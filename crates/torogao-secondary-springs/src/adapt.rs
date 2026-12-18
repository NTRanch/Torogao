//! The sidecar → springs-payload adaptation. See the crate
//! docs for the mapping table and the named losses; this
//! module is the mechanism, and it refuses — by name —
//! anything it cannot map without inventing data.

use std::collections::BTreeMap;

use serde_json::Value;

use torogao_format::validate_secondary_sidecar;
use torogao_secondary::author::{DAMPING_RATIO, GRAVITY_M_S2, SOLVER_NAME};
use torogao_secondary::glb::GlbDocument;
use torogao_secondary::math;
use torogao_springs::payload::{Chain, Payload, Region, RegionKind, SpringParams};
use torogao_springs::sim::{ChainRest, DRAG_SHAPE, SPRING_SCALE, SpringWorld};

use crate::{
    AdapterError, AdapterResult, TG_S2S_BINDING, TG_S2S_DIALECT, TG_S2S_DOCUMENT,
    TG_S2S_GEOMETRY_DISAGREE, TG_S2S_NOT_SIM_CLAIMED, TG_S2S_PARAM_BAND,
};

/// The step rate the damping mapping is calibrated at: the
/// authoring probe's own integration rate. Stepping an
/// adapted world at another rate drifts the effective damping
/// ratio (S2S-LOSS-DAMPING-RATE).
pub const CALIBRATION_RATE_HZ: u32 = 480;

/// Tolerance for the sidecar-vs-GLB segment-length agreement
/// check, metres. The authoring route computed the sidecar's
/// connection distances from the same node worlds this
/// adapter recomputes, so agreement is near-exact; anything
/// beyond a micrometre means the GLB is not the document the
/// sidecar was authored against.
pub const GEOMETRY_TOLERANCE_M: f64 = 1e-6;

/// One component's mapped parameters and the derivation
/// inputs they came from (the audit trail of the mapping).
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentMapping {
    pub name: String,
    pub region_kind: String,
    pub root_bone: String,
    /// Segment lengths, metres, root→bone1 first.
    pub segment_lengths_m: Vec<f64>,
    /// The authored per-segment frequencies, rad/s.
    pub segment_omegas_rad_s: Vec<f64>,
    /// The tip segment's frequency — the calibration segment.
    pub tip_omega_rad_s: f64,
    pub zeta: f64,
    pub stiffness: f64,
    pub drag: f64,
}

/// What the mapping did, in full: per-component derivations,
/// the collider disposition, and the named losses that apply
/// to every adapted document.
#[derive(Debug, Clone, PartialEq)]
pub struct MappingReport {
    pub document_name: String,
    pub calibration_rate_hz: u32,
    pub components: Vec<ComponentMapping>,
    pub collider_count: usize,
    pub hit_radius_m: f64,
    pub losses: Vec<String>,
}

/// The adapted artefact: a springs payload plus the rest
/// bindings `SpringWorld::new` consumes, and the report.
#[derive(Debug, Clone, PartialEq)]
pub struct Adapted {
    pub payload: Payload,
    pub rests: Vec<ChainRest>,
    pub report: MappingReport,
}

/// The named losses, stated once, carried in every report.
fn mapping_losses() -> Vec<String> {
    vec![
        "S2S-LOSS-ROOT-ORIENTATION: the authored drive (root-joint rotation) has no channel in \
         torogao-springs v1 (position anchors only); under the authoring probe's drive the \
         springs path reads exactly 0.0 mm tip travel"
            .to_string(),
        "S2S-LOSS-PER-SEGMENT-OMEGA: per-segment omega collapses to one per-region stiffness, \
         calibrated on the tip segment"
            .to_string(),
        "S2S-LOSS-DAMPING-RATE: zeta is realised as per-step retention, envelope-matched at the \
         calibration rate; other step rates drift the effective damping ratio"
            .to_string(),
        "S2S-LOSS-UNREPRESENTED-CHANNELS: gravity_power and inert are mapped to 0 (off); the \
         sidecar has no parameters for those springs channels"
            .to_string(),
        "S2S-LOSS-COLLIDERS: per-bone sphere colliders are not evaluated (springs v1 has no \
         collision response); the minimum collider radius is carried as hit_radius metadata"
            .to_string(),
    ]
}

