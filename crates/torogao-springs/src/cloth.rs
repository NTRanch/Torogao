//! Garment cloth simulation (AP-05) — the sim layer the
//! secondary-motion line was missing.
//!
//! Built ON `clothstep`/`clothcontact`, not beside them (the
//! AP-05 record states the decision and why): those crates are
//! step/contact machinery — a deterministic implicit-Euler step
//! core and deterministic collider queries — with no garment,
//! no collider population, no driver loop, and no preset
//! vocabulary. This module is that layer:
//!
//! - **Garment authoring.** A [`GarmentSpec`] authors a cloth
//!   grid against a rig: radial chains × segments (the Z-04
//!   grammar — a long gown's skirt is 10–12 radial chains ×
//!   3–4 segments anchored to Hips), top ring bound to the
//!   anchor joint by clothstep anchor springs.
//! - **Collider-population authoring.** [`author_colliders`]
//!   populates sphere/capsule colliders along named skeleton
//!   chains. The starting grammar is the corpus census of
//!   record (MINING.md G-6: MagicaCloth 2 ships 269 sphere +
//!   47 capsule colliders across 33 components — spheres at
//!   joints, capsules along segments, ≈ 85:15). The pattern is
//!   adapted; the package is never transplanted or executed.
//! - **Preset bands.** [`ClothPreset`] generalises the corpus's
//!   cup-band preset class into named parameter bands: fabric
//!   bands (silk/cotton/denim) for panel garments and cup bands
//!   (A–D) for breast-class garments. Every numeric value in a
//!   band is an AUTHORED estate value, labelled as such — the
//!   corpus's fitted constants are unmeasured in-estate (the
//!   E-2 extraction hand-on named in the AP-05 record).
//! - **Deterministic fixed-step evaluation.** [`ClothWorld`]
//!   steps at a declared integer rate; per frame the host
//!   supplies joint positions, anchor targets and collider
//!   bindings are re-resolved from them in fixed order, and
//!   `clothstep` advances the cloth. f64 throughout, `Vec` /
//!   `BTreeMap` only — twin evaluation is byte-identical
//!   ([`ClothWorld::state_hash`]).
//!
//! Dual usability (acceptance criterion): the code surface is
//! the typed spec API below (exact, deterministic); the human
//! surface is the `torogao-cloth-garment/1` JSON document
//! ([`GarmentSpec::from_json`] / [`GarmentSpec::to_json`]) — a
//! person authors the same garment as a text document, through
//! the same validation, to the same freeze hash.

use std::collections::BTreeMap;

use serde_json::Value;
use sha2::{Digest, Sha256};

use clothcontact::Collider;
use clothstep::{Anchor, Cloth, Params, Stitch};

use crate::{SpringError, SpringResult};

/// A cloth parameter outside its declared band — including the
/// planted non-physical classes (negative stiffness, negative
/// radius/mass). Refused by name, never silently clamped.
pub const TG_CLT_PARAM_BAND: &str = "TG-CLT-001";
/// Step configuration invalid (zero step rate class).
pub const TG_CLT_STEP_CONFIG: &str = "TG-CLT-002";
/// Unknown preset band name.
pub const TG_CLT_UNKNOWN_PRESET: &str = "TG-CLT-003";
/// A named skeleton joint the authoring refers to is absent.
pub const TG_CLT_MISSING_JOINT: &str = "TG-CLT-004";
/// Garment shape outside its authored range.
pub const TG_CLT_GARMENT_SHAPE: &str = "TG-CLT-005";
/// Garment document malformed.
pub const TG_CLT_MALFORMED: &str = "TG-CLT-006";

/// Radial-chain bounds for a garment grid (Z-04 grammar with
/// headroom; the corpus's unscaled skirts spend far more bones,
/// the estate bar is the scaled spec).
pub const RADIAL_CHAINS_MIN: usize = 4;
pub const RADIAL_CHAINS_MAX: usize = 24;
/// Segment (ring) bounds per radial chain.
pub const SEGMENTS_MIN: usize = 1;
pub const SEGMENTS_MAX: usize = 8;
/// Fixed-step rate bounds (Hz).
pub const RATE_HZ_MIN: u32 = 1;
pub const RATE_HZ_MAX: u32 = 240;
/// Minimiser iterations per cloth step (bounded work).
pub const STEP_ITERATIONS_MAX: usize = 50;
/// Anchor-spring stiffness binding a garment's top ring to its
/// anchor joint's ring targets.
pub const ANCHOR_STIFFNESS: f64 = 400.0;

