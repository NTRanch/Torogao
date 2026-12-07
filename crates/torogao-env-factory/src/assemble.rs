//! Assembly: place catalogue pieces per the level spec onto the
//! grid. Deterministic — placements are processed in spec order,
//! every map is a BTreeMap, and the same spec always produces the
//! same assembled level and the same record bytes.
//!
//! Assembly itself refuses (fail-closed, by name) on: a placement
//! whose piece id does not resolve in the catalogue (the
//! level-record founding rule), and a structural overlap — two
//! structural pieces claiming one cell with different traversal
//! classes. Connector parity is NOT decided here; it is gate A-G2
//! in the checker, so a mismatched level assembles and then fails
//! its named gate with full evidence.

use crate::model::*;
use std::collections::{BTreeMap, BTreeSet};

/// Final traversal class of an assembled cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CellClass {
    /// Footprint only: neither walkable nor blocking (e.g. the
    /// solid part of a thick piece with no authored surface).
    Solid,
    Walkable,
    Blocking,
}

impl CellClass {
    pub fn name(&self) -> &'static str {
        match self {
            CellClass::Solid => "solid",
            CellClass::Walkable => "walkable",
            CellClass::Blocking => "blocking",
        }
    }
}

/// One placed piece instance in the assembled level.
#[derive(Debug, Clone)]
pub struct Instance {
    pub index: usize,
    pub piece_id: String,
    pub role: String,
    pub floor: i32,
    pub origin: (i32, i32),
    pub rot: u8,
    pub room: Option<String>,
    /// Global footprint cells.
    pub footprint: BTreeSet<Cell>,
    /// Global cells this piece authors walkable (before class
    /// resolution against other pieces).
    pub walkable: BTreeSet<Cell>,
    /// Global cells this piece authors blocking.
    pub blocking: BTreeSet<Cell>,
}

/// A connector after placement: global cells + facing side.
#[derive(Debug, Clone)]
pub struct ConnInstance {
    pub instance: usize,
    pub piece_id: String,
    pub name: String,
    pub kind: String,
    pub side: Side,
    pub external: bool,
    pub floor: i32,
    pub cells: BTreeSet<Cell>,
}

impl ConnInstance {
    /// Cells directly across the facing side (planar only).
    pub fn facing_cells(&self) -> BTreeSet<Cell> {
        let (dx, dy) = self.side.step();
        self.cells
            .iter()
            .map(|&(f, x, y)| (f, x + dx, y + dy))
            .collect()
    }
}

/// The assembled level: resolved grid + instances + connectors.
#[derive(Debug, Clone)]
pub struct Assembled {
    pub level_id: String,
    /// Final class per footprint cell.
    pub cells: BTreeMap<Cell, CellClass>,
    /// Which instances cover each cell (sorted by instance index).
    pub occupants: BTreeMap<Cell, Vec<usize>>,
    pub instances: Vec<Instance>,
    pub connectors: Vec<ConnInstance>,
    /// Named room -> the room's walkable cells (final class).
    pub rooms: BTreeMap<String, BTreeSet<Cell>>,
    /// Portal links: cell -> cell across floors.
    pub portal_links: BTreeMap<Cell, Cell>,
}

fn transform(piece: &PieceDef, placement: &Placement, local: (i32, i32)) -> Cell {
    let (rx, ry) = rotate_cell(piece.w, piece.h, placement.rot, local.0, local.1);
    (placement.floor, placement.at.0 + rx, placement.at.1 + ry)
}

