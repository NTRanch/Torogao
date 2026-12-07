//! Data model for the `environment/1` factory: the lock, the piece
//! catalogue, and the level spec. Everything is grid data — a level
//! is pieces, assembled and traversable (level-construction skill
//! §1: geometry is data; the two halves are both authored).
//!
//! Coordinates are integer module cells. A cell is addressed
//! `(floor, x, y)`. Piece-local cells run `x in [0, w)`, `y in [0, h)`.

use serde::Deserialize;
use std::collections::BTreeSet;
use std::fmt;

/// A grid cell: (floor, x, y).
pub type Cell = (i32, i32, i32);

/// A named refusal. The factory never substitutes, pads, or guesses:
/// any defect is one of these, naming the offending id or cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "REFUSED: {}", self.0)
    }
}

impl std::error::Error for Refusal {}

pub fn refuse<T>(msg: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal(msg.into()))
}

/// Compass side of a piece, in piece-local orientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    North,
    East,
    South,
    West,
    Up,
    Down,
}

impl Side {
    pub fn parse(s: &str) -> Result<Side, Refusal> {
        match s {
            "N" => Ok(Side::North),
            "E" => Ok(Side::East),
            "S" => Ok(Side::South),
            "W" => Ok(Side::West),
            "Up" => Ok(Side::Up),
            "Down" => Ok(Side::Down),
            other => refuse(format!("unknown connector side '{other}'")),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Side::North => "N",
            Side::East => "E",
            Side::South => "S",
            Side::West => "W",
            Side::Up => "Up",
            Side::Down => "Down",
        }
    }

    /// Unit step across this side (planar sides only).
    pub fn step(&self) -> (i32, i32) {
        match self {
            Side::North => (0, -1),
            Side::East => (1, 0),
            Side::South => (0, 1),
            Side::West => (-1, 0),
            Side::Up | Side::Down => (0, 0),
        }
    }

    pub fn opposite(&self) -> Side {
        match self {
            Side::North => Side::South,
            Side::South => Side::North,
            Side::East => Side::West,
            Side::West => Side::East,
            Side::Up => Side::Down,
            Side::Down => Side::Up,
        }
    }

    /// Rotate clockwise by `rot` quarter turns (planar sides only;
    /// Up/Down are rotation-invariant).
    pub fn rotated(&self, rot: u8) -> Side {
        let planar = [Side::North, Side::East, Side::South, Side::West];
        if let Some(idx) = planar.iter().position(|s| s == self) {
            planar[(idx + (rot as usize % 4)) % 4]
        } else {
            *self
        }
    }

    pub fn is_portal(&self) -> bool {
        matches!(self, Side::Up | Side::Down)
    }
}

/// Rotate a piece-local cell by `rot` quarter turns clockwise inside
/// a `w` x `h` piece. Returns the rotated cell.
pub fn rotate_cell(w: i32, h: i32, rot: u8, lx: i32, ly: i32) -> (i32, i32) {
    match rot % 4 {
        0 => (lx, ly),
        1 => (h - 1 - ly, lx),
        2 => (w - 1 - lx, h - 1 - ly),
        _ => (ly, w - 1 - lx),
    }
}

/// Dimensions of a `w` x `h` piece after `rot` quarter turns.
pub fn rotated_dims(w: i32, h: i32, rot: u8) -> (i32, i32) {
    if rot % 2 == 0 { (w, h) } else { (h, w) }
}

/// The level lock: scale references and anchors, declared before any
/// piece is placed (level-construction §1.4 — lock before layout).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    /// Module unit in abstract units (cells are multiples of it).
    pub module: i32,
    pub character_height: i32,
    pub door_width: i32,
    pub palette_anchor: String,
    pub light_anchor: String,
}

