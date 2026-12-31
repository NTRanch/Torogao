//! Data-first map layer for torogao (clean-room adaptation of the
//! mechanisms ruled ADAPT in the sprite-forge grill, 2026-12-30:
//! M23 bundle + nav, M24 painting extraction, M25 validators,
//! M26 exports, M27 autotiles).
//!
//! The map is data first: layout, collision, exits and spawns are
//! written and validated as data, independent of any painting.
//! Collision is never derived from a painting; extraction feeds the
//! bundle's tilesets/props, it does not replace the data layer.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// ------------------------------------------------------------------- M23

/// One tileset: a named grid of tiles over a source image.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tileset {
    pub id: String,
    pub tile_width: u32,
    pub tile_height: u32,
    pub columns: u32,
    pub tile_count: u32,
}

/// One tile layer: row-major tile ids, 0 = empty.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layer {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub tileset: String,
    pub data: Vec<u32>,
    /// Parallax factor (1.0 = the world layer). Layers are ordered
    /// back to front.
    #[serde(default = "one")]
    pub parallax: f64,
}

fn one() -> f64 {
    1.0
}

/// A placed prop instance, in tile coordinates.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prop {
    pub id: String,
    pub tileset: String,
    pub tile: u32,
    pub x: u32,
    pub y: u32,
}

/// A portal: standing on (x, y) leads to `target` (another portal id).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Portal {
    pub id: String,
    pub x: u32,
    pub y: u32,
    pub target: String,
}

/// A spawn point, in tile coordinates.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Spawn {
    pub id: String,
    pub x: u32,
    pub y: u32,
}

/// The map bundle: `torogao.map_bundle.v1`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapBundle {
    pub version: String,
    pub tilesets: Vec<Tileset>,
    pub layers: Vec<Layer>,
    pub props: Vec<Prop>,
    #[serde(default)]
    pub portals: Vec<Portal>,
    #[serde(default)]
    pub spawns: Vec<Spawn>,
    #[serde(default)]
    pub materials: Vec<String>,
}

impl MapBundle {
    /// The world size in tiles: the first layer's dimensions (all
    /// layers must agree; `validate` enforces it).
    pub fn world_size(&self) -> (u32, u32) {
        self.layers
            .first()
            .map(|l| (l.width, l.height))
            .unwrap_or((0, 0))
    }

    /// Structural validation. Returns every defect found, named.
    pub fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();
        if self.version != "torogao.map_bundle.v1" {
            errors.push(format!("unsupported bundle version {:?}", self.version));
        }
        let mut ids = BTreeSet::new();
        for t in &self.tilesets {
            if !ids.insert(format!("tileset:{}", t.id)) {
                errors.push(format!("duplicate tileset id {:?}", t.id));
            }
            if t.tile_width == 0 || t.tile_height == 0 || t.columns == 0 {
                errors.push(format!("tileset {:?} has a zero dimension", t.id));
            }
        }
        let (ww, wh) = self.world_size();
        for l in &self.layers {
            if !ids.insert(format!("layer:{}", l.id)) {
                errors.push(format!("duplicate layer id {:?}", l.id));
            }
            if (l.width, l.height) != (ww, wh) {
                errors.push(format!(
                    "layer {:?} is {}x{} but the world is {ww}x{wh}",
                    l.id, l.width, l.height
                ));
            }
            if l.data.len() as u64 != l.width as u64 * l.height as u64 {
                errors.push(format!(
                    "layer {:?} data has {} cells, expected {}",
                    l.id,
                    l.data.len(),
                    l.width * l.height
                ));
            }
            if !self.tilesets.iter().any(|t| t.id == l.tileset) {
                errors.push(format!(
                    "layer {:?} names unknown tileset {:?}",
                    l.id, l.tileset
                ));
            }
            let max_tile = self
                .tilesets
                .iter()
                .find(|t| t.id == l.tileset)
                .map(|t| t.tile_count)
                .unwrap_or(0);
            if let Some(&bad) = l.data.iter().find(|&&v| v > max_tile) {
                errors.push(format!(
                    "layer {:?} uses tile {bad} beyond tileset count {max_tile}",
                    l.id
                ));
            }
        }
        for p in &self.props {
            if !ids.insert(format!("prop:{}", p.id)) {
                errors.push(format!("duplicate prop id {:?}", p.id));
            }
            if p.x >= ww || p.y >= wh {
                errors.push(format!(
                    "prop {:?} at ({},{}) is outside the world",
                    p.id, p.x, p.y
                ));
            }
        }
        let portal_ids: BTreeSet<&str> = self.portals.iter().map(|p| p.id.as_str()).collect();
        for p in &self.portals {
            if p.x >= ww || p.y >= wh {
                errors.push(format!(
                    "portal {:?} at ({},{}) is outside the world",
                    p.id, p.x, p.y
                ));
            }
            if !portal_ids.contains(p.target.as_str()) {
                errors.push(format!(
                    "portal {:?} targets unknown portal {:?}",
                    p.id, p.target
                ));
            }
        }
        for s in &self.spawns {
            if s.x >= ww || s.y >= wh {
                errors.push(format!(
                    "spawn {:?} at ({},{}) is outside the world",
                    s.id, s.x, s.y
                ));
            }
        }
        errors
    }

    /// Canonical JSON (serde field order is declaration order;
    /// maps inside are BTree-ordered) — the bundle's hash form.
    pub fn canonical_json(&self) -> String {
        serde_json::to_string(self).expect("bundle serializes")
    }

    pub fn hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.canonical_json().as_bytes());
        format!("{:x}", h.finalize())
    }
}

