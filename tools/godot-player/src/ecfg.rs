//! `project.binary` (ECFG) settings walker, UID codec, and the
//! `uid_cache.bin` reader.
//!
//! The Godot 4 ECFG dialect mirrors fathom's `godot_project.rs`
//! (the spec of record): magic `ECFG`, an entry count, then per
//! entry a length-prefixed key, a length-prefixed value frame, and
//! inside the frame one Variant that must consume its frame
//! exactly — a variant that does not is a named stop, and the walk
//! reports the entries recovered before it (fathom's "partial"
//! class). Godot 3 packs carry the same frame shape with the older
//! Variant numbering; the dialect is chosen by the pack's engine
//! major. Composites the settings surface does not need are
//! skipped by their sized layouts and summarised, never guessed.

use std::collections::BTreeMap;

/// A settings value: scalars and strings in full; composites as
/// the shapes the census and the player consume.
#[derive(Debug, Clone, PartialEq)]
pub enum CfgValue {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Vec<CfgValue>),
    Dict(Vec<(String, CfgValue)>),
    PackedStrings(Vec<String>),
    Object {
        class: String,
        properties: Vec<(String, CfgValue)>,
    },
    /// A value skipped by its sized layout (fixed-size composites,
    /// typed arrays, non-string packed arrays), named by type id.
    Summary {
        variant_type: u32,
        note: String,
    },
}

impl CfgValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            CfgValue::Str(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct ProjectSettings {
    /// Flat `section/key` → value, in file order of first sight.
    pub entries: Vec<(String, CfgValue)>,
    /// "parsed" (walked exactly to EOF), "partial", or "failed".
    pub class: &'static str,
    /// The named stop, when the walk did not reach EOF.
    pub stop: Option<String>,
}

impl ProjectSettings {
    pub fn get(&self, key: &str) -> Option<&CfgValue> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }
    pub fn main_scene(&self) -> Option<&str> {
        self.get("application/run/main_scene")?.as_str()
    }
    pub fn folded(&self) -> BTreeMap<String, BTreeMap<String, CfgValue>> {
        let mut sections: BTreeMap<String, BTreeMap<String, CfgValue>> = BTreeMap::new();
        for (full, value) in &self.entries {
            let (section, key) = match full.split_once('/') {
                Some((s, k)) => (s.to_string(), k.to_string()),
                None => (String::new(), full.clone()),
            };
            sections
                .entry(section)
                .or_default()
                .insert(key, value.clone());
        }
        sections
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "offset overflow".to_string())?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| format!("read of {n} bytes past end at {}", self.pos))?;
        self.pos = end;
        Ok(slice)
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        self.take(n).map(|_| ())
    }
    fn padded(&mut self, n: usize) -> Result<(), String> {
        self.skip(n.div_ceil(4) * 4)
    }
    /// ECFG string: length-prefixed, padded to 4.
    fn string(&mut self) -> Result<String, String> {
        let len = self.u32()? as usize;
        if len > self.bytes.len() {
            return Err(format!(
                "string length {len} exceeds the file at {}",
                self.pos
            ));
        }
        let raw = self.take(len)?;
        let text = String::from_utf8_lossy(raw).to_string();
        let pad = (4 - (len % 4)) % 4;
        self.skip(pad)?;
        Ok(text)
    }
}

/// Byte size of the fixed-layout Godot 4 Variant types in the
/// ECFG encoding; `None` for variable-layout types.
fn g4_fixed_size(typ: u32) -> Option<usize> {
    Some(match typ {
        5 | 6 => 8,
        7 | 8 => 16,
        9 | 10 => 12,
        11 => 24,
        12 | 13 => 16,
        14 | 15 => 16,
        16 => 24,
        17 => 36,
        18 => 48,
        19 => 64,
        20 => 16,
        23 => 8,
        _ => return None,
    })
}

