//! Deterministic nearest-point lookup over a static point set.
//!
//! A uniform grid with ring expansion. Determinism is a hard
//! requirement (M5 twin-run): cell iteration order is fixed by
//! the ring walk, ties break toward the lower point index, and
//! no hash-map iteration order can leak into a result — the grid
//! map is only ever probed by exact cell key.

use std::collections::HashMap;

use crate::geom::distance;

/// Vertex budget for one point set; above this the caller must
/// decimate first (S1 budgets exist for exactly this reason).
pub const POINT_COUNT_MAX: usize = 2_000_000;

/// Ring-expansion bound for the grid search before the brute-force
/// fallback engages.
const RING_MAX: i32 = 48;

/// Ring bound after which the search completes by exact scan
/// instead of expanding further shells. The shell volume grows
/// with the cube of the ring, so a query whose nearest point is
/// many cells away — cross-frame measurement, where the query
/// set and the grid set live in different coordinate frames —
/// otherwise probes millions of empty cells through the hash
/// map before the first hit can engage the early exit (the
/// Vela factory-line M2 stall: ~48^3 shells per query, minutes
/// per direction). The exact scan is the ground truth the ring
/// walk approximates, merged under the same win rule, so the
/// bound changes only the cost, never the answer.
const RING_FALLBACK: i32 = 8;

/// Nearest-neighbour index over a borrowed point set.
pub struct PointGrid<'a> {
    points: &'a [[f32; 3]],
    cells: HashMap<(i32, i32, i32), Vec<u32>>,
    cell_size: f32,
    min: [f32; 3],
}

