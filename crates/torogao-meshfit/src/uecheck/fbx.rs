//! FBX binary structure reader for uecheck.
//!
//! A bounded, fail-closed reader for the Kaydara FBX binary
//! container (record versions below 7500 use 32-bit offsets,
//! 7500+ use 64-bit). It extracts only what the conventions
//! read: GlobalSettings (axis frame, UnitScaleFactor), Model
//! objects (name, type, Lcl translation), Geometry vertex
//! bounds, Material presence, and the OO connection graph that
//! parents them. Vertex arrays are reduced to bounds while
//! decoding — including the zlib-compressed array encoding
//! Blender writes — and never materialised whole.
//!
//! Every length is checked before use, node/property/array
//! counts carry named budgets, and nesting depth is capped:
//! the input is untrusted.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;

use super::{AssetFormat, AssetModel, AssetNode, Bounds, FbxGlobals, NodeKind};

/// Total node-record budget for one file.
const NODES_MAX: usize = 2_000_000;
/// Node nesting depth budget (real files nest ~5 deep).
const DEPTH_MAX: usize = 64;
/// Property-count budget for a single node record.
const PROPS_MAX: u64 = 1_000_000;
/// String property budget, in bytes.
const STRING_BYTES_MAX: u32 = 1 << 20;
/// Element budget for one numeric array property.
const ARRAY_ELEMS_MAX: u32 = 1 << 27;

/// One parsed FBX property, reduced to what the reader needs.
#[derive(Debug, Clone)]
enum Prop {
    I64(i64),
    F64(f64),
    Bool,
    Str(String),
    /// A double array, reduced to its per-axis bounds
    /// (interleaved triples assumed).
    ArrayD {
        bounds: Option<Bounds>,
    },
    Other,
}

impl Prop {
    fn as_i64(&self) -> Option<i64> {
        match self {
            Prop::I64(v) => Some(*v),
            Prop::F64(v) if v.fract() == 0.0 && v.abs() < 9.0e15 => Some(*v as i64),
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            Prop::F64(v) => Some(*v),
            Prop::I64(v) => Some(*v as f64),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Prop::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// One parsed FBX node record.
#[derive(Debug)]
struct FbxNode {
    name: String,
    props: Vec<Prop>,
    children: Vec<FbxNode>,
    end: usize,
}

/// Accumulates per-axis bounds from a stream of interleaved
/// xyz doubles without storing them.
#[derive(Debug, Clone, Copy)]
struct TripleBounds {
    min: [f64; 3],
    max: [f64; 3],
    seen: u64,
}

impl TripleBounds {
    fn new() -> Self {
        TripleBounds {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
            seen: 0,
        }
    }

    fn push(&mut self, value: f64) {
        let axis = (self.seen % 3) as usize;
        if value < self.min[axis] {
            self.min[axis] = value;
        }
        if value > self.max[axis] {
            self.max[axis] = value;
        }
        self.seen += 1;
    }

    fn finish(self) -> Option<Bounds> {
        if self.seen == 0 || self.seen % 3 != 0 {
            return None;
        }
        Some(Bounds {
            min: self.min,
            max: self.max,
        })
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    wide: bool,
    nodes_seen: usize,
}

/// One little-endian f64 at `offset` in `bytes`. Callers
/// guarantee `offset + 8 <= bytes.len()` (array bodies are
/// whole multiples of 8 by construction). Written out instead
/// of `as_chunks` because the crate's MSRV (1.85) predates
/// that API's stabilisation (1.88).
fn f64_at(bytes: &[u8], offset: usize) -> f64 {
    let mut buf = [0u8; 8];
    buf.copy_from_slice(&bytes[offset..offset + 8]);
    f64::from_le_bytes(buf)
}

impl<'a> Reader<'a> {
    fn null_len(&self) -> usize {
        if self.wide { 25 } else { 13 }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(count).ok_or("FBX offset overflow")?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or("FBX record runs past end of file")?;
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn read_u64(&mut self) -> Result<u64, String> {
        let s = self.take(8)?;
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }

    fn read_i16(&mut self) -> Result<i16, String> {
        let s = self.take(2)?;
        Ok(i16::from_le_bytes([s[0], s[1]]))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        Ok(self.read_u32()? as i32)
    }

    fn read_i64(&mut self) -> Result<i64, String> {
        Ok(self.read_u64()? as i64)
    }

    fn read_f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.read_u32()?))
    }

    fn read_f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_bits(self.read_u64()?))
    }