/// One preset band's full parameter set. All values authored
/// estate values (see module docs, E-2 hand-on).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClothBand {
    /// Membrane stiffness (clothstep `k_m` scale).
    pub membrane_stiffness: f64,
    /// Bending stiffness (clothstep `k_b` scale).
    pub bending_stiffness: f64,
    /// Contact penalty stiffness - an authored band value,
    /// carried in the band of record but NOT currently applied
    /// by the step (see the params note in ClothWorld: collider
    /// contact is enforced by DAT truncation; the penalty
    /// term's measured energetic contribution on the proof
    /// garment was zero to four decimals while its self-contact
    /// broad phase priced every energy evaluation at ~45
    /// seconds per step).
    pub contact_stiffness: f64,
    /// Contact thickness / DAT margin, metres.
    pub contact_thickness_m: f64,
    /// Mass per cloth vertex, kg.
    pub mass_per_vertex_kg: f64,
}

/// Named parameter bands — the cup-band preset class of the
/// corpus, generalised. Fabric bands serve panel garments
/// (skirt/sleeve/panel); cup bands serve breast-class
/// garments, in the corpus's own preset shape (one band per
/// cup size, firmer and heavier as the band rises).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClothPreset {
    SilkLight,
    CottonMid,
    DenimHeavy,
    CupA,
    CupB,
    CupC,
    CupD,
}

impl ClothPreset {
    pub fn parse(name: &str) -> SpringResult<ClothPreset> {
        Ok(match name {
            "silk-light" => ClothPreset::SilkLight,
            "cotton-mid" => ClothPreset::CottonMid,
            "denim-heavy" => ClothPreset::DenimHeavy,
            "cup-a" => ClothPreset::CupA,
            "cup-b" => ClothPreset::CupB,
            "cup-c" => ClothPreset::CupC,
            "cup-d" => ClothPreset::CupD,
            other => {
                return Err(SpringError::new(
                    TG_CLT_UNKNOWN_PRESET,
                    format!("unknown cloth preset band `{other}`"),
                ))
            }
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            ClothPreset::SilkLight => "silk-light",
            ClothPreset::CottonMid => "cotton-mid",
            ClothPreset::DenimHeavy => "denim-heavy",
            ClothPreset::CupA => "cup-a",
            ClothPreset::CupB => "cup-b",
            ClothPreset::CupC => "cup-c",
            ClothPreset::CupD => "cup-d",
        }
    }

    /// The band's parameters. Authored values, monotone in the
    /// band order by construction (the battery asserts it).
    pub fn band(self) -> ClothBand {
        match self {
            ClothPreset::SilkLight => ClothBand {
                membrane_stiffness: 60.0,
                bending_stiffness: 0.4,
                contact_stiffness: 120.0,
                contact_thickness_m: 0.004,
                mass_per_vertex_kg: 0.004,
            },
            ClothPreset::CottonMid => ClothBand {
                membrane_stiffness: 140.0,
                bending_stiffness: 1.2,
                contact_stiffness: 160.0,
                contact_thickness_m: 0.005,
                mass_per_vertex_kg: 0.008,
            },
            ClothPreset::DenimHeavy => ClothBand {
                membrane_stiffness: 320.0,
                bending_stiffness: 3.5,
                contact_stiffness: 220.0,
                contact_thickness_m: 0.006,
                mass_per_vertex_kg: 0.014,
            },
            ClothPreset::CupA => ClothBand {
                membrane_stiffness: 50.0,
                bending_stiffness: 0.3,
                contact_stiffness: 120.0,
                contact_thickness_m: 0.004,
                mass_per_vertex_kg: 0.05,
            },
            ClothPreset::CupB => ClothBand {
                membrane_stiffness: 70.0,
                bending_stiffness: 0.45,
                contact_stiffness: 140.0,
                contact_thickness_m: 0.005,
                mass_per_vertex_kg: 0.09,
            },
            ClothPreset::CupC => ClothBand {
                membrane_stiffness: 95.0,
                bending_stiffness: 0.65,
                contact_stiffness: 160.0,
                contact_thickness_m: 0.005,
                mass_per_vertex_kg: 0.14,
            },
            ClothPreset::CupD => ClothBand {
                membrane_stiffness: 125.0,
                bending_stiffness: 0.9,
                contact_stiffness: 180.0,
                contact_thickness_m: 0.006,
                mass_per_vertex_kg: 0.20,
            },
        }
    }
}

/// Garment classes the authoring surface builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GarmentKind {
    /// Radial grid hanging from the anchor (skirts, gowns).
    Skirt,
    /// Radial grid, short and wide (sleeve bells, collars).
    Sleeve,
    /// Flat panel grid (capes, aprons) — authored as a radial
    /// grid of 4+ chains read as a sheet; the grid machinery
    /// is shared, the kind is provenance.
    Panel,
}