/// A connector on a piece: a named opening on one side, `width` cells
/// wide starting `offset` cells along the side (piece-local, before
/// rotation). Portal connectors (side Up/Down) instead name their
/// cells directly in `cells`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorDef {
    pub name: String,
    pub side: String,
    pub offset: i32,
    pub width: i32,
    /// "door" | "opening" | "portal" — parity requires equal kinds.
    pub kind: String,
    /// True if this connector may face outside the level (an
    /// exterior door). A non-external connector facing void fails
    /// gate A-G2.
    #[serde(default)]
    pub external: bool,
    /// Portal connectors only: the piece-local cells the portal
    /// occupies. Ignored for planar connectors.
    #[serde(default)]
    pub cells: Vec<(i32, i32)>,
}

/// One catalogue piece. The piece record is complete in itself —
/// pieces are complete under overlaps (parts-assembly doctrine):
/// its walkable and blocking cells are authored in full, never
/// clipped by a neighbour.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PieceDef {
    pub id: String,
    pub w: i32,
    pub h: i32,
    /// "floor" | "wall" | "stairs" | "prop" — structural pieces may
    /// not overlap each other; props may sit on other pieces.
    pub role: String,
    /// Traversal surface cells (piece-local).
    #[serde(default)]
    pub walkable: Vec<(i32, i32)>,
    /// Collision cells (piece-local).
    #[serde(default)]
    pub blocking: Vec<(i32, i32)>,
    pub material_anchor: String,
    pub palette_anchor: String,
    #[serde(default)]
    pub connectors: Vec<ConnectorDef>,
}

impl PieceDef {
    pub fn is_structural(&self) -> bool {
        self.role != "prop"
    }

    /// All footprint cells, piece-local.
    pub fn footprint(&self) -> BTreeSet<(i32, i32)> {
        let mut set = BTreeSet::new();
        for x in 0..self.w {
            for y in 0..self.h {
                set.insert((x, y));
            }
        }
        set
    }

    /// Piece-local cells of a connector, before rotation.
    pub fn connector_cells(&self, conn: &ConnectorDef) -> Result<BTreeSet<(i32, i32)>, Refusal> {
        let side = Side::parse(&conn.side)?;
        let mut set = BTreeSet::new();
        if side.is_portal() {
            for c in &conn.cells {
                set.insert(*c);
            }
            return Ok(set);
        }
        for i in 0..conn.width {
            let along = conn.offset + i;
            let cell = match side {
                Side::North => (along, 0),
                Side::South => (along, self.h - 1),
                Side::West => (0, along),
                Side::East => (self.w - 1, along),
                Side::Up | Side::Down => unreachable!(),
            };
            set.insert(cell);
        }
        Ok(set)
    }