fn refuse(code: &'static str, why: impl Into<String>) -> AdapterError {
    AdapterError::new(code, why)
}

fn doc_f64(v: &Value, ctx: &str) -> AdapterResult<f64> {
    v.as_f64()
        .ok_or_else(|| refuse(TG_S2S_DOCUMENT, format!("{ctx}: expected a number")))
}

fn doc_str<'a>(v: &'a Value, ctx: &str) -> AdapterResult<&'a str> {
    v.as_str()
        .ok_or_else(|| refuse(TG_S2S_DOCUMENT, format!("{ctx}: expected a string")))
}

/// Node-name → world position for every named node in the
/// GLB, with the structural checks that keep the authoring
/// crate's `node_worlds` walk panic-free on hostile input.
fn node_positions(doc: &GlbDocument) -> AdapterResult<BTreeMap<String, [f64; 3]>> {
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| refuse(TG_S2S_BINDING, "candidate GLB has no `nodes` array"))?;
    let count = nodes.len();
    let check_index = |v: &Value, ctx: &str| -> AdapterResult<()> {
        match v.as_u64() {
            Some(i) if (i as usize) < count => Ok(()),
            _ => Err(refuse(
                TG_S2S_BINDING,
                format!("candidate GLB: {ctx} is not an in-range node index"),
            )),
        }
    };
    for (i, node) in nodes.iter().enumerate() {
        if !node.is_object() {
            return Err(refuse(
                TG_S2S_BINDING,
                format!("candidate GLB: node {i} is not an object"),
            ));
        }
        if let Some(children) = node.get("children") {
            let children = children.as_array().ok_or_else(|| {
                refuse(
                    TG_S2S_BINDING,
                    format!("candidate GLB: node {i} `children` is not an array"),
                )
            })?;
            for child in children {
                check_index(child, &format!("node {i} child"))?;
            }
        }
    }
    if let Some(scenes) = doc.json.get("scenes") {
        let scenes = scenes
            .as_array()
            .ok_or_else(|| refuse(TG_S2S_BINDING, "candidate GLB: `scenes` is not an array"))?;
        for (si, scene) in scenes.iter().enumerate() {
            if let Some(roots) = scene.get("nodes") {
                let roots = roots.as_array().ok_or_else(|| {
                    refuse(
                        TG_S2S_BINDING,
                        format!("candidate GLB: scene {si} `nodes` is not an array"),
                    )
                })?;
                for root in roots {
                    check_index(root, &format!("scene {si} root"))?;
                }
            }
        }
    }
    let worlds = torogao_secondary::author::node_worlds(doc);
    let mut out: BTreeMap<String, [f64; 3]> = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        if let Some(name) = node.get("name").and_then(Value::as_str) {
            if out.contains_key(name) {
                return Err(refuse(
                    TG_S2S_BINDING,
                    format!(
                        "candidate GLB: duplicate node name `{name}` — name binding is ambiguous"
                    ),
                ));
            }
            out.insert(name.to_string(), math::translation_of(&worlds[i]));
        }
    }
    Ok(out)
}

struct ComponentWork {
    mapping: ComponentMapping,
    region_kind: RegionKind,
    chain: Chain,
    rest: ChainRest,
}