fn g4_variant(r: &mut Reader<'_>, depth: usize) -> Result<CfgValue, String> {
    if depth > 16 {
        return Err("variant nesting deeper than 16".to_string());
    }
    let header = r.u32()?;
    let typ = header & 0xFF;
    let enc = header >> 16;
    match typ {
        0 => Ok(CfgValue::Nil),
        1 => Ok(CfgValue::Bool(r.u32()? != 0)),
        2 => {
            if enc & 1 != 0 {
                let b = r.take(8)?;
                Ok(CfgValue::Int(i64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])))
            } else {
                let b = r.take(4)?;
                Ok(CfgValue::Int(
                    i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64
                ))
            }
        }
        3 => {
            if enc & 1 != 0 {
                let b = r.take(8)?;
                Ok(CfgValue::Float(f64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])))
            } else {
                let b = r.take(4)?;
                Ok(CfgValue::Float(
                    f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                ))
            }
        }
        4 | 21 | 22 => Ok(CfgValue::Str(r.string()?)),
        24 => {
            let class = r.string()?;
            let count = r.u32()? as usize;
            if count > 10_000 {
                return Err(format!("object property count {count} beyond bound"));
            }
            let mut properties = Vec::with_capacity(count);
            for _ in 0..count {
                let name = r.string()?;
                let value = g4_variant(r, depth + 1)?;
                properties.push((name, value));
            }
            Ok(CfgValue::Object { class, properties })
        }
        27 => {
            let raw = r.u32()?;
            let count = (raw & 0x7FFF_FFFF) as usize;
            if count > 100_000 {
                return Err(format!("dictionary count {count} beyond bound"));
            }
            let mut pairs = Vec::with_capacity(count);
            for _ in 0..count {
                let key = g4_variant(r, depth + 1)?;
                let value = g4_variant(r, depth + 1)?;
                let key = match &key {
                    CfgValue::Str(s) => s.clone(),
                    other => format!("{other:?}"),
                };
                pairs.push((key, value));
            }
            Ok(CfgValue::Dict(pairs))
        }
        28 => {
            let raw = r.u32()?;
            let typed = raw & 0x8000_0000 != 0;
            let count = (raw & 0x7FFF_FFFF) as usize;
            if count > 1_000_000 {
                return Err(format!("array count {count} beyond bound"));
            }
            if typed {
                let elem = r.u32()? & 0xFF;
                for _ in 0..count {
                    g4_typed_element(r, elem, depth + 1)?;
                }
                Ok(CfgValue::Summary {
                    variant_type: typ,
                    note: format!("typed array of {count} x type {elem}"),
                })
            } else {
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(g4_variant(r, depth + 1)?);
                }
                Ok(CfgValue::Array(items))
            }
        }
        29..=38 => {
            let count = r.u32()? as usize;
            if count > 100_000_000 {
                return Err(format!("packed array count {count} beyond bound"));
            }
            if typ == 34 {
                let mut items = Vec::with_capacity(count.min(1_000_000));
                for _ in 0..count {
                    items.push(r.string()?);
                }
                return Ok(CfgValue::PackedStrings(items));
            }
            let elem_size = match typ {
                29 => 1,
                30 | 32 => 4,
                31 | 33 => 8,
                35 => 8,
                36 => 12,
                37 | 38 => 16,
                _ => unreachable!(),
            };
            let bytes = count.checked_mul(elem_size).ok_or("packed size overflow")?;
            r.padded(bytes)?;
            Ok(CfgValue::Summary {
                variant_type: typ,
                note: format!("packed array of {count}"),
            })
        }
        _ => {
            if let Some(size) = g4_fixed_size(typ) {
                r.skip(size)?;
                Ok(CfgValue::Summary {
                    variant_type: typ,
                    note: "fixed-size composite".to_string(),
                })
            } else {
                Err(format!(
                    "variant type {typ} has no sized layout in this reader"
                ))
            }
        }
    }
}