impl GarmentKind {
    pub fn parse(name: &str) -> SpringResult<GarmentKind> {
        Ok(match name {
            "skirt" => GarmentKind::Skirt,
            "sleeve" => GarmentKind::Sleeve,
            "panel" => GarmentKind::Panel,
            other => {
                return Err(SpringError::new(
                    TG_CLT_MALFORMED,
                    format!("unknown garment kind `{other}`"),
                ))
            }
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            GarmentKind::Skirt => "skirt",
            GarmentKind::Sleeve => "sleeve",
            GarmentKind::Panel => "panel",
        }
    }
}

/// One garment, authored against a rig. The grid: `radial_chains`
/// chains × `segments` rings below the anchor ring; ring radius
/// lerps `top_radius_m` → `bottom_radius_m` over `length_m`.
#[derive(Debug, Clone, PartialEq)]
pub struct GarmentSpec {
    pub name: String,
    pub kind: GarmentKind,
    /// Skeleton joint the garment hangs from (must exist in the
    /// skeleton supplied at build time).
    pub anchor_joint: String,
    pub radial_chains: usize,
    pub segments: usize,
    pub top_radius_m: f64,
    pub bottom_radius_m: f64,
    pub length_m: f64,
    pub preset: ClothPreset,
}

fn shape_err(why: impl Into<String>) -> SpringError {
    SpringError::new(TG_CLT_GARMENT_SHAPE, why)
}

impl GarmentSpec {
    /// Validate every field against its declared band. Shared
    /// by the code surface and the JSON surface — one validation
    /// path, so both surfaces refuse identically.
    pub fn validate(&self) -> SpringResult<()> {
        if self.name.is_empty()
            || !self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(shape_err(format!("garment name `{}` is not a valid identifier", self.name)));
        }
        if !(RADIAL_CHAINS_MIN..=RADIAL_CHAINS_MAX).contains(&self.radial_chains) {
            return Err(shape_err(format!(
                "garment `{}`: radial_chains {} outside {RADIAL_CHAINS_MIN}..={RADIAL_CHAINS_MAX}",
                self.name, self.radial_chains
            )));
        }
        if !(SEGMENTS_MIN..=SEGMENTS_MAX).contains(&self.segments) {
            return Err(shape_err(format!(
                "garment `{}`: segments {} outside {SEGMENTS_MIN}..={SEGMENTS_MAX}",
                self.name, self.segments
            )));
        }
        for (field, value) in [
            ("top_radius_m", self.top_radius_m),
            ("bottom_radius_m", self.bottom_radius_m),
            ("length_m", self.length_m),
        ] {
            if !value.is_finite() || value <= 0.0 || value > 2.0 {
                return Err(SpringError::new(
                    TG_CLT_PARAM_BAND,
                    format!("garment `{}`: `{field}` = {value} outside (0, 2.0]", self.name),
                ));
            }
        }
        Ok(())
    }

    /// Vertex count of the authored grid: (segments + 1) rings
    /// × radial_chains.
    pub fn vertex_count(&self) -> usize {
        (self.segments + 1) * self.radial_chains
    }

    /// Rest positions of the grid around `anchor` (ring 0 at the
    /// anchor's height, hanging along -Y; chain c at angle
    /// 2πc/chains). Deterministic by construction.
    pub fn rest_positions(&self, anchor: [f64; 3]) -> Vec<[f64; 3]> {
        let mut out = Vec::with_capacity(self.vertex_count());
        for ring in 0..=self.segments {
            let t = ring as f64 / self.segments as f64;
            let radius = self.top_radius_m + (self.bottom_radius_m - self.top_radius_m) * t;
            let y = anchor[1] - self.length_m * t;
            for chain in 0..self.radial_chains {
                let angle = 2.0 * std::f64::consts::PI * chain as f64 / self.radial_chains as f64;
                out.push([
                    anchor[0] + radius * angle.cos(),
                    y,
                    anchor[2] + radius * angle.sin(),
                ]);
            }
        }
        out
    }

    /// Triangle index triples for the grid (rings × chains,
    /// wrapping). Winding is fixed; clothstep derives membrane
    /// and bending data from the rest pose.
    pub fn triangles(&self) -> Vec<[usize; 3]> {
        let chains = self.radial_chains;
        let mut tris = Vec::with_capacity(self.segments * chains * 2);
        for ring in 0..self.segments {
            for chain in 0..chains {
                let next = (chain + 1) % chains;
                let a = ring * chains + chain;
                let b = ring * chains + next;
                let c = (ring + 1) * chains + chain;
                let d = (ring + 1) * chains + next;
                tris.push([a, c, b]);
                tris.push([b, c, d]);
            }
        }
        tris
    }