impl<'a> PointGrid<'a> {
    /// Build the grid. Cell size derives from the set's bounds:
    /// the diagonal divided into 64 cells, floored at a small
    /// epsilon so a degenerate (flat) set still grids.
    pub fn new(points: &'a [[f32; 3]]) -> PointGrid<'a> {
        assert!(!points.is_empty(), "PointGrid over an empty set");
        assert!(points.len() <= POINT_COUNT_MAX, "point set over budget");
        let (min, max) = crate::geom::bounds(points);
        let diagonal = distance(min, max);
        let cell_size = (diagonal / 64.0).max(1e-6);
        let mut cells: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
        let grid = PointGrid {
            points,
            cells: HashMap::new(),
            cell_size,
            min,
        };
        for (index, point) in points.iter().enumerate() {
            let key = grid.cell_of(*point);
            cells.entry(key).or_default().push(index as u32);
        }
        PointGrid { cells, ..grid }
    }

    fn cell_of(&self, point: [f32; 3]) -> (i32, i32, i32) {
        let axis = |value: f32, origin: f32| ((value - origin) / self.cell_size).floor() as i32;
        (
            axis(point[0], self.min[0]),
            axis(point[1], self.min[1]),
            axis(point[2], self.min[2]),
        )
    }

    /// Index of and distance to the nearest point in the set.
    /// Ties resolve to the lower index, so the answer is a pure
    /// function of the set and the query.
    pub fn nearest(&self, query: [f32; 3]) -> (u32, f32) {
        let center = self.cell_of(query);
        let mut best: Option<(u32, f32)> = None;
        for ring in 0..=RING_MAX {
            self.scan_ring(center, ring, query, &mut best);
            // Once a hit exists and the ring's inner face is
            // farther than the hit, no later ring can win.
            if let Some((_, best_distance)) = best {
                if ring as f32 * self.cell_size > best_distance {
                    return best.expect("best is set");
                }
            }
            if ring >= RING_FALLBACK {
                break;
            }
        }
        // Complete by exact scan: either the set's points all
        // live farther than the scanned rings (sparse outlier
        // geometry), or the query is far outside the grid's
        // frame and further shells cost more than the scan.
        // Merged under the ring walk's win rule (nearer wins,
        // ties to the lower index), so the answer is the exact
        // nearest either way.
        for (index, point) in self.points.iter().enumerate() {
            let candidate = distance(query, *point);
            let wins = match best {
                None => true,
                Some((best_index, best_distance)) => {
                    candidate < best_distance
                        || (candidate == best_distance && (index as u32) < best_index)
                }
            };
            if wins {
                best = Some((index as u32, candidate));
            }
        }
        best.expect("the set is non-empty")
    }

    fn scan_ring(
        &self,
        center: (i32, i32, i32),
        ring: i32,
        query: [f32; 3],
        best: &mut Option<(u32, f32)>,
    ) {
        for dx in -ring..=ring {
            for dy in -ring..=ring {
                for dz in -ring..=ring {
                    if dx.abs().max(dy.abs()).max(dz.abs()) != ring {
                        continue;
                    }
                    let key = (center.0 + dx, center.1 + dy, center.2 + dz);
                    if let Some(indices) = self.cells.get(&key) {
                        for index in indices {
                            let candidate = distance(query, self.points[*index as usize]);
                            let wins = match best {
                                None => true,
                                Some((best_index, best_distance)) => {
                                    candidate < *best_distance
                                        || (candidate == *best_distance && *index < *best_index)
                                }
                            };
                            if wins {
                                *best = Some((*index, candidate));
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_finds_the_planted_point() {
        let points = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        let grid = PointGrid::new(&points);
        let (index, distance) = grid.nearest([9.0, 1.0, 0.0]);
        assert_eq!(index, 1);
        assert!((distance - std::f32::consts::SQRT_2).abs() < 1e-5);
    }

    #[test]
    fn nearest_far_query_matches_brute_force() {
        // Cross-frame shape (the Vela M2 stall): the query lives
        // hundreds of cells outside the grid's frame. The answer
        // must be the exact nearest, not an artefact of the ring
        // bound.
        let points: Vec<[f32; 3]> = (0..64)
            .map(|i| {
                let f = i as f32;
                [
                    0.01 * (f % 8.0),
                    0.01 * ((f / 8.0) % 8.0),
                    0.01 * (f / 64.0),
                ]
            })
            .collect();
        let grid = PointGrid::new(&points);
        let query = [40.0, -25.0, 12.0];
        let (index, dist) = grid.nearest(query);
        let mut brute: Option<(u32, f32)> = None;
        for (i, point) in points.iter().enumerate() {
            let d = distance(query, *point);
            if brute.is_none_or(|(_, bd)| d < bd) {
                brute = Some((i as u32, d));
            }
        }
        assert_eq!(Some((index, dist)), brute);
    }

    #[test]
    fn nearest_mixed_frame_queries_match_brute_force() {
        // Two clusters a metre apart; queries from one against
        // the other's grid — near and far queries alike must
        // agree with the exact scan.
        let cluster: Vec<[f32; 3]> = (0..32)
            .map(|i| {
                let f = i as f32;
                [
                    0.02 * (f % 4.0),
                    0.02 * ((f / 4.0) % 4.0),
                    0.02 * (f / 16.0),
                ]
            })
            .collect();
        let grid = PointGrid::new(&cluster);
        for query in [[0.01, 0.03, 0.0], [0.0, 1.4, 0.02], [-0.5, -0.5, 0.9]] {
            let (index, dist) = grid.nearest(query);
            let mut brute: Option<(u32, f32)> = None;
            for (i, point) in cluster.iter().enumerate() {
                let d = distance(query, *point);
                if brute.is_none_or(|(_, bd)| d < bd) {
                    brute = Some((i as u32, d));
                }
            }
            assert_eq!(Some((index, dist)), brute, "query {query:?}");
        }
    }

    #[test]
    fn nearest_is_deterministic_across_calls() {
        let points: Vec<[f32; 3]> = (0..500)
            .map(|i| [i as f32 * 0.1, (i % 7) as f32, 0.0])
            .collect();
        let grid = PointGrid::new(&points);
        let first = grid.nearest([3.33, 2.0, 0.5]);
        for _ in 0..8 {
            assert_eq!(grid.nearest([3.33, 2.0, 0.5]), first);
        }
    }
}