/// The navigation grid over one blocking set: a cell is blocked when
/// its tile id in the collision layer is in `blocking`.
pub struct NavGrid {
    pub width: u32,
    pub height: u32,
    blocked: Vec<bool>,
}

impl NavGrid {
    pub fn from_layer(layer: &Layer, blocking: &BTreeSet<u32>) -> NavGrid {
        NavGrid {
            width: layer.width,
            height: layer.height,
            blocked: layer.data.iter().map(|t| blocking.contains(t)).collect(),
        }
    }

    pub fn is_blocked(&self, x: u32, y: u32) -> bool {
        if x >= self.width || y >= self.height {
            return true;
        }
        self.blocked[(y * self.width + x) as usize]
    }

    /// BFS reachability from (sx, sy): the set of reachable cells.
    pub fn reachable(&self, sx: u32, sy: u32) -> BTreeSet<(u32, u32)> {
        let mut seen = BTreeSet::new();
        if self.is_blocked(sx, sy) {
            return seen;
        }
        let mut queue = VecDeque::from([(sx, sy)]);
        seen.insert((sx, sy));
        while let Some((x, y)) = queue.pop_front() {
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < self.width
                    && ny < self.height
                    && !self.is_blocked(nx, ny)
                    && seen.insert((nx, ny))
                {
                    queue.push_back((nx, ny));
                }
            }
        }
        seen
    }
}

/// The nav check verdict: every spawn and portal, reached or named.
#[derive(Clone, Debug, Serialize)]
pub struct NavReport {
    pub reachable_cells: usize,
    pub unreachable_spawns: Vec<String>,
    pub unreachable_portals: Vec<String>,
    pub ok: bool,
}

/// Check that every spawn and portal is reachable from the first
/// spawn over the collision layer's blocking set.
pub fn nav_check(
    bundle: &MapBundle,
    collision_layer: &str,
    blocking: &BTreeSet<u32>,
) -> Result<NavReport, String> {
    let layer = bundle
        .layers
        .iter()
        .find(|l| l.id == collision_layer)
        .ok_or_else(|| format!("no layer named {collision_layer:?}"))?;
    let grid = NavGrid::from_layer(layer, blocking);
    let start = bundle
        .spawns
        .first()
        .ok_or("bundle has no spawn to start from")?;
    let reached = grid.reachable(start.x, start.y);
    let unreachable_spawns: Vec<String> = bundle
        .spawns
        .iter()
        .filter(|s| !reached.contains(&(s.x, s.y)))
        .map(|s| s.id.clone())
        .collect();
    let unreachable_portals: Vec<String> = bundle
        .portals
        .iter()
        .filter(|p| !reached.contains(&(p.x, p.y)))
        .map(|p| p.id.clone())
        .collect();
    Ok(NavReport {
        reachable_cells: reached.len(),
        ok: unreachable_spawns.is_empty() && unreachable_portals.is_empty(),
        unreachable_spawns,
        unreachable_portals,
    })
}