    /// Validate one piece at catalogue load. Fail-closed, by name.
    pub fn validate(&self) -> Result<(), Refusal> {
        if self.w <= 0 || self.h <= 0 {
            return refuse(format!(
                "piece '{}': non-positive dimensions {}x{}",
                self.id, self.w, self.h
            ));
        }
        if !["floor", "wall", "stairs", "prop"].contains(&self.role.as_str()) {
            return refuse(format!("piece '{}': unknown role '{}'", self.id, self.role));
        }
        let walk: BTreeSet<_> = self.walkable.iter().copied().collect();
        let block: BTreeSet<_> = self.blocking.iter().copied().collect();
        if walk.len() != self.walkable.len() || block.len() != self.blocking.len() {
            return refuse(format!("piece '{}': duplicate authored cells", self.id));
        }
        for c in walk.union(&block) {
            if c.0 < 0 || c.0 >= self.w || c.1 < 0 || c.1 >= self.h {
                return refuse(format!(
                    "piece '{}': authored cell ({},{}) outside {}x{} footprint",
                    self.id, c.0, c.1, self.w, self.h
                ));
            }
        }
        if let Some(both) = walk.intersection(&block).next() {
            return refuse(format!(
                "piece '{}': cell ({},{}) authored both walkable and blocking",
                self.id, both.0, both.1
            ));
        }
        for conn in &self.connectors {
            let side = Side::parse(&conn.side)?;
            if !["door", "opening", "portal"].contains(&conn.kind.as_str()) {
                return refuse(format!(
                    "piece '{}' connector '{}': unknown kind '{}'",
                    self.id, conn.name, conn.kind
                ));
            }
            if side.is_portal() {
                if conn.kind != "portal" {
                    return refuse(format!(
                        "piece '{}' connector '{}': side {} requires kind 'portal'",
                        self.id,
                        conn.name,
                        side.name()
                    ));
                }
                for c in &conn.cells {
                    if !walk.contains(c) {
                        return refuse(format!(
                            "piece '{}' connector '{}': portal cell ({},{}) is not walkable",
                            self.id, conn.name, c.0, c.1
                        ));
                    }
                }
            } else {
                if conn.kind == "portal" {
                    return refuse(format!(
                        "piece '{}' connector '{}': kind 'portal' requires side Up/Down",
                        self.id, conn.name
                    ));
                }
                let span = match side {
                    Side::North | Side::South => self.w,
                    _ => self.h,
                };
                if conn.offset < 0 || conn.width <= 0 || conn.offset + conn.width > span {
                    return refuse(format!(
                        "piece '{}' connector '{}': span offset {} width {} exceeds side length {}",
                        self.id, conn.name, conn.offset, conn.width, span
                    ));
                }
                // A planar connector's cells must be passable: a door
                // you cannot walk through is a drawing, not a door.
                for c in self.connector_cells(conn)? {
                    if block.contains(&c) {
                        return refuse(format!(
                            "piece '{}' connector '{}': cell ({},{}) is blocking",
                            self.id, conn.name, c.0, c.1
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// The catalogue: every piece a level may place, by id.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub pieces: Vec<PieceDef>,
}

impl Catalogue {
    pub fn load(json: &str) -> Result<Catalogue, Refusal> {
        let cat: Catalogue = serde_json::from_str(json)
            .map_err(|e| Refusal(format!("catalogue does not parse: {e}")))?;
        let mut seen = BTreeSet::new();
        for piece in &cat.pieces {
            if !seen.insert(piece.id.clone()) {
                return refuse(format!("catalogue: duplicate piece id '{}'", piece.id));
            }
            piece.validate()?;
        }
        Ok(cat)
    }

    pub fn get(&self, id: &str) -> Option<&PieceDef> {
        self.pieces.iter().find(|p| p.id == id)
    }
}

/// One placement of a catalogue piece in a level.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub piece: String,
    /// Global origin of the piece's rotated (0,0) cell.
    pub at: (i32, i32),
    #[serde(default)]
    pub floor: i32,
    /// Quarter turns clockwise.
    #[serde(default)]
    pub rot: u8,
    /// Named room this placement belongs to, if any. The traversal
    /// walk must visit every named room.
    #[serde(default)]
    pub room: Option<String>,
}

/// An inclusive rectangle on one floor: [x0, y0, x1, y1].
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FloorRect {
    pub floor: i32,
    pub rect: (i32, i32, i32, i32),
}

impl FloorRect {
    pub fn contains(&self, cell: Cell) -> bool {
        cell.0 == self.floor
            && cell.1 >= self.rect.0
            && cell.1 <= self.rect.2
            && cell.2 >= self.rect.1
            && cell.2 <= self.rect.3
    }

    pub fn cells(&self) -> impl Iterator<Item = Cell> + '_ {
        let (x0, y0, x1, y1) = self.rect;
        let floor = self.floor;
        (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (floor, x, y)))
    }

    /// True if `other` (same floor) is fully inside this rect.
    pub fn covers(&self, other: &FloorRect) -> bool {
        self.floor == other.floor
            && other.rect.0 >= self.rect.0
            && other.rect.1 >= self.rect.1
            && other.rect.2 <= self.rect.2
            && other.rect.3 <= self.rect.3
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spawn {
    pub name: String,
    pub at: (i32, i32),
    #[serde(default)]
    pub floor: i32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exit {
    pub name: String,
    pub at: (i32, i32),
    #[serde(default)]
    pub floor: i32,
    /// What this exit leads to ("outside", or another level id).
    pub target: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interactive {
    pub id: String,
    pub at: (i32, i32),
    #[serde(default)]
    pub floor: i32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraSpec {
    #[serde(flatten)]
    pub bounds: FloorRect,
    /// Viewport size in cells: [w, h]. Bounded — see check.rs.
    pub viewport: (i32, i32),
}

/// The level spec: lock + placements + the authored traversal half.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelSpec {
    pub level_id: String,
    pub lock: Lock,
    pub placements: Vec<Placement>,
    pub playable_bounds: Vec<FloorRect>,
    #[serde(default)]
    pub spawns: Vec<Spawn>,
    #[serde(default)]
    pub exits: Vec<Exit>,
    #[serde(default)]
    pub interactives: Vec<Interactive>,
    #[serde(default)]
    pub cameras: Vec<CameraSpec>,
}

impl LevelSpec {
    pub fn load(json: &str) -> Result<LevelSpec, Refusal> {
        let spec: LevelSpec = serde_json::from_str(json)
            .map_err(|e| Refusal(format!("level spec does not parse: {e}")))?;
        if spec.lock.module <= 0 || spec.lock.character_height <= 0 || spec.lock.door_width <= 0 {
            return refuse(format!(
                "level '{}': lock scale references must be positive",
                spec.level_id
            ));
        }
        if spec.spawns.is_empty() {
            return refuse(format!("level '{}': no spawn authored", spec.level_id));
        }
        if spec.exits.is_empty() {
            return refuse(format!("level '{}': no exit authored", spec.level_id));
        }
        for cam in &spec.cameras {
            if cam.viewport.0 <= 0
                || cam.viewport.1 <= 0
                || cam.viewport.0 > 64
                || cam.viewport.1 > 64
            {
                return refuse(format!(
                    "level '{}': camera viewport {:?} outside 1..=64 cells",
                    spec.level_id, cam.viewport
                ));
            }
        }
        Ok(spec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate_cell_quarter_turns() {
        // 4x3 piece, cell (0,0): CW turns walk the corners.
        assert_eq!(rotate_cell(4, 3, 0, 0, 0), (0, 0));
        assert_eq!(rotate_cell(4, 3, 1, 0, 0), (2, 0));
        assert_eq!(rotate_cell(4, 3, 2, 0, 0), (3, 2));
        assert_eq!(rotate_cell(4, 3, 3, 0, 0), (0, 3));
        assert_eq!(rotated_dims(4, 3, 1), (3, 4));
        assert_eq!(rotated_dims(4, 3, 2), (4, 3));
    }

    #[test]
    fn side_rotation_cycles() {
        assert_eq!(Side::North.rotated(1), Side::East);
        assert_eq!(Side::East.rotated(1), Side::South);
        assert_eq!(Side::North.rotated(4), Side::North);
        assert_eq!(Side::Up.rotated(2), Side::Up);
    }

    #[test]
    fn piece_validation_refuses_contradiction() {
        let json = r#"{"pieces":[{"id":"bad","w":2,"h":2,"role":"floor",
            "walkable":[[0,0]],"blocking":[[0,0]],
            "material_anchor":"m","palette_anchor":"p"}]}"#;
        let err = Catalogue::load(json).unwrap_err();
        assert!(err.0.contains("both walkable and blocking"), "{err}");
    }

    #[test]
    fn piece_validation_refuses_blocked_door() {
        let json = r#"{"pieces":[{"id":"w","w":3,"h":1,"role":"wall",
            "blocking":[[0,0],[1,0],[2,0]],
            "material_anchor":"m","palette_anchor":"p",
            "connectors":[{"name":"d","side":"S","offset":1,"width":1,"kind":"door"}]}]}"#;
        let err = Catalogue::load(json).unwrap_err();
        assert!(err.0.contains("is blocking"), "{err}");
    }

    #[test]
    fn catalogue_refuses_duplicate_ids() {
        let one =
            r#"{"id":"a","w":1,"h":1,"role":"floor","material_anchor":"m","palette_anchor":"p"}"#;
        let json = format!("{{\"pieces\":[{one},{one}]}}");
        assert!(Catalogue::load(&json).is_err());
    }
}
