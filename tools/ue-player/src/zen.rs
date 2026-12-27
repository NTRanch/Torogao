//! Zen package front-ends: two dialects, one export core.
//!
//! `zen-package/1` (UE5-era) follows fathom's proven layout
//! (uasset.rs): 60-byte fixed header + 8-byte prefix, name map
//! at byte 68, seven section offsets at [24..52], name count
//! at [52], name string bytes at [56]; export map is the third
//! section, bundle entries the fourth; payloads sit in the
//! same chunk at header_size + cooked offset.
//!
//! `zen-package/0` (UE4.27-era) was derived firsthand in the
//! G-T13 Stage-0 census from HypnoGen's map chunk and
//! confirmed byte-exact on a second specimen (Entry.umap):
//! 60-byte header, name map at byte 60 (no prefix), five
//! section offsets at [24..44], name count at [44], name
//! string bytes at [48], and field [20] holds the payload
//! base — payloads tile the chunk after the header in cooked
//! order at header_size + (cooked - [20]).
//!
//! Export entries are the same 72-byte layout in both
//! dialects: cooked offset, serial size, name index/number,
//! then outer / class / super / template references. A
//! reference is u64::MAX for none (the package, for outer),
//! a local export ordinal when below the export count, and
//! otherwise a script-import hash, reported raw and never
//! reversed.

use crate::err::{Result, UeError};

pub const MAX_NAMES: u64 = 1_000_000;
pub const MAX_EXPORTS: u64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Zen0,
    Zen1,
}

impl Dialect {
    pub fn label(&self) -> &'static str {
        match self {
            Dialect::Zen0 => "zen-package/0",
            Dialect::Zen1 => "zen-package/1",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ref {
    Null,
    Local(usize),
    Script(u64),
}

#[derive(Debug, Clone)]
pub struct Export {
    pub name: String,
    pub outer: Ref,
    pub class: Ref,
    pub super_: Ref,
    pub template: Ref,
    pub cooked_offset: u64,
    pub serial_size: u64,
    pub payload: (usize, usize),
}

#[derive(Debug)]
pub struct Package {
    pub dialect: Dialect,
    pub name: String,
    pub exports: Vec<Export>,
    pub bundle: Vec<(u32, u32)>,
    pub header_size: usize,
}

fn u32_at(b: &[u8], off: usize) -> Result<u32> {
    if off + 4 > b.len() {
        return Err(UeError::Truncated {
            section: "zen header",
            needed: off + 4,
            have: b.len(),
        });
    }
    Ok(u32::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
    ]))
}

fn u64_at(b: &[u8], off: usize) -> Result<u64> {
    if off + 8 > b.len() {
        return Err(UeError::Truncated {
            section: "zen export entry",
            needed: off + 8,
            have: b.len(),
        });
    }
    Ok(u64::from_le_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ]))
}

/// Parse a name map starting at `start`: one u64 hash per name,
/// one big-endian u16 length per name (0x8000 = UTF-16LE, low
/// 15 bits = character count), then the concatenated bytes.
/// Returns the names and the end offset; the consumed string
/// bytes must equal `string_bytes` exactly.
fn parse_name_map(
    b: &[u8],
    start: usize,
    count: usize,
    string_bytes: usize,
) -> Result<(Vec<String>, usize)> {
    let lengths_at = start + 8 * count;
    let strings_at = lengths_at + 2 * count;
    if strings_at > b.len() {
        return Err(UeError::Truncated {
            section: "zen name map",
            needed: strings_at,
            have: b.len(),
        });
    }
    let mut names = Vec::with_capacity(count);
    let mut pos = strings_at;
    for i in 0..count {
        let raw = u16::from_be_bytes([b[lengths_at + 2 * i], b[lengths_at + 2 * i + 1]]);
        let wide = raw & 0x8000 != 0;
        let chars = (raw & 0x7FFF) as usize;
        let byte_len = if wide { chars * 2 } else { chars };
        if pos + byte_len > b.len() {
            return Err(UeError::Truncated {
                section: "zen name strings",
                needed: pos + byte_len,
                have: b.len(),
            });
        }
        let slice = &b[pos..pos + byte_len];
        let name = if wide {
            let units: Vec<u16> = slice
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            String::from_utf16(&units)
                .map_err(|_| UeError::MalformedPackage("name is invalid UTF-16".to_string()))?
        } else {
            String::from_utf8(slice.to_vec())
                .map_err(|_| UeError::MalformedPackage("name is invalid UTF-8".to_string()))?
        };
        names.push(name);
        pos += byte_len;
    }
    if pos - strings_at != string_bytes {
        return Err(UeError::MalformedPackage(format!(
            "name strings consumed {} bytes against a {string_bytes}-byte field",
            pos - strings_at
        )));
    }
    Ok((names, pos))
}

