//! skin-deform-bench: host harness for the K2 Mojo GPU kernel stage
//! (linear-blend skinning combined with deformer-approx/1 basis
//! evaluation). This binary is the stage's CPU reference of record:
//! the Mojo kernel in `../mojo/skin_deform.mojo` transcribes the
//! stage function below expression-for-expression, and the parity
//! gate byte-compares GPU output against this reference.
//!
//! Stage semantics (the contract both sides implement):
//!
//!   delta_v   = sum over the vertex's terms, in stored order
//!               (region order, then basis index), of
//!               coeff[slot] * basis[term_offset + j],  j in 0..3
//!   point     = bind_v + delta_v                      (bind space)
//!   world_v   = sum over the 4 influence slots, in slot order, of
//!               weight_s * (M[bone_s] * (point, 1))
//!
//! This is torogao-rig's skinning contract
//! (`crates/torogao-rig/src/skin.rs`: `world_i = sum_b w_ib *
//! (abs_b * inv_bind_b) * (v_i + deform_i)`) carried to 3D f64, with
//! the deformer-approx/1 delta as `deform_i`. Skin matrices
//! (abs * inv_bind per bone per pose) are host-computed inputs; the
//! deformer coefficients are host-computed inputs (see below).
//!
//! CPU/GPU boundary: the deformer-approx/1 MLP (features with
//! sin(pi*x), hidden tanh, de-standardised output) is evaluated
//! HOST-side, per pose, by the deformer programme's evaluator of
//! record. Transcendentals stay off the device -- the same
//! pre-activation discipline as torogao-render3d's Mojo splat
//! kernel, whose bit-exactness rests on the kernel needing no
//! transcendentals. Everything the kernel does is IEEE-exact
//! +, * on f64 in a fixed association order. The `coeff-check`
//! mode below proves this harness's own transcription of the MLP
//! reproduces the crate of record's recorded fixture outputs
//! bit-exactly, so coefficients handed to the stage are the format's
//! own values.
//!
//! Bounds: every count is validated against the input file length
//! before any allocation; fixture dimensions are compile-time
//! constants in `gen`.

use std::env;
use std::fs;
use std::process::exit;

// ------------------------------------------------------------------
// Part 1: deformer-approx/1 evaluator transcription (coefficients).
// Transcribed from the bundled crate of record
// (ml-deformer-adaptation-20261203, bundled/deform-approx/src/main.rs,
// sha256 48ddfe124fc4e36586ada46ddc58c90d121d598b8482d1963a8f86406d354b67):
// identical payload parsing, identical feature/MLP/blend arithmetic
// and association order. Hash-pin verification of basis.f64le stays
// with the evaluator of record; this harness reads fixtures only.
// ------------------------------------------------------------------

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn u32(&mut self) -> u32 {
        let v = u32::from_le_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        v
    }
    fn f64(&mut self) -> f64 {
        let v = f64::from_le_bytes(self.buf[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        v
    }
    fn f64s(&mut self, n: usize) -> Vec<f64> {
        (0..n).map(|_| self.f64()).collect()
    }
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        s
    }
}

fn mlp(
    feats: &[f64],
    hidden: usize,
    k: usize,
    w1: &[f64],
    b1: &[f64],
    w2: &[f64],
    b2: &[f64],
    cmean: &[f64],
    cstd: &[f64],
) -> Vec<f64> {
    let d = feats.len();
    let mut h = vec![0.0f64; hidden];
    for j in 0..hidden {
        let mut acc = b1[j];
        for i in 0..d {
            acc += feats[i] * w1[i * hidden + j];
        }
        h[j] = acc.tanh();
    }
    let mut coeff = vec![0.0f64; k];
    for i in 0..k {
        let mut acc = b2[i];
        for j in 0..hidden {
            acc += h[j] * w2[j * k + i];
        }
        coeff[i] = acc * cstd[i] + cmean[i];
    }
    coeff
}

