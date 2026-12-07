//! The checker: gates over an assembled level.
//!
//! A-G2 (connector parity, level-construction §3.4) is the
//! factory's own assembly gate. T-G1/T-G2/T-G4/T-G5 are the
//! traversal gates the level-construction skill §7 specifies and
//! records as HELD-UNTESTED until a consumer implements them —
//! this factory is that consumer, and these are real
//! implementations: every count is mechanical, every failure names
//! the room, connector, or cell responsible.

use crate::assemble::{Assembled, CellClass};
use crate::model::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone)]
pub struct GateResult {
    pub gate: &'static str,
    pub pass: bool,
    pub evidence: Vec<String>,
}

impl GateResult {
    fn new(gate: &'static str) -> GateResult {
        GateResult {
            gate,
            pass: true,
            evidence: Vec::new(),
        }
    }

    fn fail(&mut self, line: String) {
        self.pass = false;
        self.evidence.push(format!("FAIL: {line}"));
    }

    fn note(&mut self, line: String) {
        self.evidence.push(line);
    }
}

pub fn check_all(spec: &LevelSpec, asm: &Assembled) -> Vec<GateResult> {
    vec![
        gate_connector_parity(asm),
        gate_walk(spec, asm),
        gate_containment(spec, asm),
        gate_collision_census(spec, asm),
        gate_camera(spec, asm),
    ]
}

pub fn all_pass(results: &[GateResult]) -> bool {
    results.iter().all(|r| r.pass)
}

/// A-G2 — connector parity (§3.4: socket parity at assembly).
/// A planar connector facing another piece must meet a connector
/// of the same kind on the opposite side, spanning exactly the
/// facing cells. Facing void is legal only for connectors marked
/// external. Portal connectors must pair exactly across floors.
fn gate_connector_parity(asm: &Assembled) -> GateResult {
    let mut g = GateResult::new("A-G2");
    let mut checked = 0usize;
    for conn in &asm.connectors {
        checked += 1;
        let label = format!(
            "connector '{}' of piece '{}' (placement {})",
            conn.name, conn.piece_id, conn.instance
        );
        if conn.side.is_portal() {
            for &cell in &conn.cells {
                if !asm.portal_links.contains_key(&cell) {
                    g.fail(format!(
                        "{label}: portal cell ({},{},{}) has no paired portal on the adjacent floor",
                        cell.0, cell.1, cell.2
                    ));
                }
            }
            continue;
        }
        let facing = conn.facing_cells();
        let occupied: Vec<&Cell> = facing
            .iter()
            .filter(|c| asm.occupants.contains_key(c))
            .collect();
        if occupied.is_empty() {
            if conn.external {
                g.note(format!("{label}: faces outside the level, marked external"));
            } else {
                g.fail(format!("{label}: faces void but is not marked external"));
            }
            continue;
        }
        if occupied.len() != facing.len() {
            g.fail(format!(
                "{label}: faces a partially built edge ({} of {} cells occupied)",
                occupied.len(),
                facing.len()
            ));
            continue;
        }
        let partner = asm.connectors.iter().find(|other| {
            other.instance != conn.instance
                && other.cells == facing
                && other.side == conn.side.opposite()
                && other.kind == conn.kind
                && other.facing_cells() == conn.cells
        });
        match partner {
            Some(p) => g.note(format!(
                "{label}: parity with connector '{}' of piece '{}' (placement {})",
                p.name, p.piece_id, p.instance
            )),
            None => {
                let blockers: BTreeSet<&str> = occupied
                    .iter()
                    .flat_map(|c| asm.occupants[c].iter())
                    .map(|&i| asm.instances[i].piece_id.as_str())
                    .collect();
                g.fail(format!(
                    "{label}: faces piece(s) {blockers:?} with no matching {} connector on the {} side",
                    conn.kind,
                    conn.side.opposite().name()
                ));
            }
        }
    }
    g.note(format!("{checked} connectors checked"));
    g
}