    fn parse_node(&mut self, depth: usize) -> Result<FbxNode, String> {
        if depth > DEPTH_MAX {
            return Err(format!("FBX nesting deeper than {DEPTH_MAX}"));
        }
        self.nodes_seen += 1;
        if self.nodes_seen > NODES_MAX {
            return Err(format!("FBX node count over the {NODES_MAX} budget"));
        }
        let (end, prop_count) = if self.wide {
            let end = self.read_u64()?;
            let count = self.read_u64()?;
            let _prop_bytes = self.read_u64()?;
            (end, count)
        } else {
            let end = self.read_u32()? as u64;
            let count = self.read_u32()? as u64;
            let _prop_bytes = self.read_u32()?;
            (end, count)
        };
        let end = usize::try_from(end).map_err(|_| "FBX node end overflows usize")?;
        if prop_count > PROPS_MAX {
            return Err(format!("FBX node property count {prop_count} over budget"));
        }
        let name_len = self.read_u8()? as usize;
        let name_bytes = self.take(name_len)?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();

        let mut props = Vec::new();
        for _ in 0..prop_count {
            props.push(self.parse_prop()?);
        }

        let mut children = Vec::new();
        if end != 0 {
            if end > self.bytes.len() {
                return Err("FBX node end offset beyond end of file".to_string());
            }
            if self.pos > end {
                return Err("FBX node properties overrun their record".to_string());
            }
            while self.pos + self.null_len() < end {
                let child = self.parse_node(depth + 1)?;
                if child.end == 0 && child.name.is_empty() && child.props.is_empty() {
                    break; // the null record terminates the child list
                }
                children.push(child);
            }
            self.pos = end;
        }
        Ok(FbxNode {
            name,
            props,
            children,
            end,
        })
    }

    fn parse_prop(&mut self) -> Result<Prop, String> {
        let kind = self.read_u8()?;
        match kind {
            b'Y' => Ok(Prop::I64(self.read_i16()? as i64)),
            b'C' => {
                self.read_u8()?;
                Ok(Prop::Bool)
            }
            b'I' => Ok(Prop::I64(self.read_i32()? as i64)),
            b'F' => Ok(Prop::F64(self.read_f32()? as f64)),
            b'D' => Ok(Prop::F64(self.read_f64()?)),
            b'L' => Ok(Prop::I64(self.read_i64()?)),
            b'S' => {
                let len = self.read_u32()?;
                if len > STRING_BYTES_MAX {
                    return Err(format!("FBX string of {len} bytes over budget"));
                }
                let raw = self.take(len as usize)?;
                Ok(Prop::Str(String::from_utf8_lossy(raw).into_owned()))
            }
            b'R' => {
                let len = self.read_u32()? as usize;
                self.take(len)?;
                Ok(Prop::Other)
            }
            b'd' => self.parse_double_array(),
            b'f' => self.skip_array(4),
            b'i' => self.skip_array(4),
            b'l' => self.skip_array(8),
            b'b' => self.skip_array(1),
            other => Err(format!("unknown FBX property type byte 0x{other:02x}")),
        }
    }

    fn skip_array(&mut self, elem_bytes: u64) -> Result<Prop, String> {
        let count = self.read_u32()? as u64;
        let encoding = self.read_u32()?;
        let comp_len = self.read_u32()? as u64;
        let byte_len = if encoding == 0 {
            count
                .checked_mul(elem_bytes)
                .ok_or("FBX array size overflow")?
        } else {
            comp_len
        };
        let byte_len = usize::try_from(byte_len).map_err(|_| "FBX array too large")?;
        self.take(byte_len)?;
        Ok(Prop::Other)
    }

    fn parse_double_array(&mut self) -> Result<Prop, String> {
        let count = self.read_u32()?;
        let encoding = self.read_u32()?;
        let comp_len = self.read_u32()?;
        if count > ARRAY_ELEMS_MAX {
            return Err(format!("FBX double array of {count} elements over budget"));
        }
        let mut acc = TripleBounds::new();
        match encoding {
            0 => {
                let raw = self.take(count as usize * 8)?;
                for offset in (0..raw.len()).step_by(8) {
                    acc.push(f64_at(raw, offset));
                }
            }
            1 => {
                let comp = self.take(comp_len as usize)?;
                let mut decoder = flate2::read::ZlibDecoder::new(comp);
                let mut buf = [0u8; 8192];
                let mut pending: Vec<u8> = Vec::with_capacity(8);
                let mut total: u64 = 0;
                loop {
                    let read = decoder
                        .read(&mut buf)
                        .map_err(|e| format!("FBX zlib array undecodable: {e}"))?;
                    if read == 0 {
                        break;
                    }
                    total += read as u64;
                    if total > count as u64 * 8 {
                        return Err("FBX zlib array larger than its header count".to_string());
                    }
                    pending.extend_from_slice(&buf[..read]);
                    let whole = pending.len() / 8 * 8;
                    for offset in (0..whole).step_by(8) {
                        acc.push(f64_at(&pending, offset));
                    }
                    pending.drain(..whole);
                }
                if total != count as u64 * 8 || !pending.is_empty() {
                    return Err("FBX zlib array size disagrees with its header".to_string());
                }
            }
            other => {
                return Err(format!("unknown FBX array encoding {other}"));
            }
        }
        Ok(Prop::ArrayD {
            bounds: acc.finish(),
        })
    }
}

