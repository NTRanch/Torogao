//! The authoring route: census the plan's regions on the source
//! geometry, derive chain bone positions (segment centroids),
//! append the bones, reweight by the stated rule, derive spring
//! parameters from segment lengths (pendulum derivation), derive
//! collider radii from measured part thickness, and emit the
//! GAP-05 sidecar through torogao-format's validator.
//!
//! Weight rule (stated, deterministic): a region vertex at segment
//! s of S gives its *dominant* joint slot alpha = alpha_cap *
//! (s+1)/S of that slot's weight to the segment's secondary bone;
//! the secondary (joint, weight) pair occupies the vertex's first
//! zero-weight slot (region vertices are checked to have one);
//! every other slot is bit-unchanged; the vertex weight sum is
//! preserved. Nothing outside the regions changes at all.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use torogao_format::clip_companions::{canonical_bytes, validate_secondary_sidecar_document};

use crate::error::{Result, SecondaryError};
use crate::glb::{self, GlbDocument};
use crate::math;
use crate::plan::{PARENT_PROXIMITY_MAX_MM, Plan};

pub const GRAVITY_M_S2: f64 = 9.81;
pub const DAMPING_RATIO: f64 = 0.25;
pub const AUTHORING_FORMAT: &str = "torogao-secondary-authoring/1";
pub const SOLVER_NAME: &str = "torogao-secondary pendulum-chain/1";

#[derive(Debug, Clone)]
pub struct VertSel {
    pub mesh: usize,
    pub vert: usize,
    pub segment: usize,
    pub dom_slot: usize,
    pub dom_joint: u32,
    pub w_dom: f32,
}

/// World matrices of every node, by traversal from the scene roots.
pub fn node_worlds(doc: &GlbDocument) -> Vec<math::Mat4> {
    let nodes = doc.json["nodes"].as_array().expect("nodes array");
    let mut worlds = vec![math::identity(); nodes.len()];
    let mut done = vec![false; nodes.len()];
    fn walk(
        doc: &GlbDocument,
        node: usize,
        parent: &math::Mat4,
        worlds: &mut Vec<math::Mat4>,
        done: &mut Vec<bool>,
    ) {
        let local = math::node_local(&doc.json["nodes"][node]);
        worlds[node] = math::mul(parent, &local);
        done[node] = true;
        if let Some(children) = doc.json["nodes"][node]
            .get("children")
            .and_then(Value::as_array)
        {
            for child in children {
                let child = child.as_u64().expect("child index") as usize;
                let world = worlds[node];
                walk(doc, child, &world, worlds, done);
            }
        }
    }
    if let Some(scenes) = doc.json["scenes"].as_array() {
        for scene in scenes {
            if let Some(roots) = scene["nodes"].as_array() {
                for root in roots {
                    walk(
                        doc,
                        root.as_u64().expect("root index") as usize,
                        &math::identity(),
                        &mut worlds,
                        &mut done,
                    );
                }
            }
        }
    }
    for i in 0..nodes.len() {
        if !done[i] {
            walk(doc, i, &math::identity(), &mut worlds, &mut done);
        }
    }
    worlds
}

/// Joint name -> (joint index in skin, node index).
pub fn joint_map(doc: &GlbDocument) -> BTreeMap<String, (usize, usize)> {
    let skin = &doc.json["skins"][0];
    let mut out = BTreeMap::new();
    for (ji, node) in skin["joints"]
        .as_array()
        .expect("joints")
        .iter()
        .enumerate()
    {
        let node = node.as_u64().expect("joint node") as usize;
        let name = doc.json["nodes"][node]["name"]
            .as_str()
            .unwrap_or("")
            .to_string();
        out.insert(name, (ji, node));
    }
    out
}

struct PrimData {
    positions: Vec<f32>,
    joints: Vec<u32>,
    weights: Vec<f32>,
    joints_ct: u32,
    count: usize,
}

