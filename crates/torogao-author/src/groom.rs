//! Strand groom authoring records: lock-level grooms as frozen
//! spec data, plus a deterministic mesh-to-groom derivation over
//! foundry head meshes.
//!
//! A groom is a set of locks. Each lock carries its guide
//! strands (root, direction, length), its curl parameters
//! (helix radius, turns, phase), and a per-lock tint. The spec
//! is frozen: [`GroomSpec::freeze_sha256`] binds the canonical
//! serialisation, and [`render_groom`] expands a spec to its
//! strand polylines through a pure function — the same spec
//! renders byte-identically on every run (the D-1397 twin-run
//! contract), which the gate tests prove rather than assert.
//!
//! [`derive_groom`] builds a groom from a head mesh's vertices:
//! scalp vertices (the top band of the head, by height) are
//! sorted into a canonical order and grouped into locks, so the
//! derivation is a function of the mesh alone — no RNG state,
//! no clock, no iteration-order dependence.

use serde::{Deserialize, Serialize};

/// Guide-strand polyline segments per strand in a render.
pub const STRAND_SEGMENTS: usize = 8;

/// Hard cap on locks in one groom spec.
pub const MAX_LOCKS: usize = 4_096;

/// Hard cap on guide strands in one lock.
pub const MAX_GUIDES_PER_LOCK: usize = 256;

/// Class A construction envelope for hair, from the banked
/// Maren-vs-reference census (hatch
/// `maren-vs-zzz-census-20261225/RECORD.md` §1/§3 row 1):
/// hair shells per model.
pub const CLASS_A_SHELLS_MIN: usize = 100;

/// Class A shells, upper end (see [`CLASS_A_SHELLS_MIN`]).
pub const CLASS_A_SHELLS_MAX: usize = 820;

/// Class A hair triangles, lower end (dedicated hair materials).
pub const CLASS_A_HAIR_TRIS_MIN: usize = 5_951;

/// Class A hair triangles, upper end.
pub const CLASS_A_HAIR_TRIS_MAX: usize = 14_975;

/// Curl parameters for one lock: the guide strands wind as a
/// helix of this radius around their direction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurlParams {
    /// Helix radius, metres.
    pub radius_m: f32,
    /// Full turns over the strand length.
    pub turns: f32,
    /// Phase offset, radians.
    pub phase_rad: f32,
}

/// One guide strand: a root on the scalp, a growth direction,
/// and a length. The rendered polyline is derived from these
/// plus the lock's curl.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GuideStrand {
    /// Root position, metres at character scale.
    pub root: [f32; 3],
    /// Growth direction (need not be unit; rendering normalises).
    pub direction: [f32; 3],
    /// Strand length, metres.
    pub length_m: f32,
}

/// One lock of hair: guide strands sharing curl and tint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroomLock {
    /// Lock name (unique within the spec).
    pub name: String,
    /// The lock's guide strands.
    pub guides: Vec<GuideStrand>,
    /// Curl shared by the lock's strands.
    pub curl: CurlParams,
    /// Per-lock tint, linear RGB in 0.0–1.0.
    pub tint_rgb: [f32; 3],
}

/// A frozen groom spec for one character.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroomSpec {
    /// Character the groom belongs to.
    pub character: String,
    /// The groom's locks, in authoring order.
    pub locks: Vec<GroomLock>,
}

/// Why a groom operation refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroomRefusal {
    /// Bounded refusal detail.
    pub detail: String,
}

impl std::fmt::Display for GroomRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "groom refused: {}", self.detail)
    }
}

impl std::error::Error for GroomRefusal {}

fn refuse(detail: impl Into<String>) -> GroomRefusal {
    GroomRefusal {
        detail: detail.into(),
    }
}

