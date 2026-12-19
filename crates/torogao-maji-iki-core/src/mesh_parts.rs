//! Mesh-part presentation (S4, census R5): the title's second
//! character assembly — body parts as individual meshes posed
//! by code.
//!
//! Census facts (extraction sprite/MECHANISM §3): the shipped
//! build holds 504 prefab GameObjects, of which 480 are
//! MeshFilter+MeshRenderer pairs, with 69 meshes and 419
//! materials; part-named prefabs/meshes (the oppai / oshiri /
//! ashi series, `obj1`, …) are body parts as individual
//! meshes, posed by code. R5 rules this material REFERENCE for
//! the sprite line but part of the title build: the sex-room
//! renderer draws its body textures from this line
//! (`EroSurv07_1` / `EroSurv07_4`, static swaps — see
//! [`crate::stills`]), and the Zoom surfaces (`ZoomParts` x2 in
//! level0, with `ZoomBreast` / `ZoomPussy`) present single
//! mesh parts enlarged.
//!
//! This module is the presentation model: a named mesh-part
//! assembly whose parts take code-side poses in the same
//! frozen integer quanta as the PartRig (milli-unit position,
//! milliradian Euler, milli-percent scale), plus the body-
//! texture swap and the zoom state. Rendering is the surface
//! layer's; the model is what the gate exercises.
//!
//! Also carried here, by R5's own note: the SexPoseData
//! gauge/tank parameter blocks are title-specific reaction
//! parameters — referenced for this title's sex-room session
//! (see [`crate::presentation::SexRoomSession`]), NOT
//! generalised into the sprite tooling.
//!
//! Not ported, by disposition: `BallChainSimulation` (R2,
//! REFERENCE) — a code-only spring/chain secondary-motion
//! system serialising zero fields; the estate's dynamics
//! surface already owns that pattern, and there is no data
//! to adapt. Named here so its absence is a ruling, not a
//! gap.

use std::collections::BTreeMap;

/// Prefab GameObjects in the shipped build (census).
pub const PREFAB_COUNT: usize = 504;
/// MeshFilter+MeshRenderer prefab pairs (census).
pub const MESH_PAIR_COUNT: usize = 480;
/// Distinct meshes (census).
pub const MESH_COUNT: usize = 69;
/// Materials (census).
pub const MATERIAL_COUNT: usize = 419;

/// A code-side pose for one mesh part, in frozen quanta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshPose {
    pub pos_milli: [i64; 3],
    pub euler_millirad: [i64; 3],
    pub scale_milli_pct: [i64; 3],
}

/// One named mesh part of an assembly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshPart {
    pub name: String,
    pub mesh_index: u32,
    pub material_index: Option<u32>,
}

/// A named mesh-part assembly (one character's mesh form):
/// parts posed by code, one pose per part name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshAssembly {
    pub parts: Vec<MeshPart>,
    poses: BTreeMap<String, MeshPose>,
}

impl MeshAssembly {
    pub fn new(parts: Vec<MeshPart>) -> MeshAssembly {
        MeshAssembly {
            parts,
            poses: BTreeMap::new(),
        }
    }

    /// Pose one part by name. Unknown part names are refused:
    /// a pose for a part the assembly does not carry is a
    /// content error, not a silent no-op.
    pub fn pose_part(&mut self, name: &str, pose: MeshPose) -> Result<(), String> {
        if self.parts.iter().any(|p| p.name == name) {
            self.poses.insert(name.to_string(), pose);
            Ok(())
        } else {
            Err(format!("no mesh part named `{name}`"))
        }
    }

    /// The pose currently applied to a part (identity pose —
    /// unit scale, zero offset — when none was applied).
    pub fn pose_of(&self, name: &str) -> MeshPose {
        self.poses.get(name).copied().unwrap_or(MeshPose {
            pos_milli: [0; 3],
            euler_millirad: [0; 3],
            scale_milli_pct: [100_000; 3],
        })
    }

    pub fn posed_part_count(&self) -> usize {
        self.poses.len()
    }
}

