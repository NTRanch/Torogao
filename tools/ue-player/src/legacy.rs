//! Legacy package front-end (G-T17 stage two): parse a
//! legacy `.uasset`/`.umap` package's `FPackageFileSummary`
//! per fathom's `uasset.rs` `parse_summary` layouts, then
//! the name map and export map the summary points at.
//!
//! The layout is chosen by peeking the legacy version at
//! bytes [4..8]: ≤ −8 → `ue5_package_name`, otherwise
//! `legacy_folder` (fathom's rule). Both layouts are proven
//! unversioned only, so version-gated fields are absent; a
//! package whose name table does not parse to printable
//! strings under its layout is refused rather than misread.
//! Export/import strides are derived per file from
//! neighbouring map offsets, as in fathom.
//!
//! Composition order for a level package is the export map
//! order. Payloads are unversioned property streams:
//! inventoried (offset, size, SHA-1 in the trace), never
//! decoded — value decoding needs a class schema (.usmap),
//! which is the GAPS2-A3 leg, not this one.

use crate::err::{Result, UeError};

pub const UASSET_MAGIC: u32 = 0x9E2A_83C1;
const MAX_NAMES: i64 = 1_000_000;
const MAX_EXPORTS: i64 = 1_000_000;
const MAX_IMPORTS: i64 = 1_000_000;
const MAX_NAME_BYTES: i64 = 16 * 1024 * 1024;
const MAX_CUSTOM_VERSIONS: i32 = 4096;

fn bad(msg: impl Into<String>) -> UeError {
    UeError::MalformedPackage(msg.into())
}

/// One export-map row.
#[derive(Debug, Clone)]
pub struct LegacyExport {
    pub name: String,
    /// Package indices: negative = import (−index−1),
    /// positive = export (index−1), zero = none.
    pub outer: i32,
    pub class: i32,
    pub super_: i32,
    pub template: i32,
    pub serial_size: i64,
    pub serial_offset: i64,
    /// The payload's byte range in the package.
    pub payload: (usize, usize),
}

/// One import-map row. The class facts are carried for
/// census parity with fathom's import rows; the trace
/// resolves an import by its object name, as fathom's
/// export rows do.
#[derive(Debug, Clone)]
pub struct LegacyImport {
    pub name: String,
    #[allow(dead_code)]
    pub class_name: String,
    #[allow(dead_code)]
    pub class_package: String,
}

/// A parsed legacy package summary + maps.
#[derive(Debug)]
pub struct LegacyPackage {
    pub name: String,
    /// `legacy_folder` or `ue5_package_name` (fathom's
    /// layout names).
    pub layout: &'static str,
    pub legacy_version: i32,
    pub total_header_size: i32,
    pub names: Vec<String>,
    pub imports: Vec<LegacyImport>,
    pub exports: Vec<LegacyExport>,
}

impl LegacyPackage {
    pub fn dialect_label(&self) -> String {
        format!("legacy-uasset/{}", self.layout)
    }

    /// Resolve a package index to a display name: a local
    /// export's or an import's object name, `-` for none.
    pub fn resolve_index(&self, index: i32) -> String {
        if index > 0 {
            self.exports
                .get((index - 1) as usize)
                .map(|e| e.name.clone())
                .unwrap_or_else(|| format!("<export {}>", index - 1))
        } else if index < 0 {
            self.imports
                .get((-index - 1) as usize)
                .map(|i| i.name.clone())
                .unwrap_or_else(|| format!("<import {}>", -index - 1))
        } else {
            "-".to_string()
        }
    }

