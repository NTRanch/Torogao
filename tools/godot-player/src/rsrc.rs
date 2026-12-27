//! Binary resource reader (RSRC), per fathom's `godot_save.rs`
//! (the spec of record): header, string table, external/internal
//! resource tables, then each internal resource's class and
//! property walk in the binary Variant dialect. RSCC (compressed)
//! resources are refused by name with their compression mode —
//! the corpus specimens are plain RSRC, and the zlib-inflate route
//! of the bakin precedent is the named cure if one ever appears.

use crate::variant::Variant;

pub const VALUE_DEPTH_MAX: usize = 128;
pub const VALUE_ELEMENTS_MAX: usize = 1_000_000;

#[derive(Debug, Clone)]
pub struct ExtResource {
    pub class: String,
    pub path: String,
    pub uid: Option<u64>,
}

#[derive(Debug)]
pub struct Resource {
    pub path: String,
    pub class: String,
    pub properties: Vec<(String, Variant)>,
}

impl Resource {
    pub fn get(&self, name: &str) -> Option<&Variant> {
        self.properties
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
    }
}

#[derive(Debug)]
pub struct Rsrc {
    pub resource_type: String,
    pub engine: [u32; 2],
    pub format_version: u32,
    pub big_endian: bool,
    pub real_is_double: bool,
    pub uid: u64,
    pub script_class: Option<String>,
    pub ext_resources: Vec<ExtResource>,
    pub resources: Vec<Resource>,
}

struct BinReader<'a> {
    data: &'a [u8],
    pos: usize,
    big_endian: bool,
    real_is_double: bool,
    string_map: Vec<String>,
    ext_count: usize,
    int_paths: Vec<String>,
    ver_format: u32,
    using_named_scene_ids: bool,
}