/// A Properties70 block as (name, props) pairs.
fn properties70(node: &FbxNode) -> Vec<(&str, &[Prop])> {
    let mut out = Vec::new();
    for child in &node.children {
        if child.name != "Properties70" {
            continue;
        }
        for p in &child.children {
            if p.name == "P" {
                if let Some(name) = p.props.first().and_then(Prop::as_str) {
                    out.push((name, p.props.as_slice()));
                }
            }
        }
    }
    out
}

fn p70_props<'n>(props: &[(&'n str, &'n [Prop])], name: &str) -> Option<&'n [Prop]> {
    props.iter().find(|(n, _)| *n == name).map(|(_, p)| *p)
}

fn p70_value<'n>(props: &[(&'n str, &'n [Prop])], name: &str) -> Option<&'n Prop> {
    p70_props(props, name).and_then(|p| p.get(4))
}

/// One Model object, mid-assembly.
struct ModelRec {
    id: i64,
    name: String,
    kind: NodeKind,
    translation: [f64; 3],
    bounds_blocked: bool,
}

/// Read FBX bytes into the normalised model.
pub fn read(bytes: &[u8]) -> Result<AssetModel, String> {
    if bytes.len() < 27 {
        return Err("FBX file shorter than its 27-byte header".to_string());
    }
    let version = u32::from_le_bytes([bytes[23], bytes[24], bytes[25], bytes[26]]);
    if !(7000..=9999).contains(&version) {
        return Err(format!("FBX version {version} outside the supported range"));
    }
    let mut reader = Reader {
        bytes,
        pos: 27,
        wide: version >= 7500,
        nodes_seen: 0,
    };
    let mut top: Vec<FbxNode> = Vec::new();
    while reader.pos + reader.null_len() < bytes.len() {
        let node = reader.parse_node(0)?;
        if node.end == 0 && node.name.is_empty() && node.props.is_empty() {
            break; // trailing null record; the footer follows
        }
        top.push(node);
    }

    // GlobalSettings.
    let mut globals: Option<FbxGlobals> = None;
    for node in &top {
        if node.name == "GlobalSettings" {
            let props = properties70(node);
            let get_i = |name: &str, default: i64| {
                p70_value(&props, name)
                    .and_then(Prop::as_i64)
                    .unwrap_or(default)
            };
            globals = Some(FbxGlobals {
                up_axis: get_i("UpAxis", 1),
                up_axis_sign: get_i("UpAxisSign", 1),
                front_axis: get_i("FrontAxis", 2),
                front_axis_sign: get_i("FrontAxisSign", 1),
                coord_axis: get_i("CoordAxis", 0),
                coord_axis_sign: get_i("CoordAxisSign", 1),
                unit_scale_factor: p70_value(&props, "UnitScaleFactor")
                    .and_then(Prop::as_f64)
                    .unwrap_or(1.0),
            });
        }
    }

    // Objects + connections.
    let mut models: Vec<ModelRec> = Vec::new();
    let mut model_index: HashMap<i64, usize> = HashMap::new();
    let mut geometries: HashMap<i64, Option<Bounds>> = HashMap::new();
    let mut materials: HashSet<i64> = HashSet::new();
    let mut connections: Vec<(i64, i64)> = Vec::new();
    for node in &top {
        match node.name.as_str() {
            "Objects" => {
                for child in &node.children {
                    match child.name.as_str() {
                        "Model" => {
                            let Some(id) = child.props.first().and_then(Prop::as_i64) else {
                                continue;
                            };
                            let raw_name = child
                                .props
                                .get(1)
                                .and_then(Prop::as_str)
                                .unwrap_or_default();
                            let name = raw_name
                                .split('\u{0}')
                                .next()
                                .unwrap_or_default()
                                .to_string();
                            let model_type = child
                                .props
                                .get(2)
                                .and_then(Prop::as_str)
                                .unwrap_or_default();
                            let kind = match model_type {
                                "Mesh" => NodeKind::Mesh,
                                "Null" => NodeKind::Empty,
                                _ => NodeKind::Other,
                            };
                            let props = properties70(child);
                            let mut translation = [0.0; 3];
                            if let Some(full) = p70_props(&props, "Lcl Translation") {
                                for (axis, slot) in translation.iter_mut().enumerate() {
                                    if let Some(v) = full.get(4 + axis).and_then(Prop::as_f64) {
                                        *slot = v;
                                    }
                                }
                            }
                            let non_identity = |name: &str, identity: f64| {
                                props.iter().any(|(n, full)| {
                                    *n == name
                                        && (4..7).any(|i| {
                                            full.get(i)
                                                .and_then(Prop::as_f64)
                                                .is_some_and(|v| (v - identity).abs() > 1e-9)
                                        })
                                })
                            };
                            let bounds_blocked = non_identity("Lcl Rotation", 0.0)
                                || non_identity("Lcl Scaling", 1.0);
                            model_index.insert(id, models.len());
                            models.push(ModelRec {
                                id,
                                name,
                                kind,
                                translation,
                                bounds_blocked,
                            });
                        }
                        "Geometry" => {
                            if let Some(id) = child.props.first().and_then(Prop::as_i64) {
                                let mut bounds: Option<Bounds> = None;
                                for sub in &child.children {
                                    if sub.name == "Vertices" {
                                        if let Some(Prop::ArrayD { bounds: b, .. }) =
                                            sub.props.first()
                                        {
                                            bounds = *b;
                                        }
                                    }
                                }
                                geometries.insert(id, bounds);
                            }
                        }
                        "Material" => {
                            if let Some(id) = child.props.first().and_then(Prop::as_i64) {
                                materials.insert(id);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "Connections" => {
                for child in &node.children {
                    if child.name != "C" {
                        continue;
                    }
                    if child.props.first().and_then(Prop::as_str) != Some("OO") {
                        continue;
                    }
                    if let (Some(c), Some(p)) = (
                        child.props.get(1).and_then(Prop::as_i64),
                        child.props.get(2).and_then(Prop::as_i64),
                    ) {
                        connections.push((c, p));
                    }
                }
            }
            _ => {}
        }
    }

    // Assembly: parents, geometry bounds, materials.
    let mut nodes: Vec<AssetNode> = Vec::with_capacity(models.len());
    for rec in &models {
        let parent = connections
            .iter()
            .find(|(child, _)| *child == rec.id)
            .and_then(|(_, parent_id)| {
                if *parent_id == 0 {
                    None
                } else {
                    model_index.get(parent_id).copied()
                }
            });
        let mut bounds: Option<Bounds> = None;
        for (child, parent_id) in &connections {
            if *parent_id == rec.id {
                if let Some(Some(b)) = geometries.get(child) {
                    bounds = Some(match bounds {
                        None => *b,
                        Some(prev) => prev.union(*b),
                    });
                }
            }
        }
        let has_material = connections.iter().any(|(a, b)| {
            (*a == rec.id && materials.contains(b)) || (*b == rec.id && materials.contains(a))
        });
        let (bounds, bounds_note) = if rec.bounds_blocked {
            (
                None,
                Some(
                    "model carries non-identity Lcl rotation/scaling; world bounds are not composed by this reader"
                        .to_string(),
                ),
            )
        } else {
            let shifted = bounds.map(|b| Bounds {
                min: [
                    b.min[0] + rec.translation[0],
                    b.min[1] + rec.translation[1],
                    b.min[2] + rec.translation[2],
                ],
                max: [
                    b.max[0] + rec.translation[0],
                    b.max[1] + rec.translation[1],
                    b.max[2] + rec.translation[2],
                ],
            });
            let note = if shifted.is_none() && rec.kind == NodeKind::Mesh {
                Some("model has no readable Vertices geometry".to_string())
            } else {
                None
            };
            (shifted, note)
        };
        nodes.push(AssetNode {
            name: rec.name.clone(),
            kind: rec.kind,
            parent,
            translation: rec.translation,
            has_material,
            bounds,
            bounds_note,
        });
    }
    let roots: Vec<usize> = nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.parent.is_none())
        .map(|(index, _)| index)
        .collect();

    Ok(AssetModel {
        format: AssetFormat::Fbx,
        nodes,
        roots,
        fbx_globals: globals,
    })
}