    /// The outer chain of an export as a path under the
    /// package name. Bounded: a chain that cycles or runs
    /// past the export count is refused.
    pub fn outer_path(&self, export: &LegacyExport) -> Result<String> {
        let mut parts: Vec<String> = Vec::new();
        let mut at = export.outer;
        let mut steps = 0usize;
        while at != 0 {
            if at > 0 {
                let outer = self
                    .exports
                    .get((at - 1) as usize)
                    .ok_or(UeError::OuterChain)?;
                parts.push(outer.name.clone());
                at = outer.outer;
            } else {
                parts.push(self.resolve_index(at));
                break;
            }
            steps += 1;
            if steps > self.exports.len() {
                return Err(UeError::OuterChain);
            }
        }
        parts.reverse();
        if parts.is_empty() {
            Ok(self.name.clone())
        } else {
            Ok(format!("{}/{}", self.name, parts.join("/")))
        }
    }
}

/// A little-endian cursor over the package bytes.
struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Cursor { bytes, pos: 0 }
    }

    fn u32(&mut self) -> Result<u32> {
        let end = self
            .pos
            .checked_add(4)
            .filter(|e| *e <= self.bytes.len())
            .ok_or_else(|| bad("uasset summary is truncated"))?;
        let value = u32::from_le_bytes(self.bytes[self.pos..end].try_into().expect("4 bytes"));
        self.pos = end;
        Ok(value)
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    fn skip(&mut self, count: usize) -> Result<()> {
        self.pos = self
            .pos
            .checked_add(count)
            .filter(|p| *p <= self.bytes.len())
            .ok_or_else(|| bad("uasset summary is truncated"))?;
        Ok(())
    }

    /// One FString (i32 length; negative = UTF-16LE).
    fn fstring(&mut self) -> Result<String> {
        let len = self.i32()?;
        if len == 0 {
            return Ok(String::new());
        }
        if len < 0 {
            let units = i64::from(len).unsigned_abs();
            if units > (MAX_NAME_BYTES as u64) / 2 {
                return Err(bad("uasset FString length over cap"));
            }
            let byte_len = (units as usize) * 2;
            let end = self
                .pos
                .checked_add(byte_len)
                .filter(|e| *e <= self.bytes.len())
                .ok_or_else(|| bad("uasset summary is truncated"))?;
            let slice = &self.bytes[self.pos..end];
            self.pos = end;
            let words: Vec<u16> = slice
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            let text = String::from_utf16(&words)
                .map_err(|_| bad("uasset FString is not valid UTF-16"))?;
            return Ok(text.strip_suffix('\0').unwrap_or(&text).to_string());
        }
        if i64::from(len) > MAX_NAME_BYTES {
            return Err(bad("uasset FString length over cap"));
        }
        let end = self
            .pos
            .checked_add(len as usize)
            .filter(|e| *e <= self.bytes.len())
            .ok_or_else(|| bad("uasset summary is truncated"))?;
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        let text =
            std::str::from_utf8(slice).map_err(|_| bad("uasset FString is not valid UTF-8"))?;
        Ok(text.strip_suffix('\0').unwrap_or(text).to_string())
    }
}

/// Resolve an FName index at byte offset `at` to its
/// string (fathom's `name_at`).
fn name_at(bytes: &[u8], names: &[String], at: usize) -> Option<String> {
    let slice = bytes.get(at..at + 4)?;
    let index = i32::from_le_bytes(slice.try_into().ok()?);
    if index < 0 {
        return None;
    }
    names.get(index as usize).cloned()
}

fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    let slice = bytes.get(at..at + 4)?;
    Some(i32::from_le_bytes(slice.try_into().ok()?))
}

fn i64_at(bytes: &[u8], at: usize) -> Option<i64> {
    let slice = bytes.get(at..at + 8)?;
    Some(i64::from_le_bytes(slice.try_into().ok()?))
}

/// Render an FName (index, number) pair: a nonzero number
/// appends `_{number-1}`, as in the Zen front-end.
fn render_name(names: &[String], at: usize, bytes: &[u8]) -> Option<String> {
    let base = name_at(bytes, names, at)?;
    let number = i32_at(bytes, at + 4).unwrap_or(0);
    if number > 0 {
        Some(format!("{base}_{}", number - 1))
    } else {
        Some(base)
    }
}