/// Adapt one `torogao-secondary-motion/1` sidecar, bound
/// against its candidate GLB, into the springs payload +
/// rests. Pure function of the two byte strings.
pub fn adapt(sidecar_bytes: &[u8], candidate_glb_bytes: &[u8]) -> AdapterResult<Adapted> {
    // 1. The landed GAP-05 validator is the document's first
    // gate; its refusal is final and carried by name.
    validate_secondary_sidecar(sidecar_bytes).map_err(|e| {
        refuse(
            TG_S2S_DOCUMENT,
            format!(
                "GAP-05 validator refused the document ({}): {}",
                e.code(),
                e.message()
            ),
        )
    })?;
    let doc: Value = serde_json::from_slice(sidecar_bytes)
        .map_err(|e| refuse(TG_S2S_DOCUMENT, format!("sidecar is not valid JSON: {e}")))?;
    let root = doc
        .as_object()
        .ok_or_else(|| refuse(TG_S2S_DOCUMENT, "sidecar root is not an object"))?;

    // 2. Dialect + claim checks: this adapter consumes exactly
    // the authoring crate's pendulum-chain dialect, and only
    // documents that claim simulation.
    let solver = doc_str(root.get("solver").unwrap_or(&Value::Null), "solver")?;
    if solver != SOLVER_NAME {
        return Err(refuse(
            TG_S2S_DIALECT,
            format!("solver dialect `{solver}` is not the pendulum-chain dialect `{SOLVER_NAME}`"),
        ));
    }
    let sim_claimed = root
        .get("sim_claimed")
        .and_then(Value::as_bool)
        .ok_or_else(|| refuse(TG_S2S_DOCUMENT, "`sim_claimed` is missing or not a boolean"))?;
    if !sim_claimed {
        return Err(refuse(
            TG_S2S_NOT_SIM_CLAIMED,
            "document does not claim simulation; consuming a census as dynamics would be a silent upgrade",
        ));
    }
    let document_name = doc_str(root.get("name").unwrap_or(&Value::Null), "name")?.to_string();

    // 3. Bind geometry from the candidate GLB.
    let glb = GlbDocument::parse(candidate_glb_bytes)
        .map_err(|e| refuse(TG_S2S_BINDING, format!("candidate GLB refused: {e}")))?;
    let positions = node_positions(&glb)?;
    let world_of = |name: &str, ctx: &str| -> AdapterResult<[f64; 3]> {
        positions.get(name).copied().ok_or_else(|| {
            refuse(
                TG_S2S_BINDING,
                format!("{ctx}: node `{name}` is not in the candidate GLB"),
            )
        })
    };

    // 4. Colliders: validated by GAP-05; here they are counted
    // and their minimum radius carried as metadata. No
    // collision response exists in springs v1
    // (S2S-LOSS-COLLIDERS).
    let colliders = root
        .get("colliders")
        .and_then(Value::as_array)
        .ok_or_else(|| refuse(TG_S2S_DOCUMENT, "`colliders` is missing or not an array"))?;
    if colliders.is_empty() {
        return Err(refuse(
            TG_S2S_DOCUMENT,
            "document carries no colliders; there is no hit_radius to carry",
        ));
    }
    let mut hit_radius_m = f64::INFINITY;
    for (i, col) in colliders.iter().enumerate() {
        let ctx = format!("collider {i}");
        let radius_mm = doc_f64(col.get("radius_mm").unwrap_or(&Value::Null), &ctx)?;
        if !radius_mm.is_finite() || radius_mm <= 0.0 {
            return Err(refuse(
                TG_S2S_DOCUMENT,
                format!("{ctx}: radius_mm {radius_mm} is not a positive finite length"),
            ));
        }
        hit_radius_m = hit_radius_m.min(radius_mm / 1000.0);
    }
    if hit_radius_m > 0.5 {
        return Err(refuse(
            TG_S2S_PARAM_BAND,
            format!(
                "minimum collider radius {hit_radius_m} m exceeds the springs hit_radius band (0, 0.5]"
            ),
        ));
    }

    // 5. Components → regions.
    let components = root
        .get("components")
        .and_then(Value::as_array)
        .ok_or_else(|| refuse(TG_S2S_DOCUMENT, "`components` is missing or not an array"))?;
    let mut works: Vec<ComponentWork> = Vec::with_capacity(components.len());
    for comp in components {
        let name = doc_str(comp.get("name").unwrap_or(&Value::Null), "component name")?.to_string();
        let ctx = format!("component `{name}`");
        let kind = doc_str(comp.get("kind").unwrap_or(&Value::Null), &ctx)?;
        let root_bone = doc_str(comp.get("root_bone").unwrap_or(&Value::Null), &ctx)?.to_string();
        let bones_v = comp
            .get("bone_chain")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                refuse(
                    TG_S2S_DOCUMENT,
                    format!("{ctx}: `bone_chain` is not an array"),
                )
            })?;
        let mut bones: Vec<String> = Vec::with_capacity(bones_v.len());
        for b in bones_v {
            bones.push(doc_str(b, &ctx)?.to_string());
        }
        if bones.len() < 2 {
            return Err(refuse(
                TG_S2S_BINDING,
                format!(
                    "{ctx}: a single-bone chain has no tip segment to express in the springs \
                     chain shape (joints + end_offset) without inventing geometry"
                ),
            ));
        }
        let conns_v = comp
            .get("connection_distances_mm")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                refuse(
                    TG_S2S_DOCUMENT,
                    format!("{ctx}: `connection_distances_mm` is not an array"),
                )
            })?;
        if conns_v.len() != bones.len() - 1 {
            return Err(refuse(
                TG_S2S_DOCUMENT,
                format!(
                    "{ctx}: {} connection distances for {} bones (expected {})",
                    conns_v.len(),
                    bones.len(),
                    bones.len() - 1
                ),
            ));
        }
        let mut connections_m: Vec<f64> = Vec::with_capacity(conns_v.len());
        for (i, c) in conns_v.iter().enumerate() {
            let mm = doc_f64(c, &format!("{ctx} connection {i}"))?;
            if !mm.is_finite() || mm <= 0.0 {
                return Err(refuse(
                    TG_S2S_DOCUMENT,
                    format!(
                        "{ctx}: connection distance {i} is {mm} mm — not a positive finite length"
                    ),
                ));
            }
            connections_m.push(mm / 1000.0);
        }

        let root_pos = world_of(&root_bone, &ctx)?;
        let mut bone_pos: Vec<[f64; 3]> = Vec::with_capacity(bones.len());
        for b in &bones {
            bone_pos.push(world_of(b, &ctx)?);
        }
        // Segment lengths from the bound geometry; every
        // segment after the first is cross-checked against the
        // sidecar's own connection distance.
        let mut lengths: Vec<f64> = Vec::with_capacity(bones.len());
        let mut parent = root_pos;
        for (i, p) in bone_pos.iter().enumerate() {
            let len = math::dist(parent, *p);
            if !len.is_finite() || len <= 0.0 {
                return Err(refuse(
                    TG_S2S_BINDING,
                    format!("{ctx}: segment {i} has degenerate length {len} in the candidate GLB"),
                ));
            }
            if i >= 1 {
                let declared = connections_m[i - 1];
                if (len - declared).abs() > GEOMETRY_TOLERANCE_M {
                    return Err(refuse(
                        TG_S2S_GEOMETRY_DISAGREE,
                        format!(
                            "{ctx}: segment {i} measures {len} m in the candidate GLB but the \
                             sidecar declares {declared} m — the GLB is not the document this \
                             sidecar was authored against"
                        ),
                    ));
                }
            }
            lengths.push(len);
            parent = *p;
        }

        // The parameter mapping (crate docs carry the table).
        let omegas: Vec<f64> = lengths.iter().map(|l| (GRAVITY_M_S2 / l).sqrt()).collect();
        let tip_omega = *omegas
            .last()
            .expect("at least two bones, so at least one segment");
        let tip_len = *lengths.last().expect("segments exist");
        let stiffness = GRAVITY_M_S2 / (SPRING_SCALE * tip_len);
        if !(stiffness > 0.0 && stiffness < 150.0) {
            return Err(refuse(
                TG_S2S_PARAM_BAND,
                format!(
                    "{ctx}: tip segment {tip_len} m derives stiffness {stiffness}, outside the \
                     springs band (0, 150) — refused, not clamped"
                ),
            ));
        }
        // Springs damping is a per-step velocity retention
        // `r = 1 - drag * DRAG_SHAPE`. Only the velocity
        // component is damped, so the discrete oscillator's
        // amplitude multiplier per step is sqrt(r), not r:
        // envelope-matching the probe's viscous decay
        // exp(-zeta * omega * t) therefore needs
        // r = exp(-2 * zeta * omega * dt). (Measured
        // confirmation: with the factor of 2 omitted, the
        // adapted chain's step response showed effective
        // zeta = 0.127 for an authored 0.25.)
        let drag = (1.0
            - (-(2.0 * DAMPING_RATIO * tip_omega) / f64::from(CALIBRATION_RATE_HZ)).exp())
            / DRAG_SHAPE;
        if !drag.is_finite() || !(0.0..=1.0).contains(&drag) {
            return Err(refuse(
                TG_S2S_PARAM_BAND,
                format!(
                    "{ctx}: damping ratio {DAMPING_RATIO} at omega {tip_omega} derives drag {drag}, outside [0, 1]"
                ),
            ));
        }

        let region_kind = if name.starts_with("Hair") {
            RegionKind::Hair
        } else if name.starts_with("Skirt") {
            RegionKind::Skirt
        } else {
            RegionKind::Other
        };
        let _ = kind; // the sidecar kind is census vocabulary; the
        // region kind is a label only — springs dynamics
        // never branch on it (sim.rs step path).
        let n = bones.len();
        let end_offset = [
            bone_pos[n - 1][0] - bone_pos[n - 2][0],
            bone_pos[n - 1][1] - bone_pos[n - 2][1],
            bone_pos[n - 1][2] - bone_pos[n - 2][2],
        ];
        works.push(ComponentWork {
            mapping: ComponentMapping {
                name: name.clone(),
                region_kind: region_kind.name().to_string(),
                root_bone: root_bone.clone(),
                segment_lengths_m: lengths,
                segment_omegas_rad_s: omegas,
                tip_omega_rad_s: tip_omega,
                zeta: DAMPING_RATIO,
                stiffness,
                drag,
            },
            region_kind,
            chain: Chain {
                name: name.clone(),
                joints: bones[..n - 1].to_vec(),
                end_offset,
            },
            rest: ChainRest {
                chain_name: name,
                anchor_joint: root_bone,
                anchor_rest: root_pos,
                rest_positions: bone_pos,
            },
        });
    }

    // 6. Assemble, then prove the output consumable: the
    // springs payload parser must accept its own serialisation
    // of it, and a world must build from it at the calibration
    // rate.
    let mut regions: Vec<Region> = Vec::with_capacity(works.len());
    let mut rests: Vec<ChainRest> = Vec::with_capacity(works.len());
    let mut mappings: Vec<ComponentMapping> = Vec::with_capacity(works.len());
    for w in works {
        regions.push(Region {
            name: w.mapping.name.clone(),
            kind: w.region_kind,
            params: SpringParams {
                stiffness: w.mapping.stiffness,
                drag: w.mapping.drag,
                gravity_power: 0.0,
                hit_radius: hit_radius_m,
                limit_angle_deg: 180.0,
                inert: 0.0,
            },
            chains: vec![w.chain],
        });
        rests.push(w.rest);
        mappings.push(w.mapping);
    }
    let payload = Payload {
        version: 1,
        regions,
    };
    let round_tripped = Payload::from_json(payload.to_json().as_bytes()).map_err(|e| {
        refuse(
            TG_S2S_PARAM_BAND,
            format!("adapted payload fails springs' own parser: {e}"),
        )
    })?;
    if round_tripped != payload {
        return Err(refuse(
            TG_S2S_PARAM_BAND,
            "adapted payload does not round-trip through springs' serialisation",
        ));
    }
    SpringWorld::new(payload.clone(), &rests, CALIBRATION_RATE_HZ).map_err(|e| {
        refuse(
            TG_S2S_BINDING,
            format!("adapted artefact does not build a springs world: {e}"),
        )
    })?;

    Ok(Adapted {
        payload,
        rests,
        report: MappingReport {
            document_name,
            calibration_rate_hz: CALIBRATION_RATE_HZ,
            components: mappings,
            collider_count: colliders.len(),
            hit_radius_m,
            losses: mapping_losses(),
        },
    })
}