fn g4_typed_element(r: &mut Reader<'_>, typ: u32, depth: usize) -> Result<(), String> {
    if depth > 16 {
        return Err("typed array nesting deeper than 16".to_string());
    }
    match typ {
        0 => Ok(()),
        1 => r.skip(4),
        2 => r.skip(8),
        3 => r.skip(8),
        4 | 21 | 22 => r.string().map(|_| ()),
        27 | 28 => g4_variant(r, depth + 1).map(|_| ()),
        _ => {
            if let Some(size) = g4_fixed_size(typ) {
                r.skip(size)
            } else {
                Err(format!(
                    "typed array element type {typ} not sized by this reader"
                ))
            }
        }
    }
}

/// Godot 3 ECFG dialect: the older Variant numbering (RECT2=6,
/// TRANSFORM2D=8, POOL_* arrays 20–26, OBJECT=17), with the same
/// header shape as Godot 4 (type in the low byte, width flag in
/// the high bits) — proven on the Eronest specimen, whose INT
/// frames are exactly 8 bytes (header + i32). Object values
/// (type 17) decode as class name + property pairs, the same
/// shape as Godot 4's object form.
fn g3_variant(r: &mut Reader<'_>, depth: usize) -> Result<CfgValue, String> {
    if depth > 16 {
        return Err("variant nesting deeper than 16".to_string());
    }
    let header = r.u32()?;
    let typ = header & 0xFF;
    let enc = header >> 16;
    match typ {
        0 => Ok(CfgValue::Nil),
        1 => Ok(CfgValue::Bool(r.u32()? != 0)),
        2 => {
            if enc & 1 != 0 {
                let b = r.take(8)?;
                Ok(CfgValue::Int(i64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])))
            } else {
                let b = r.take(4)?;
                Ok(CfgValue::Int(
                    i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64
                ))
            }
        }
        3 => {
            if enc & 1 != 0 {
                let b = r.take(8)?;
                Ok(CfgValue::Float(f64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ])))
            } else {
                let b = r.take(4)?;
                Ok(CfgValue::Float(
                    f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                ))
            }
        }
        4 | 15 => Ok(CfgValue::Str(r.string()?)),
        18 => {
            let count = (r.u32()? & 0x7FFF_FFFF) as usize;
            if count > 100_000 {
                return Err(format!("dictionary count {count} beyond bound"));
            }
            let mut pairs = Vec::with_capacity(count);
            for _ in 0..count {
                let key = g3_variant(r, depth + 1)?;
                let value = g3_variant(r, depth + 1)?;
                let key = match &key {
                    CfgValue::Str(s) => s.clone(),
                    other => format!("{other:?}"),
                };
                pairs.push((key, value));
            }
            Ok(CfgValue::Dict(pairs))
        }
        19 => {
            let count = (r.u32()? & 0x7FFF_FFFF) as usize;
            if count > 1_000_000 {
                return Err(format!("array count {count} beyond bound"));
            }
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(g3_variant(r, depth + 1)?);
            }
            Ok(CfgValue::Array(items))
        }
        20..=26 => {
            // Pool arrays: element-counted; strings materialise,
            // the rest skip by element size.
            let count = r.u32()? as usize;
            if count > 100_000_000 {
                return Err(format!("pool array count {count} beyond bound"));
            }
            match typ {
                23 => {
                    let mut items = Vec::with_capacity(count.min(1_000_000));
                    for _ in 0..count {
                        items.push(r.string()?);
                    }
                    Ok(CfgValue::PackedStrings(items))
                }
                _ => {
                    let elem_size = match typ {
                        20 => 1,
                        21 | 22 => 4,
                        24 => 8,
                        25 => 12,
                        26 => 16,
                        _ => unreachable!(),
                    };
                    let bytes = count.checked_mul(elem_size).ok_or("pool size overflow")?;
                    r.padded(bytes)?;
                    Ok(CfgValue::Summary {
                        variant_type: typ,
                        note: format!("pool array of {count}"),
                    })
                }
            }
        }
        5..=14 => {
            let size = match typ {
                5 => 8,   // Vector2
                6 => 16,  // Rect2
                7 => 12,  // Vector3
                8 => 24,  // Transform2D
                9 => 16,  // Plane
                10 => 16, // Quat
                11 => 24, // AABB
                12 => 36, // Basis
                13 => 48, // Transform
                14 => 16, // Color
                _ => unreachable!(),
            };
            r.skip(size)?;
            Ok(CfgValue::Summary {
                variant_type: typ,
                note: "fixed-size composite".to_string(),
            })
        }
        16 => {
            r.skip(8)?;
            Ok(CfgValue::Summary {
                variant_type: typ,
                note: "RID".to_string(),
            })
        }
        17 => {
            // Object: padded class-name string, property count,
            // then (name string, value) pairs — proven on the
            // Eronest specimen's input actions (InputEventKey
            // with 13 properties). Walked fully, rendered as an
            // opaque class token.
            let class = r.string()?;
            let count = r.u32()? as usize;
            if count > 65_536 {
                return Err(format!("object property count {count} beyond bound"));
            }
            for _ in 0..count {
                let _name = r.string()?;
                let _value = g3_variant(r, depth + 1)?;
            }
            Ok(CfgValue::Str(format!("<object {class}>")))
        }
        other => Err(format!(
            "Godot 3 variant type {other} has no sized layout in this reader"
        )),
    }
}