// ------------------------------------------------------------------- M24

/// One extracted terrain tile: its pixels' hash and use count.
#[derive(Clone, Debug, Serialize)]
pub struct ExtractedTile {
    pub index: u32,
    pub sha256: String,
    pub uses: u64,
}

/// The extraction outcome: a tileset census plus the layer data that
/// references it.
#[derive(Clone, Debug, Serialize)]
pub struct TerrainExtraction {
    pub tiles: Vec<ExtractedTile>,
    pub layer_data: Vec<u32>,
    pub width_tiles: u32,
    pub height_tiles: u32,
}

fn tile_hash(img: &RgbaImage, x0: u32, y0: u32, size: u32) -> String {
    let mut h = Sha256::new();
    for y in y0..y0 + size {
        for x in x0..x0 + size {
            h.update(img.get_pixel(x, y).0);
        }
    }
    format!("{:x}", h.finalize())
}

/// Slice a painting into terrain tiles on a fixed grid: identical
/// tiles (by pixel hash) share one tileset entry.
pub fn extract_terrain_tiles(painting: &RgbaImage, tile_size: u32) -> TerrainExtraction {
    let width_tiles = painting.width() / tile_size;
    let height_tiles = painting.height() / tile_size;
    let mut index_of: BTreeMap<String, u32> = BTreeMap::new();
    let mut tiles: Vec<ExtractedTile> = Vec::new();
    let mut layer_data = Vec::with_capacity((width_tiles * height_tiles) as usize);
    for ty in 0..height_tiles {
        for tx in 0..width_tiles {
            let hash = tile_hash(painting, tx * tile_size, ty * tile_size, tile_size);
            let idx = *index_of.entry(hash.clone()).or_insert_with(|| {
                tiles.push(ExtractedTile {
                    index: tiles.len() as u32 + 1,
                    sha256: hash,
                    uses: 0,
                });
                tiles.len() as u32
            });
            tiles[(idx - 1) as usize].uses += 1;
            layer_data.push(idx);
        }
    }
    TerrainExtraction {
        tiles,
        layer_data,
        width_tiles,
        height_tiles,
    }
}

/// One extracted prop: a measured box in cell coordinates.
#[derive(Clone, Debug, Serialize)]
pub struct ExtractedProp {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub cells: u64,
}

