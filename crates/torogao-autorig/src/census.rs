//! The census gate — the verification surface for L-157 and L-160.
//!
//! L-157 (1): coverage is verified BY COUNT on the in-memory
//! weights — every vertex must carry weight, every weight sum must
//! be 1 ± 1e-3. Nothing here trusts a producer's success return.
//! L-157 (2): the tell was per-joint mass (hand mass exactly 0.0
//! while coverage read full). The census therefore reports the
//! mass of every deform bone and the gate requires every deform
//! bone — both hands explicitly — to carry mass > 0.
//! L-160: a GLB-side weight census alone can be fooled by an
//! exporter hiding unskinned vertices behind a `neutral_bone`.
//! The exported census therefore ALSO checks the exported joint
//! set: it must equal the expected 22-name skeleton exactly — an
//! extra joint (e.g. `neutral_bone`) or a missing one fails the
//! gate even if every exported weight sum reads clean.

use crate::skeleton::BONE_NAMES;
use crate::weights::SkinWeights;

#[derive(Clone, Debug)]
pub struct Census {
    pub vertices: usize,
    pub zero_weight_vertices: usize,
    pub bad_sum_vertices: usize,
    /// Total weight mass per bone, bone-index order (22).
    pub per_bone_mass: Vec<f32>,
    /// Joint names as found (in-memory: the canonical set;
    /// exported: read from the GLB skin).
    pub joint_names: Vec<String>,
    pub animations: Vec<String>,
}

impl Census {
    pub fn hand_masses(&self) -> (f32, f32) {
        (
            self.per_bone_mass[crate::skeleton::L_HAND],
            self.per_bone_mass[crate::skeleton::R_HAND],
        )
    }
    /// The full gate. Returns Err with every failed leg named.
    pub fn assert_gate(&self) -> Result<(), String> {
        let mut fails: Vec<String> = Vec::new();
        if self.zero_weight_vertices > 0 {
            fails.push(format!(
                "{} zero-weight vertices",
                self.zero_weight_vertices
            ));
        }
        if self.bad_sum_vertices > 0 {
            fails.push(format!(
                "{} vertices with weight sum outside 1 ± 1e-3",
                self.bad_sum_vertices
            ));
        }
        let expected: Vec<String> = BONE_NAMES.iter().map(|s| s.to_string()).collect();
        if self.joint_names != expected {
            fails.push(format!(
                "joint set mismatch: got {:?}, expected the 22-name torogao-humanoid set",
                self.joint_names
            ));
        }
        for (b, &m) in self.per_bone_mass.iter().enumerate() {
            if b == crate::skeleton::ROOT {
                continue; // Root is a motion node, not a deform bone.
            }
            if m <= 0.0 {
                fails.push(format!("bone {} carries zero mass", BONE_NAMES[b]));
            }
        }
        let (hl, hr) = self.hand_masses();
        if hl <= 0.0 || hr <= 0.0 {
            fails.push(format!(
                "L-157 tell: hand mass left {hl:.3} right {hr:.3} (both must be > 0)"
            ));
        }
        if fails.is_empty() {
            Ok(())
        } else {
            Err(fails.join("; "))
        }
    }
}

/// Census the in-memory weights (the primary L-157/L-160 surface:
/// this is the artefact before any exporter can hide anything).
pub fn census_in_memory(skin: &SkinWeights, vertex_count: usize) -> Census {
    let mut zero = 0usize;
    let mut bad = 0usize;
    let mut mass = vec![0.0f32; 22];
    for i in 0..vertex_count {
        let sum: f32 = skin.weights[i].iter().sum();
        if skin.weights[i].iter().all(|&w| w == 0.0) {
            zero += 1;
        }
        if (sum - 1.0).abs() > 1e-3 {
            bad += 1;
        }
        for k in 0..4 {
            mass[skin.joints[i][k] as usize] += skin.weights[i][k];
        }
    }
    Census {
        vertices: vertex_count,
        zero_weight_vertices: zero,
        bad_sum_vertices: bad,
        per_bone_mass: mass,
        joint_names: BONE_NAMES.iter().map(|s| s.to_string()).collect(),
        animations: Vec::new(),
    }
}

/// Census a rigged GLB from disk bytes: weight coverage by count
/// AND the exported joint set (the L-160 pair of signals).
pub fn census_glb_bytes(bytes: &[u8]) -> Result<Census, crate::AutoRigError> {
    let (doc, buffers, _img) = gltf::import_slice(bytes)
        .map_err(|e| crate::AutoRigError::Parse(format!("census GLB import: {e}")))?;
    let mut zero = 0usize;
    let mut bad = 0usize;
    let mut total = 0usize;
    let mut mass = vec![0.0f32; 22];
    let mut joint_names: Vec<String> = Vec::new();
    if let Some(skin) = doc.skins().next() {
        joint_names = skin
            .joints()
            .map(|j| j.name().unwrap_or("").to_string())
            .collect();
    }
    for mesh in doc.meshes() {
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let joints = reader.read_joints(0);
            let weights = reader.read_weights(0);
            if let (Some(j), Some(w)) = (joints, weights) {
                let jv: Vec<[u16; 4]> = j.into_u16().collect();
                let wv: Vec<[f32; 4]> = w.into_f32().collect();
                total += wv.len();
                for i in 0..wv.len() {
                    let sum: f32 = wv[i].iter().sum();
                    if wv[i].iter().all(|&x| x == 0.0) {
                        zero += 1;
                    }
                    if (sum - 1.0).abs() > 1e-3 {
                        bad += 1;
                    }
                    for k in 0..4 {
                        let b = jv[i][k] as usize;
                        if b < mass.len() {
                            mass[b] += wv[i][k];
                        }
                    }
                }
            }
        }
    }
    Ok(Census {
        vertices: total,
        zero_weight_vertices: zero,
        bad_sum_vertices: bad,
        per_bone_mass: mass,
        joint_names,
        animations: doc
            .animations()
            .map(|a| a.name().unwrap_or("").to_string())
            .collect(),
    })
}

impl std::fmt::Display for Census {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "vertices: {}", self.vertices)?;
        writeln!(f, "zero-weight vertices: {}", self.zero_weight_vertices)?;
        writeln!(f, "bad-sum vertices: {}", self.bad_sum_vertices)?;
        writeln!(
            f,
            "joints ({}): {}",
            self.joint_names.len(),
            self.joint_names.join(", ")
        )?;
        writeln!(f, "animations: {}", self.animations.join(", "))?;
        writeln!(f, "per-bone mass:")?;
        for (b, m) in self.per_bone_mass.iter().enumerate() {
            writeln!(
                f,
                "  {:<14} {:.3}",
                BONE_NAMES.get(b).copied().unwrap_or("?"),
                m
            )?;
        }
        Ok(())
    }
}