    /// Index of the named landmark vertex `hem_front`: the
    /// bottom ring's chain-0 vertex — the proof's measured
    /// landmark of record.
    pub fn hem_front_index(&self) -> usize {
        self.segments * self.radial_chains
    }

    /// Freeze hash of the canonical JSON form — the spec's
    /// identity for dual-surface equality and twin proofs.
    pub fn freeze_hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.to_json().as_bytes());
        format!("{:x}", h.finalize())
    }

    /// Serialise to the `torogao-cloth-garment/1` document —
    /// the human authoring surface's form.
    pub fn to_json(&self) -> String {
        let doc = serde_json::json!({
            "format": "torogao-cloth-garment/1",
            "name": self.name,
            "kind": self.kind.name(),
            "anchor_joint": self.anchor_joint,
            "radial_chains": self.radial_chains,
            "segments": self.segments,
            "top_radius_m": self.top_radius_m,
            "bottom_radius_m": self.bottom_radius_m,
            "length_m": self.length_m,
            "preset": self.preset.name(),
        });
        let mut s = serde_json::to_string_pretty(&doc).unwrap_or_default();
        s.push('\n');
        s
    }

    /// Parse a `torogao-cloth-garment/1` document (the human
    /// surface) through the same validation as the code surface.
    pub fn from_json(bytes: &[u8]) -> SpringResult<GarmentSpec> {
        let malformed = |why: String| SpringError::new(TG_CLT_MALFORMED, why);
        let doc: Value = serde_json::from_slice(bytes)
            .map_err(|e| malformed(format!("garment document is not valid JSON: {e}")))?;
        if doc.get("format").and_then(Value::as_str) != Some("torogao-cloth-garment/1") {
            return Err(malformed("garment document: `format` must be `torogao-cloth-garment/1`".to_string()));
        }
        let get_str = |key: &str| -> SpringResult<String> {
            doc.get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| malformed(format!("garment document: missing string field `{key}`")))
        };
        let get_usize = |key: &str| -> SpringResult<usize> {
            doc.get(key)
                .and_then(Value::as_u64)
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| malformed(format!("garment document: missing integer field `{key}`")))
        };
        let get_f64 = |key: &str| -> SpringResult<f64> {
            doc.get(key)
                .and_then(Value::as_f64)
                .ok_or_else(|| malformed(format!("garment document: missing number field `{key}`")))
        };
        let spec = GarmentSpec {
            name: get_str("name")?,
            kind: GarmentKind::parse(&get_str("kind")?)?,
            anchor_joint: get_str("anchor_joint")?,
            radial_chains: get_usize("radial_chains")?,
            segments: get_usize("segments")?,
            top_radius_m: get_f64("top_radius_m")?,
            bottom_radius_m: get_f64("bottom_radius_m")?,
            length_m: get_f64("length_m")?,
            preset: ClothPreset::parse(&get_str("preset")?)?,
        };
        spec.validate()?;
        Ok(spec)
    }
}

// ---------------------------------------------------------------------------
// Collider-population authoring
// ---------------------------------------------------------------------------

/// One skeleton chain to populate with colliders: spheres at
/// each named joint, capsules along each consecutive pair —
/// the corpus population pattern (MINING.md G-6).
#[derive(Debug, Clone, PartialEq)]
pub struct ColliderChainSpec {
    /// Ordered skeleton joint names, root → tip.
    pub joints: Vec<String>,
    /// Sphere radius at each joint, metres.
    pub sphere_radius_m: f64,
    /// Capsule radius along each segment, metres.
    pub capsule_radius_m: f64,
    /// Capsule stride: a capsule is authored along every
    /// -th segment (1 = every segment). The
    /// corpus population is sphere-dominant (269 sphere :
    /// 47 capsule) because capsules ride only some segments;
    /// the stride is how an author expresses that proportion.
    pub capsule_stride: usize,
}

/// A collider bound to skeleton joints, re-resolved per frame
/// from the host's joint positions. `joint_b` is `Some` for
/// capsules (segment joint_a → joint_b), `None` for spheres.
#[derive(Debug, Clone, PartialEq)]
pub struct ColliderBinding {
    pub joint_a: String,
    pub joint_b: Option<String>,
    pub radius_m: f64,
}

/// Population census of an authored collider set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColliderCensus {
    pub spheres: usize,
    pub capsules: usize,
}

impl ColliderCensus {
    /// Sphere share of the population (the corpus grammar of
    /// record reads ≈ 0.85: 269 / (269 + 47)).
    pub fn sphere_share(&self) -> f64 {
        let total = self.spheres + self.capsules;
        if total == 0 {
            0.0
        } else {
            self.spheres as f64 / total as f64
        }
    }
}