fn prim_data(doc: &GlbDocument, mesh: usize) -> Result<PrimData> {
    let prims = doc.json["meshes"][mesh]["primitives"]
        .as_array()
        .ok_or_else(|| SecondaryError::Glb {
            detail: format!("mesh {mesh} has no primitives"),
        })?;
    if prims.len() != 1 {
        return Err(SecondaryError::Refused {
            code: "TG-SEC-MULTI-PRIM",
            detail: format!(
                "mesh {mesh} carries {} primitives; this route authors single-primitive meshes only",
                prims.len()
            ),
        });
    }
    let attrs = &prims[0]["attributes"];
    let pos_acc = attrs["POSITION"].as_u64().expect("POSITION") as usize;
    let j_acc = attrs["JOINTS_0"].as_u64().expect("JOINTS_0") as usize;
    let w_acc = attrs["WEIGHTS_0"].as_u64().expect("WEIGHTS_0") as usize;
    let (_, _, jct, _, _) = glb::accessor_range(doc, j_acc)?;
    Ok(PrimData {
        positions: glb::read_f32s(doc, pos_acc)?,
        joints: glb::read_ints(doc, j_acc)?,
        weights: glb::read_f32s(doc, w_acc)?,
        joints_ct: jct,
        count: glb::accessor_range(doc, pos_acc)?.4,
    })
}

/// Select a chain's region vertices on the *source* document.
/// Deterministic: meshes in plan order, vertices ascending.
pub fn select_chain_verts(
    doc: &GlbDocument,
    plan: &Plan,
    chain_index: usize,
) -> Result<Vec<VertSel>> {
    let chain = &plan.chains[chain_index];
    let joints = joint_map(doc);
    let (parent_joint, _) =
        joints
            .get(&chain.parent)
            .cloned()
            .ok_or_else(|| SecondaryError::Refused {
                code: "TG-SEC-PARENT-MISSING",
                detail: format!(
                    "chain {:?} parent {:?} is not a joint of the source skin",
                    chain.name, chain.parent
                ),
            })?;
    // First pass: raw candidates per mesh, and the region's y_min.
    let mut per_mesh: Vec<(usize, PrimData, Vec<(usize, usize, u32, f32)>)> = Vec::new();
    let mut y_min = f64::INFINITY;
    for &mesh in &chain.meshes {
        let data = prim_data(doc, mesh)?;
        let mut cands = Vec::new();
        for v in 0..data.count {
            let (x, y, z) = (
                data.positions[v * 3] as f64,
                data.positions[v * 3 + 1] as f64,
                data.positions[v * 3 + 2] as f64,
            );
            if y >= chain.y_top {
                continue;
            }
            let w = &data.weights[v * 4..v * 4 + 4];
            let dom_slot = (0..4)
                .max_by(|&a, &b| w[a].partial_cmp(&w[b]).expect("weights finite"))
                .expect("slot");
            let dom_joint = data.joints[v * 4 + dom_slot];
            let in_region = match chain.region.as_str() {
                "hair_lock" => true,
                "skirt_sector" => {
                    if dom_joint != parent_joint as u32 {
                        false
                    } else {
                        let count = chain.sector_count.expect("sector_count checked in plan");
                        let width = 360.0 / count as f64;
                        let centre = chain.sector_index.expect("sector_index checked in plan")
                            as f64
                            * width;
                        let mut ang = x.atan2(z).to_degrees(); // angle from +Z (front), toward +X (left)
                        if ang < 0.0 {
                            ang += 360.0;
                        }
                        let mut diff = (ang - centre) % 360.0;
                        if diff > 180.0 {
                            diff -= 360.0;
                        }
                        if diff < -180.0 {
                            diff += 360.0;
                        }
                        diff >= -width / 2.0 && diff < width / 2.0
                    }
                }
                _ => unreachable!(),
            };
            if in_region {
                if y < y_min {
                    y_min = y;
                }
                cands.push((v, dom_slot, dom_joint, w[dom_slot]));
            }
        }
        per_mesh.push((mesh, data, cands));
    }
    if y_min == f64::INFINITY {
        return Err(SecondaryError::Refused {
            code: "TG-SEC-REGION-EMPTY",
            detail: format!("chain {:?} region selects zero vertices", chain.name),
        });
    }
    let span = chain.y_top - y_min;
    let mut out = Vec::new();
    for (mesh, _data, cands) in &per_mesh {
        // y per vertex is needed for the segment: re-read from data.
        for &(v, dom_slot, dom_joint, w_dom) in cands {
            let y = _data.positions[v * 3 + 1] as f64;
            let t = if span > 0.0 {
                (chain.y_top - y) / span
            } else {
                0.0
            };
            let segment = ((t * chain.segments as f64).floor() as usize).min(chain.segments - 1);
            out.push(VertSel {
                mesh: *mesh,
                vert: v,
                segment,
                dom_slot,
                dom_joint,
                w_dom,
            });
        }
    }
    Ok(out)
}