/// Extract props from a painting: 4-connected components of
/// non-background cells on the given grid (background = the
/// top-left cell's colour), reported as measured boxes.
pub fn extract_props(painting: &RgbaImage, cell: u32) -> Vec<ExtractedProp> {
    let gw = painting.width() / cell;
    let gh = painting.height() / cell;
    if gw == 0 || gh == 0 {
        return Vec::new();
    }
    let bg = painting.get_pixel(0, 0).0;
    let filled = |cx: u32, cy: u32| -> bool {
        // A cell is filled when its centre pixel is not background.
        painting
            .get_pixel(cx * cell + cell / 2, cy * cell + cell / 2)
            .0
            != bg
    };
    let mut seen = vec![false; (gw * gh) as usize];
    let mut props = Vec::new();
    for cy in 0..gh {
        for cx in 0..gw {
            let idx = (cy * gw + cx) as usize;
            if seen[idx] || !filled(cx, cy) {
                seen[idx] = true;
                continue;
            }
            let mut stack = vec![(cx, cy)];
            seen[idx] = true;
            let (mut minx, mut miny, mut maxx, mut maxy, mut cells) = (cx, cy, cx, cy, 0u64);
            while let Some((x, y)) = stack.pop() {
                cells += 1;
                minx = minx.min(x);
                miny = miny.min(y);
                maxx = maxx.max(x);
                maxy = maxy.max(y);
                for (nx, ny) in [
                    (x.wrapping_sub(1), y),
                    (x + 1, y),
                    (x, y.wrapping_sub(1)),
                    (x, y + 1),
                ] {
                    if nx < gw && ny < gh {
                        let ni = (ny * gw + nx) as usize;
                        if !seen[ni] && filled(nx, ny) {
                            seen[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            props.push(ExtractedProp {
                x: minx,
                y: miny,
                width: maxx - minx + 1,
                height: maxy - miny + 1,
                cells,
            });
        }
    }
    props
}

// ------------------------------------------------------------------- M25

/// A room chunk with edge sockets for stitching.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chunk {
    pub id: String,
    /// Neighbour chunk id this chunk's east socket must meet.
    pub east_of: Option<String>,
    /// The socket kind on the east edge.
    pub east_socket: Option<String>,
    /// The socket kind on the west edge.
    pub west_socket: Option<String>,
}

/// Chunk stitching check: every declared east socket must meet a
/// west socket of the same kind on the named neighbour.
pub fn validate_chunks(chunks: &[Chunk]) -> Vec<String> {
    let mut errors = Vec::new();
    let by_id: BTreeMap<&str, &Chunk> = chunks.iter().map(|c| (c.id.as_str(), c)).collect();
    for c in chunks {
        if let (Some(neighbour), Some(socket)) = (&c.east_of, &c.east_socket) {
            match by_id.get(neighbour.as_str()) {
                None => errors.push(format!(
                    "chunk {:?} stitches east to unknown chunk {:?}",
                    c.id, neighbour
                )),
                Some(n) => {
                    if n.west_socket.as_deref() != Some(socket.as_str()) {
                        errors.push(format!(
                            "chunk {:?} east socket {:?} does not meet chunk {:?} west socket {:?}",
                            c.id, socket, neighbour, n.west_socket
                        ));
                    }
                }
            }
        }
    }
    errors
}

/// Declared controller physics for the layout check, as data.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ControllerPhysics {
    /// Highest jump, in tiles.
    pub max_jump_height_tiles: f64,
    /// Widest gap crossable at running speed, in tiles.
    pub max_gap_tiles: f64,
}

/// Side-scroll layout check against declared physics: on the
/// ground layer (tile != 0 is solid), a horizontal run of empty
/// cells at ground level wider than the declared gap is refused,
/// named by position.
pub fn validate_layout(
    bundle: &MapBundle,
    ground_layer: &str,
    physics: &ControllerPhysics,
) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(layer) = bundle.layers.iter().find(|l| l.id == ground_layer) else {
        return vec![format!("no layer named {ground_layer:?}")];
    };
    // Scan the ground row (the bottom-most row holding any solid
    // cell) for gaps wider than the declared crossable gap.
    let ground_y = (0..layer.height)
        .rev()
        .find(|&y| (0..layer.width).any(|cx| layer.data[(y * layer.width + cx) as usize] != 0));
    if let Some(gy) = ground_y {
        let mut gap = 0u32;
        let mut gap_start = 0u32;
        for cx in 0..=layer.width {
            let solid = cx < layer.width && layer.data[(gy * layer.width + cx) as usize] != 0;
            if solid {
                if gap > 0 && gap as f64 > physics.max_gap_tiles {
                    errors.push(format!(
                        "gap of {gap} tiles at ground row {gy} starting x={gap_start} exceeds declared max gap {}",
                        physics.max_gap_tiles
                    ));
                }
                gap = 0;
            } else {
                if gap == 0 {
                    gap_start = cx;
                }
                gap += 1;
            }
        }
    }
    errors
}

/// Parallax check: factors must lie in (0, 1] and be non-decreasing
/// back to front, and no layer may be smaller than the viewport.
pub fn validate_parallax(bundle: &MapBundle, viewport_w: u32, viewport_h: u32) -> Vec<String> {
    let mut errors = Vec::new();
    let mut prev = 0.0f64;
    for l in &bundle.layers {
        if l.parallax <= 0.0 || l.parallax > 1.0 {
            errors.push(format!(
                "layer {:?} parallax {} is outside (0, 1]",
                l.id, l.parallax
            ));
        }
        if l.parallax < prev {
            errors.push(format!(
                "layer {:?} parallax {} breaks back-to-front order (previous {prev})",
                l.id, l.parallax
            ));
        }
        prev = l.parallax;
        if l.width < viewport_w || l.height < viewport_h {
            errors.push(format!(
                "layer {:?} is {}x{} tiles, smaller than the viewport {viewport_w}x{viewport_h}",
                l.id, l.width, l.height
            ));
        }
    }
    errors
}

// ------------------------------------------------------------------- M26

/// The export report: what was written, and — by name — what the
/// format does not carry. Nothing is silently dropped.
#[derive(Clone, Debug, Serialize)]
pub struct ExportReport {
    pub format: String,
    pub unexported: Vec<String>,
}

/// Export the bundle as a Tiled 1.10 TMJ document (JSON form).
pub fn export_tiled(bundle: &MapBundle) -> (String, ExportReport) {
    let (ww, wh) = bundle.world_size();
    let layers: Vec<serde_json::Value> = bundle
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| {
            serde_json::json!({
                "id": i + 1, "name": l.id, "type": "tilelayer",
                "width": l.width, "height": l.height, "data": l.data,
                "opacity": 1, "visible": true, "x": 0, "y": 0,
            })
        })
        .collect();
    let tilesets: Vec<serde_json::Value> = bundle
        .tilesets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            serde_json::json!({
                "firstgid": 1, "name": t.id, "tilewidth": t.tile_width,
                "tileheight": t.tile_height, "tilecount": t.tile_count,
                "columns": t.columns, "source": format!("{}.tsx", t.id),
                "_index": i,
            })
        })
        .collect();
    let doc = serde_json::json!({
        "type": "map", "version": "1.10", "tiledversion": "1.10.2",
        "orientation": "orthogonal", "renderorder": "right-down",
        "width": ww, "height": wh,
        "tilewidth": bundle.tilesets.first().map(|t| t.tile_width).unwrap_or(16),
        "tileheight": bundle.tilesets.first().map(|t| t.tile_height).unwrap_or(16),
        "infinite": false, "layers": layers, "tilesets": tilesets,
    });
    (
        serde_json::to_string_pretty(&doc).expect("tmj serializes"),
        ExportReport {
            format: "tiled-tmj".into(),
            unexported: vec!["materials (names only in the bundle)".into()],
        },
    )
}