/// Parse the name table at `offset`: FString + hash word
/// per name; every name must be non-empty and printable
/// (fathom's validation rule).
fn parse_names(bytes: &[u8], offset: i32, count: i32) -> Result<Vec<String>> {
    if count < 0 || i64::from(count) > MAX_NAMES || offset < 0 {
        return Err(bad("uasset name count/offset out of bounds"));
    }
    let mut cursor = Cursor::new(bytes);
    cursor.pos = offset as usize;
    if cursor.pos > bytes.len() {
        return Err(bad("uasset name offset overruns the package"));
    }
    let mut names = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let name = cursor.fstring()?;
        if name.is_empty() || !name.chars().all(|ch| !ch.is_control() || ch == '\t') {
            return Err(bad(
                "uasset summary does not validate under the layout; version-gated summary fields beyond the corpus layouts are a named gap",
            ));
        }
        cursor.skip(4)?; // Per-name hash word.
        names.push(name);
    }
    Ok(names)
}

/// Derive a map's entry stride from neighbouring offsets
/// (fathom's `derive_stride`): the smallest offset strictly
/// greater than the map's (or the total header size),
/// divided by the entry count, must be integral and in
/// range.
fn derive_stride(
    map_offset: i32,
    count: i32,
    neighbours: &[i32],
    min: usize,
    max: usize,
) -> Option<usize> {
    if count <= 0 || map_offset < 0 {
        return None;
    }
    let mut best: Option<i32> = None;
    for candidate in neighbours {
        if *candidate > map_offset && best.is_none_or(|held| *candidate < held) {
            best = Some(*candidate);
        }
    }
    let end = best?;
    let span = (end as usize).checked_sub(map_offset as usize)?;
    if !span.is_multiple_of(count as usize) {
        return None;
    }
    let stride = span / count as usize;
    if (min..=max).contains(&stride) {
        Some(stride)
    } else {
        None
    }
}