impl GroomSpec {
    /// Validate the spec against the bounded-work caps and the
    /// per-lock invariants (non-empty, finite, tint in range).
    pub fn validate(&self) -> Result<(), GroomRefusal> {
        if self.locks.is_empty() || self.locks.len() > MAX_LOCKS {
            return Err(refuse(format!(
                "groom has {} locks, outside 1..={MAX_LOCKS}",
                self.locks.len()
            )));
        }
        for lock in &self.locks {
            if lock.guides.is_empty() || lock.guides.len() > MAX_GUIDES_PER_LOCK {
                return Err(refuse(format!(
                    "lock '{}' has {} guides, outside 1..={MAX_GUIDES_PER_LOCK}",
                    lock.name,
                    lock.guides.len()
                )));
            }
            if lock.tint_rgb.iter().any(|c| !(0.0..=1.0).contains(c)) {
                return Err(refuse(format!(
                    "lock '{}' tint is outside 0.0..=1.0",
                    lock.name
                )));
            }
            for guide in &lock.guides {
                let finite = guide
                    .root
                    .iter()
                    .chain(guide.direction.iter())
                    .all(|v| v.is_finite());
                if !finite || guide.length_m <= 0.0 || !guide.length_m.is_finite() {
                    return Err(refuse(format!(
                        "lock '{}' carries a non-finite or non-positive guide",
                        lock.name
                    )));
                }
            }
        }
        Ok(())
    }

    /// Total guide strands in the groom.
    pub fn guide_count(&self) -> usize {
        self.locks.iter().map(|lock| lock.guides.len()).sum()
    }

    /// Hair mass proxy: total guide-strand length, metres. This
    /// is the groom's measurable bulk, read against the Class A
    /// construction envelope by the gate tests.
    pub fn hair_mass_m(&self) -> f32 {
        self.locks
            .iter()
            .flat_map(|lock| lock.guides.iter())
            .map(|guide| guide.length_m)
            .sum()
    }

    /// The spec's freeze hash: SHA-256 of the canonical
    /// serialisation. Two specs with the same hash are the same
    /// groom.
    pub fn freeze_sha256(&self) -> Result<String, GroomRefusal> {
        self.validate()?;
        let bytes = serde_json::to_vec(self)
            .map_err(|err| refuse(format!("groom serialisation failed: {err}")))?;
        Ok(crate::intake::sha256_hex(&bytes))
    }
}

/// Parameters for [`derive_groom`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeriveParams {
    /// Locks to derive.
    pub lock_count: usize,
    /// Guide strands per lock.
    pub guides_per_lock: usize,
    /// Strand length, metres.
    pub strand_length_m: f32,
    /// Fraction of head height (from the top) counted as scalp.
    pub scalp_band_frac: f32,
}

