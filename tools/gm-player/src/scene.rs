//! Room scene parsing and deterministic stepping.
//!
//! Room entry layout (GMS2 pointer-table form, derived from the
//! SoulQuest data.win by hand census 2026-12-27 and cross-checked
//! on rooms 0/5/100): +0 name (GEN8 string pointer), +4 caption
//! pointer, +8 width, +12 height, list pointers at +40
//! (backgrounds), +44 (views), +48 (instances), +52 (tiles),
//! +88 (layers), +92 (reserved). A list pointer names a
//! (u32 count, count × u32 entry pointers) table. An instance
//! entry reads x i32, y i32, object u32, id u32 at +0..+16.
//! A layer entry's first word is its name pointer.
//!
//! Files whose first room fails the sanity checks (plausible
//! name, plausible size) are reported as the legacy layout —
//! the GMS1.4 form (Doujin Fever) is not parsed by this route.

use crate::form::{Form, FormError, i32_at, u32_at};
use std::fmt;

pub const ROOMS_MAX: usize = 4096;
pub const INSTANCES_PER_ROOM_MAX: u32 = 100_000;
pub const TRACE_EVENTS_MAX: usize = 4_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SceneError {
    Form(FormError),
    LegacyLayout,
    TooManyRooms(usize),
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SceneError::Form(e) => write!(f, "{e}"),
            SceneError::LegacyLayout => {
                write!(
                    f,
                    "room entries do not match the GMS2 pointer-table layout (legacy form)"
                )
            }
            SceneError::TooManyRooms(n) => write!(f, "{n} rooms, over the bound"),
        }
    }
}

impl std::error::Error for SceneError {}

impl From<FormError> for SceneError {
    fn from(e: FormError) -> Self {
        SceneError::Form(e)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub x: i32,
    pub y: i32,
    pub object: u32,
    pub id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub backgrounds: u32,
    pub views: u32,
    pub tiles: u32,
    pub instances: Vec<Instance>,
    pub layers: Vec<String>,
}

fn list_count(form: &Form, entry: usize, delta: usize) -> u32 {
    let ptr = u32_at(form.bytes(), entry + delta) as usize;
    if ptr == 0 || ptr >= form.bytes().len() {
        return 0;
    }
    u32_at(form.bytes(), ptr)
}

fn list_entries(form: &Form, entry: usize, delta: usize) -> Vec<u32> {
    let ptr = u32_at(form.bytes(), entry + delta) as usize;
    if ptr == 0 || ptr >= form.bytes().len() {
        return Vec::new();
    }
    let count = u32_at(form.bytes(), ptr);
    if count > INSTANCES_PER_ROOM_MAX {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        out.push(u32_at(form.bytes(), ptr + 4 + i * 4));
    }
    out
}

fn parse_room(form: &Form, entry: u32) -> Result<Room, SceneError> {
    let at = entry as usize;
    let bytes = form.bytes();
    if at + 96 > bytes.len() {
        return Err(SceneError::LegacyLayout);
    }
    let name = form
        .gen8_string(u32_at(bytes, at))
        .map_err(|_| SceneError::LegacyLayout)?;
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
        return Err(SceneError::LegacyLayout);
    }
    let width = u32_at(bytes, at + 8);
    let height = u32_at(bytes, at + 12);
    if !(1..=65_536).contains(&width) || !(1..=65_536).contains(&height) {
        return Err(SceneError::LegacyLayout);
    }
    let mut instances = Vec::new();
    for ptr in list_entries(form, at, 48) {
        let p = ptr as usize;
        if p + 16 > bytes.len() {
            continue;
        }
        instances.push(Instance {
            x: i32_at(bytes, p),
            y: i32_at(bytes, p + 4),
            object: u32_at(bytes, p + 8),
            id: u32_at(bytes, p + 12),
        });
    }
    let mut layers = Vec::new();
    for ptr in list_entries(form, at, 88) {
        let p = ptr as usize;
        if p + 4 > bytes.len() {
            continue;
        }
        if let Ok(name) = form.gen8_string(u32_at(bytes, p)) {
            layers.push(name);
        }
    }
    Ok(Room {
        name,
        width,
        height,
        backgrounds: list_count(form, at, 40),
        views: list_count(form, at, 44),
        tiles: list_count(form, at, 52),
        instances,
        layers,
    })
}

pub fn parse_rooms(form: &Form) -> Result<Vec<Room>, SceneError> {
    let chunk = form.chunk("ROOM").ok_or(FormError::MissingChunk("ROOM"))?;
    let offsets = form.count_table(chunk)?;
    if offsets.len() > ROOMS_MAX {
        return Err(SceneError::TooManyRooms(offsets.len()));
    }
    let mut rooms = Vec::with_capacity(offsets.len());
    for (i, off) in offsets.iter().enumerate() {
        match parse_room(form, *off) {
            Ok(room) => rooms.push(room),
            Err(e) => {
                // The first room decides the layout verdict; a
                // later room failing is reported in place.
                if i == 0 {
                    return Err(e);
                }
                rooms.push(Room {
                    name: format!("<unparsed room {i}>"),
                    width: 0,
                    height: 0,
                    backgrounds: 0,
                    views: 0,
                    tiles: 0,
                    instances: Vec::new(),
                    layers: Vec::new(),
                });
            }
        }
    }
    Ok(rooms)
}