/// Parse a legacy package. `fallback_name` (the container
/// path) names the package when the summary's own label is
/// empty, and is the trace's root either way the label
/// reads — the summary label is a folder/package string
/// whose form varies by layout, while the container path
/// is the stable identity.
pub fn parse_package(bytes: &[u8], fallback_name: &str) -> Result<LegacyPackage> {
    if bytes.len() < 8 {
        return Err(UeError::NotLegacyPackage(
            "package too small to carry a summary".to_string(),
        ));
    }
    let mut cursor = Cursor::new(bytes);
    if cursor.u32()? != UASSET_MAGIC {
        return Err(UeError::NotLegacyPackage(
            "target lacks the uasset package magic (C1 83 2A 9E)".to_string(),
        ));
    }
    let legacy_version = cursor.i32()?;
    let layout: &'static str = if legacy_version <= -8 {
        "ue5_package_name"
    } else {
        "legacy_folder"
    };
    if legacy_version <= -7 {
        cursor.u32()?; // UE5 version word.
    }
    cursor.i32()?; // UE4 version.
    cursor.i32()?; // Licensee version.
    let custom_count = cursor.i32()?;
    if !(0..=MAX_CUSTOM_VERSIONS).contains(&custom_count) {
        return Err(bad("uasset custom-version count out of bounds"));
    }
    cursor.skip((custom_count as usize) * 20)?;
    if layout == "ue5_package_name" {
        cursor.skip(20)?; // GUID + one word (opaque here).
    }
    let total_header_size = cursor.i32()?;
    if layout == "ue5_package_name" {
        cursor.skip(4)?; // One further word.
    }
    let label = cursor.fstring()?;
    cursor.u32()?; // Package flags.
    let name_count = cursor.i32()?;
    let name_offset = cursor.i32()?;
    let names = parse_names(bytes, name_offset, name_count)?;
    if layout == "ue5_package_name" {
        cursor.skip(8)?; // Soft-object-paths count/offset.
    }
    cursor.skip(8)?; // Gatherable-text count/offset.
    let export_count = cursor.i32()?;
    let export_offset = cursor.i32()?;
    let import_count = cursor.i32()?;
    let import_offset = cursor.i32()?;
    let depends_offset = cursor.i32()?;
    if export_count < 0
        || i64::from(export_count) > MAX_EXPORTS
        || import_count < 0
        || i64::from(import_count) > MAX_IMPORTS
    {
        return Err(bad("uasset export/import count out of bounds"));
    }
    let neighbours = [
        depends_offset,
        total_header_size,
        import_offset,
        export_offset,
    ];
    let import_stride =
        derive_stride(import_offset, import_count, &neighbours, 28, 40).unwrap_or(28);
    let mut imports = Vec::with_capacity(import_count as usize);
    for index in 0..import_count {
        let base = (import_offset as usize)
            .checked_add((index as usize) * import_stride)
            .ok_or_else(|| bad("uasset import map overruns the package"))?;
        let (Some(class_package), Some(class_name), Some(name)) = (
            name_at(bytes, &names, base),
            name_at(bytes, &names, base + 8),
            render_name(&names, base + 20, bytes),
        ) else {
            return Err(bad("uasset import map row does not validate"));
        };
        imports.push(LegacyImport {
            name,
            class_name,
            class_package,
        });
    }
    let exports = if export_count > 0 {
        let stride =
            derive_stride(export_offset, export_count, &neighbours, 44, 200).ok_or_else(|| {
                bad("uasset export map stride could not be derived from neighbouring offsets")
            })?;
        let mut rows = Vec::with_capacity(export_count as usize);
        for index in 0..export_count {
            let base = (export_offset as usize)
                .checked_add((index as usize) * stride)
                .ok_or_else(|| bad("uasset export map overruns the package"))?;
            let name = render_name(&names, base + 16, bytes)
                .ok_or_else(|| bad("uasset export map row does not validate"))?;
            let class = i32_at(bytes, base).unwrap_or(0);
            let super_ = i32_at(bytes, base + 4).unwrap_or(0);
            let template = i32_at(bytes, base + 8).unwrap_or(0);
            let outer = i32_at(bytes, base + 12).unwrap_or(0);
            let serial_size = i64_at(bytes, base + 28)
                .ok_or_else(|| bad("uasset export map row is truncated"))?;
            let serial_offset = i64_at(bytes, base + 36)
                .ok_or_else(|| bad("uasset export map row is truncated"))?;
            if serial_size < 0 || serial_offset < 0 {
                return Err(bad("uasset export declares a negative serial range"));
            }
            let start = serial_offset as usize;
            let end = start
                .checked_add(serial_size as usize)
                .filter(|e| *e <= bytes.len())
                .ok_or_else(|| bad("uasset export payload overruns the package"))?;
            rows.push(LegacyExport {
                name,
                outer,
                class,
                super_,
                template,
                serial_size,
                serial_offset,
                payload: (start, end),
            });
        }
        rows
    } else {
        Vec::new()
    };
    let name = if fallback_name.is_empty() {
        label
    } else {
        fallback_name.to_string()
    };
    Ok(LegacyPackage {
        name,
        layout,
        legacy_version,
        total_header_size,
        names,
        imports,
        exports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fstring(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&((s.len() + 1) as i32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
        out.push(0);
    }

    /// Build a synthetic package in one layout. Names:
    /// 0=None 1=/Script/Engine 2=Class 3=World 4=Map
    /// 5=PersistentLevel. One import (Class from
    /// /Script/Engine), two exports: World (class = the
    /// import, payload "abcd") and PersistentLevel (outer =
    /// World, payload "xy").
    fn build(legacy_version: i32) -> Vec<u8> {
        let ue5_layout = legacy_version <= -8;
        let names = [
            "None",
            "/Script/Engine",
            "Class",
            "World",
            "Map",
            "PersistentLevel",
        ];
        let mut summary: Vec<u8> = Vec::new();
        summary.extend_from_slice(&UASSET_MAGIC.to_le_bytes());
        summary.extend_from_slice(&legacy_version.to_le_bytes());
        if legacy_version <= -7 {
            summary.extend_from_slice(&0u32.to_le_bytes()); // UE5 word
        }
        summary.extend_from_slice(&0i32.to_le_bytes()); // UE4 version
        summary.extend_from_slice(&0i32.to_le_bytes()); // licensee
        summary.extend_from_slice(&0i32.to_le_bytes()); // custom count
        if ue5_layout {
            summary.extend_from_slice(&[0u8; 20]); // opaque block
        }
        let header_size_at = summary.len();
        summary.extend_from_slice(&0i32.to_le_bytes()); // total header size (patched)
        if ue5_layout {
            summary.extend_from_slice(&0u32.to_le_bytes()); // further word
        }
        fstring(&mut summary, "/Game/Map");
        summary.extend_from_slice(&0u32.to_le_bytes()); // flags
        let name_count_at = summary.len();
        summary.extend_from_slice(&0i32.to_le_bytes()); // name count (patched)
        summary.extend_from_slice(&0i32.to_le_bytes()); // name offset (patched)
        if ue5_layout {
            summary.extend_from_slice(&0i32.to_le_bytes()); // soft paths count
            summary.extend_from_slice(&0i32.to_le_bytes()); // soft paths offset
        }
        summary.extend_from_slice(&0i32.to_le_bytes()); // gatherable count
        summary.extend_from_slice(&0i32.to_le_bytes()); // gatherable offset
        let export_count_at = summary.len();
        summary.extend_from_slice(&2i32.to_le_bytes()); // export count
        summary.extend_from_slice(&0i32.to_le_bytes()); // export offset (patched)
        summary.extend_from_slice(&1i32.to_le_bytes()); // import count
        summary.extend_from_slice(&0i32.to_le_bytes()); // import offset (patched)
        summary.extend_from_slice(&0i32.to_le_bytes()); // depends offset (patched)

        // Name table.
        let name_offset = summary.len();
        let mut table: Vec<u8> = Vec::new();
        for n in &names {
            fstring(&mut table, n);
            table.extend_from_slice(&0u32.to_le_bytes());
        }
        summary.extend_from_slice(&table);
        // Import map: one 28-byte row.
        let import_offset = summary.len();
        let mut row = Vec::new();
        row.extend_from_slice(&1i32.to_le_bytes()); // class package name idx
        row.extend_from_slice(&0i32.to_le_bytes());
        row.extend_from_slice(&2i32.to_le_bytes()); // class name idx
        row.extend_from_slice(&0i32.to_le_bytes());
        row.extend_from_slice(&0i32.to_le_bytes()); // outer index
        row.extend_from_slice(&2i32.to_le_bytes()); // object name idx ("Class")
        row.extend_from_slice(&0i32.to_le_bytes());
        assert_eq!(row.len(), 28);
        summary.extend_from_slice(&row);
        // Export map: two 104-byte rows (UE4-era stride).
        let export_offset = summary.len();
        let payload_at = export_offset + 2 * 104;
        let mut exp = Vec::new();
        // World: class = import 0 -> package index -1.
        exp.extend_from_slice(&(-1i32).to_le_bytes()); // class
        exp.extend_from_slice(&0i32.to_le_bytes()); // super
        exp.extend_from_slice(&0i32.to_le_bytes()); // template
        exp.extend_from_slice(&0i32.to_le_bytes()); // outer (package)
        exp.extend_from_slice(&3i32.to_le_bytes()); // name idx "World"
        exp.extend_from_slice(&0i32.to_le_bytes()); // number
        exp.extend_from_slice(&0u32.to_le_bytes()); // flags
        exp.extend_from_slice(&4i64.to_le_bytes()); // serial size
        exp.extend_from_slice(&(payload_at as i64).to_le_bytes()); // serial offset
        exp.resize(104, 0);
        // PersistentLevel: outer = export 0 -> index 1.
        exp.extend_from_slice(&(-1i32).to_le_bytes());
        exp.extend_from_slice(&0i32.to_le_bytes());
        exp.extend_from_slice(&0i32.to_le_bytes());
        exp.extend_from_slice(&1i32.to_le_bytes()); // outer
        exp.extend_from_slice(&5i32.to_le_bytes()); // name idx
        exp.extend_from_slice(&0i32.to_le_bytes());
        exp.extend_from_slice(&0u32.to_le_bytes());
        exp.extend_from_slice(&2i64.to_le_bytes());
        exp.extend_from_slice(&((payload_at + 4) as i64).to_le_bytes());
        exp.resize(208, 0);
        summary.extend_from_slice(&exp);
        let total_header_size = summary.len();
        summary.extend_from_slice(b"abcdxy");
        // Patch the deferred fields.
        let patch = |bytes: &mut Vec<u8>, at: usize, v: i32| {
            bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        };
        patch(&mut summary, header_size_at, total_header_size as i32);
        patch(&mut summary, name_count_at, names.len() as i32);
        patch(&mut summary, name_count_at + 4, name_offset as i32);
        patch(&mut summary, export_count_at + 4, export_offset as i32);
        patch(&mut summary, export_count_at + 12, import_offset as i32);
        patch(&mut summary, export_count_at + 16, total_header_size as i32);
        summary
    }

    #[test]
    fn legacy_folder_layout_parses() {
        let pkg = parse_package(&build(-7), "Game/Content/Map").expect("legacy parse");
        assert_eq!(pkg.layout, "legacy_folder");
        assert_eq!(pkg.exports.len(), 2);
        assert_eq!(pkg.exports[0].name, "World");
        assert_eq!(pkg.exports[0].class, -1);
        assert_eq!(pkg.resolve_index(-1), "Class");
        assert_eq!(pkg.exports[1].name, "PersistentLevel");
        assert_eq!(pkg.exports[1].outer, 1);
        assert_eq!(
            pkg.outer_path(&pkg.exports[1]).expect("outer path"),
            "Game/Content/Map/World"
        );
        assert_eq!(pkg.exports[0].serial_size, 4);
        assert_eq!(pkg.legacy_version, -7);
        assert_eq!(pkg.names.len(), 6);
        assert_eq!(pkg.imports.len(), 1);
        assert_eq!(pkg.imports[0].name, "Class");
        assert_eq!(pkg.imports[0].class_name, "Class");
        assert_eq!(pkg.imports[0].class_package, "/Script/Engine");
    }

    #[test]
    fn ue5_package_name_layout_parses() {
        let pkg = parse_package(&build(-9), "Game/Content/Map").expect("ue5 parse");
        assert_eq!(pkg.layout, "ue5_package_name");
        assert_eq!(pkg.exports.len(), 2);
        assert_eq!(pkg.exports[1].name, "PersistentLevel");
    }

    #[test]
    fn adversarial_packages_refused() {
        // Bad magic.
        assert!(matches!(
            parse_package(b"not a package at all........", "x"),
            Err(UeError::NotLegacyPackage(_))
        ));
        // Truncated summary.
        let good = build(-7);
        assert!(parse_package(&good[..40], "x").is_err());
        // Lying name count: the table runs out mid-way.
        let mut bad = build(-7);
        // Name count sits after magic+version+ue5word+ue4+
        // licensee+custom+headersize+label fstring+flags:
        // 4+4+4+4+4+4+4 + (4+10) + 4 = 46.
        bad[46..50].copy_from_slice(&999i32.to_le_bytes());
        assert!(parse_package(&bad, "x").is_err());
    }
}