impl<'a> BinReader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "offset overflow".to_string())?;
        let slice = self.data.get(self.pos..end).ok_or_else(|| {
            format!(
                "binary resource truncated at offset {} (need {n} bytes, {} remain)",
                self.pos,
                self.data.len().saturating_sub(self.pos)
            )
        })?;
        self.pos = end;
        Ok(slice)
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        let a = [b[0], b[1], b[2], b[3]];
        Ok(if self.big_endian {
            u32::from_be_bytes(a)
        } else {
            u32::from_le_bytes(a)
        })
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }
    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(if self.big_endian {
            u64::from_be_bytes(a)
        } else {
            u64::from_le_bytes(a)
        })
    }
    fn i64(&mut self) -> Result<i64, String> {
        Ok(self.u64()? as i64)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        let pair = [b[0], b[1]];
        Ok(if self.big_endian {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        })
    }
    fn f32(&mut self) -> Result<f32, String> {
        let b = self.take(4)?;
        let a = [b[0], b[1], b[2], b[3]];
        Ok(if self.big_endian {
            f32::from_be_bytes(a)
        } else {
            f32::from_le_bytes(a)
        })
    }
    fn f64(&mut self) -> Result<f64, String> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(if self.big_endian {
            f64::from_be_bytes(a)
        } else {
            f64::from_le_bytes(a)
        })
    }
    fn real(&mut self) -> Result<f64, String> {
        if self.real_is_double {
            self.f64()
        } else {
            Ok(self.f32()? as f64)
        }
    }
    fn reals(&mut self, n: usize) -> Result<Vec<f64>, String> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(self.real()?);
        }
        Ok(out)
    }
    fn unicode_string(&mut self) -> Result<String, String> {
        let len = self.u32()? as usize;
        if len > VALUE_ELEMENTS_MAX {
            return Err("binary resource string exceeds the length bound".to_string());
        }
        let raw = self.take(len)?.to_vec();
        let s = String::from_utf8(raw)
            .map_err(|_| "binary resource string is not UTF-8".to_string())?;
        Ok(s.trim_end_matches('\0').to_string())
    }
    fn table_string(&mut self) -> Result<String, String> {
        let id = self.u32()?;
        if id & 0x8000_0000 != 0 {
            let len = (id & 0x7FFF_FFFF) as usize;
            if len > VALUE_ELEMENTS_MAX {
                return Err("binary resource inline string exceeds the length bound".to_string());
            }
            let raw = self.take(len)?.to_vec();
            String::from_utf8(raw)
                .map_err(|_| "binary resource inline string is not UTF-8".to_string())
        } else {
            self.string_map
                .get(id as usize)
                .cloned()
                .ok_or_else(|| format!("string-table index {id} out of range"))
        }
    }
    fn advance_padding(&mut self, len: usize) -> Result<(), String> {
        let pad = (4 - (len % 4)) % 4;
        self.take(pad)?;
        Ok(())
    }

    /// One Variant in the RSRC binary dialect (type ids per
    /// fathom's `parse_variant`).
    pub fn parse_variant(&mut self, depth: usize) -> Result<Variant, String> {
        if depth > VALUE_DEPTH_MAX {
            return Err("binary variant nesting exceeds the depth bound".to_string());
        }
        let prop_type = self.u32()?;
        let v = match prop_type {
            1 => Variant::Nil,
            2 => Variant::Bool(self.u32()? != 0),
            3 => Variant::Int(self.i32()? as i64),
            40 => Variant::Int(self.i64()?),
            4 => Variant::Float(self.f32()? as f64),
            41 => Variant::Float(self.f64()?),
            5 => Variant::Str(self.unicode_string()?),
            44 => Variant::StringName(self.unicode_string()?),
            10 => {
                let r = self.reals(2)?;
                Variant::Vector2([r[0], r[1]])
            }
            45 => Variant::Vector2i([self.i32()? as i64, self.i32()? as i64]),
            11 => {
                let r = self.reals(4)?;
                Variant::Rect2([r[0], r[1], r[2], r[3]])
            }
            46 => Variant::Rect2i([
                self.i32()? as i64,
                self.i32()? as i64,
                self.i32()? as i64,
                self.i32()? as i64,
            ]),
            12 => {
                let r = self.reals(3)?;
                Variant::Vector3([r[0], r[1], r[2]])
            }
            47 => Variant::Vector3i([self.i32()? as i64, self.i32()? as i64, self.i32()? as i64]),
            50 => {
                let r = self.reals(4)?;
                Variant::Vector4([r[0], r[1], r[2], r[3]])
            }
            51 => Variant::Vector4i([
                self.i32()? as i64,
                self.i32()? as i64,
                self.i32()? as i64,
                self.i32()? as i64,
            ]),
            13 => {
                let r = self.reals(4)?;
                Variant::Plane([r[0], r[1], r[2], r[3]])
            }
            14 => {
                let r = self.reals(4)?;
                Variant::Quaternion([r[0], r[1], r[2], r[3]])
            }
            15 => {
                let r = self.reals(6)?;
                Variant::Aabb([r[0], r[1], r[2], r[3], r[4], r[5]])
            }
            18 => {
                let r = self.reals(6)?;
                Variant::Transform2d([r[0], r[1], r[2], r[3], r[4], r[5]])
            }
            16 => {
                let r = self.reals(9)?;
                Variant::Basis([r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7], r[8]])
            }
            17 => {
                let r = self.reals(12)?;
                Variant::Transform3d([
                    r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7], r[8], r[9], r[10], r[11],
                ])
            }
            52 => {
                let r = self.reals(16)?;
                let mut a = [0.0; 16];
                a.copy_from_slice(&r);
                Variant::Projection(a)
            }
            20 => {
                // Color is always single-precision.
                Variant::Color([
                    self.f32()? as f64,
                    self.f32()? as f64,
                    self.f32()? as f64,
                    self.f32()? as f64,
                ])
            }
            22 => {
                let name_count = self.u16()? as usize;
                let mut subname_count = self.u16()? as u32;
                let absolute = subname_count & 0x8000 != 0;
                subname_count &= 0x7FFF;
                if self.ver_format < 3 {
                    subname_count += 1;
                }
                if name_count + subname_count as usize > VALUE_ELEMENTS_MAX {
                    return Err("NodePath exceeds the element bound".to_string());
                }
                let mut names = Vec::with_capacity(name_count);
                for _ in 0..name_count {
                    names.push(self.table_string()?);
                }
                let mut subnames = Vec::with_capacity(subname_count as usize);
                for _ in 0..subname_count {
                    subnames.push(self.table_string()?);
                }
                Variant::NodePath {
                    names,
                    subnames,
                    absolute,
                }
            }
            23 => Variant::Rid(self.u32()? as u64),
            24 => {
                let objtype = self.u32()?;
                match objtype {
                    0 => Variant::ObjectNull,
                    1 => {
                        let class = self.unicode_string()?;
                        let path = self.unicode_string()?;
                        Variant::ObjectExternal { class, path }
                    }
                    2 => {
                        let index = self.u32()? as usize;
                        if self.using_named_scene_ids {
                            // The scene model resolves the index
                            // through int_paths; keep the index and
                            // let the caller name it.
                            let _ = self.int_paths.get(index).ok_or_else(|| {
                                format!("internal resource index {index} out of range")
                            })?;
                        }
                        Variant::ObjectInternal(index)
                    }
                    3 => {
                        let index = self.u32()? as usize;
                        if index >= self.ext_count {
                            return Err(format!("external resource index {index} out of range"));
                        }
                        Variant::ObjectExternalIndex(index)
                    }
                    other => return Err(format!("unknown object sub-kind {other}")),
                }
            }
            25 | 42 | 43 => Variant::Opaque(prop_type),
            26 => {
                let len = (self.u32()? & 0x7FFF_FFFF) as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("dictionary exceeds the element bound".to_string());
                }
                let mut pairs = Vec::with_capacity(len);
                for _ in 0..len {
                    let k = self.parse_variant(depth + 1)?;
                    let val = self.parse_variant(depth + 1)?;
                    pairs.push((k, val));
                }
                Variant::Dict(pairs)
            }
            30 => {
                let len = (self.u32()? & 0x7FFF_FFFF) as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push(self.parse_variant(depth + 1)?);
                }
                Variant::Array(items)
            }
            31 => {
                let len = self.u32()? as usize;
                if len > 268_435_456 {
                    return Err("packed byte array exceeds the byte bound".to_string());
                }
                let raw = self.take(len)?.to_vec();
                self.advance_padding(len)?;
                Variant::PackedBytes(raw)
            }
            32 => {
                let len = self.u32()? as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("packed array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push(self.i32()?);
                }
                Variant::PackedI32(items)
            }
            48 => {
                let len = self.u32()? as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("packed array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push(self.i64()?);
                }
                Variant::PackedI64(items)
            }
            33 => {
                let len = self.u32()? as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("packed array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push(self.f32()?);
                }
                Variant::PackedF32(items)
            }
            49 => {
                let len = self.u32()? as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("packed array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push(self.f64()?);
                }
                Variant::PackedF64(items)
            }
            34 => {
                let len = self.u32()? as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("packed string array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push(self.unicode_string()?);
                }
                Variant::PackedStrings(items)
            }
            37 => {
                let len = self.u32()? as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("packed array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    let r = self.reals(2)?;
                    items.push([r[0], r[1]]);
                }
                Variant::PackedV2(items)
            }
            35 => {
                let len = self.u32()? as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("packed array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    let r = self.reals(3)?;
                    items.push([r[0], r[1], r[2]]);
                }
                Variant::PackedV3(items)
            }
            53 => {
                let len = self.u32()? as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("packed array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    let r = self.reals(4)?;
                    items.push([r[0], r[1], r[2], r[3]]);
                }
                Variant::PackedV4(items)
            }
            36 => {
                let len = self.u32()? as usize;
                if len > VALUE_ELEMENTS_MAX {
                    return Err("packed array exceeds the element bound".to_string());
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push([
                        self.f32()? as f64,
                        self.f32()? as f64,
                        self.f32()? as f64,
                        self.f32()? as f64,
                    ]);
                }
                Variant::PackedColors(items)
            }
            other => return Err(format!("unknown binary variant type id {other}")),
        };
        Ok(v)
    }
}