/// T-G1 — walk: a scripted traversal goes entrance -> every exit
/// and touches every interactive's trigger (§7). Implemented as a
/// breadth-first walk over the assembled grid from the first spawn;
/// the path to the first exit is recorded as the traversal proof.
fn gate_walk(spec: &LevelSpec, asm: &Assembled) -> GateResult {
    let mut g = GateResult::new("T-G1");
    let spawn = &spec.spawns[0];
    let start: Cell = (spawn.floor, spawn.at.0, spawn.at.1);
    if asm.cells.get(&start) != Some(&CellClass::Walkable) {
        g.fail(format!(
            "spawn '{}' at ({},{},{}) is not on a walkable cell",
            spawn.name, start.0, start.1, start.2
        ));
        return g;
    }
    // Breadth-first walk; parent map doubles as the path proof.
    let mut parent: BTreeMap<Cell, Option<Cell>> = BTreeMap::new();
    let mut queue: VecDeque<Cell> = VecDeque::new();
    parent.insert(start, None);
    queue.push_back(start);
    while let Some(cell) = queue.pop_front() {
        let (f, x, y) = cell;
        let mut next: Vec<Cell> = vec![(f, x + 1, y), (f, x - 1, y), (f, x, y + 1), (f, x, y - 1)];
        if let Some(&linked) = asm.portal_links.get(&cell) {
            next.push(linked);
        }
        for n in next {
            if !parent.contains_key(&n) && asm.cells.get(&n) == Some(&CellClass::Walkable) {
                parent.insert(n, Some(cell));
                queue.push_back(n);
            }
        }
    }
    let reached = parent.len();
    let total_walkable = asm
        .cells
        .values()
        .filter(|c| **c == CellClass::Walkable)
        .count();
    g.note(format!(
        "walk from spawn '{}' reached {reached} of {total_walkable} walkable cells",
        spawn.name
    ));

    for exit in &spec.exits {
        let cell = (exit.floor, exit.at.0, exit.at.1);
        if parent.contains_key(&cell) {
            g.note(format!("exit '{}' reached", exit.name));
        } else {
            g.fail(format!(
                "exit '{}' at ({},{},{}) is not reachable from spawn '{}'",
                exit.name, cell.0, cell.1, cell.2, spawn.name
            ));
        }
    }
    for (room, cells) in &asm.rooms {
        if cells.iter().any(|c| parent.contains_key(c)) {
            g.note(format!("room '{room}' visited"));
        } else {
            g.fail(format!(
                "room '{room}' is not reachable from spawn '{}' (disconnected room)",
                spawn.name
            ));
        }
    }
    for it in &spec.interactives {
        let cell = (it.floor, it.at.0, it.at.1);
        let (f, x, y) = cell;
        let touched = parent.contains_key(&cell)
            || [(f, x + 1, y), (f, x - 1, y), (f, x, y + 1), (f, x, y - 1)]
                .iter()
                .any(|n| parent.contains_key(n));
        if touched {
            g.note(format!("interactive '{}' touched", it.id));
        } else {
            g.fail(format!(
                "interactive '{}' at ({},{},{}) cannot be touched from the walk",
                it.id, f, x, y
            ));
        }
    }

    // Traversal proof: the path spawn -> first exit, if reached.
    if let Some(exit) = spec.exits.first() {
        let target = (exit.floor, exit.at.0, exit.at.1);
        if parent.contains_key(&target) {
            let mut path = vec![target];
            let mut cur = target;
            while let Some(Some(prev)) = parent.get(&cur) {
                path.push(*prev);
                cur = *prev;
            }
            path.reverse();
            let floors: BTreeSet<i32> = path.iter().map(|c| c.0).collect();
            g.note(format!(
                "path spawn->exit '{}': {} cells across {} floor(s)",
                exit.name,
                path.len(),
                floors.len()
            ));
            g.note(format!("path: {path:?}"));
        }
    }
    g
}

/// T-G2 — containment: every spawn, exit anchor, and interactive
/// position is inside the playable bounds and outside the blocking
/// set (§7).
fn gate_containment(spec: &LevelSpec, asm: &Assembled) -> GateResult {
    let mut g = GateResult::new("T-G2");
    let mut points: Vec<(String, Cell)> = Vec::new();
    for s in &spec.spawns {
        points.push((format!("spawn '{}'", s.name), (s.floor, s.at.0, s.at.1)));
    }
    for e in &spec.exits {
        points.push((format!("exit '{}'", e.name), (e.floor, e.at.0, e.at.1)));
    }
    for i in &spec.interactives {
        points.push((format!("interactive '{}'", i.id), (i.floor, i.at.0, i.at.1)));
    }
    for (label, cell) in &points {
        let in_bounds = spec
            .playable_bounds
            .iter()
            .any(|r| r.floor == cell.0 && r.contains(*cell));
        if !in_bounds {
            g.fail(format!(
                "{label} at ({},{},{}) is outside the playable bounds",
                cell.0, cell.1, cell.2
            ));
        }
        if asm.cells.get(cell) == Some(&CellClass::Blocking) {
            g.fail(format!(
                "{label} at ({},{},{}) stands inside the blocking set",
                cell.0, cell.1, cell.2
            ));
        }
    }
    g.note(format!("{} authored points checked", points.len()));
    g
}