fn check_radius(field: &str, value: f64) -> SpringResult<()> {
    if !value.is_finite() || value <= 0.0 || value > 1.0 {
        return Err(SpringError::new(
            TG_CLT_PARAM_BAND,
            format!("collider population: `{field}` = {value} outside (0, 1.0]"),
        ));
    }
    Ok(())
}

/// Author a collider population against a skeleton (joint
/// name → rest position). Returns the bindings (the per-frame
/// surface) and the census. A chain naming an absent joint, an
/// empty chain, or a non-positive radius is refused by name.
pub fn author_colliders(
    skeleton: &BTreeMap<String, [f64; 3]>,
    chains: &[ColliderChainSpec],
) -> SpringResult<(Vec<ColliderBinding>, ColliderCensus)> {
    let mut bindings = Vec::new();
    let mut census = ColliderCensus { spheres: 0, capsules: 0 };
    for chain in chains {
        if chain.joints.is_empty() {
            return Err(SpringError::new(TG_CLT_GARMENT_SHAPE, "collider chain has no joints"));
        }
        check_radius("sphere_radius_m", chain.sphere_radius_m)?;
        check_radius("capsule_radius_m", chain.capsule_radius_m)?;
        for joint in &chain.joints {
            if !skeleton.contains_key(joint) {
                return Err(SpringError::new(
                    TG_CLT_MISSING_JOINT,
                    format!("collider chain: joint `{joint}` is not in the skeleton"),
                ));
            }
        }
        for joint in &chain.joints {
            bindings.push(ColliderBinding {
                joint_a: joint.clone(),
                joint_b: None,
                radius_m: chain.sphere_radius_m,
            });
            census.spheres += 1;
        }
        if chain.capsule_stride == 0 {
            return Err(SpringError::new(
                TG_CLT_GARMENT_SHAPE,
                "collider chain: capsule_stride must be at least 1",
            ));
        }
        for (segment_idx, pair) in chain.joints.windows(2).enumerate() {
            if segment_idx % chain.capsule_stride != 0 {
                continue;
            }
            bindings.push(ColliderBinding {
                joint_a: pair[0].clone(),
                joint_b: Some(pair[1].clone()),
                radius_m: chain.capsule_radius_m,
            });
            census.capsules += 1;
        }
    }
    Ok((bindings, census))
}