fn render_name(names: &[String], index: u32, number: u32) -> Result<String> {
    let base = names
        .get(index as usize)
        .ok_or_else(|| UeError::MalformedPackage(format!("name index {index} out of range")))?;
    if number == 0 {
        Ok(base.clone())
    } else {
        Ok(format!("{base}_{}", number - 1))
    }
}

fn resolve_ref(value: u64, export_count: usize) -> Ref {
    if value == u64::MAX {
        Ref::Null
    } else if value < export_count as u64 {
        Ref::Local(value as usize)
    } else {
        Ref::Script(value)
    }
}

fn parse_exports(
    b: &[u8],
    start: usize,
    end: usize,
    names: &[String],
    header_size: usize,
    payload_base: u64,
) -> Result<Vec<Export>> {
    if end < start || (end - start) % 72 != 0 {
        return Err(UeError::MalformedPackage(
            "export map size is not a multiple of 72".to_string(),
        ));
    }
    let count = (end - start) / 72;
    if count as u64 > MAX_EXPORTS {
        return Err(UeError::CountOverCap {
            what: "export",
            count: count as u64,
            cap: MAX_EXPORTS,
        });
    }
    let mut exports = Vec::with_capacity(count);
    for i in 0..count {
        let base = start + 72 * i;
        let cooked_offset = u64_at(b, base)?;
        let serial_size = u64_at(b, base + 8)?;
        let name = render_name(names, u32_at(b, base + 16)?, u32_at(b, base + 20)?)?;
        let outer = resolve_ref(u64_at(b, base + 24)?, count);
        let class = resolve_ref(u64_at(b, base + 32)?, count);
        let super_ = resolve_ref(u64_at(b, base + 40)?, count);
        let template = resolve_ref(u64_at(b, base + 48)?, count);
        if cooked_offset < payload_base {
            return Err(UeError::MalformedPackage(format!(
                "export {i} cooked offset {cooked_offset} below payload base {payload_base}"
            )));
        }
        let rel = (cooked_offset - payload_base) as usize;
        let payload_start = header_size
            .checked_add(rel)
            .ok_or_else(|| UeError::MalformedPackage("payload offset overflow".to_string()))?;
        let payload_end = payload_start
            .checked_add(serial_size as usize)
            .ok_or_else(|| UeError::MalformedPackage("payload size overflow".to_string()))?;
        if payload_end > b.len() {
            return Err(UeError::MalformedPackage(format!(
                "export {i} payload [{payload_start}, {payload_end}) overruns the {}-byte chunk",
                b.len()
            )));
        }
        exports.push(Export {
            name,
            outer,
            class,
            super_,
            template,
            cooked_offset,
            serial_size,
            payload: (payload_start, payload_end),
        });
    }
    Ok(exports)
}

fn parse_bundle(
    b: &[u8],
    start: usize,
    end: usize,
    export_count: usize,
) -> Result<Vec<(u32, u32)>> {
    if end < start || (end - start) % 8 != 0 {
        return Err(UeError::MalformedPackage(
            "bundle section size is not a multiple of 8".to_string(),
        ));
    }
    let mut bundle = Vec::with_capacity((end - start) / 8);
    for off in (start..end).step_by(8) {
        let export_index = u32_at(b, off)?;
        let command = u32_at(b, off + 4)?;
        if export_index as usize >= export_count {
            return Err(UeError::MalformedPackage(format!(
                "bundle entry names export {export_index} of {export_count}"
            )));
        }
        if command > 1 {
            return Err(UeError::MalformedPackage(format!(
                "bundle command {command} is not create (0) or serialize (1)"
            )));
        }
        bundle.push((export_index, command));
    }
    Ok(bundle)
}