/// FNV-1a 64 over the trace lines (same scheme as kag-player).
pub fn trace_hash(trace: &[String]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for line in trace {
        for byte in line.bytes().chain(std::iter::once(0u8)) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

/// Step rooms `from..upto` (or all), emitting the canonical
/// scene trace.
pub fn step_rooms(rooms: &[Room], from: usize, upto: Option<usize>) -> Vec<String> {
    let end = upto.unwrap_or(rooms.len()).min(rooms.len());
    let mut trace = Vec::new();
    for (i, room) in rooms.iter().enumerate().take(end).skip(from) {
        if trace.len() >= TRACE_EVENTS_MAX {
            break;
        }
        trace.push(format!(
            "room {i} {} {}x{} bg {} views {} tiles {} layers {}",
            room.name,
            room.width,
            room.height,
            room.backgrounds,
            room.views,
            room.tiles,
            room.layers.len()
        ));
        for layer in &room.layers {
            trace.push(format!("layer {layer}"));
        }
        for inst in &room.instances {
            trace.push(format!(
                "instance {} {} {} {}",
                inst.id, inst.object, inst.x, inst.y
            ));
        }
    }
    trace
}

/// Save/load: a bookmark is the room index reached plus the
/// trace prefix length and hash, so a resumed run can be checked
/// against the uninterrupted run exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub room: usize,
    pub trace_len: usize,
    pub trace_hash: u64,
}

impl Bookmark {
    pub fn to_line(&self) -> String {
        format!(
            "gm1\t{}\t{}\t{:016x}",
            self.room, self.trace_len, self.trace_hash
        )
    }

    pub fn from_line(line: &str) -> Result<Bookmark, String> {
        let fields: Vec<&str> = line.trim().split('\t').collect();
        if fields.len() != 4 || fields[0] != "gm1" {
            return Err(format!("bad bookmark line: {line}"));
        }
        Ok(Bookmark {
            room: fields[1].parse().map_err(|_| "bad bookmark room")?,
            trace_len: fields[2].parse().map_err(|_| "bad bookmark length")?,
            trace_hash: u64::from_str_radix(fields[3], 16).map_err(|_| "bad bookmark hash")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal FORM with GEN8 name strings and a ROOM
    /// chunk holding two rooms (one with instances + a layer).
    fn fixture() -> Vec<u8> {
        let mut file: Vec<u8> = Vec::new();
        file.extend_from_slice(b"FORM");
        file.extend_from_slice(&0u32.to_le_bytes()); // patched at end
        // GEN8 chunk: name strings live here.
        let gen8_at = file.len();
        file.extend_from_slice(b"GEN8");
        file.extend_from_slice(&0u32.to_le_bytes());
        let gen8_body = file.len();
        let name0 = file.len() as u32;
        file.extend_from_slice(b"rm_one\0");
        let name1 = file.len() as u32;
        file.extend_from_slice(b"rm_two\0");
        let layer_name = file.len() as u32;
        file.extend_from_slice(b"Instances\0");
        let gen8_size = (file.len() - gen8_body) as u32;
        file[gen8_at + 4..gen8_at + 8].copy_from_slice(&gen8_size.to_le_bytes());
        // ROOM chunk.
        let room_at = file.len();
        file.extend_from_slice(b"ROOM");
        file.extend_from_slice(&0u32.to_le_bytes());
        let room_body = file.len();
        file.extend_from_slice(&2u32.to_le_bytes());
        let offs_at = file.len();
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        // Room 0 entry (96 bytes fixed part).
        let room0 = file.len() as u32;
        let room0_at = file.len();
        file.extend_from_slice(&name0.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&640u32.to_le_bytes());
        file.extend_from_slice(&480u32.to_le_bytes());
        file.resize(file.len() + 24, 0); // +16..+40
        let bg_list_slot = file.len();
        file.extend_from_slice(&0u32.to_le_bytes()); // +40 patched
        let view_list_slot = file.len();
        file.extend_from_slice(&0u32.to_le_bytes()); // +44
        let inst_list_slot = file.len();
        file.extend_from_slice(&0u32.to_le_bytes()); // +48
        let tile_list_slot = file.len();
        file.extend_from_slice(&0u32.to_le_bytes()); // +52
        file.resize(file.len() + 32, 0); // +56..+88
        let layer_list_slot = file.len();
        file.extend_from_slice(&0u32.to_le_bytes()); // +88
        file.extend_from_slice(&0u32.to_le_bytes()); // +92
        debug_assert_eq!(file.len() - room0_at, 96);
        // Room 0 lists: backgrounds 0, views 0, tiles 0 (null).
        // Instances list: count 2 + entry pointers.
        let inst_list = file.len() as u32;
        file.extend_from_slice(&2u32.to_le_bytes());
        let inst_ptrs_at = file.len();
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        let inst0 = file.len() as u32;
        file.extend_from_slice(&10i32.to_le_bytes());
        file.extend_from_slice(&20i32.to_le_bytes());
        file.extend_from_slice(&7u32.to_le_bytes());
        file.extend_from_slice(&100001u32.to_le_bytes());
        file.resize(file.len() + 32, 0);
        let inst1 = file.len() as u32;
        file.extend_from_slice(&(-5i32).to_le_bytes());
        file.extend_from_slice(&30i32.to_le_bytes());
        file.extend_from_slice(&7u32.to_le_bytes());
        file.extend_from_slice(&100002u32.to_le_bytes());
        file.resize(file.len() + 32, 0);
        // Layers list: count 1.
        let layer_list = file.len() as u32;
        file.extend_from_slice(&1u32.to_le_bytes());
        let layer_ptrs_at = file.len();
        file.extend_from_slice(&0u32.to_le_bytes());
        let layer0 = file.len() as u32;
        file.extend_from_slice(&layer_name.to_le_bytes());
        file.resize(file.len() + 44, 0);
        // Room 1 entry: empty room.
        let room1 = file.len() as u32;
        file.extend_from_slice(&name1.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&320u32.to_le_bytes());
        file.extend_from_slice(&240u32.to_le_bytes());
        file.resize(file.len() + 80, 0);
        // Patch pointers.
        file[bg_list_slot..bg_list_slot + 4].copy_from_slice(&0u32.to_le_bytes());
        file[view_list_slot..view_list_slot + 4].copy_from_slice(&0u32.to_le_bytes());
        file[tile_list_slot..tile_list_slot + 4].copy_from_slice(&0u32.to_le_bytes());
        file[inst_list_slot..inst_list_slot + 4].copy_from_slice(&inst_list.to_le_bytes());
        file[layer_list_slot..layer_list_slot + 4].copy_from_slice(&layer_list.to_le_bytes());
        file[inst_ptrs_at..inst_ptrs_at + 4].copy_from_slice(&inst0.to_le_bytes());
        file[inst_ptrs_at + 4..inst_ptrs_at + 8].copy_from_slice(&inst1.to_le_bytes());
        file[layer_ptrs_at..layer_ptrs_at + 4].copy_from_slice(&layer0.to_le_bytes());
        file[offs_at..offs_at + 4].copy_from_slice(&room0.to_le_bytes());
        file[offs_at + 4..offs_at + 8].copy_from_slice(&room1.to_le_bytes());
        let room_size = (file.len() - room_body) as u32;
        file[room_at + 4..room_at + 8].copy_from_slice(&room_size.to_le_bytes());
        let total = (file.len() - 8) as u32;
        file[4..8].copy_from_slice(&total.to_le_bytes());
        file
    }

    #[test]
    fn steps_rooms_with_instances() {
        let form = Form::parse(fixture()).unwrap();
        let rooms = parse_rooms(&form).unwrap();
        assert_eq!(rooms.len(), 2);
        assert_eq!(rooms[0].name, "rm_one");
        assert_eq!(rooms[0].instances.len(), 2);
        assert_eq!(rooms[0].instances[1].x, -5);
        assert_eq!(rooms[0].layers, vec!["Instances".to_string()]);
        let trace = step_rooms(&rooms, 0, None);
        assert_eq!(
            trace,
            [
                "room 0 rm_one 640x480 bg 0 views 0 tiles 0 layers 1",
                "layer Instances",
                "instance 100001 7 10 20",
                "instance 100002 7 -5 30",
                "room 1 rm_two 320x240 bg 0 views 0 tiles 0 layers 0",
            ]
            .map(|s| s.to_string())
        );
    }

    #[test]
    fn bookmark_round_trip_and_resume() {
        let form = Form::parse(fixture()).unwrap();
        let rooms = parse_rooms(&form).unwrap();
        let full = step_rooms(&rooms, 0, None);
        let prefix = step_rooms(&rooms, 0, Some(1));
        let bookmark = Bookmark {
            room: 1,
            trace_len: prefix.len(),
            trace_hash: trace_hash(&prefix),
        };
        let parsed = Bookmark::from_line(&bookmark.to_line()).unwrap();
        assert_eq!(parsed, bookmark);
        let resumed = step_rooms(&rooms, parsed.room, None);
        let mut joined = prefix.clone();
        joined.extend(resumed);
        assert_eq!(joined, full);
    }

    #[test]
    fn legacy_room_is_named_not_panicked() {
        let mut bytes = fixture();
        // Zero the first room's width: implausible size.
        let form = Form::parse(bytes.clone()).unwrap();
        let room_chunk = form.chunk("ROOM").unwrap();
        let first = u32_at(&bytes, room_chunk.offset + 4) as usize;
        bytes[first + 8..first + 12].copy_from_slice(&0u32.to_le_bytes());
        let form = Form::parse(bytes).unwrap();
        assert_eq!(parse_rooms(&form), Err(SceneError::LegacyLayout));
    }
}