/// T-G4 — collision census: blocking counted mechanically against
/// the authored collision (§7). Per piece: authored blocking vs
/// the assembled blocking set; the wall rule — a visual wall cell
/// that is neither blocking nor a connector opening is named.
fn gate_collision_census(spec: &LevelSpec, asm: &Assembled) -> GateResult {
    let mut g = GateResult::new("T-G4");
    let _ = spec;
    let mut authored_total = 0usize;
    let mut union: BTreeSet<Cell> = BTreeSet::new();
    for inst in &asm.instances {
        authored_total += inst.blocking.len();
        union.extend(inst.blocking.iter().copied());
        g.note(format!(
            "piece '{}' (placement {}): footprint {} cells, walkable {}, blocking {}",
            inst.piece_id,
            inst.index,
            inst.footprint.len(),
            inst.walkable.len(),
            inst.blocking.len()
        ));
    }
    let assembled_blocking: BTreeSet<Cell> = asm
        .cells
        .iter()
        .filter(|(_, c)| **c == CellClass::Blocking)
        .map(|(cell, _)| *cell)
        .collect();
    g.note(format!(
        "census: authored blocking {authored_total} cells, union {}, assembled blocking {}",
        union.len(),
        assembled_blocking.len()
    ));
    if union != assembled_blocking {
        g.fail(
            "assembled blocking set differs from the union of authored blocking cells".to_string(),
        );
    }
    // The wall rule.
    for inst in &asm.instances {
        if inst.role != "wall" {
            continue;
        }
        let conn_cells: BTreeSet<Cell> = asm
            .connectors
            .iter()
            .filter(|c| c.instance == inst.index)
            .flat_map(|c| c.cells.iter().copied())
            .collect();
        for &cell in &inst.footprint {
            let class = asm.cells.get(&cell);
            if class != Some(&CellClass::Blocking) && !conn_cells.contains(&cell) {
                g.fail(format!(
                    "wall piece '{}' (placement {}) cell ({},{},{}) is visual wall with no blocking and no connector",
                    inst.piece_id, inst.index, cell.0, cell.1, cell.2
                ));
            }
        }
    }
    g
}