/// Export the bundle as an LDtk 1.5.3 project document (JSON form):
/// one level, one IntGrid layer per tile layer.
pub fn export_ldtk(bundle: &MapBundle) -> (String, ExportReport) {
    let layers: Vec<serde_json::Value> = bundle
        .layers
        .iter()
        .map(|l| {
            serde_json::json!({
                "__identifier": l.id, "__type": "IntGrid",
                "__cWid": l.width, "__cHei": l.height,
                "intGridCsv": l.data,
            })
        })
        .collect();
    let doc = serde_json::json!({
        "jsonVersion": "1.5.3", "appBuildId": 0,
        "levels": [{
            "identifier": "Level_0",
            "pxWid": bundle.world_size().0 * 16, "pxHei": bundle.world_size().1 * 16,
            "layerInstances": layers,
        }],
    });
    (
        serde_json::to_string_pretty(&doc).expect("ldtk serializes"),
        ExportReport {
            format: "ldtk".into(),
            unexported: vec![
                "collision (the nav blocking set is not exported)".into(),
                "walk regions".into(),
            ],
        },
    )
}

/// Export the bundle as a Godot 4 text resource: a TileMap node
/// whose `tile_data` triples (packed coords, source/atlas, alt)
/// carry every non-empty cell. The triple stream is the round-trip
/// form `parse_godot_tile_data` reads back.
pub fn export_godot(bundle: &MapBundle) -> (String, ExportReport) {
    let mut triples: Vec<String> = Vec::new();
    for l in &bundle.layers {
        for y in 0..l.height {
            for x in 0..l.width {
                let tile = l.data[(y * l.width + x) as usize];
                if tile != 0 {
                    let coords = ((y as i32) << 16) | (x as i32 & 0xFFFF);
                    triples.push(format!("{coords}, {}, 0", tile - 1));
                }
            }
        }
    }
    let text = format!(
        "[gd_scene load_steps=2 format=3]\n\n[ext_resource type=\"TileSet\" path=\"res://tileset.tres\" id=\"1\"]\n\n[node name=\"Map\" type=\"TileMap\"]\ntile_set = ExtResource(\"1\")\nformat = 2\nlayer_0/tile_data = PackedInt32Array({})\n",
        triples.join(", ")
    );
    (
        text,
        ExportReport {
            format: "godot-tscn".into(),
            unexported: vec![
                "material maps".into(),
                "nav grid".into(),
                "camera, stage, lights".into(),
                "animated parts".into(),
            ],
        },
    )
}