/// The sex-room body textures (static swaps, Q7): the
/// renderer's two body-texture states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyTexture {
    EroSurv07_1,
    EroSurv07_4,
}

impl BodyTexture {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            BodyTexture::EroSurv07_1 => "EroSurv07_1",
            BodyTexture::EroSurv07_4 => "EroSurv07_4",
        }
    }
}

/// Which zoom surface is presenting (the census's Zoom*
/// classes: `ZoomParts` in level0, `ZoomBreast`, `ZoomPussy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomKind {
    Parts,
    Breast,
    Pussy,
}

/// The zoom presentation state: one target part, one zoom
/// factor (milli-units, 1000 = 1x), over a mesh assembly.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoomPresentation {
    pub kind: ZoomKind,
    pub target_part: String,
    pub zoom_milli: i64,
}

impl ZoomPresentation {
    /// Open a zoom on a part of the assembly. The factor is
    /// bounded to [1000, 8000] milli — a presentation bound
    /// of this build (the census carries no zoom constants;
    /// the bound is stated here as build design, not as
    /// recovered data).
    pub fn open(
        assembly: &MeshAssembly,
        kind: ZoomKind,
        target_part: &str,
        zoom_milli: i64,
    ) -> Result<ZoomPresentation, String> {
        if !assembly.parts.iter().any(|p| p.name == target_part) {
            return Err(format!("no mesh part named `{target_part}`"));
        }
        Ok(ZoomPresentation {
            kind,
            target_part: target_part.to_string(),
            zoom_milli: zoom_milli.clamp(1000, 8000),
        })
    }

    /// The effective scale of the zoomed part: its posed
    /// scale scaled by the zoom factor.
    pub fn effective_scale_milli_pct(&self, assembly: &MeshAssembly) -> [i64; 3] {
        let pose = assembly.pose_of(&self.target_part);
        let mut out = [0i64; 3];
        for axis in 0..3 {
            out[axis] = pose.scale_milli_pct[axis] * self.zoom_milli / 1000;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assembly() -> MeshAssembly {
        MeshAssembly::new(vec![
            MeshPart {
                name: "oppai".to_string(),
                mesh_index: 1,
                material_index: Some(2),
            },
            MeshPart {
                name: "oshiri".to_string(),
                mesh_index: 2,
                material_index: None,
            },
            MeshPart {
                name: "ashi".to_string(),
                mesh_index: 3,
                material_index: None,
            },
        ])
    }

    #[test]
    fn census_counts_are_the_shipped_ones() {
        assert_eq!(MESH_PAIR_COUNT, 480);
        assert_eq!(PREFAB_COUNT, 504);
        assert_eq!(MESH_COUNT, 69);
        assert_eq!(MATERIAL_COUNT, 419);
    }

    #[test]
    fn parts_pose_by_name_and_unknown_names_refuse() {
        let mut a = assembly();
        let pose = MeshPose {
            pos_milli: [10, 20, 0],
            euler_millirad: [0, 0, 100],
            scale_milli_pct: [110_000; 3],
        };
        assert!(a.pose_part("oppai", pose).is_ok());
        assert_eq!(a.pose_of("oppai"), pose);
        assert_eq!(a.pose_of("ashi").scale_milli_pct, [100_000; 3]);
        assert!(a.pose_part("mune", pose).is_err());
        assert_eq!(a.posed_part_count(), 1);
    }

    #[test]
    fn zoom_scales_the_target_part_only() {
        let mut a = assembly();
        a.pose_part(
            "oppai",
            MeshPose {
                scale_milli_pct: [100_000; 3],
                ..MeshPose::default()
            },
        )
        .unwrap();
        let zoom = ZoomPresentation::open(&a, ZoomKind::Breast, "oppai", 2500).unwrap();
        assert_eq!(zoom.effective_scale_milli_pct(&a), [250_000; 3]);
        assert!(ZoomPresentation::open(&a, ZoomKind::Parts, "nope", 2000).is_err());
        assert_eq!(BodyTexture::EroSurv07_4.name(), "EroSurv07_4");
    }
}