pub fn assemble(spec: &LevelSpec, catalogue: &Catalogue) -> Result<Assembled, Refusal> {
    let mut instances: Vec<Instance> = Vec::new();
    let mut connectors: Vec<ConnInstance> = Vec::new();
    // Per-cell authored claims: (walkable claimants, blocking claimants)
    let mut claims: BTreeMap<Cell, (BTreeSet<usize>, BTreeSet<usize>)> = BTreeMap::new();
    let mut occupants: BTreeMap<Cell, Vec<usize>> = BTreeMap::new();
    // Structural occupancy for the overlap rule.
    let mut structural: BTreeMap<Cell, (usize, bool, bool)> = BTreeMap::new();

    for (index, placement) in spec.placements.iter().enumerate() {
        let piece = catalogue.get(&placement.piece).ok_or_else(|| {
            Refusal(format!(
                "level '{}': placement {} names piece '{}', which the catalogue does not carry",
                spec.level_id, index, placement.piece
            ))
        })?;
        let mut footprint = BTreeSet::new();
        let mut walkable = BTreeSet::new();
        let mut blocking = BTreeSet::new();
        for local in piece.footprint() {
            footprint.insert(transform(piece, placement, local));
        }
        for local in &piece.walkable {
            walkable.insert(transform(piece, placement, *local));
        }
        for local in &piece.blocking {
            blocking.insert(transform(piece, placement, *local));
        }

        if piece.is_structural() {
            for &cell in &footprint {
                let class = (walkable.contains(&cell), blocking.contains(&cell));
                if let Some(&(other_idx, ow, ob)) = structural.get(&cell) {
                    if (ow, ob) != class {
                        return refuse(format!(
                            "level '{}': structural overlap at cell ({},{},{}) between placements {} ('{}') and {} ('{}') with different traversal classes",
                            spec.level_id,
                            cell.0,
                            cell.1,
                            cell.2,
                            other_idx,
                            spec.placements[other_idx].piece,
                            index,
                            placement.piece
                        ));
                    }
                } else {
                    structural.insert(cell, (index, class.0, class.1));
                }
            }
        }

        for &cell in &footprint {
            occupants.entry(cell).or_default().push(index);
            let entry = claims.entry(cell).or_default();
            if walkable.contains(&cell) {
                entry.0.insert(index);
            }
            if blocking.contains(&cell) {
                entry.1.insert(index);
            }
        }

        for conn in &piece.connectors {
            let side = Side::parse(&conn.side)?.rotated(placement.rot);
            let cells = piece
                .connector_cells(conn)?
                .iter()
                .map(|&local| transform(piece, placement, local))
                .collect();
            connectors.push(ConnInstance {
                instance: index,
                piece_id: piece.id.clone(),
                name: conn.name.clone(),
                kind: conn.kind.clone(),
                side,
                external: conn.external,
                floor: placement.floor,
                cells,
            });
        }

        instances.push(Instance {
            index,
            piece_id: piece.id.clone(),
            role: piece.role.clone(),
            floor: placement.floor,
            origin: placement.at,
            rot: placement.rot % 4,
            room: placement.room.clone(),
            footprint,
            walkable,
            blocking,
        });
    }

    // Resolve final classes: blocking wins over walkable (a prop on
    // a floor makes that cell blocking; the floor's own record stays
    // complete underneath).
    let mut cells: BTreeMap<Cell, CellClass> = BTreeMap::new();
    for (cell, (walkers, blockers)) in &claims {
        let class = if !blockers.is_empty() {
            CellClass::Blocking
        } else if !walkers.is_empty() {
            CellClass::Walkable
        } else {
            CellClass::Solid
        };
        cells.insert(*cell, class);
    }
    // Footprint cells with no authored class at all are Solid.
    for inst in &instances {
        for &cell in &inst.footprint {
            cells.entry(cell).or_insert(CellClass::Solid);
        }
    }

    // Rooms: final-walkable cells per named room.
    let mut rooms: BTreeMap<String, BTreeSet<Cell>> = BTreeMap::new();
    for inst in &instances {
        if let Some(room) = &inst.room {
            let entry = rooms.entry(room.clone()).or_default();
            for &cell in &inst.walkable {
                if cells.get(&cell) == Some(&CellClass::Walkable) {
                    entry.insert(cell);
                }
            }
        }
    }

    // Portal links are resolved by the checker (gate A-G2); here we
    // only record candidate pairs by geometry: an Up connector cell
    // links to the cell one floor above if that cell belongs to a
    // Down connector. The checker verifies the pairing is exact.
    let mut down_cells: BTreeSet<Cell> = BTreeSet::new();
    for conn in &connectors {
        if conn.side == Side::Down {
            down_cells.extend(conn.cells.iter().copied());
        }
    }
    let mut portal_links = BTreeMap::new();
    for conn in &connectors {
        if conn.side == Side::Up {
            for &(f, x, y) in &conn.cells {
                let above = (f + 1, x, y);
                if down_cells.contains(&above) {
                    portal_links.insert((f, x, y), above);
                    portal_links.insert(above, (f, x, y));
                }
            }
        }
    }

    Ok(Assembled {
        level_id: spec.level_id.clone(),
        cells,
        occupants,
        instances,
        connectors,
        rooms,
        portal_links,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue() -> Catalogue {
        Catalogue::load(
            r#"{"pieces":[
              {"id":"floor-2","w":2,"h":2,"role":"floor",
               "walkable":[[0,0],[1,0],[0,1],[1,1]],
               "material_anchor":"m","palette_anchor":"p"},
              {"id":"wall-2","w":2,"h":1,"role":"wall",
               "blocking":[[0,0],[1,0]],
               "material_anchor":"m","palette_anchor":"p"}
            ]}"#,
        )
        .unwrap()
    }

    fn spec(placements: &str) -> LevelSpec {
        LevelSpec::load(&format!(
            r#"{{"level_id":"t","lock":{{"module":1,"character_height":2,"door_width":1,
              "palette_anchor":"p","light_anchor":"l"}},
              "placements":{placements},
              "playable_bounds":[{{"floor":0,"rect":[-2,-2,4,4]}}],
              "spawns":[{{"name":"s","at":[0,0]}}],
              "exits":[{{"name":"e","at":[1,1],"target":"outside"}}]}}"#
        ))
        .unwrap()
    }

    #[test]
    fn unresolved_piece_refused_by_name() {
        let s = spec(r#"[{"piece":"nope","at":[0,0]}]"#);
        let err = assemble(&s, &catalogue()).unwrap_err();
        assert!(err.0.contains("'nope'"), "{err}");
    }

    #[test]
    fn structural_overlap_conflict_refused() {
        // Floor (walkable) and wall (blocking) on the same cell.
        let s = spec(r#"[{"piece":"floor-2","at":[0,0]},{"piece":"wall-2","at":[0,0]}]"#);
        let err = assemble(&s, &catalogue()).unwrap_err();
        assert!(err.0.contains("structural overlap"), "{err}");
    }

    #[test]
    fn prop_overlap_resolves_blocking() {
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
        let s = spec(r#"[{"piece":"floor-2","at":[0,0]},{"piece":"table","at":[1,0]}]"#);
        let a = assemble(&s, &cat).unwrap();
        assert_eq!(a.cells[&(0, 1, 0)], CellClass::Blocking);
        assert_eq!(a.cells[&(0, 0, 0)], CellClass::Walkable);
    }
}