fn parse_zen0(b: &[u8]) -> Result<Package> {
    if b.len() < 60 || u32_at(b, 0)? != 0 {
        return Err(UeError::NotZenPackage(
            "zen-package/0 header does not open".to_string(),
        ));
    }
    let header_size = u32_at(b, 4)? as usize;
    if header_size < 60 || header_size > b.len() {
        return Err(UeError::MalformedPackage(
            "header size outside the chunk".to_string(),
        ));
    }
    let name_count = u32_at(b, 44)? as u64;
    if name_count == 0 || name_count > MAX_NAMES {
        return Err(UeError::CountOverCap {
            what: "name",
            count: name_count,
            cap: MAX_NAMES,
        });
    }
    let name_bytes = u32_at(b, 48)? as usize;
    let (names, name_end) = parse_name_map(b, 60, name_count as usize, name_bytes)?;
    let offsets: Vec<usize> = (0..5)
        .map(|i| u32_at(b, 24 + 4 * i).map(|v| v as usize))
        .collect::<Result<_>>()?;
    if offsets[0] != name_end {
        return Err(UeError::MalformedPackage(format!(
            "name map ends at {name_end}, first section offset says {}",
            offsets[0]
        )));
    }
    for w in offsets.windows(2) {
        if w[0] > w[1] {
            return Err(UeError::MalformedPackage(
                "section offsets decrease".to_string(),
            ));
        }
    }
    if offsets[4] > header_size {
        return Err(UeError::MalformedPackage(
            "last section overruns the header".to_string(),
        ));
    }
    let payload_base = u32_at(b, 20)? as u64;
    let exports = parse_exports(b, offsets[2], offsets[3], &names, header_size, payload_base)?;
    let bundle = parse_bundle(b, offsets[3], offsets[4], exports.len())?;
    let name = render_name(&names, u32_at(b, 8)?, u32_at(b, 12)?)?;
    Ok(Package {
        dialect: Dialect::Zen0,
        name,
        exports,
        bundle,
        header_size,
    })
}

fn parse_zen1(b: &[u8]) -> Result<Package> {
    if b.len() < 68 || u32_at(b, 0)? != 0 {
        return Err(UeError::NotZenPackage(
            "zen-package/1 header does not open".to_string(),
        ));
    }
    let header_size = u32_at(b, 4)? as usize;
    if header_size < 68 || header_size > b.len() {
        return Err(UeError::MalformedPackage(
            "header size outside the chunk".to_string(),
        ));
    }
    let name_count = u32_at(b, 52)? as u64;
    if name_count == 0 || name_count > MAX_NAMES {
        return Err(UeError::CountOverCap {
            what: "name",
            count: name_count,
            cap: MAX_NAMES,
        });
    }
    let name_bytes = u32_at(b, 56)? as usize;
    let (names, name_end) = parse_name_map(b, 68, name_count as usize, name_bytes)?;
    let offsets: Vec<usize> = (0..7)
        .map(|i| u32_at(b, 24 + 4 * i).map(|v| v as usize))
        .collect::<Result<_>>()?;
    for w in offsets.windows(2) {
        if w[0] > w[1] {
            return Err(UeError::MalformedPackage(
                "section offsets decrease".to_string(),
            ));
        }
    }
    if offsets[6] > header_size || offsets[0] < name_end {
        return Err(UeError::MalformedPackage(
            "sections inconsistent with the name map or header".to_string(),
        ));
    }
    // Measured shape: export map is the third section, bundle
    // entries the fourth. If that shape does not validate, scan
    // the remaining section pairs before refusing.
    let attempt = |k: usize| -> Result<Package> {
        let exports = parse_exports(b, offsets[k], offsets[k + 1], &names, header_size, 0)?;
        if exports.is_empty() {
            return Err(UeError::MalformedPackage("empty export map".to_string()));
        }
        let bundle = parse_bundle(b, offsets[k + 1], offsets[k + 2], exports.len())?;
        let name = render_name(&names, u32_at(b, 8)?, u32_at(b, 12)?)?;
        Ok(Package {
            dialect: Dialect::Zen1,
            name,
            exports,
            bundle,
            header_size,
        })
    };
    match attempt(2) {
        Ok(pkg) => Ok(pkg),
        Err(first) => {
            for k in [0usize, 1, 3, 4] {
                if let Ok(pkg) = attempt(k) {
                    return Ok(pkg);
                }
            }
            Err(first)
        }
    }
}