fn blend(coeff: &[f64], basis: &[f64], r: usize) -> Vec<f64> {
    let mut out = vec![0.0f64; r * 3];
    for (i, &c) in coeff.iter().enumerate() {
        let base = i * r * 3;
        for v in 0..r * 3 {
            out[v] += c * basis[base + v];
        }
    }
    out
}

fn read_basis_raw(dir: &str) -> Vec<f64> {
    let bbuf = fs::read(format!("{dir}/basis.f64le")).expect("read basis.f64le");
    bbuf.chunks_exact(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn eval_dfa1(dir: &str, theta_deg: f64) -> Vec<f64> {
    let mbuf = fs::read(format!("{dir}/model.bin")).expect("read model.bin");
    assert_eq!(&mbuf[0..4], b"DFA1", "DFA1 magic");
    let mut rd = Reader { buf: &mbuf, pos: 4 };
    assert_eq!(rd.u32(), 1, "DFA1 version");
    let r = rd.u32() as usize;
    let k = rd.u32() as usize;
    let hidden = rd.u32() as usize;
    let theta_min = rd.f64();
    let theta_max = rd.f64();
    let cmean = rd.f64s(k);
    let cstd = rd.f64s(k);
    let w1 = rd.f64s(3 * hidden);
    let b1 = rd.f64s(hidden);
    let w2 = rd.f64s(hidden * k);
    let b2 = rd.f64s(k);
    let _hash = rd.bytes(32);
    let basis = read_basis_raw(dir);
    assert_eq!(basis.len(), k * r * 3, "DFA1 basis size");
    let x = (theta_deg - theta_min) / (theta_max - theta_min);
    let feats = [x, (std::f64::consts::PI * x).sin(), x * x];
    let coeff = mlp(&feats, hidden, k, &w1, &b1, &w2, &b2, &cmean, &cstd);
    blend(&coeff, &basis, r)
}

struct Region2 {
    r: usize,
    k: usize,
    cmean: Vec<f64>,
    cstd: Vec<f64>,
    w1: Vec<f64>,
    b1: Vec<f64>,
    w2: Vec<f64>,
    b2: Vec<f64>,
    basis_off: usize,
}

fn eval_dfa2(dir: &str, theta: f64, phi: f64) -> Vec<f64> {
    let mbuf = fs::read(format!("{dir}/model.bin")).expect("read model.bin");
    assert_eq!(&mbuf[0..4], b"DFA2", "DFA2 magic");
    let mut rd = Reader { buf: &mbuf, pos: 4 };
    assert_eq!(rd.u32(), 2, "DFA2 version");
    assert_eq!(rd.u32(), 2, "DFA2 inputs");
    let theta_min = rd.f64();
    let theta_max = rd.f64();
    let phi_min = rd.f64();
    let phi_max = rd.f64();
    let _ext_knee = rd.f64();
    let _ext_slope = rd.f64();
    let _flex_knee = rd.f64();
    let _flex_slope = rd.f64();
    let fdim = rd.u32() as usize;
    let hidden = rd.u32() as usize;
    let n_regions = rd.u32() as usize;
    let mut regions = Vec::new();
    let mut off = 0usize;
    for _ in 0..n_regions {
        let r = rd.u32() as usize;
        let k = rd.u32() as usize;
        let cmean = rd.f64s(k);
        let cstd = rd.f64s(k);
        let w1 = rd.f64s(fdim * hidden);
        let b1 = rd.f64s(hidden);
        let w2 = rd.f64s(hidden * k);
        let b2 = rd.f64s(k);
        regions.push(Region2 {
            r,
            k,
            cmean,
            cstd,
            w1,
            b1,
            w2,
            b2,
            basis_off: off,
        });
        off += k * r * 3;
    }
    let _hash = rd.bytes(32);
    let basis = read_basis_raw(dir);
    assert_eq!(basis.len(), off, "DFA2 basis size");
    let x1 = (theta - theta_min) / (theta_max - theta_min);
    let x2 = (phi - phi_min) / (phi_max - phi_min);
    let s1 = (std::f64::consts::PI * x1).sin();
    let feats = [
        x1,
        s1,
        x1 * x1,
        x2,
        (std::f64::consts::PI * x2).sin(),
        x2 * x2,
        x1 * x2,
        s1 * x2,
    ];
    assert_eq!(feats.len(), fdim, "feature dim");
    let mut out = Vec::new();
    for reg in &regions {
        let coeff = mlp(
            &feats, hidden, reg.k, &reg.w1, &reg.b1, &reg.w2, &reg.b2, &reg.cmean, &reg.cstd,
        );
        let blk = blend(
            &coeff,
            &basis[reg.basis_off..reg.basis_off + reg.k * reg.r * 3],
            reg.r,
        );
        out.extend_from_slice(&blk);
    }
    out
}

fn f64le_bytes(data: &[f64]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(data.len() * 8);
    for v in data {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    buf
}

fn coeff_check(fixtures: &str) -> i32 {
    let mut fails = 0;
    let mut check = |name: &str, got: Vec<f64>, expected_path: String| {
        let expected = fs::read(&expected_path).expect("read expected");
        if f64le_bytes(&got) == expected {
            println!("COEFF_CHECK {name} BIT-EXACT");
        } else {
            println!("COEFF_CHECK {name} MISMATCH");
            fails += 1;
        }
    };
    let s1 = format!("{fixtures}/synth1");
    let s2 = format!("{fixtures}/synth2");
    check(
        "dfa1-eval45",
        eval_dfa1(&s1, 45.0),
        format!("{fixtures}/expected/eval1-45.f64le"),
    );
    // DFA1 sweep over grid1.txt
    let grid1 = fs::read_to_string(format!("{fixtures}/grid1.txt")).unwrap();
    let mut all = Vec::new();
    for line in grid1.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        all.extend_from_slice(&eval_dfa1(&s1, line.parse().unwrap()));
    }
    check(
        "dfa1-sweep",
        all,
        format!("{fixtures}/expected/sweep1.f64le"),
    );
    check(
        "dfa2-eval90-30",
        eval_dfa2(&s2, 90.0, 30.0),
        format!("{fixtures}/expected/eval2-90-30.f64le"),
    );
    let grid2 = fs::read_to_string(format!("{fixtures}/grid2.txt")).unwrap();
    let mut all = Vec::new();
    for line in grid2.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let t: f64 = it.next().unwrap().parse().unwrap();
        let p: f64 = it.next().unwrap().parse().unwrap();
        all.extend_from_slice(&eval_dfa2(&s2, t, p));
    }
    check(
        "dfa2-sweep",
        all,
        format!("{fixtures}/expected/sweep2.f64le"),
    );
    if fails == 0 {
        println!("COEFF_CHECK ALL BIT-EXACT");
        0
    } else {
        println!("COEFF_CHECK FAILURES {fails}");
        1
    }
}

// ------------------------------------------------------------------
// Part 2: the stage fixture + CPU reference.
// File layout (little-endian; header = 16 u64 = 128 bytes):
//   header: [V, P, B, TMAX, COEFFS, NBASIS_ELEMS,
//            off_bind, off_bone, off_weight, off_terms, off_tcount,
//            off_basis, off_coeffs, off_mats, total_bytes, 0]
//   bind:     V*3 f64            bind-space positions
//   bone:     V*4 u32            influence bone indices, slot order
//   weight:   V*4 f64            influence weights, slot order
//   terms:    V*TMAX*2 u32       (coeff slot, basis elem offset)
//   tcount:   V u32              live terms per vertex (<= TMAX)
//   basis:    NBASIS_ELEMS f64   all region basis blocks concatenated
//   coeffs:   P*COEFFS f64       per-pose coefficients, region order
//   mats:     P*B*16 f64         skin matrices, column-major
// Output: P*V*3 f64 world positions, pose-major.
// ------------------------------------------------------------------

const HEADER_U64: usize = 16;
const HEADER_BYTES: usize = HEADER_U64 * 8;

struct Stage {
    v: usize,
    p: usize,
    b: usize,
    tmax: usize,
    coeffs: usize,
    bind: Vec<f64>,
    bone: Vec<u32>,
    weight: Vec<f64>,
    terms: Vec<u32>,
    tcount: Vec<u32>,
    basis: Vec<f64>,
    coeff: Vec<f64>,
    mats: Vec<f64>,
}

fn stage_eval(s: &Stage) -> Vec<f64> {
    let mut out = vec![0.0f64; s.p * s.v * 3];
    for p in 0..s.p {
        for v in 0..s.v {
            // delta: terms in stored order (region order, then k).
            let mut d = [0.0f64; 3];
            let tc = s.tcount[v] as usize;
            for t in 0..tc {
                let slot = s.terms[(v * s.tmax + t) * 2] as usize;
                let off = s.terms[(v * s.tmax + t) * 2 + 1] as usize;
                let c = s.coeff[p * s.coeffs + slot];
                for j in 0..3 {
                    d[j] += c * s.basis[off + j];
                }
            }
            let px = s.bind[v * 3] + d[0];
            let py = s.bind[v * 3 + 1] + d[1];
            let pz = s.bind[v * 3 + 2] + d[2];
            // LBS: slots in order, out += moved * weight.
            let mut o = [0.0f64; 3];
            for slot in 0..4 {
                let bone = s.bone[v * 4 + slot] as usize;
                let w = s.weight[v * 4 + slot];
                let m = &s.mats[(p * s.b + bone) * 16..(p * s.b + bone) * 16 + 16];
                // Column-major Mat4 * (x, y, z, 1), rows folded
                // ((a + b) + c) + d, the splat kernel's apply_mat
                // association.
                let mx = ((m[0] * px + m[4] * py) + m[8] * pz) + m[12];
                let my = ((m[1] * px + m[5] * py) + m[9] * pz) + m[13];
                let mz = ((m[2] * px + m[6] * py) + m[10] * pz) + m[14];
                o[0] += mx * w;
                o[1] += my * w;
                o[2] += mz * w;
            }
            let dst = (p * s.v + v) * 3;
            out[dst] = o[0];
            out[dst + 1] = o[1];
            out[dst + 2] = o[2];
        }
    }
    out
}

fn write_stage(s: &Stage) -> Vec<u8> {
    let v = s.v;
    let off_bind = HEADER_BYTES;
    let off_bone = off_bind + v * 3 * 8;
    let off_weight = off_bone + v * 4 * 4;
    let off_terms = off_weight + v * 4 * 8;
    let off_tcount = off_terms + v * s.tmax * 2 * 4;
    let off_basis = off_tcount + v * 4;
    let off_coeffs = off_basis + s.basis.len() * 8;
    let off_mats = off_coeffs + s.coeff.len() * 8;
    let total = off_mats + s.mats.len() * 8;
    let header: [u64; HEADER_U64] = [
        v as u64,
        s.p as u64,
        s.b as u64,
        s.tmax as u64,
        s.coeffs as u64,
        s.basis.len() as u64,
        off_bind as u64,
        off_bone as u64,
        off_weight as u64,
        off_terms as u64,
        off_tcount as u64,
        off_basis as u64,
        off_coeffs as u64,
        off_mats as u64,
        total as u64,
        0,
    ];
    let mut buf = Vec::with_capacity(total);
    for h in header {
        buf.extend_from_slice(&h.to_le_bytes());
    }
    buf.extend_from_slice(&f64le_bytes(&s.bind));
    for x in &s.bone {
        buf.extend_from_slice(&x.to_le_bytes());
    }
    buf.extend_from_slice(&f64le_bytes(&s.weight));
    for x in &s.terms {
        buf.extend_from_slice(&x.to_le_bytes());
    }
    for x in &s.tcount {
        buf.extend_from_slice(&x.to_le_bytes());
    }
    buf.extend_from_slice(&f64le_bytes(&s.basis));
    buf.extend_from_slice(&f64le_bytes(&s.coeff));
    buf.extend_from_slice(&f64le_bytes(&s.mats));
    assert_eq!(buf.len(), total, "stage file length");
    buf
}

fn read_stage(buf: &[u8]) -> Stage {
    assert!(buf.len() >= HEADER_BYTES, "stage file shorter than header");
    let h = |i: usize| -> u64 { u64::from_le_bytes(buf[i * 8..i * 8 + 8].try_into().unwrap()) };
    let (v, p, b, tmax, coeffs) = (
        h(0) as usize,
        h(1) as usize,
        h(2) as usize,
        h(3) as usize,
        h(4) as usize,
    );
    let total = h(14) as usize;
    assert_eq!(buf.len(), total, "stage file length does not match header");
    let f64s = |off: usize, n: usize| -> Vec<f64> {
        buf[off..off + n * 8]
            .chunks_exact(8)
            .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
            .collect()
    };
    let u32s = |off: usize, n: usize| -> Vec<u32> {
        buf[off..off + n * 4]
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect()
    };
    Stage {
        v,
        p,
        b,
        tmax,
        coeffs,
        bind: f64s(h(6) as usize, v * 3),
        bone: u32s(h(7) as usize, v * 4),
        weight: f64s(h(8) as usize, v * 4),
        terms: u32s(h(9) as usize, v * tmax * 2),
        tcount: u32s(h(10) as usize, v),
        basis: f64s(h(11) as usize, h(5) as usize),
        coeff: f64s(h(12) as usize, p * coeffs),
        mats: f64s(h(13) as usize, p * b * 16),
    }
}

// SplitMix64: deterministic fixture generation, no dependencies.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        // [0, 1) with 53 random bits.
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

fn gen_stage(seed: u64) -> Stage {
    // Fixture dimensions: a batched, resident workload (32 poses x
    // 8192 verts), two deformer regions with an overlap band, in the
    // DFA2 shape (region A k=4 over local verts 0..2048, region B
    // k=3 over local verts 1024..3072 of the region window).
    let v = 8192usize;
    let p = 32usize;
    let b = 16usize;
    let coeffs = 7usize; // 4 (region A) + 3 (region B)
    let tmax = 7usize;
    let region_verts = 2048usize;
    let basis_elems = (4 + 3) * region_verts * 3;
    let mut rng = Rng(seed);
    let mut bind = vec![0.0f64; v * 3];
    for x in bind.iter_mut() {
        *x = rng.range(-1.0, 1.0);
    }
    let mut basis = vec![0.0f64; basis_elems];
    for x in basis.iter_mut() {
        *x = rng.range(-0.02, 0.02);
    }
    let mut coeff = vec![0.0f64; p * coeffs];
    for x in coeff.iter_mut() {
        *x = rng.range(-1.5, 1.5);
    }
    // Skin matrices: per pose per bone, rotation from a normalised
    // quaternion + translation, column-major.
    let mut mats = vec![0.0f64; p * b * 16];
    for i in 0..p * b {
        let (mut qx, mut qy, mut qz, mut qw) = (
            rng.range(-1.0, 1.0),
            rng.range(-1.0, 1.0),
            rng.range(-1.0, 1.0),
            rng.range(-1.0, 1.0),
        );
        let n = (qx * qx + qy * qy + qz * qz + qw * qw).sqrt();
        qx /= n;
        qy /= n;
        qz /= n;
        qw /= n;
        let (tx, ty, tz) = (
            rng.range(-2.0, 2.0),
            rng.range(-2.0, 2.0),
            rng.range(-2.0, 2.0),
        );
        let m = &mut mats[i * 16..i * 16 + 16];
        m[0] = 1.0 - 2.0 * (qy * qy + qz * qz);
        m[1] = 2.0 * (qx * qy + qw * qz);
        m[2] = 2.0 * (qx * qz - qw * qy);
        m[3] = 0.0;
        m[4] = 2.0 * (qx * qy - qw * qz);
        m[5] = 1.0 - 2.0 * (qx * qx + qz * qz);
        m[6] = 2.0 * (qy * qz + qw * qx);
        m[7] = 0.0;
        m[8] = 2.0 * (qx * qz + qw * qy);
        m[9] = 2.0 * (qy * qz - qw * qx);
        m[10] = 1.0 - 2.0 * (qx * qx + qy * qy);
        m[11] = 0.0;
        m[12] = tx;
        m[13] = ty;
        m[14] = tz;
        m[15] = 1.0;
    }
    // Influences: two live slots (distinct bones, weights summing
    // to 1), two zero-weight slots.
    let mut bone = vec![0u32; v * 4];
    let mut weight = vec![0.0f64; v * 4];
    for i in 0..v {
        let b0 = (rng.next() % b as u64) as u32;
        let mut b1 = (rng.next() % b as u64) as u32;
        if b1 == b0 {
            b1 = (b0 + 1) % b as u32;
        }
        let w0 = rng.range(0.05, 0.95);
        bone[i * 4] = b0;
        bone[i * 4 + 1] = b1;
        weight[i * 4] = w0;
        weight[i * 4 + 1] = 1.0 - w0;
    }
    // Terms: region A covers verts 0..2048 (slots 0..4), region B
    // covers verts 1024..3072 (slots 4..7). Stored in region order,
    // then basis index -- the crate blend's accumulation order.
    let mut terms = vec![0u32; v * tmax * 2];
    let mut tcount = vec![0u32; v];
    for i in 0..v {
        let mut t = 0usize;
        if i < region_verts {
            let la = i;
            for k in 0..4 {
                terms[(i * tmax + t) * 2] = k as u32;
                terms[(i * tmax + t) * 2 + 1] = (k * region_verts * 3 + la * 3) as u32;
                t += 1;
            }
        }
        if (1024..3072).contains(&i) {
            let lb = i - 1024;
            for k in 0..3 {
                terms[(i * tmax + t) * 2] = (4 + k) as u32;
                terms[(i * tmax + t) * 2 + 1] =
                    (4 * region_verts * 3 + k * region_verts * 3 + lb * 3) as u32;
                t += 1;
            }
        }
        tcount[i] = t as u32;
    }
    Stage {
        v,
        p,
        b,
        tmax,
        coeffs,
        bind,
        bone,
        weight,
        terms,
        tcount,
        basis,
        coeff,
        mats,
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: skin-deform-bench <coeff-check|gen|reference|perturb> ...");
        exit(64);
    }
    match args[1].as_str() {
        "coeff-check" => exit(coeff_check(&args[2])),
        "gen" => {
            let seed: u64 = args[2].parse().expect("seed");
            let s = gen_stage(seed);
            fs::write(&args[3], write_stage(&s)).expect("write fixture");
            fs::write(&args[4], f64le_bytes(&stage_eval(&s))).expect("write expected");
            println!(
                "GEN seed={} V={} P={} B={} fixture_bytes={}",
                seed,
                s.v,
                s.p,
                s.b,
                write_stage(&s).len()
            );
        }
        "reference" => {
            let buf = fs::read(&args[2]).expect("read fixture");
            let s = read_stage(&buf);
            let out = stage_eval(&s);
            fs::write(&args[3], f64le_bytes(&out)).expect("write output");
            println!("REFERENCE wrote {} f64", out.len());
        }
        "perturb" => {
            // Divergence control input: one coefficient moved by
            // +0.001 (pose 0, slot 0). Any honest parity comparison
            // against the unperturbed expected output must FAIL.
            let buf = fs::read(&args[2]).expect("read fixture");
            let mut s = read_stage(&buf);
            s.coeff[0] += 0.001;
            fs::write(&args[3], write_stage(&s)).expect("write perturbed");
            println!("PERTURB coeff[0] += 0.001");
        }
        other => {
            eprintln!("unknown subcommand {other}");
            exit(64);
        }
    }
}
