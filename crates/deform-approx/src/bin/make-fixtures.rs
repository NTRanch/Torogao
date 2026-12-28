//! make-fixtures: generate the synthetic, mechanism-only test
//! fixtures for deform-approx.
//!
//! The fixtures are NOT character artefacts: weights and basis
//! morphs are seeded pseudo-random numbers over toy vertex counts,
//! so the vectors test the evaluator mechanism (payload parsing,
//! hash pin, MLP evaluation, blending, range refusal) and nothing
//! else. Real artefacts are lane-local data and never enter this
//! crate.
//!
//! Usage: make-fixtures <deform-eval-reference-binary> <fixtures-dir>
//!
//! Writes synth1/ (DFA1), synth2/ (DFA2), synth3/ (DFA3,
//! contact-phase) and synth4/ (DFA4, exemplar retrieval) artefact
//! dirs, grid*.txt pose lists, and expected/ outputs produced by
//! the reference binary, plus expected/manifest.json pinning every
//! generated file by sha256. Deterministic: the fixture stream is
//! CPython `random.Random(1397)` (MT19937, reproduced bit-exactly
//! below) and fixed evaluation poses.
//!
//! Rust port of tools/make_fixtures.py (KC8 class-4 conversion);
//! output is byte-identical to the Python original, verified
//! against captured ground truth. The "generator" provenance
//! string in the manifests is part of that byte identity and is
//! kept verbatim.

#[path = "../sha256.rs"]
mod sha256;

use std::path::{Path, PathBuf};

const SEED: u32 = 1397;

// ---- CPython-compatible MT19937 (random.Random) ----

struct PyRandom {
    state: [u32; 624],
    index: usize,
}