/// Walk a `project.binary`. `engine_major` selects the dialect
/// (3 or 4; anything else walks as 4, fathom's only dialect).
pub fn parse_project_binary(bytes: &[u8], engine_major: u32) -> ProjectSettings {
    let fail = |stop: String| ProjectSettings {
        entries: Vec::new(),
        class: "failed",
        stop: Some(stop),
    };
    if bytes.len() < 8 || &bytes[0..4] != b"ECFG" {
        return fail("not an ECFG project.binary (magic absent)".to_string());
    }
    let mut r = Reader { bytes, pos: 4 };
    let count = match r.u32() {
        Ok(c) => c as usize,
        Err(e) => return fail(e),
    };
    if count > 100_000 {
        return fail(format!("entry count {count} beyond bound"));
    }
    let mut entries: Vec<(String, CfgValue)> = Vec::new();
    let mut stop: Option<String> = None;
    for _ in 0..count {
        let entry_start = r.pos;
        let result = (|| -> Result<(String, CfgValue), String> {
            let key_len = r.u32()? as usize;
            if key_len == 0 || key_len > 1024 {
                return Err(format!("implausible key length {key_len}"));
            }
            let key_bytes = r.take(key_len)?;
            let key = String::from_utf8(key_bytes.to_vec())
                .map_err(|_| "key is not valid UTF-8".to_string())?;
            let value_len = r.u32()? as usize;
            let value_bytes = r.take(value_len)?;
            let mut vr = Reader {
                bytes: value_bytes,
                pos: 0,
            };
            let value = if engine_major == 3 {
                g3_variant(&mut vr, 0)?
            } else {
                g4_variant(&mut vr, 0)?
            };
            if vr.pos != value_bytes.len() {
                return Err(format!(
                    "variant consumed {} of its {value_len} frame bytes",
                    vr.pos
                ));
            }
            Ok((key, value))
        })();
        match result {
            Ok((key, value)) => entries.push((key, value)),
            Err(e) => {
                stop = Some(format!(
                    "entry {} at byte {entry_start}: {e}",
                    entries.len() + 1
                ));
                break;
            }
        }
    }
    let class = if stop.is_none() && r.pos == bytes.len() {
        "parsed"
    } else if !entries.is_empty() {
        "partial"
    } else {
        "failed"
    };
    let stop = stop.or_else(|| {
        if class == "parsed" {
            None
        } else {
            Some(format!(
                "walk ended at byte {} of {} with {} entries unaccounted",
                r.pos,
                bytes.len(),
                count.saturating_sub(entries.len())
            ))
        }
    });
    ProjectSettings {
        entries,
        class,
        stop,
    }
}