/// T-G5 — camera: camera bounds checked against playable bounds
/// and level extent; the four extreme camera positions are
/// rendered (text frames, construction class) and read for
/// void/unbuilt space (§7).
fn gate_camera(spec: &LevelSpec, asm: &Assembled) -> GateResult {
    let mut g = GateResult::new("T-G5");
    if spec.cameras.is_empty() {
        g.note("no camera authored; gate vacuous".to_string());
        return g;
    }
    for cam in &spec.cameras {
        let floor = cam.bounds.floor;
        // Camera bounds must contain the floor's playable bounds.
        let playable_uncovered = spec
            .playable_bounds
            .iter()
            .any(|r| r.floor == floor && !cam.bounds.covers(r));
        if playable_uncovered {
            g.fail(format!(
                "camera bounds on floor {floor} do not contain the playable bounds"
            ));
        }
        // Level extent on this floor: footprint union playable.
        let mut extent: BTreeSet<Cell> =
            asm.cells.keys().filter(|c| c.0 == floor).copied().collect();
        for rect in spec.playable_bounds.iter().filter(|r| r.floor == floor) {
            extent.extend(rect.cells());
        }
        let (x0, y0, x1, y1) = cam.bounds.rect;
        let (vw, vh) = cam.viewport;
        let mut origins = BTreeSet::new();
        origins.insert((x0, y0));
        origins.insert((x1 - vw + 1, y0));
        origins.insert((x0, y1 - vh + 1));
        origins.insert((x1 - vw + 1, y1 - vh + 1));
        for (ox, oy) in origins {
            let mut voids: Vec<Cell> = Vec::new();
            let mut frame = String::new();
            for yy in oy..oy + vh {
                let mut row = String::new();
                for xx in ox..ox + vw {
                    let cell = (floor, xx, yy);
                    if !extent.contains(&cell) {
                        voids.push(cell);
                        row.push(' ');
                    } else {
                        row.push(match asm.cells.get(&cell) {
                            Some(CellClass::Blocking) => '#',
                            Some(CellClass::Walkable) => '.',
                            Some(CellClass::Solid) => '+',
                            None => ' ',
                        });
                    }
                }
                frame.push_str(&row);
                frame.push('\n');
            }
            g.note(format!(
                "camera extreme floor {floor} origin ({ox},{oy}) viewport {vw}x{vh} (construction-class frame; # blocking, . walkable, + solid, blank void):"
            ));
            for line in frame.lines() {
                g.note(format!("  |{line}|"));
            }
            if !voids.is_empty() {
                g.fail(format!(
                    "camera extreme floor {floor} origin ({ox},{oy}) shows {} void/unbuilt cells, first at ({},{},{})",
                    voids.len(),
                    voids[0].0,
                    voids[0].1,
                    voids[0].2
                ));
            }
        }
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assemble::assemble;

    const CAT: &str = r#"{"pieces":[
      {"id":"floor-2","w":2,"h":2,"role":"floor",
       "walkable":[[0,0],[1,0],[0,1],[1,1]],
       "material_anchor":"m","palette_anchor":"p"}
    ]}"#;

    fn spec_with_camera(cam_rect: (i32, i32, i32, i32)) -> LevelSpec {
        LevelSpec::load(&format!(
            r#"{{"level_id":"t","lock":{{"module":1,"character_height":2,"door_width":1,
              "palette_anchor":"p","light_anchor":"l"}},
              "placements":[{{"piece":"floor-2","at":[0,0],"room":"r"}}],
              "playable_bounds":[{{"floor":0,"rect":[0,0,1,1]}}],
              "spawns":[{{"name":"s","at":[0,0]}}],
              "exits":[{{"name":"e","at":[1,1],"target":"outside"}}],
              "cameras":[{{"floor":0,"rect":[{},{},{},{}],"viewport":[2,2]}}]}}"#,
            cam_rect.0, cam_rect.1, cam_rect.2, cam_rect.3
        ))
        .unwrap()
    }

    #[test]
    fn camera_beyond_extent_fails_tg5() {
        // Camera bounds reach past the built floor: void must show.
        let spec = spec_with_camera((-2, -2, 1, 1));
        let cat = Catalogue::load(CAT).unwrap();
        let asm = assemble(&spec, &cat).unwrap();
        let results = check_all(&spec, &asm);
        let tg5 = results.iter().find(|r| r.gate == "T-G5").unwrap();
        assert!(!tg5.pass, "expected T-G5 failure, got {:?}", tg5.evidence);
    }

    #[test]
    fn camera_within_extent_passes_tg5() {
        let spec = spec_with_camera((0, 0, 1, 1));
        let cat = Catalogue::load(CAT).unwrap();
        let asm = assemble(&spec, &cat).unwrap();
        let results = check_all(&spec, &asm);
        assert!(all_pass(&results), "{results:?}");
    }

    #[test]
    fn spawn_in_blocking_fails_tg2() {
        let cat = Catalogue::load(
            r#"{"pieces":[
              {"id":"floor-2","w":2,"h":2,"role":"floor",
               "walkable":[[0,0],[1,0],[0,1],[1,1]],
               "material_anchor":"m","palette_anchor":"p"},
              {"id":"table","w":1,"h":1,"role":"prop","blocking":[[0,0]],
               "material_anchor":"m","palette_anchor":"p"}
            ]}"#,
        )
        .unwrap();
        let spec = LevelSpec::load(
            r#"{"level_id":"t","lock":{"module":1,"character_height":2,"door_width":1,
              "palette_anchor":"p","light_anchor":"l"},
              "placements":[{"piece":"floor-2","at":[0,0]},{"piece":"table","at":[0,0]}],
              "playable_bounds":[{"floor":0,"rect":[0,0,1,1]}],
              "spawns":[{"name":"s","at":[0,0]}],
              "exits":[{"name":"e","at":[1,1],"target":"outside"}]}"#,
        )
        .unwrap();
        let asm = assemble(&spec, &cat).unwrap();
        let results = check_all(&spec, &asm);
        let tg2 = results.iter().find(|r| r.gate == "T-G2").unwrap();
        assert!(!tg2.pass);
    }
}
