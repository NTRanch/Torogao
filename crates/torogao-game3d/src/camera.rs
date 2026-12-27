//! The game camera (spec §6 step 7): follow lerps toward
//! target + offset by the scene's `lerp` factor per tick;
//! fixed holds its authored pose. A staging camera track
//! (staging.rs) overrides both while it runs.

use torogao_render3d::math::V3;

use crate::spec::CameraSpec;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraState {
    pub pos: V3,
    pub look: V3,
}

impl CameraState {
    /// Initialise on the target (no lerp sweep from the
    /// origin on tick 0).
    pub fn new(spec: &CameraSpec, target_pos: V3) -> CameraState {
        match *spec {
            CameraSpec::Follow {
                offset,
                look_offset,
                ..
            } => CameraState {
                pos: target_pos.plus(v3(offset)),
                look: target_pos.plus(v3(look_offset)),
            },
            CameraSpec::Fixed { pos, look_at, .. } => CameraState {
                pos: v3(pos),
                look: v3(look_at),
            },
        }
    }

    pub fn step(&mut self, spec: &CameraSpec, target_pos: V3) {
        if let CameraSpec::Follow {
            offset,
            look_offset,
            lerp,
            ..
        } = *spec
        {
            let want_pos = target_pos.plus(v3(offset));
            let want_look = target_pos.plus(v3(look_offset));
            self.pos = self.pos.plus(want_pos.minus(self.pos).scale(lerp));
            self.look = self.look.plus(want_look.minus(self.look).scale(lerp));
        }
    }
}

pub fn v3(a: [f64; 3]) -> V3 {
    V3::new(a[0], a[1], a[2])
}

pub fn arr(v: V3) -> [f64; 3] {
    [v.x, v.y, v.z]
}