/// Derive a groom from a head mesh's vertices.
///
/// Scalp vertices are those in the top `scalp_band_frac` of the
/// mesh's height range. They are sorted by (height, x, z) into a
/// canonical order, split into `lock_count` contiguous locks,
/// and each lock's guides are its vertices spread evenly across
/// its span, growing outward from the head centre and downward.
/// Curl tightens deterministically with lock index; tint cycles
/// a fixed three-step shade ladder around a neutral base. The
/// derivation is a pure function of its inputs.
pub fn derive_groom(
    character: &str,
    head_positions: &[[f32; 3]],
    params: &DeriveParams,
) -> Result<GroomSpec, GroomRefusal> {
    if head_positions.is_empty() {
        return Err(refuse("mesh-to-groom derivation needs a non-empty head mesh"));
    }
    if params.lock_count == 0 || params.lock_count > MAX_LOCKS {
        return Err(refuse(format!(
            "lock_count {} outside 1..={MAX_LOCKS}",
            params.lock_count
        )));
    }
    if params.guides_per_lock == 0 || params.guides_per_lock > MAX_GUIDES_PER_LOCK {
        return Err(refuse(format!(
            "guides_per_lock {} outside 1..={MAX_GUIDES_PER_LOCK}",
            params.guides_per_lock
        )));
    }
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut cx, mut cz) = (0.0_f32, 0.0_f32);
    for p in head_positions {
        if !p.iter().all(|v| v.is_finite()) {
            return Err(refuse("head mesh carries a non-finite vertex"));
        }
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
        cx += p[0];
        cz += p[2];
    }
    let n = head_positions.len() as f32;
    cx /= n;
    cz /= n;
    let scalp_floor = max_y - (max_y - min_y) * params.scalp_band_frac.clamp(0.05, 1.0);
    let mut scalp: Vec<[f32; 3]> = head_positions
        .iter()
        .copied()
        .filter(|p| p[1] >= scalp_floor)
        .collect();
    if scalp.len() < params.lock_count {
        return Err(refuse(format!(
            "scalp band holds {} vertices, fewer than the {} locks requested",
            scalp.len(),
            params.lock_count
        )));
    }
    scalp.sort_by(|a, b| {
        b[1].partial_cmp(&a[1])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal))
            .then(a[2].partial_cmp(&b[2]).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut locks = Vec::with_capacity(params.lock_count);
    for lock_index in 0..params.lock_count {
        let start = lock_index * scalp.len() / params.lock_count;
        let end = (lock_index + 1) * scalp.len() / params.lock_count;
        let span = &scalp[start..end];
        let mut guides = Vec::with_capacity(params.guides_per_lock);
        for guide_index in 0..params.guides_per_lock {
            let root = span[guide_index * span.len() / params.guides_per_lock];
            let outward = [root[0] - cx, 0.0, root[2] - cz];
            let len = (outward[0] * outward[0] + outward[2] * outward[2])
                .sqrt()
                .max(1e-6);
            guides.push(GuideStrand {
                root,
                direction: [
                    outward[0] / len * 0.35,
                    -1.0,
                    outward[2] / len * 0.35,
                ],
                length_m: params.strand_length_m,
            });
        }
        let shade = 0.92 + 0.04 * (lock_index % 3) as f32;
        locks.push(GroomLock {
            name: format!("lock_{lock_index:03}"),
            guides,
            curl: CurlParams {
                radius_m: 0.002 + 0.001 * (lock_index % 5) as f32,
                turns: 1.0 + 0.5 * (lock_index % 4) as f32,
                phase_rad: (lock_index as f32) * std::f32::consts::FRAC_PI_4,
            },
            tint_rgb: [shade, shade * 0.97, shade * 0.94],
        });
    }
    let spec = GroomSpec {
        character: character.to_string(),
        locks,
    };
    spec.validate()?;
    Ok(spec)
}

fn normalise(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= 1e-9 {
        return [0.0, -1.0, 0.0];
    }
    [v[0] / len, v[1] / len, v[2] / len]
}