/// Parse a plain RSRC resource. RSCC input is refused by name
/// with its compression mode, read from the wrapper header when
/// legible.
pub fn parse(bytes: &[u8]) -> Result<Rsrc, String> {
    if bytes.starts_with(b"RSCC") {
        // FileAccessCompressed layout: mode is the u32 at offset 8
        // (after magic + original length u64 in Godot's writer,
        // big-endian field first per fathom's decompress_rscc —
        // we only name it, never decompress).
        let mode = if bytes.len() >= 12 {
            u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]])
        } else {
            0
        };
        return Err(format!(
            "RSCC compressed resource (mode {mode}) refused: compression is not read by this route"
        ));
    }
    if !bytes.starts_with(b"RSRC") {
        return Err("binary resource without RSRC/RSCC magic".to_string());
    }
    let mut r = BinReader {
        data: bytes,
        pos: 4,
        big_endian: false,
        real_is_double: false,
        string_map: Vec::new(),
        ext_count: 0,
        int_paths: Vec::new(),
        ver_format: 0,
        using_named_scene_ids: false,
    };
    let big_endian = r.u32()? != 0;
    r.big_endian = big_endian;
    let use_real64 = r.u32()? != 0;
    let ver_major = r.u32()?;
    let ver_minor = r.u32()?;
    let ver_format = r.u32()?;
    r.ver_format = ver_format;
    if ver_format > 6 || ver_major > 4 {
        return Err(format!(
            "binary resource format {ver_format} / engine {ver_major}.{ver_minor} is newer than this reader implements"
        ));
    }
    let resource_type = r.unicode_string()?;
    let _importmd_ofs = r.u64()?;
    let flags = r.u32()?;
    r.using_named_scene_ids = flags & 1 != 0;
    let using_uids = flags & 2 != 0;
    r.real_is_double = use_real64 || (flags & 4 != 0);
    let uid = r.u64()?;
    let script_class = if flags & 8 != 0 {
        Some(r.unicode_string()?)
    } else {
        None
    };
    for _ in 0..11 {
        r.u32()?;
    }
    let string_count = r.u32()? as usize;
    if string_count > VALUE_ELEMENTS_MAX {
        return Err("string table exceeds the element bound".to_string());
    }
    for _ in 0..string_count {
        let s = r.unicode_string()?;
        r.string_map.push(s);
    }
    let ext_count = r.u32()? as usize;
    if ext_count > VALUE_ELEMENTS_MAX {
        return Err("external resource table exceeds the element bound".to_string());
    }
    r.ext_count = ext_count;
    let mut ext_resources = Vec::with_capacity(ext_count);
    for _ in 0..ext_count {
        let class = r.unicode_string()?;
        let path = r.unicode_string()?;
        let uid = if using_uids { Some(r.u64()?) } else { None };
        ext_resources.push(ExtResource { class, path, uid });
    }
    let int_count = r.u32()? as usize;
    if int_count > VALUE_ELEMENTS_MAX {
        return Err("internal resource table exceeds the element bound".to_string());
    }
    let mut int_table: Vec<(String, u64)> = Vec::with_capacity(int_count);
    for _ in 0..int_count {
        let p = r.unicode_string()?;
        let off = r.u64()?;
        r.int_paths.push(p.clone());
        int_table.push((p, off));
    }
    let mut resources = Vec::with_capacity(int_count);
    for (path, offset) in &int_table {
        let off = *offset as usize;
        if off >= bytes.len() {
            return Err(format!(
                "internal resource '{path}' offset {off} is out of bounds"
            ));
        }
        r.pos = off;
        let class = r.unicode_string()?;
        let prop_count = r.u32()? as usize;
        if prop_count > VALUE_ELEMENTS_MAX {
            return Err("property count exceeds the element bound".to_string());
        }
        let mut properties = Vec::with_capacity(prop_count);
        for _ in 0..prop_count {
            let name = r.table_string()?;
            let value = r.parse_variant(0)?;
            properties.push((name, value));
        }
        resources.push(Resource {
            path: path.clone(),
            class,
            properties,
        });
    }
    Ok(Rsrc {
        resource_type,
        engine: [ver_major, ver_minor],
        format_version: ver_format,
        big_endian,
        real_is_double: r.real_is_double,
        uid,
        script_class,
        ext_resources,
        resources,
    })
}