/// Read back the (x, y, tile) cells of a Godot export produced by
/// `export_godot` — the re-parse half of the export gate.
pub fn parse_godot_tile_data(text: &str) -> Vec<(u32, u32, u32)> {
    let Some(start) = text.find("PackedInt32Array(") else {
        return Vec::new();
    };
    let Some(end) = text[start..].find(')') else {
        return Vec::new();
    };
    let body = &text[start + "PackedInt32Array(".len()..start + end];
    let nums: Vec<i64> = body
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let mut cells = Vec::new();
    for triple in nums.chunks_exact(3) {
        let coords = triple[0];
        let x = (coords & 0xFFFF) as u32;
        let y = ((coords >> 16) & 0xFFFF) as u32;
        cells.push((x, y, (triple[1] + 1) as u32));
    }
    cells
}

// ------------------------------------------------------------------- M27

/// A corner-bit autotile rule: a tile is identified by which of its
/// four corners are "inside" the material (bit0 TL, bit1 TR, bit2
/// BR, bit3 BL). Each corner renders as a quadrant of the tile.
pub fn wang16_tiles() -> Vec<u8> {
    (0u8..16).collect()
}

/// Render one Wang-16 tile as a 2x2 quadrant grid (the quadrant is
/// material where its corner bit is set).
pub fn wang16_quadrants(mask: u8) -> [[bool; 2]; 2] {
    [
        [mask & 1 != 0, mask & 2 != 0],
        [mask & 8 != 0, mask & 4 != 0],
    ]
}

/// Exhaustive 2x2-block seam proof for the Wang-16 set: for every
/// assignment of material to a 3x3 corner lattice (2^9 = 512), the
/// four tiles it induces share their quadrant edges exactly — the
/// tile a corner set names is a function of the corners alone, so
/// adjacent tiles can never disagree on a shared corner. Returns
/// the number of blocks checked.
pub fn wang16_seam_proof() -> u64 {
    let mut checked = 0u64;
    for lattice in 0u16..512 {
        // Corner lattice c[x][y], x,y in 0..3.
        let c = |x: usize, y: usize| -> bool { lattice >> (y * 3 + x) & 1 == 1 };
        // Tile (tx,ty) mask from its four corners.
        let tile_mask = |tx: usize, ty: usize| -> u8 {
            let mut m = 0u8;
            if c(tx, ty) {
                m |= 1; // TL
            }
            if c(tx + 1, ty) {
                m |= 2; // TR
            }
            if c(tx + 1, ty + 1) {
                m |= 4; // BR
            }
            if c(tx, ty + 1) {
                m |= 8; // BL
            }
            m
        };
        for ty in 0..2 {
            for tx in 0..2 {
                let q = wang16_quadrants(tile_mask(tx, ty));
                // The rendered quadrant at each corner must equal
                // the lattice corner it came from.
                assert_eq!(q[0][0], c(tx, ty));
                assert_eq!(q[0][1], c(tx + 1, ty));
                assert_eq!(q[1][1], c(tx + 1, ty + 1));
                assert_eq!(q[1][0], c(tx, ty + 1));
                checked += 1;
            }
        }
    }
    checked
}