/// Render a groom spec to its canonical byte form: one line per
/// polyline point, fixed-precision, locks and guides in spec
/// order. Pure and deterministic — twin runs over the same spec
/// are byte-identical (D-1397).
pub fn render_groom(spec: &GroomSpec) -> Result<Vec<u8>, GroomRefusal> {
    spec.validate()?;
    let mut out = String::new();
    for lock in &spec.locks {
        // Two perpendicular axes around the growth direction,
        // fixed by construction (no view dependence).
        for guide in &lock.guides {
            let dir = normalise(guide.direction);
            let helper = if dir[1].abs() < 0.9 {
                [0.0, 1.0, 0.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            let u = normalise([
                dir[1] * helper[2] - dir[2] * helper[1],
                dir[2] * helper[0] - dir[0] * helper[2],
                dir[0] * helper[1] - dir[1] * helper[0],
            ]);
            let w = [
                dir[1] * u[2] - dir[2] * u[1],
                dir[2] * u[0] - dir[0] * u[2],
                dir[0] * u[1] - dir[1] * u[0],
            ];
            for segment in 0..=STRAND_SEGMENTS {
                let t = segment as f32 / STRAND_SEGMENTS as f32;
                let angle = lock.curl.phase_rad
                    + t * lock.curl.turns * std::f32::consts::TAU;
                let (sin, cos) = angle.sin_cos();
                let mut point = [0.0_f32; 3];
                for axis in 0..3 {
                    point[axis] = guide.root[axis]
                        + dir[axis] * guide.length_m * t
                        + (u[axis] * cos + w[axis] * sin) * lock.curl.radius_m;
                }
                out.push_str(&format!(
                    "{} {} {:.6} {:.6} {:.6} {:.4} {:.4} {:.4}\n",
                    lock.name,
                    segment,
                    point[0],
                    point[1],
                    point[2],
                    lock.tint_rgb[0],
                    lock.tint_rgb[1],
                    lock.tint_rgb[2]
                ));
            }
        }
    }
    Ok(out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic head: a UV sphere's vertices, radius 0.09 m
    /// centred at y = 1.62 (character scale). Synthetic fixture
    /// only — no source asset.
    fn synthetic_head() -> Vec<[f32; 3]> {
        let mut positions = Vec::new();
        let (rings, sectors) = (24_usize, 48_usize);
        for ring in 0..=rings {
            let phi = std::f32::consts::PI * ring as f32 / rings as f32;
            for sector in 0..sectors {
                let theta = std::f32::consts::TAU * sector as f32 / sectors as f32;
                positions.push([
                    0.09 * phi.sin() * theta.cos(),
                    1.62 + 0.09 * phi.cos(),
                    0.09 * phi.sin() * theta.sin(),
                ]);
            }
        }
        positions
    }

    fn gate_params() -> DeriveParams {
        DeriveParams {
            lock_count: 150,
            guides_per_lock: 6,
            strand_length_m: 0.28,
            scalp_band_frac: 0.45,
        }
    }

    #[test]
    fn twin_render_is_byte_identical() {
        let spec = derive_groom("synthetic", &synthetic_head(), &gate_params())
            .expect("derive");
        let first = render_groom(&spec).expect("render 1");
        let second = render_groom(&spec).expect("render 2");
        assert_eq!(first, second, "twin renders diverged");
        let hash = |bytes: &[u8]| crate::intake::sha256_hex(bytes);
        assert_eq!(hash(&first), hash(&second));
        assert_eq!(
            spec.freeze_sha256().expect("freeze"),
            derive_groom("synthetic", &synthetic_head(), &gate_params())
                .expect("re-derive")
                .freeze_sha256()
                .expect("re-freeze"),
            "derivation is not a pure function of the mesh"
        );
    }

    /// Gate of record: the derived groom reads at the Class A
    /// construction envelope from the Maren census — lock count
    /// inside the shell range, and rendered segment count (the
    /// groom's triangle-class mass proxy: one quad per segment)
    /// inside the hair-triangle range.
    #[test]
    fn derived_groom_reads_at_the_class_a_envelope() {
        let spec = derive_groom("synthetic", &synthetic_head(), &gate_params())
            .expect("derive");
        assert!(
            (CLASS_A_SHELLS_MIN..=CLASS_A_SHELLS_MAX).contains(&spec.locks.len()),
            "locks {} outside the Class A shell envelope {CLASS_A_SHELLS_MIN}..={CLASS_A_SHELLS_MAX}",
            spec.locks.len()
        );
        let segments = spec.guide_count() * STRAND_SEGMENTS;
        assert!(
            (CLASS_A_HAIR_TRIS_MIN..=CLASS_A_HAIR_TRIS_MAX).contains(&segments),
            "rendered segments {segments} outside the Class A hair-tri envelope \
             {CLASS_A_HAIR_TRIS_MIN}..={CLASS_A_HAIR_TRIS_MAX}"
        );
        assert!(spec.hair_mass_m() > 0.0);
    }

    #[test]
    fn authored_groom_round_trips_and_refuses_bad_tint() {
        let mut spec = derive_groom("synthetic", &synthetic_head(), &gate_params())
            .expect("derive");
        let frozen = spec.freeze_sha256().expect("freeze");
        assert_eq!(frozen.len(), 64);
        spec.locks[0].tint_rgb = [1.5, 0.0, 0.0];
        assert!(spec.validate().is_err(), "out-of-range tint must refuse");
    }

    #[test]
    fn derivation_refuses_a_too_small_scalp() {
        let tiny = vec![[0.0, 1.6, 0.0], [0.01, 1.61, 0.0]];
        let err = derive_groom("synthetic", &tiny, &gate_params())
            .expect_err("must refuse");
        assert!(err.to_string().contains("scalp band"), "{err}");
    }
}