/// Segment centroids (world == mesh-local; the route refuses a
/// non-identity mesh node transform rather than guess).
fn segment_centroids(
    doc: &GlbDocument,
    _chain_index: usize,
    sels: &[VertSel],
    segments: usize,
) -> Result<Vec<[f64; 3]>> {
    let mut sums = vec![[0.0f64; 3]; segments];
    let mut counts = vec![0usize; segments];
    // positions per mesh, cached
    let mut cache: BTreeMap<usize, Vec<f32>> = BTreeMap::new();
    for sel in sels {
        let positions = cache
            .entry(sel.mesh)
            .or_insert_with(|| prim_data(doc, sel.mesh).expect("prim data").positions);
        sums[sel.segment][0] += positions[sel.vert * 3] as f64;
        sums[sel.segment][1] += positions[sel.vert * 3 + 1] as f64;
        sums[sel.segment][2] += positions[sel.vert * 3 + 2] as f64;
        counts[sel.segment] += 1;
    }
    let mut out = Vec::with_capacity(segments);
    for s in 0..segments {
        if counts[s] == 0 {
            return Err(SecondaryError::Refused {
                code: "TG-SEC-SEGMENT-EMPTY",
                detail: format!(
                    "segment {s} selects zero vertices; chain geometry does not support that many segments"
                ),
            });
        }
        out.push([
            sums[s][0] / counts[s] as f64,
            sums[s][1] / counts[s] as f64,
            sums[s][2] / counts[s] as f64,
        ]);
    }
    Ok(out)
}