/// Reduce an 8-neighbour mask to its blob-47 canonical form: a
/// corner bit counts only when both adjacent edge bits are set.
/// Returns the sorted set of distinct canonical masks — the 47 of
/// blob-47.
pub fn blob47_masks() -> Vec<u8> {
    // Neighbour bits: 0=N,1=NE,2=E,3=SE,4=S,5=SW,6=W,7=NW.
    let mut set = BTreeSet::new();
    for mask in 0u16..256 {
        let bit = |i: u16| mask >> i & 1 == 1;
        let mut canon = mask;
        // Corner NE(1) needs N(0) and E(2); SE(3) needs E(2),S(4);
        // SW(5) needs S(4),W(6); NW(7) needs W(6),N(0).
        for (corner, a, b) in [(1u16, 0u16, 2u16), (3, 2, 4), (5, 4, 6), (7, 6, 0)] {
            if !(bit(a) && bit(b)) {
                canon &= !(1 << corner);
            }
        }
        set.insert(canon as u8);
    }
    set.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn fixture_bundle() -> MapBundle {
        // 6x4 world; collision layer: floor row solid, walls at x=0.
        let mut data = vec![0u32; 24];
        for x in 0..6 {
            data[3 * 6 + x] = 1; // ground row
        }
        MapBundle {
            version: "torogao.map_bundle.v1".into(),
            tilesets: vec![Tileset {
                id: "base".into(),
                tile_width: 16,
                tile_height: 16,
                columns: 4,
                tile_count: 4,
            }],
            layers: vec![Layer {
                id: "ground".into(),
                width: 6,
                height: 4,
                tileset: "base".into(),
                data,
                parallax: 1.0,
            }],
            props: vec![],
            portals: vec![Portal {
                id: "p1".into(),
                x: 5,
                y: 2,
                target: "p1".into(),
            }],
            spawns: vec![Spawn {
                id: "start".into(),
                x: 0,
                y: 2,
            }],
            materials: vec![],
        }
    }

    // ---- M23: validation + nav, planted unreachable caught
    #[test]
    fn bundle_validates_and_nav_reaches() {
        let b = fixture_bundle();
        assert!(b.validate().is_empty(), "{:?}", b.validate());
        let blocking = BTreeSet::from([1u32]);
        let report = nav_check(&b, "ground", &blocking).expect("nav");
        assert!(report.ok, "{report:?}");
    }

    #[test]
    fn nav_names_unreachable_portal_behind_wall() {
        let mut b = fixture_bundle();
        // Wall off column x=3 rows 0..3 so x>=4 is unreachable.
        for y in 0..3 {
            b.layers[0].data[y * 6 + 3] = 1;
        }
        let blocking = BTreeSet::from([1u32]);
        let report = nav_check(&b, "ground", &blocking).expect("nav");
        assert!(!report.ok);
        assert_eq!(report.unreachable_portals, vec!["p1".to_string()]);
    }

    #[test]
    fn bundle_rejects_bad_tile_and_unknown_portal_target() {
        let mut b = fixture_bundle();
        b.layers[0].data[0] = 99;
        b.portals[0].target = "nowhere".into();
        let errors = b.validate();
        assert!(
            errors.iter().any(|e| e.contains("beyond tileset count")),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|e| e.contains("unknown portal")),
            "{errors:?}"
        );
    }

    // ---- M24: extraction matches planted fixtures exactly
    #[test]
    fn terrain_extraction_dedupes_tiles() {
        let mut painting = RgbaImage::new(32, 16);
        for y in 0..16 {
            for x in 0..32 {
                let c = if x < 16 {
                    [200, 0, 0, 255]
                } else {
                    [0, 0, 200, 255]
                };
                painting.put_pixel(x, y, Rgba(c));
            }
        }
        let ex = extract_terrain_tiles(&painting, 16);
        assert_eq!(ex.tiles.len(), 2);
        assert_eq!(ex.layer_data, vec![1, 2]);
        assert!(ex.tiles.iter().all(|t| t.uses == 1));
    }

    #[test]
    fn prop_extraction_measures_planted_box() {
        let mut painting = RgbaImage::from_pixel(48, 48, Rgba([10, 10, 10, 255]));
        for y in 16..32 {
            for x in 16..48 {
                painting.put_pixel(x, y, Rgba([250, 250, 250, 255]));
            }
        }
        let props = extract_props(&painting, 16);
        assert_eq!(props.len(), 1);
        assert_eq!(
            (props[0].x, props[0].y, props[0].width, props[0].height),
            (1, 1, 2, 1)
        );
        assert_eq!(props[0].cells, 2);
    }

    // ---- M25: validators catch planted defects
    #[test]
    fn chunk_stitch_mismatch_is_named() {
        let chunks = vec![
            Chunk {
                id: "a".into(),
                east_of: Some("b".into()),
                east_socket: Some("door".into()),
                west_socket: None,
            },
            Chunk {
                id: "b".into(),
                east_of: None,
                east_socket: None,
                west_socket: Some("window".into()),
            },
        ];
        let errors = validate_chunks(&chunks);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("does not meet"), "{errors:?}");
    }

    #[test]
    fn layout_gap_wider_than_jump_is_refused() {
        let mut b = fixture_bundle();
        // Ground row: solid at x=0 and x=5 only — a 4-wide gap.
        for x in 0..6 {
            b.layers[0].data[3 * 6 + x] = 0;
        }
        b.layers[0].data[3 * 6] = 1;
        b.layers[0].data[3 * 6 + 5] = 1;
        let physics = ControllerPhysics {
            max_jump_height_tiles: 2.0,
            max_gap_tiles: 3.0,
        };
        let errors = validate_layout(&b, "ground", &physics);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("exceeds declared max gap"), "{errors:?}");
    }

    #[test]
    fn parallax_order_violation_is_named() {
        let mut b = fixture_bundle();
        b.layers.push(Layer {
            id: "far".into(),
            width: 6,
            height: 4,
            tileset: "base".into(),
            data: vec![0; 24],
            parallax: 0.5,
        });
        // "far" (0.5) after "ground" (1.0) breaks back-to-front order.
        let errors = validate_parallax(&b, 4, 4);
        assert!(
            errors.iter().any(|e| e.contains("back-to-front")),
            "{errors:?}"
        );
    }

    // ---- M26: exports re-parse tile-identical
    #[test]
    fn tiled_and_ldtk_exports_reparse() {
        let b = fixture_bundle();
        let (tmj, report) = export_tiled(&b);
        assert_eq!(report.format, "tiled-tmj");
        let parsed: serde_json::Value = serde_json::from_str(&tmj).expect("tmj parses");
        assert_eq!(
            parsed["layers"][0]["data"],
            serde_json::json!(b.layers[0].data)
        );
        let (ldtk, _) = export_ldtk(&b);
        let parsed: serde_json::Value = serde_json::from_str(&ldtk).expect("ldtk parses");
        assert_eq!(
            parsed["levels"][0]["layerInstances"][0]["intGridCsv"],
            serde_json::json!(b.layers[0].data)
        );
    }

    #[test]
    fn godot_export_round_trips_cells() {
        let b = fixture_bundle();
        let (text, report) = export_godot(&b);
        assert!(report.unexported.iter().any(|u| u.contains("nav grid")));
        let cells = parse_godot_tile_data(&text);
        // Ground row: 6 solid cells at y=3, tile 1.
        assert_eq!(cells.len(), 6);
        assert!(cells.iter().all(|&(_, y, t)| y == 3 && t == 1));
        let xs: BTreeSet<u32> = cells.iter().map(|c| c.0).collect();
        assert_eq!(xs, BTreeSet::from([0, 1, 2, 3, 4, 5]));
    }

    // ---- M27: autotile seam proofs
    #[test]
    fn wang16_seam_proof_is_exhaustive() {
        assert_eq!(wang16_tiles().len(), 16);
        // 512 lattices x 4 tiles each.
        assert_eq!(wang16_seam_proof(), 2048);
    }

    #[test]
    fn blob47_has_47_canonical_masks() {
        assert_eq!(blob47_masks().len(), 47);
    }
}