/// Parse a package chunk in either dialect.
pub fn parse_package(b: &[u8]) -> Result<Package> {
    match parse_zen0(b) {
        Ok(pkg) => Ok(pkg),
        Err(e0) => match parse_zen1(b) {
            Ok(pkg) => Ok(pkg),
            Err(e1) => Err(UeError::NotZenPackage(format!(
                "zen-package/0: {e0}; zen-package/1: {e1}"
            ))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Builder {
        bytes: Vec<u8>,
    }

    impl Builder {
        fn u32(&mut self, v: u32) {
            self.bytes.extend_from_slice(&v.to_le_bytes());
        }
    }

    fn name_map(names: &[&str]) -> (Vec<u8>, usize) {
        let mut out = Vec::new();
        out.extend(std::iter::repeat_n(0u8, 8 * names.len()));
        let mut string_bytes = 0usize;
        for n in names {
            out.extend_from_slice(&(n.len() as u16).to_be_bytes());
            string_bytes += n.len();
        }
        for n in names {
            out.extend_from_slice(n.as_bytes());
        }
        (out, string_bytes)
    }

    #[allow(clippy::too_many_arguments)]
    fn export_entry(
        cooked: u64,
        size: u64,
        name: u32,
        number: u32,
        outer: u64,
        class: u64,
        super_: u64,
        template: u64,
    ) -> Vec<u8> {
        let mut e = Vec::new();
        e.extend_from_slice(&cooked.to_le_bytes());
        e.extend_from_slice(&size.to_le_bytes());
        e.extend_from_slice(&name.to_le_bytes());
        e.extend_from_slice(&number.to_le_bytes());
        e.extend_from_slice(&outer.to_le_bytes());
        e.extend_from_slice(&class.to_le_bytes());
        e.extend_from_slice(&super_.to_le_bytes());
        e.extend_from_slice(&template.to_le_bytes());
        e.extend_from_slice(&[0u8; 16]);
        e
    }

    /// zen-package/0: names [Pkg, Thing, Default__Thing,
    /// /Game/Pkg]; export 0 = Thing (class = script hash),
    /// export 1 = its Default__ (class = local 0).
    fn synthetic_zen0() -> Vec<u8> {
        let names = ["Pkg", "Thing", "Default__Thing", "/Game/Pkg"];
        let (map, string_bytes) = name_map(&names);
        let name_end = 60 + map.len();
        let section_a_end = name_end + 24;
        let export_map = section_a_end;
        let bundle_at = export_map + 2 * 72;
        let graph_at = bundle_at + 4 * 8;
        let header_size = graph_at + 31;
        let mut b = Builder { bytes: Vec::new() };
        b.u32(0); // bitfield
        b.u32(header_size as u32);
        b.u32(3); // package name index
        b.u32(0); // package name number
        b.u32(0x8002_2200); // flags-like word
        b.u32(5000); // payload base
        b.u32(name_end as u32);
        b.u32(section_a_end as u32);
        b.u32(export_map as u32);
        b.u32(bundle_at as u32);
        b.u32(graph_at as u32);
        b.u32(names.len() as u32); // name count @44
        b.u32(string_bytes as u32); // name bytes @48
        b.u32(0); // @52
        b.u32(0); // @56
        assert_eq!(b.bytes.len(), 60);
        b.bytes.extend_from_slice(&map);
        b.bytes.extend(std::iter::repeat_n(0u8, 24));
        b.bytes.extend_from_slice(&export_entry(
            5000,
            3,
            1,
            0,
            u64::MAX,
            0xABCD,
            u64::MAX,
            u64::MAX,
        ));
        b.bytes.extend_from_slice(&export_entry(
            5003,
            2,
            2,
            0,
            u64::MAX,
            0,
            u64::MAX,
            u64::MAX,
        ));
        for (ei, cmd) in [(0u32, 0u32), (0, 1), (1, 0), (1, 1)] {
            b.u32(ei);
            b.u32(cmd);
        }
        b.bytes.extend(std::iter::repeat_n(0u8, 31));
        assert_eq!(b.bytes.len(), header_size);
        b.bytes.extend_from_slice(b"abcde");
        b.bytes
    }

    #[test]
    fn zen0_specimen_parses() {
        let pkg = parse_package(&synthetic_zen0()).expect("zen0 parse");
        assert_eq!(pkg.dialect, Dialect::Zen0);
        assert_eq!(pkg.name, "/Game/Pkg");
        assert_eq!(pkg.exports.len(), 2);
        assert_eq!(pkg.exports[0].name, "Thing");
        assert_eq!(pkg.exports[0].class, Ref::Script(0xABCD));
        assert_eq!(pkg.exports[0].outer, Ref::Null);
        assert_eq!(pkg.exports[1].name, "Default__Thing");
        assert_eq!(pkg.exports[1].class, Ref::Local(0));
        assert_eq!(
            pkg.exports[0].payload,
            (pkg.header_size, pkg.header_size + 3)
        );
        assert_eq!(pkg.bundle.len(), 4);
    }

    /// zen-package/1: names [Map, World, /Game/Map]; one export
    /// (World, outer = package), payload right after header.
    fn synthetic_zen1() -> Vec<u8> {
        let names = ["Map", "World", "/Game/Map"];
        let (map, string_bytes) = name_map(&names);
        let name_end = 68 + map.len();
        let o0 = name_end + 10;
        let o1 = o0 + 16;
        let o2 = o1 + 8;
        let o3 = o2 + 72;
        let o4 = o3 + 16;
        let o5 = o4 + 8;
        let o6 = o5 + 8;
        let header_size = o6 + 4;
        let mut b = Builder { bytes: Vec::new() };
        b.u32(0);
        b.u32(header_size as u32);
        b.u32(2); // package name index
        b.u32(0);
        b.u32(0x8002_2200);
        b.u32(0); // @20 raw in v1
        for o in [o0, o1, o2, o3, o4, o5, o6] {
            b.u32(o as u32);
        }
        b.u32(names.len() as u32); // @52
        b.u32(string_bytes as u32); // @56
        b.u32(0); // @60
        b.u32(0); // @64
        assert_eq!(b.bytes.len(), 68);
        b.bytes.extend_from_slice(&map);
        b.bytes.resize(o2, 0);
        b.bytes.extend_from_slice(&export_entry(
            0,
            4,
            1,
            0,
            u64::MAX,
            0x1234,
            u64::MAX,
            u64::MAX,
        ));
        assert_eq!(b.bytes.len(), o3);
        for (ei, cmd) in [(0u32, 0u32), (0, 1)] {
            b.u32(ei);
            b.u32(cmd);
        }
        b.bytes.resize(header_size, 0);
        b.bytes.extend_from_slice(b"wxyz");
        b.bytes
    }

    #[test]
    fn zen1_specimen_parses() {
        let pkg = parse_package(&synthetic_zen1()).expect("zen1 parse");
        assert_eq!(pkg.dialect, Dialect::Zen1);
        assert_eq!(pkg.name, "/Game/Map");
        assert_eq!(pkg.exports.len(), 1);
        assert_eq!(pkg.exports[0].name, "World");
        assert_eq!(
            pkg.exports[0].payload,
            (pkg.header_size, pkg.header_size + 4)
        );
    }

    #[test]
    fn adversarial_packages_refused() {
        // Bitfield set.
        let mut bad = synthetic_zen0();
        bad[0] = 1;
        assert!(parse_package(&bad).is_err());
        // Truncated.
        let good = synthetic_zen0();
        assert!(parse_package(&good[..80]).is_err());
        // Export payload overruns the chunk.
        let mut bad = synthetic_zen0();
        let size_off = 60
            + name_map(&["Pkg", "Thing", "Default__Thing", "/Game/Pkg"])
                .0
                .len()
            + 24
            + 8;
        bad[size_off..size_off + 8].copy_from_slice(&9999u64.to_le_bytes());
        assert!(parse_package(&bad).is_err());
        // Not a package at all.
        assert!(matches!(
            parse_package(b"definitely not a zen package........"),
            Err(UeError::NotZenPackage(_))
        ));
    }
}