#[derive(Debug)]
pub struct Authored {
    pub candidate: GlbDocument,
    pub record: Value,
    pub sidecar: Value,
    pub sidecar_bytes: String,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn author(source_bytes: &[u8], plan: &Plan) -> Result<Authored> {
    let actual_sha = sha256_hex(source_bytes);
    if actual_sha != plan.source_sha256 {
        return Err(SecondaryError::Refused {
            code: "TG-SEC-SOURCE-HASH",
            detail: format!(
                "source sha256 {actual_sha} != plan's pinned {}",
                plan.source_sha256
            ),
        });
    }
    // Parent law, first half, enforced again at the route (the
    // plan parser checks it too; a plan built or mutated in code
    // must not be able to walk around it).
    for chain in &plan.chains {
        if !chain.allowed_parents.iter().any(|p| p == &chain.parent) {
            return Err(SecondaryError::Plan {
                code: "TG-SEC-PARENT-NOT-ALLOWED",
                detail: format!(
                    "chain {:?} declares parent {:?}, which is not in its allowed set {:?}; a secondary chain parents only to its region's host joint",
                    chain.name, chain.parent, chain.allowed_parents
                ),
            });
        }
    }
    let source = GlbDocument::parse(source_bytes)?;
    // Mesh-node transforms must be identity: positions are then
    // world-space, which every derivation below assumes. Refuse
    // rather than approximate.
    let worlds = node_worlds(&source);
    for (i, node) in source.json["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .enumerate()
    {
        if node.get("mesh").is_some() {
            let w = worlds[i];
            let id = math::identity();
            for c in 0..4 {
                for r in 0..4 {
                    if (w[c][r] - id[c][r]).abs() > 1e-6 {
                        return Err(SecondaryError::Refused {
                            code: "TG-SEC-MESH-TRANSFORM",
                            detail: format!(
                                "mesh node {i} has a non-identity world transform; this route derives in world space and refuses"
                            ),
                        });
                    }
                }
            }
        }
    }
    let joints = joint_map(&source);
    let orig_joint_count = source.json["skins"][0]["joints"]
        .as_array()
        .expect("joints")
        .len();

    // Derive every chain on the source before touching anything.
    struct Derived {
        sels: Vec<VertSel>,
        centroids: Vec<[f64; 3]>,
        parent_joint: usize,
        parent_node: usize,
        parent_world: [f64; 3],
    }
    let mut derived: Vec<Derived> = Vec::new();
    for (ci, chain) in plan.chains.iter().enumerate() {
        let sels = select_chain_verts(&source, plan, ci)?;
        let centroids = segment_centroids(&source, ci, &sels, chain.segments)?;
        let (parent_joint, parent_node) = *joints
            .get(&chain.parent)
            .expect("parent checked in selection");
        let parent_world = math::translation_of(&worlds[parent_node]);
        // Parent law, second half (gate 6): geometric proximity.
        let d_mm = math::dist(centroids[0], parent_world) * 1000.0;
        if d_mm > PARENT_PROXIMITY_MAX_MM {
            return Err(SecondaryError::Refused {
                code: "TG-SEC-PARENT-PROXIMITY",
                detail: format!(
                    "chain {:?}: first bone derives to {:.1} mm from declared parent {:?}; over the {PARENT_PROXIMITY_MAX_MM} mm proximity law — the parent is not this region's host",
                    chain.name, d_mm, chain.parent
                ),
            });
        }
        derived.push(Derived {
            sels,
            centroids,
            parent_joint,
            parent_node,
            parent_world,
        });
    }
    // No vertex may be claimed by two chains.
    {
        let mut seen: Vec<(usize, usize)> = Vec::new();
        for d in &derived {
            for s in &d.sels {
                let key = (s.mesh, s.vert);
                if seen.contains(&key) {
                    return Err(SecondaryError::Refused {
                        code: "TG-SEC-REGION-OVERLAP",
                        detail: format!(
                            "vertex {} of mesh {} is claimed by two chains",
                            s.vert, s.mesh
                        ),
                    });
                }
                seen.push(key);
            }
        }
    }

    let mut cand = source.clone();
    let orig_node_count = cand.json["nodes"].as_array().expect("nodes").len();
    let mut new_joint_index = orig_joint_count;
    let mut record_chains: Vec<Value> = Vec::new();
    let mut sidecar_components: Vec<Value> = Vec::new();
    // Per-mesh weight edits: (mesh) -> map vert -> (slot_joint, slot_weight, dom_slot, dom_new_weight)
    let mut edits: BTreeMap<usize, Vec<(usize, usize, u32, f32, f32)>> = BTreeMap::new();

    for (ci, chain) in plan.chains.iter().enumerate() {
        let d = &derived[ci];
        let mut bone_names: Vec<String> = Vec::new();
        let mut bone_records: Vec<Value> = Vec::new();
        let mut prev_world = d.parent_world;
        let mut prev_node: Option<usize> = None;
        let mut connection_mm: Vec<f64> = Vec::new();
        for s in 0..chain.segments {
            let name = format!("sec:{}_{}", chain.name, s + 1);
            let world_pos = d.centroids[s];
            let seg_len = math::dist(world_pos, prev_world);
            // Local translation under the previous bone / parent joint.
            let local = [
                world_pos[0] - prev_world[0],
                world_pos[1] - prev_world[1],
                world_pos[2] - prev_world[2],
            ];
            let node_index = {
                let nodes = cand.json["nodes"].as_array_mut().expect("nodes");
                nodes.push(json!({"name": name, "translation": [local[0], local[1], local[2]]}));
                nodes.len() - 1
            };
            // Wire the child link.
            let parent_node_idx = prev_node.unwrap_or(d.parent_node);
            let nodes = cand.json["nodes"].as_array_mut().expect("nodes");
            let children = nodes[parent_node_idx]
                .as_object_mut()
                .expect("node object")
                .entry("children")
                .or_insert_with(|| json!([]));
            children
                .as_array_mut()
                .expect("children")
                .push(json!(node_index));
            // Skin joint append.
            cand.json["skins"][0]["joints"]
                .as_array_mut()
                .expect("joints")
                .push(json!(node_index));
            let joint_index = new_joint_index;
            new_joint_index += 1;
            if s > 0 {
                connection_mm.push(math::dist(world_pos, d.centroids[s - 1]) * 1000.0);
            }
            let omega = (GRAVITY_M_S2 / seg_len).sqrt();
            let alpha = plan.alpha_cap * (s + 1) as f64 / chain.segments as f64;
            let vcount = d.sels.iter().filter(|x| x.segment == s).count();
            bone_records.push(json!({
                "name": name, "node": node_index, "joint_index": joint_index,
                "world_position_m": world_pos,
                "segment_length_mm": seg_len * 1000.0,
                "omega_rad_s": omega, "period_s": 2.0 * std::f64::consts::PI / omega,
                "damping_ratio": DAMPING_RATIO, "alpha": alpha,
                "vertex_count": vcount,
            }));
            bone_names.push(name);
            prev_world = world_pos;
            prev_node = Some(node_index);
        }
        // Inverse bind matrices: append after the originals (the
        // accessor itself is built once, after all chains).
        for sel in &d.sels {
            let joint_index = orig_joint_count
                + plan.chains[..ci].iter().map(|c| c.segments).sum::<usize>()
                + sel.segment;
            let alpha = plan.alpha_cap * (sel.segment + 1) as f64 / chain.segments as f64;
            let w_new = (alpha * sel.w_dom as f64) as f32;
            let dom_new = (sel.w_dom as f64 - alpha * sel.w_dom as f64) as f32;
            edits.entry(sel.mesh).or_default().push((
                sel.vert,
                sel.dom_slot,
                joint_index as u32,
                w_new,
                dom_new,
            ));
        }
        record_chains.push(json!({
            "name": chain.name, "kind": chain.kind, "region": chain.region,
            "parent": chain.parent, "parent_joint_index": d.parent_joint,
            "bones": bone_records,
        }));
        sidecar_components.push(json!({
            "name": chain.name, "kind": chain.kind, "root_bone": chain.parent,
            "bone_chain": bone_names, "attribute_classes": ["move"],
            "connection_distances_mm": connection_mm,
        }));
    }

    // IBM accessor: original matrices copied value-exact, then the
    // new joints' inverses (pure translations: inverse = negated).
    {
        let ibm_acc = source.json["skins"][0]["inverseBindMatrices"]
            .as_u64()
            .expect("ibm") as usize;
        let mut ibm = glb::read_f32s(&source, ibm_acc)?;
        // New joint world positions in joint order.
        let mut positions: Vec<[f64; 3]> = Vec::new();
        for (ci, _) in plan.chains.iter().enumerate() {
            for c in &derived[ci].centroids {
                positions.push(*c);
            }
        }
        for p in &positions {
            let mut m = [0.0f32; 16];
            m[0] = 1.0;
            m[5] = 1.0;
            m[10] = 1.0;
            m[15] = 1.0;
            m[12] = -p[0] as f32;
            m[13] = -p[1] as f32;
            m[14] = -p[2] as f32;
            ibm.extend_from_slice(&m);
        }
        let view = cand.append_bin(&glb::f32_bytes(&ibm))?;
        let acc = cand.add_accessor(view, 5126, "MAT4", orig_joint_count + positions.len())?;
        cand.json["skins"][0]["inverseBindMatrices"] = json!(acc);
    }

    // Weight rewrites per affected mesh.
    let mut total_reweighted = 0usize;
    for (mesh, mesh_edits) in &edits {
        let data = prim_data(&source, *mesh)?;
        let mut joints_out = data.joints.clone();
        let mut weights_out = data.weights.clone();
        for &(vert, dom_slot, joint_index, w_new, dom_new) in mesh_edits {
            // First zero-weight slot.
            let free = (0..4).find(|&s| data.weights[vert * 4 + s] == 0.0).ok_or_else(|| SecondaryError::Refused {
                code: "TG-SEC-NO-FREE-SLOT",
                detail: format!("mesh {mesh} vertex {vert} has no zero-weight slot for a secondary influence; the 4-influence ceiling is hard in 3D"),
            })?;
            joints_out[vert * 4 + free] = joint_index;
            weights_out[vert * 4 + free] = w_new;
            weights_out[vert * 4 + dom_slot] = dom_new;
            total_reweighted += 1;
        }
        let jview = cand.append_bin(&glb::int_bytes(&joints_out, data.joints_ct))?;
        let jacc = cand.add_accessor(jview, data.joints_ct, "VEC4", data.count)?;
        let wview = cand.append_bin(&glb::f32_bytes(&weights_out))?;
        let wacc = cand.add_accessor(wview, 5126, "VEC4", data.count)?;
        cand.json["meshes"][*mesh]["primitives"][0]["attributes"]["JOINTS_0"] = json!(jacc);
        cand.json["meshes"][*mesh]["primitives"][0]["attributes"]["WEIGHTS_0"] = json!(wacc);
    }

    // Colliders: radius = max perpendicular distance from the
    // bone->axis_to line among measure-mesh vertices dominated by
    // the collider's bone (the part's measured thickness).
    let mut sidecar_colliders: Vec<Value> = Vec::new();
    let mut record_colliders: Vec<Value> = Vec::new();
    for spec in &plan.colliders {
        let (bone_joint, bone_node) =
            joints
                .get(&spec.bone)
                .cloned()
                .ok_or_else(|| SecondaryError::Refused {
                    code: "TG-SEC-COLLIDER-BONE",
                    detail: format!(
                        "collider {:?} bone {:?} is not a joint",
                        spec.name, spec.bone
                    ),
                })?;
        let (_, axis_node) =
            joints
                .get(&spec.axis_to)
                .cloned()
                .ok_or_else(|| SecondaryError::Refused {
                    code: "TG-SEC-COLLIDER-AXIS",
                    detail: format!(
                        "collider {:?} axis_to {:?} is not a joint",
                        spec.name, spec.axis_to
                    ),
                })?;
        let p = math::translation_of(&worlds[bone_node]);
        let c = math::translation_of(&worlds[axis_node]);
        let axis = [c[0] - p[0], c[1] - p[1], c[2] - p[2]];
        let axis_len = math::dist(c, p);
        let data = prim_data(&source, spec.measure_mesh)?;
        let mut radius = 0.0f64;
        let mut measured = 0usize;
        for v in 0..data.count {
            let w = &data.weights[v * 4..v * 4 + 4];
            let dom_slot = (0..4)
                .max_by(|&a, &b| w[a].partial_cmp(&w[b]).expect("finite"))
                .expect("slot");
            if data.joints[v * 4 + dom_slot] != bone_joint as u32 {
                continue;
            }
            measured += 1;
            let pt = [
                data.positions[v * 3] as f64,
                data.positions[v * 3 + 1] as f64,
                data.positions[v * 3 + 2] as f64,
            ];
            let rel = [pt[0] - p[0], pt[1] - p[1], pt[2] - p[2]];
            let along = (rel[0] * axis[0] + rel[1] * axis[1] + rel[2] * axis[2]) / axis_len;
            let perp2 =
                (rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2] - along * along).max(0.0);
            radius = radius.max(perp2.sqrt());
        }
        if measured == 0 {
            return Err(SecondaryError::Refused {
                code: "TG-SEC-COLLIDER-EMPTY",
                detail: format!("collider {:?} measured zero vertices", spec.name),
            });
        }
        sidecar_colliders.push(json!({
            "name": spec.name, "shape": "sphere", "bone": spec.bone,
            "radius_mm": radius * 1000.0,
        }));
        record_colliders.push(json!({
            "name": spec.name, "bone": spec.bone, "axis_to": spec.axis_to,
            "measure_mesh": spec.measure_mesh, "measured_vertices": measured,
            "radius_mm": radius * 1000.0,
        }));
    }

    let sidecar = json!({
        "format": "torogao-secondary-motion/1",
        "name": plan.name.clone(),
        "solver": SOLVER_NAME,
        "sim_claimed": true,
        "components": sidecar_components,
        "colliders": sidecar_colliders,
    });
    let report =
        validate_secondary_sidecar_document(&sidecar).map_err(|e| SecondaryError::Refused {
            code: "TG-SEC-SIDECAR-INVALID",
            detail: format!("authored sidecar fails the landed GAP-05 validator: {e}"),
        })?;
    let sidecar_bytes = canonical_bytes(&sidecar);

    let record = json!({
        "format": AUTHORING_FORMAT,
        "name": plan.name,
        "source_sha256": plan.source_sha256,
        "weight_rule": "secondary weight = alpha(segment) * dominant-slot weight, taken from the dominant slot; alpha(segment s of S) = alpha_cap * (s+1)/S; pair placed in the first zero-weight slot; all other slots bit-unchanged; sums preserved",
        "spring_derivation": "pendulum derivation per segment: omega = sqrt(g / L), g = 9.81 m/s^2, L = segment length (parent joint/bone position to this bone's derived position); period = 2*pi/omega; damping ratio 0.25 (estate doctrine constant, underdamped settle)",
        "alpha_cap": plan.alpha_cap,
        "orig_joint_count": orig_joint_count,
        "orig_node_count": orig_node_count,
        "new_joint_count": new_joint_index - orig_joint_count,
        "reweighted_vertices": total_reweighted,
        "chains": record_chains,
        "colliders": record_colliders,
        "sidecar_report": {"components": report.components, "colliders": report.colliders, "bones": report.bones},
    });
    Ok(Authored {
        candidate: cand,
        record,
        sidecar,
        sidecar_bytes,
    })
}