// ---------------------------------------------------------------------
// Resource UIDs
// ---------------------------------------------------------------------

/// Godot's UID text encoding (ResourceUID): base 34 — letters
/// `a`–`y` carry 0–24 and digits `0`–`8` carry 25–33. An upstream
/// off-by-one (`char_count = 'z' - 'a'`, GH-83843) makes `z` and
/// `9` unencodable; the quirk is load-bearing and kept exactly.
/// Decode a UID body (the part after `uid://`) to its integer id.
/// Errors name the offending character.
pub fn uid_text_to_id(text: &str) -> Result<i64, String> {
    let mut uid: u64 = 0;
    for c in text.chars() {
        uid = uid.wrapping_mul(34);
        let v = match c {
            'a'..='y' => c as u64 - 'a' as u64,
            '0'..='8' => c as u64 - '0' as u64 + 25,
            other => {
                return Err(format!(
                    "character '{other}' cannot appear in a Godot UID (alphabet is a-y, 0-8)"
                ));
            }
        };
        uid = uid.wrapping_add(v);
    }
    Ok((uid & 0x7FFF_FFFF_FFFF_FFFF) as i64)
}

/// Encode an integer id to its UID body.
pub fn uid_id_to_text(id: i64) -> String {
    if id < 0 {
        return "<invalid>".to_string();
    }
    let mut v = id as u64;
    let mut chars: Vec<char> = Vec::new();
    loop {
        let c = (v % 34) as u32;
        let ch = if c < 25 {
            char::from_u32('a' as u32 + c).unwrap_or('?')
        } else {
            char::from_u32('0' as u32 + (c - 25)).unwrap_or('?')
        };
        chars.push(ch);
        v /= 34;
        if v == 0 {
            break;
        }
    }
    chars.iter().rev().collect()
}

/// Parse `.godot/uid_cache.bin`: u32 count, then per entry a u64
/// id and a length-prefixed path. The walk must end exactly at
/// EOF; a trailing byte is a named error.
pub fn parse_uid_cache(bytes: &[u8]) -> Result<Vec<(i64, String)>, String> {
    let mut r = Reader { bytes, pos: 0 };
    let count = r.u32()? as usize;
    if count > 1_000_000 {
        return Err(format!("uid cache count {count} beyond bound"));
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let b = r.take(8)?;
        let id = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
        let len = r.u32()? as usize;
        let raw = r.take(len)?;
        let path = String::from_utf8(raw.to_vec())
            .map_err(|_| "uid cache path is not valid UTF-8".to_string())?;
        out.push(((id & 0x7FFF_FFFF_FFFF_FFFF) as i64, path));
    }
    if r.pos != bytes.len() {
        return Err(format!(
            "uid cache walk ended at byte {} of {}",
            r.pos,
            bytes.len()
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uid_round_trip_and_corpus_pairs() {
        // (text, id) pairs cross-checked on the SlutMaker specimen
        // between .import files and uid_cache.bin (G-T16 census).
        let pairs: [(&str, i64); 4] = [
            ("bp5odbvcr66g5", 3502040151244911214),
            ("cjhroij0aao1v", 5420049229624554017),
            ("sxoqbrqynikk", 1311758563973751206),
            ("dl01c2652l514", 7984532455767894161),
        ];
        for (text, id) in pairs {
            assert_eq!(uid_text_to_id(text).unwrap(), id, "decode {text}");
            assert_eq!(uid_id_to_text(id), text, "encode {id}");
        }
    }

    #[test]
    fn uid_rejects_z_and_9() {
        assert!(uid_text_to_id("z").is_err());
        assert!(uid_text_to_id("ab9").is_err());
    }
}
