//! Kinematic collision (spec §6 step 5): AABB/sphere
//! overlap tests and axis-separated movement resolution in
//! the fixed order X, Z, Y. A sphere is resolved through
//! its bounding AABB — the stated v1 rule.

/// An axis-aligned box in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    pub fn translated(&self, by: [f64; 3]) -> Aabb {
        Aabb {
            min: [
                self.min[0] + by[0],
                self.min[1] + by[1],
                self.min[2] + by[2],
            ],
            max: [
                self.max[0] + by[0],
                self.max[1] + by[1],
                self.max[2] + by[2],
            ],
        }
    }
    pub fn overlaps(&self, other: &Aabb) -> bool {
        self.min[0] < other.max[0]
            && self.max[0] > other.min[0]
            && self.min[1] < other.max[1]
            && self.max[1] > other.min[1]
            && self.min[2] < other.max[2]
            && self.max[2] > other.min[2]
    }
}

/// Move `mover` along one axis by `delta`, clamped by the
/// first blocker contact along that axis. Returns the
/// clamped delta and whether contact occurred. The mover
/// that already overlaps a blocker is not pushed out by
/// this function (spawn overlap is a document error, not a
/// physics case).
pub fn move_axis(mover: &Aabb, blockers: &[Aabb], axis: usize, delta: f64) -> (f64, bool) {
    if delta == 0.0 {
        return (0.0, false);
    }
    let mut allowed = delta;
    let mut contact = false;
    for b in blockers {
        // The other two axes must overlap for this blocker
        // to stand in the way along `axis`.
        let others_overlap =
            (0..3).all(|a| a == axis || (mover.min[a] < b.max[a] && mover.max[a] > b.min[a]));
        if !others_overlap {
            continue;
        }
        if delta > 0.0 {
            let gap = b.min[axis] - mover.max[axis];
            if gap >= 0.0 && gap < allowed {
                allowed = gap;
                contact = true;
            }
        } else {
            let gap = b.max[axis] - mover.min[axis];
            if gap <= 0.0 && gap > allowed {
                allowed = gap;
                contact = true;
            }
        }
    }
    (allowed, contact)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(min: [f64; 3], max: [f64; 3]) -> Aabb {
        Aabb { min, max }
    }

    #[test]
    fn axis_move_clamps_at_first_contact() {
        let mover = bx([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let wall = bx([3.0, -1.0, -1.0], [4.0, 2.0, 2.0]);
        let (d, contact) = move_axis(&mover, &[wall], 0, 5.0);
        assert_eq!(d, 2.0);
        assert!(contact);
        // Moving away is free.
        let (d, contact) = move_axis(&mover, &[wall], 0, -5.0);
        assert_eq!(d, -5.0);
        assert!(!contact);
        // A blocker beside the path (no overlap on other axes) does not clamp.
        let beside = bx([3.0, 5.0, 5.0], [4.0, 6.0, 6.0]);
        let (d, contact) = move_axis(&mover, &[beside], 0, 5.0);
        assert_eq!(d, 5.0);
        assert!(!contact);
    }

    #[test]
    fn overlap_is_strict() {
        let a = bx([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let touching = bx([1.0, 0.0, 0.0], [2.0, 1.0, 1.0]);
        assert!(!a.overlaps(&touching), "face contact is not overlap");
        let inside = bx([0.5, 0.0, 0.0], [2.0, 1.0, 1.0]);
        assert!(a.overlaps(&inside));
    }
}