impl PyRandom {
    fn new(seed: u32) -> Self {
        // init_genrand(19650218) then init_by_array([seed]),
        // exactly as CPython's _randommodule.c seeds an int.
        let mut mt = [0u32; 624];
        mt[0] = 19650218;
        for i in 1..624 {
            mt[i] = 1812433253u32
                .wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        let key = [seed];
        let mut i = 1usize;
        let mut j = 0usize;
        for _ in 0..624 {
            mt[i] = (mt[i] ^ ((mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_mul(1664525)))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= 624 {
                mt[0] = mt[623];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 0..623 {
            mt[i] = (mt[i] ^ ((mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_mul(1566083941)))
                .wrapping_sub(i as u32);
            i += 1;
            if i >= 624 {
                mt[0] = mt[623];
                i = 1;
            }
        }
        mt[0] = 0x8000_0000;
        PyRandom {
            state: mt,
            index: 624,
        }
    }

    fn twist(&mut self) {
        for i in 0..624 {
            let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
            self.state[i] = self.state[(i + 397) % 624] ^ (y >> 1);
            if y % 2 == 1 {
                self.state[i] ^= 0x9908_b0df;
            }
        }
        self.index = 0;
    }

    fn int32(&mut self) -> u32 {
        if self.index >= 624 {
            self.twist();
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// CPython genrand_res53.
    fn random(&mut self) -> f64 {
        let a = self.int32() >> 5;
        let b = self.int32() >> 6;
        (a as f64 * 67108864.0 + b as f64) * (1.0 / 9007199254740992.0)
    }

    fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.random()
    }

    fn draw(&mut self, n: usize, a: f64, b: f64) -> Vec<f64> {
        (0..n).map(|_| self.uniform(a, b)).collect()
    }
}

// ---- helpers ----

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn pack_f64(vals: &[f64]) -> Vec<u8> {
    vals.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn pack_u32(vals: &[u32]) -> Vec<u8> {
    vals.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Minimal JSON value for the artefact manifests, serialized in
/// the Python `json.dump(indent=1, sort_keys=True)` layout. All
/// manifest floats are short decimals; they are carried as
/// pre-formatted strings (raw) so the bytes match CPython exactly.
#[derive(Clone)]
enum J {
    S(String),
    I(i64),
    Raw(String),
    A(Vec<J>),
    O(Vec<(String, J)>),
}

fn write_j(v: &J, level: usize, out: &mut String) {
    match v {
        J::S(s) => {
            out.push('"');
            for c in s.chars() {
                if c == '"' || c == '\\' {
                    out.push('\\');
                }
                out.push(c);
            }
            out.push('"');
        }
        J::I(i) => out.push_str(&i.to_string()),
        J::Raw(r) => out.push_str(r),
        J::A(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                out.push_str(&" ".repeat(level + 1));
                write_j(item, level + 1, out);
                if i + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(level));
            out.push(']');
        }
        J::O(pairs) => {
            let mut sorted: Vec<&(String, J)> = pairs.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            out.push_str("{\n");
            for (i, (key, val)) in sorted.iter().enumerate() {
                out.push_str(&" ".repeat(level + 1));
                write_j(&J::S((*key).clone()), level + 1, out);
                out.push_str(": ");
                write_j(val, level + 1, out);
                if i + 1 < sorted.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(level));
            out.push('}');
        }
    }
}

fn dump_j(v: &J) -> String {
    let mut s = String::new();
    write_j(v, 0, &mut s);
    s.push('\n');
    s
}

fn f(v: f64) -> J {
    // CPython repr for the manifest constants used here: integral
    // values print as "N.0", the rest in shortest decimal form.
    if v == v.trunc() && v.abs() < 1e16 {
        J::Raw(format!("{v:.1}"))
    } else {
        J::Raw(format!("{v}"))
    }
}

fn write_artefact(outdir: &Path, basis_bytes: &[u8], model: &[u8], manifest: &J) {
    std::fs::create_dir_all(outdir).expect("create artefact dir");
    std::fs::write(outdir.join("basis.f64le"), basis_bytes).expect("write basis");
    std::fs::write(outdir.join("model.bin"), model).expect("write model");
    std::fs::write(outdir.join("artefact.json"), dump_j(manifest)).expect("write manifest");
}

fn base_manifest(payload: &str) -> Vec<(String, J)> {
    vec![
        ("format".into(), J::S("deformer-approx/1".into())),
        ("payload".into(), J::S(payload.into())),
        (
            "provenance".into(),
            J::S("SYNTHETIC TEST VECTOR - mechanism only, no character data".into()),
        ),
        (
            "generator".into(),
            J::S("tools/make_fixtures.py seed 1397".into()),
        ),
    ]
}

fn with_hashes(mut pairs: Vec<(String, J)>, basis_bytes: &[u8], model: &[u8]) -> J {
    pairs.push((
        "basis_sha256".into(),
        J::S(hex(&sha256::sha256(basis_bytes))),
    ));
    pairs.push(("model_sha256".into(), J::S(hex(&sha256::sha256(model)))));
    J::O(pairs)
}

fn gen_dfa1(rng: &mut PyRandom, outdir: &Path) {
    let (r, k, h) = (5usize, 2usize, 4usize);
    let (tmin, tmax) = (0.0f64, 120.0f64);
    let basis = rng.draw(k * r * 3, -0.01, 0.01);
    let basis_bytes = pack_f64(&basis);
    let cmean = rng.draw(k, -0.5, 0.5);
    let cstd = rng.draw(k, 0.5, 1.5);
    let w1 = rng.draw(3 * h, -1.0, 1.0);
    let b1 = rng.draw(h, -0.5, 0.5);
    let w2 = rng.draw(h * k, -1.0, 1.0);
    let b2 = rng.draw(k, -0.5, 0.5);
    let mut mb = Vec::new();
    mb.extend_from_slice(b"DFA1");
    mb.extend_from_slice(&pack_u32(&[1, r as u32, k as u32, h as u32]));
    mb.extend_from_slice(&pack_f64(&[tmin, tmax]));
    for arr in [&cmean, &cstd, &w1, &b1, &w2, &b2] {
        mb.extend_from_slice(&pack_f64(arr));
    }
    mb.extend_from_slice(&sha256::sha256(&basis_bytes));
    let mut pairs = base_manifest("DFA1");
    pairs.push(("region_verts".into(), J::I(r as i64)));
    pairs.push(("basis_k".into(), J::I(k as i64)));
    pairs.push(("hidden".into(), J::I(h as i64)));
    pairs.push(("theta_range_deg".into(), J::A(vec![f(tmin), f(tmax)])));
    write_artefact(
        outdir,
        &basis_bytes,
        &mb,
        &with_hashes(pairs, &basis_bytes, &mb),
    );
}

fn gen_dfa2(rng: &mut PyRandom, outdir: &Path) {
    let regions: [(usize, usize); 2] = [(4, 2), (3, 3)];
    let (fd, h) = (8usize, 4usize);
    let (tmin, tmax, pmin, pmax) = (0.0f64, 145.0f64, -45.0f64, 135.0f64);
    let (ext_knee, ext_slope, flex_knee, flex_slope) = (15.0f64, 0.9f64, 105.0f64, 0.45f64);
    let mut basis: Vec<f64> = Vec::new();
    for (r, k) in regions {
        basis.extend(rng.draw(k * r * 3, -0.01, 0.01));
    }
    let basis_bytes = pack_f64(&basis);
    let mut mb = Vec::new();
    mb.extend_from_slice(b"DFA2");
    mb.extend_from_slice(&pack_u32(&[2, 2]));
    mb.extend_from_slice(&pack_f64(&[
        tmin, tmax, pmin, pmax, ext_knee, ext_slope, flex_knee, flex_slope,
    ]));
    mb.extend_from_slice(&pack_u32(&[fd as u32, h as u32, regions.len() as u32]));
    for (r, k) in regions {
        let cmean = rng.draw(k, -0.5, 0.5);
        let cstd = rng.draw(k, 0.5, 1.5);
        let w1 = rng.draw(fd * h, -1.0, 1.0);
        let b1 = rng.draw(h, -0.5, 0.5);
        let w2 = rng.draw(h * k, -1.0, 1.0);
        let b2 = rng.draw(k, -0.5, 0.5);
        mb.extend_from_slice(&pack_u32(&[r as u32, k as u32]));
        for arr in [&cmean, &cstd, &w1, &b1, &w2, &b2] {
            mb.extend_from_slice(&pack_f64(arr));
        }
    }
    mb.extend_from_slice(&sha256::sha256(&basis_bytes));
    let mut pairs = base_manifest("DFA2");
    pairs.push((
        "regions".into(),
        J::A(
            regions
                .iter()
                .map(|(r, k)| {
                    J::O(vec![
                        ("verts".into(), J::I(*r as i64)),
                        ("basis_k".into(), J::I(*k as i64)),
                    ])
                })
                .collect(),
        ),
    ));
    pairs.push(("feature_dim".into(), J::I(fd as i64)));
    pairs.push(("hidden".into(), J::I(h as i64)));
    pairs.push(("theta_range_deg".into(), J::A(vec![f(tmin), f(tmax)])));
    pairs.push(("phi_range_deg".into(), J::A(vec![f(pmin), f(pmax)])));
    pairs.push((
        "coupled_envelope".into(),
        J::O(vec![
            ("ext_knee".into(), f(ext_knee)),
            ("ext_slope".into(), f(ext_slope)),
            ("flex_knee".into(), f(flex_knee)),
            ("flex_slope".into(), f(flex_slope)),
        ]),
    ));
    write_artefact(
        outdir,
        &basis_bytes,
        &mb,
        &with_hashes(pairs, &basis_bytes, &mb),
    );
}

fn gen_dfa3(rng: &mut PyRandom, outdir: &Path) {
    let (r, k, fd, h) = (5usize, 2usize, 8usize, 4usize);
    let (tmin, tmax, cmin, cmax) = (0.0f64, 145.0f64, 0.0f64, 1.0f64);
    let basis = rng.draw(k * r * 3, -0.01, 0.01);
    let basis_bytes = pack_f64(&basis);
    let cmean = rng.draw(k, -0.5, 0.5);
    let cstd = rng.draw(k, 0.5, 1.5);
    let w1 = rng.draw(fd * h, -1.0, 1.0);
    let b1 = rng.draw(h, -0.5, 0.5);
    let w2 = rng.draw(h * k, -1.0, 1.0);
    let b2 = rng.draw(k, -0.5, 0.5);
    let mut mb = Vec::new();
    mb.extend_from_slice(b"DFA3");
    mb.extend_from_slice(&pack_u32(&[3, 2]));
    mb.extend_from_slice(&pack_f64(&[tmin, tmax, cmin, cmax]));
    mb.extend_from_slice(&pack_u32(&[fd as u32, h as u32, 1]));
    mb.extend_from_slice(&pack_u32(&[r as u32, k as u32]));
    for arr in [&cmean, &cstd, &w1, &b1, &w2, &b2] {
        mb.extend_from_slice(&pack_f64(arr));
    }
    mb.extend_from_slice(&sha256::sha256(&basis_bytes));
    let mut pairs = base_manifest("DFA3");
    pairs.push(("region_verts".into(), J::I(r as i64)));
    pairs.push(("basis_k".into(), J::I(k as i64)));
    pairs.push(("hidden".into(), J::I(h as i64)));
    pairs.push(("theta_range_deg".into(), J::A(vec![f(tmin), f(tmax)])));
    pairs.push(("contact_range".into(), J::A(vec![f(cmin), f(cmax)])));
    write_artefact(
        outdir,
        &basis_bytes,
        &mb,
        &with_hashes(pairs, &basis_bytes, &mb),
    );
}

fn gen_dfa4(rng: &mut PyRandom, outdir: &Path) {
    let inputs: [(f64, f64, f64); 2] = [(0.0, 145.0, 1.0 / 145.0), (-90.0, 135.0, 1.0 / 225.0)];
    let poses: [(f64, f64); 6] = [
        (0.0, -90.0),
        (30.0, -30.0),
        (60.0, 30.0),
        (90.0, 60.0),
        (120.0, 100.0),
        (145.0, 135.0),
    ];
    let regions: [usize; 2] = [4, 3];
    let per_exemplar: usize = regions.iter().map(|r| r * 3).sum();
    let basis = rng.draw(poses.len() * per_exemplar, -0.01, 0.01);
    let basis_bytes = pack_f64(&basis);
    let mut mb = Vec::new();
    mb.extend_from_slice(b"DFA4");
    mb.extend_from_slice(&pack_u32(&[4, inputs.len() as u32]));
    for (lo, hi, sc) in inputs {
        mb.extend_from_slice(&pack_f64(&[lo, hi, sc]));
    }
    mb.extend_from_slice(&pack_u32(&[poses.len() as u32, regions.len() as u32]));
    for r in regions {
        mb.extend_from_slice(&pack_u32(&[r as u32]));
    }
    let flat: Vec<f64> = poses.iter().flat_map(|p| [p.0, p.1]).collect();
    mb.extend_from_slice(&pack_f64(&flat));
    mb.extend_from_slice(&sha256::sha256(&basis_bytes));
    let mut pairs = base_manifest("DFA4");
    pairs.push(("exemplars".into(), J::I(poses.len() as i64)));
    pairs.push((
        "regions".into(),
        J::A(regions.iter().map(|r| J::I(*r as i64)).collect()),
    ));
    pairs.push((
        "input_ranges".into(),
        J::A(
            inputs
                .iter()
                .map(|(lo, hi, _)| J::A(vec![f(*lo), f(*hi)]))
                .collect(),
        ),
    ));
    write_artefact(
        outdir,
        &basis_bytes,
        &mb,
        &with_hashes(pairs, &basis_bytes, &mb),
    );
}

fn run(exe: &str, args: &[String]) {
    let p = std::process::Command::new(exe)
        .args(args)
        .output()
        .expect("run reference binary");
    assert!(
        p.status.success(),
        "{} failed: {}",
        args[0],
        String::from_utf8_lossy(&p.stderr)
    );
}

fn collect_files(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("read dir")
        .map(|e| e.expect("entry").path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_files(&p, base, out);
        } else {
            out.push(p.strip_prefix(base).expect("prefix").to_path_buf());
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let exe = &args[1];
    let fx = PathBuf::from(&args[2]);
    let mut rng = PyRandom::new(SEED);
    std::fs::create_dir_all(&fx).expect("create fixtures dir");
    gen_dfa1(&mut rng, &fx.join("synth1"));
    gen_dfa2(&mut rng, &fx.join("synth2"));
    gen_dfa3(&mut rng, &fx.join("synth3"));
    gen_dfa4(&mut rng, &fx.join("synth4"));

    // Grid pose lists: fixed constants, byte-identical to the
    // Python tool's formatting of its literal tables.
    std::fs::write(fx.join("grid1.txt"), "0\n15\n30\n45\n60\n90\n120\n").expect("grid1");
    std::fs::write(
        fx.join("grid2.txt"),
        "0 0\n45 30\n90 -20\n120 60\n145 105\n118 -45\n131.5 135\n",
    )
    .expect("grid2");
    std::fs::write(fx.join("grid3.txt"), "0 0\n45 0.5\n90 1\n145 0.25\n").expect("grid3");
    std::fs::write(fx.join("grid4.txt"), "0 -90\n60 30\n145 135\n30 -30\n").expect("grid4");

    let exp = fx.join("expected");
    std::fs::create_dir_all(&exp).expect("create expected");
    let j = |parts: &[&str]| parts.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let fx_s = fx.display().to_string();
    let exp_s = exp.display().to_string();
    let jobs: Vec<Vec<String>> = vec![
        j(&[
            "eval",
            &format!("{fx_s}/synth1"),
            "45",
            &format!("{exp_s}/eval1-45.f64le"),
        ]),
        j(&[
            "sweep",
            &format!("{fx_s}/synth1"),
            &format!("{fx_s}/grid1.txt"),
            &format!("{exp_s}/sweep1.f64le"),
        ]),
        j(&[
            "eval2",
            &format!("{fx_s}/synth2"),
            "90",
            "30",
            &format!("{exp_s}/eval2-90-30.f64le"),
        ]),
        j(&[
            "sweep2",
            &format!("{fx_s}/synth2"),
            &format!("{fx_s}/grid2.txt"),
            &format!("{exp_s}/sweep2.f64le"),
        ]),
        j(&[
            "eval3",
            &format!("{fx_s}/synth3"),
            "45",
            "0.5",
            &format!("{exp_s}/eval3-45-05.f64le"),
        ]),
        j(&[
            "sweep3",
            &format!("{fx_s}/synth3"),
            &format!("{fx_s}/grid3.txt"),
            &format!("{exp_s}/sweep3.f64le"),
        ]),
        j(&[
            "eval4",
            &format!("{fx_s}/synth4"),
            "60",
            "30",
            &format!("{exp_s}/eval4-60-30.f64le"),
        ]),
        j(&[
            "sweep4",
            &format!("{fx_s}/synth4"),
            &format!("{fx_s}/grid4.txt"),
            &format!("{exp_s}/sweep4.f64le"),
        ]),
    ];
    for job in &jobs {
        run(exe, job);
    }

    let mut files = Vec::new();
    collect_files(&fx, &fx, &mut files);
    let mut pairs: Vec<(String, J)> = Vec::new();
    for rel in &files {
        let rel_s = rel.display().to_string();
        if rel_s == "expected/manifest.json" {
            continue;
        }
        let bytes = std::fs::read(fx.join(rel)).expect("read generated");
        pairs.push((rel_s, J::S(hex(&sha256::sha256(&bytes)))));
    }
    let manifest = J::O(vec![
        (
            "provenance".into(),
            J::S("expected outputs recorded from the crate of record's deform-eval binary over the synthetic fixtures".into()),
        ),
        ("seed".into(), J::I(SEED as i64)),
        ("files_sha256".into(), J::O(pairs)),
    ]);
    std::fs::write(exp.join("manifest.json"), dump_j(&manifest)).expect("write manifest");
    println!("fixtures written under {}", fx.display());
}