/// Resolve bindings to concrete colliders at one frame's joint
/// positions. A binding whose joint is absent from the frame
/// is refused by name (a silently dropped collider would make
/// the contact evidence lie).
pub fn resolve_colliders(
    bindings: &[ColliderBinding],
    joints: &BTreeMap<String, [f64; 3]>,
) -> SpringResult<Vec<Collider>> {
    let mut out = Vec::with_capacity(bindings.len());
    for binding in bindings {
        let a = joints.get(&binding.joint_a).ok_or_else(|| {
            SpringError::new(
                TG_CLT_MISSING_JOINT,
                format!("collider resolve: joint `{}` absent from frame", binding.joint_a),
            )
        })?;
        match &binding.joint_b {
            None => out.push(Collider::Sphere { center: *a, radius: binding.radius_m }),
            Some(joint_b) => {
                let b = joints.get(joint_b).ok_or_else(|| {
                    SpringError::new(
                        TG_CLT_MISSING_JOINT,
                        format!("collider resolve: joint `{joint_b}` absent from frame"),
                    )
                })?;
                out.push(Collider::Capsule { a: *a, b: *b, radius: binding.radius_m });
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The cloth world — deterministic fixed-step evaluation
// ---------------------------------------------------------------------------

/// A built garment under evaluation: the clothstep cloth, its
/// preset-derived step params, its collider bindings, and the
/// anchor-ring binding to the host skeleton.
#[derive(Debug)]
pub struct ClothWorld {
    spec: GarmentSpec,
    band: ClothBand,
    cloth: Cloth,
    bindings: Vec<ColliderBinding>,
    /// Rest offset of each top-ring vertex from the anchor
    /// joint, frozen at build (translation binding: per frame
    /// the target is anchor position + rest offset).
    ring_offsets: Vec<[f64; 3]>,
    dt: f64,
    pub frame: u64,
}

impl ClothWorld {
    /// Build a world at rest. `skeleton` maps joint name →
    /// rest world position and must contain the garment's
    /// anchor joint. `rate_hz` is the fixed step rate (one
    /// `step` = one integer frame); zero is refused by name
    /// (the zero-step planted control class).
    pub fn new(
        spec: GarmentSpec,
        skeleton: &BTreeMap<String, [f64; 3]>,
        bindings: Vec<ColliderBinding>,
        rate_hz: u32,
    ) -> SpringResult<ClothWorld> {
        spec.validate()?;
        if !(RATE_HZ_MIN..=RATE_HZ_MAX).contains(&rate_hz) {
            return Err(SpringError::new(
                TG_CLT_STEP_CONFIG,
                format!("cloth step rate {rate_hz} Hz outside {RATE_HZ_MIN}..={RATE_HZ_MAX}"),
            ));
        }
        let anchor = skeleton.get(&spec.anchor_joint).ok_or_else(|| {
            SpringError::new(
                TG_CLT_MISSING_JOINT,
                format!("garment `{}`: anchor joint `{}` is not in the skeleton", spec.name, spec.anchor_joint),
            )
        })?;
        let band = spec.preset.band();
        if !(band.membrane_stiffness > 0.0) || !(band.mass_per_vertex_kg > 0.0) {
            return Err(SpringError::new(
                TG_CLT_PARAM_BAND,
                format!("preset band `{}` carries a non-positive stiffness/mass", spec.preset.name()),
            ));
        }
        let positions = spec.rest_positions(*anchor);
        let count = positions.len();
        let anchors: Vec<Anchor> = (0..spec.radial_chains)
            .map(|i| Anchor { vertex: i, target: positions[i], stiffness: ANCHOR_STIFFNESS })
            .collect();
        let ring_offsets: Vec<[f64; 3]> = (0..spec.radial_chains)
            .map(|i| {
                [
                    positions[i][0] - anchor[0],
                    positions[i][1] - anchor[1],
                    positions[i][2] - anchor[2],
                ]
            })
            .collect();
        let cloth = Cloth::new(
            positions,
            vec![[0.0; 3]; count],
            vec![band.mass_per_vertex_kg; count],
            vec![false; count],
            spec.triangles(),
            Vec::<Stitch>::new(),
            anchors,
        )
        .map_err(|e| SpringError::new(TG_CLT_MALFORMED, format!("cloth build: {e}")))?;
        Ok(ClothWorld {
            spec,
            band,
            cloth,
            bindings,
            ring_offsets,
            dt: 1.0 / f64::from(rate_hz),
            frame: 0,
        })
    }

    /// Step params derived from the preset band at this
    /// world's fixed dt. Rebuilt per step from the band so a
    /// band is the single source of the numbers.
    fn params(&self) -> Params {
        // Contact stiffness is 0.0 BY MEASURED DECISION (AP-05
        // record, diagnosis section): with k_c > 0, clothstep's
        // self-contact penalty prices every energy evaluation
        // through a broad-phase grid whose cell size is the
        // contact thickness (millimetres), which cost 44.8 s
        // for one step of the proof garment; with k_c = 0 the
        // same step costs 0.007 s and the energy/gradient
        // trajectory is identical to four decimals (the penalty
        // contributes nothing at these gaps). Collider contact
        // is enforced by clothstep's DAT truncation of proposed
        // displacements against the colliders, which runs
        // independently of k_c - colliders demonstrably act
        // (the battery's collider-free control). The band's
        // authored contact_stiffness awaits a clothstep
        // self-contact broad phase whose cell size is not the
        // margin; registered as a remainder in the AP-05 record.
        Params::new(
            self.dt,
            [0.0, -9.8, 0.0],
            self.band.membrane_stiffness,
            self.band.bending_stiffness,
            1.0,
            0.0,
            self.band.contact_thickness_m,
            STEP_ITERATIONS_MAX,
            1e-9,
        )
        .expect("band values are validated at build")
    }

    /// Advance one integer frame. `joints` maps joint name →
    /// world position for this frame; it must contain the
    /// anchor joint and every collider binding joint. On a
    /// refusal the world state is unchanged.
    pub fn step(&mut self, joints: &BTreeMap<String, [f64; 3]>) -> SpringResult<()> {
        let anchor = joints.get(&self.spec.anchor_joint).ok_or_else(|| {
            SpringError::new(
                TG_CLT_MISSING_JOINT,
                format!("cloth step: anchor joint `{}` absent from frame", self.spec.anchor_joint),
            )
        })?;
        let targets: Vec<[f64; 3]> = self
            .ring_offsets
            .iter()
            .map(|o| [anchor[0] + o[0], anchor[1] + o[1], anchor[2] + o[2]])
            .collect();
        let colliders = resolve_colliders(&self.bindings, joints)?;
        self.cloth
            .update_anchor_targets(&targets)
            .map_err(|e| SpringError::new(TG_CLT_MALFORMED, format!("anchor drive: {e}")))?;
        self.cloth
            .step(&self.params(), &colliders)
            .map_err(|e| SpringError::new(TG_CLT_MALFORMED, format!("cloth step: {e}")))?;
        self.frame += 1;
        Ok(())
    }

    /// Current vertex positions, in grid order.
    pub fn positions(&self) -> &[[f64; 3]] {
        self.cloth.positions()
    }

    /// The measured landmark of record: the hem-front vertex.
    pub fn hem_front(&self) -> [f64; 3] {
        self.cloth.positions()[self.spec.hem_front_index()]
    }

    /// Centroid of the bottom (hem) ring.
    pub fn hem_centroid(&self) -> [f64; 3] {
        let positions = self.cloth.positions();
        let chains = self.spec.radial_chains;
        let base = self.spec.segments * chains;
        let mut sum = [0.0; 3];
        for i in 0..chains {
            let p = positions[base + i];
            sum = [sum[0] + p[0], sum[1] + p[1], sum[2] + p[2]];
        }
        let n = chains as f64;
        [sum[0] / n, sum[1] / n, sum[2] / n]
    }

    /// SHA-256 over the frame counter + every vertex position
    /// (f64 LE bits, grid order). Twin-run determinism evidence.
    pub fn state_hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.frame.to_le_bytes());
        for p in self.cloth.positions() {
            for component in p {
                h.update(component.to_le_bytes());
            }
        }
        format!("{:x}", h.finalize())
    }

    pub fn spec(&self) -> &GarmentSpec {
        &self.spec
    }
}

// ---------------------------------------------------------------------------
// Probed cloth response (the programme's measurement discipline)
// ---------------------------------------------------------------------------

/// The proof driver: the anchor joint's x displacement over
/// the proof window — a 1 Hz sinusoid of 0.05 m amplitude for
/// the first 180 frames, then held at zero for a 60-frame
/// settle tail (240 frames at 60 fps).
pub const PROOF_FRAMES: usize = 240;
pub const PROOF_RATE_HZ: u32 = 60;
pub const PROOF_DRIVE_FRAMES: usize = 180;

pub fn proof_driver_x(frame: usize) -> f64 {
    if frame < PROOF_DRIVE_FRAMES {
        let t = frame as f64 / f64::from(PROOF_RATE_HZ);
        0.05 * (2.0 * std::f64::consts::PI * t).sin()
    } else {
        0.0
    }
}

/// The probed-response report: the cloth landmark measured
/// against its driver, AP-06a discipline (secondary motion
/// measured relative to its anchor; the lag number carries
/// its peak correlation).
#[derive(Debug, Clone, PartialEq)]
pub struct ClothProofReport {
    pub garment: String,
    pub preset: String,
    pub colliders: usize,
    /// Peak cross-correlation of hem-front x against driver x
    /// over the driven window, and the lag at that peak.
    pub peak_correlation: f64,
    pub lag_ms: f64,
    /// Relative hem-front x amplitude ÷ driver amplitude
    /// (RMS ratio over the driven window).
    pub amplitude_ratio: f64,
    /// Max |relative hem-front x| over the settle tail's
    /// final 30 frames, relative to the anchor (the pendulum
    /// tail of record: this garment class is lightly damped
    /// and the number is reported, not asserted away).
    pub settle_tail_max_m: f64,
    /// Freeze hash of the full per-frame landmark series —
    /// the proof clip's identity.
    pub series_freeze_hash: String,
}

/// Run the proof scene: a fixture skeleton (Hips anchor +
/// pelvis/thigh collider chains when `with_colliders`), the
/// garment built on it, driven by [`proof_driver_x`]. Returns
/// the report and the per-frame hem-front series (the proof
/// clip's curve data).
pub fn run_cloth_proof(
    spec: &GarmentSpec,
    with_colliders: bool,
) -> SpringResult<(ClothProofReport, Vec<[f64; 3]>)> {
    // Fixture skeleton (construction class): Hips at origin,
    // pelvis and thigh joints below it.
    let mut skeleton: BTreeMap<String, [f64; 3]> = BTreeMap::new();
    skeleton.insert("Hips".to_string(), [0.0, 0.0, 0.0]);
    skeleton.insert("Pelvis".to_string(), [0.0, -0.02, 0.0]);
    skeleton.insert("ThighL".to_string(), [-0.09, -0.45, 0.0]);
    skeleton.insert("ThighR".to_string(), [0.09, -0.45, 0.0]);
    skeleton.insert("KneeL".to_string(), [-0.09, -0.85, 0.0]);
    skeleton.insert("KneeR".to_string(), [0.09, -0.85, 0.0]);
    let bindings = if with_colliders {
        let chains = vec![
            ColliderChainSpec {
                joints: vec!["Hips".to_string(), "ThighL".to_string(), "KneeL".to_string()],
                sphere_radius_m: 0.085,
                capsule_radius_m: 0.075,
                capsule_stride: 1,
            },
            ColliderChainSpec {
                joints: vec!["Hips".to_string(), "ThighR".to_string(), "KneeR".to_string()],
                sphere_radius_m: 0.085,
                capsule_radius_m: 0.075,
                capsule_stride: 1,
            },
            ColliderChainSpec {
                joints: vec!["Pelvis".to_string()],
                sphere_radius_m: 0.13,
                capsule_radius_m: 0.075,
                capsule_stride: 1,
            },
        ];
        author_colliders(&skeleton, &chains)?.0
    } else {
        Vec::new()
    };
    let collider_count = bindings.len();
    let mut world = ClothWorld::new(spec.clone(), &skeleton, bindings, PROOF_RATE_HZ)?;
    let mut series: Vec<[f64; 3]> = Vec::with_capacity(PROOF_FRAMES);
    let mut driver: Vec<f64> = Vec::with_capacity(PROOF_FRAMES);
    for frame in 0..PROOF_FRAMES {
        let dx = proof_driver_x(frame);
        let mut joints = skeleton.clone();
        for position in joints.values_mut() {
            position[0] += dx;
        }
        world.step(&joints)?;
        series.push(world.hem_front());
        driver.push(dx);
    }
    // Measurement discipline (AP-06a): secondary motion is
    // measured RELATIVE to its anchor. The landmark series is
    // therefore read as hem displacement from the position the
    // anchor motion alone would give it (anchor rest offset +
    // this frame's driver offset) - a raw read would report
    // the rest offset itself as amplitude, which is the defect
    // this lane's first proof run caught (ratio 9.06 on a hem
    // swinging +/-0.07 m).
    let rest_hem = spec.rest_positions([0.0, 0.0, 0.0])[spec.hem_front_index()];
    let hem_rel: Vec<f64> = series
        .iter()
        .zip(driver.iter())
        .map(|(p, dx)| p[0] - dx - rest_hem[0])
        .collect();
    // Lag: cross-correlate relative hem x against driver x
    // over the driven window, lags 0..=30 frames; report peak.
    let (peak_correlation, lag_frames) = cross_correlate_peak(&driver, &hem_rel, PROOF_DRIVE_FRAMES, 30);
    let lag_ms = lag_frames as f64 * 1000.0 / f64::from(PROOF_RATE_HZ);
    let rms = |v: &[f64]| (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt();
    let amplitude_ratio = rms(&hem_rel[..PROOF_DRIVE_FRAMES]) / rms(&driver[..PROOF_DRIVE_FRAMES]);
    let settle_tail_max_m = hem_rel[PROOF_FRAMES - 30..]
        .iter()
        .map(|x| x.abs())
        .fold(0.0f64, f64::max);
    let mut h = Sha256::new();
    for p in &series {
        for component in p {
            h.update(component.to_le_bytes());
        }
    }
    Ok((
        ClothProofReport {
            garment: spec.name.clone(),
            preset: spec.preset.name().to_string(),
            colliders: collider_count,
            peak_correlation,
            lag_ms,
            amplitude_ratio,
            settle_tail_max_m,
            series_freeze_hash: format!("{:x}", h.finalize()),
        },
        series,
    ))
}

/// Peak normalised cross-correlation of `signal` against
/// `driver` over the first `window` samples, for lags
/// 0..=`lag_max` (signal lags driver). Returns (peak r, lag).
fn cross_correlate_peak(driver: &[f64], signal: &[f64], window: usize, lag_max: usize) -> (f64, usize) {
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let d_mean = mean(&driver[..window]);
    let s_mean = mean(&signal[..window]);
    let d_dev: Vec<f64> = driver[..window].iter().map(|x| x - d_mean).collect();
    let s_dev: Vec<f64> = signal[..window].iter().map(|x| x - s_mean).collect();
    let d_norm = d_dev.iter().map(|x| x * x).sum::<f64>().sqrt();
    let mut best = (f64::NEG_INFINITY, 0usize);
    for lag in 0..=lag_max {
        let n = window - lag;
        let mut num = 0.0;
        let mut s_norm_sq = 0.0;
        for i in 0..n {
            num += d_dev[i] * s_dev[i + lag];
            s_norm_sq += s_dev[i + lag] * s_dev[i + lag];
        }
        let denom = d_norm * s_norm_sq.sqrt();
        let r = if denom > 0.0 { num / denom } else { 0.0 };
        if r > best.0 {
            best = (r, lag);
        }
    }
    best
}
