//! Scene composition: the deterministic trace of a level
//! package. The walk follows the package's bundle entries in
//! order; each step names the export, its outer chain resolved
//! to a path, its class (a local export's name, or a raw
//! script-import hash — never reversed), its payload size and
//! its payload SHA-1. The trace closes with the SHA-1 of its
//! own lines.

use crate::err::{Result, UeError};
use crate::zen::{Export, Package, Ref};

pub struct Trace {
    pub header: String,
    pub steps: Vec<String>,
    pub sha1: String,
}

fn render_ref(pkg: &Package, r: Ref) -> String {
    match r {
        Ref::Null => "-".to_string(),
        Ref::Local(i) => pkg
            .exports
            .get(i)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| format!("<export {i}>")),
        Ref::Script(h) => format!("script:{h:016x}"),
    }
}

/// The outer chain of an export as a path under the package
/// name, e.g. `/Game/Map/PersistentLevel/PlayerStart_1`.
/// Bounded: a chain that cycles or runs past the export count
/// is refused.
pub fn outer_path(pkg: &Package, export: &Export) -> Result<String> {
    let mut parts: Vec<&str> = Vec::new();
    let mut at = export.outer;
    let mut steps = 0usize;
    while let Ref::Local(i) = at {
        let outer = pkg.exports.get(i).ok_or(UeError::OuterChain)?;
        parts.push(outer.name.as_str());
        at = outer.outer;
        steps += 1;
        if steps > pkg.exports.len() {
            return Err(UeError::OuterChain);
        }
    }
    parts.reverse();
    if parts.is_empty() {
        Ok(pkg.name.clone())
    } else {
        Ok(format!("{}/{}", pkg.name, parts.join("/")))
    }
}

pub fn compose(pkg: &Package, chunk: &[u8]) -> Result<Trace> {
    let header = format!(
        "package {} dialect {} exports {} header-bytes {}",
        pkg.name,
        pkg.dialect.label(),
        pkg.exports.len(),
        pkg.header_size
    );
    let mut steps: Vec<String> = Vec::with_capacity(pkg.bundle.len());
    for (step, &(export_index, command)) in pkg.bundle.iter().enumerate() {
        let export = &pkg.exports[export_index as usize];
        let payload = &chunk[export.payload.0..export.payload.1];
        let cmd = if command == 0 { "create" } else { "serialize" };
        steps.push(format!(
            "step {} {} export {} {} outer={} class={} super={} template={} cooked={} size={} sha1={}",
            step,
            cmd,
            export_index,
            export.name,
            outer_path(pkg, export)?,
            render_ref(pkg, export.class),
            render_ref(pkg, export.super_),
            render_ref(pkg, export.template),
            export.cooked_offset,
            export.serial_size,
            crate::sha1::sha1_hex(payload),
        ));
    }
    let mut material = String::new();
    material.push_str(&header);
    material.push('\n');
    for line in &steps {
        material.push_str(line);
        material.push('\n');
    }
    let sha1 = crate::sha1::sha1_hex(material.as_bytes());
    Ok(Trace {
        header,
        steps,
        sha1,
    })
}

/// Compose the trace of a legacy package (G-T17): one step
/// per export, in export map order — for legacy packages the
/// export map order is the composition order. The step line
/// shape is byte-identical to the Zen composition's: step,
/// command, export ordinal and name, outer path, class /
/// super / template resolved through the package indices,
/// cooked (serial) offset, payload size and payload SHA-1.
/// The trace closes with the SHA-1 of its own lines, exactly
/// like the Zen path.
pub fn compose_legacy(pkg: &crate::legacy::LegacyPackage, bytes: &[u8]) -> Result<Trace> {
    let header = format!(
        "package {} dialect {} exports {} header-bytes {}",
        pkg.name,
        pkg.dialect_label(),
        pkg.exports.len(),
        pkg.total_header_size
    );
    let mut steps: Vec<String> = Vec::with_capacity(pkg.exports.len());
    for (step, export) in pkg.exports.iter().enumerate() {
        let payload = &bytes[export.payload.0..export.payload.1];
        steps.push(format!(
            "step {} {} export {} {} outer={} class={} super={} template={} cooked={} size={} sha1={}",
            step,
            "serialize",
            step,
            export.name,
            pkg.outer_path(export)?,
            pkg.resolve_index(export.class),
            pkg.resolve_index(export.super_),
            pkg.resolve_index(export.template),
            export.serial_offset,
            export.serial_size,
            crate::sha1::sha1_hex(payload),
        ));
    }
    let mut material = String::new();
    material.push_str(&header);
    material.push('\n');
    for line in &steps {
        material.push_str(line);
        material.push('\n');
    }
    let sha1 = crate::sha1::sha1_hex(material.as_bytes());
    Ok(Trace {
        header,
        steps,
        sha1,
    })
}

impl Trace {
    /// All lines of the full trace, closing line included.
    pub fn full_lines(&self) -> Vec<String> {
        let mut out = vec![self.header.clone()];
        out.extend(self.steps.iter().cloned());
        out.push(format!("trace-sha1 {}", self.sha1));
        out
    }

    /// The resume view: header, the steps from `at` on, and the
    /// closing line. The step lines are byte-identical to the
    /// full trace's suffix.
    pub fn suffix_lines(&self, at: usize) -> Vec<String> {
        let mut out = vec![self.header.clone()];
        out.extend(self.steps.iter().skip(at).cloned());
        out.push(format!("trace-sha1 {}", self.sha1));
        out
    }
}

/// A save bookmark: enough to re-derive the run and prove the
/// resumed trace is the same one.
pub struct Bookmark {
    pub utoc_len: u64,
    pub toc_version: u32,
    pub chunk_count: usize,
    pub index_sha1: String,
    pub map: String,
    pub at: usize,
    pub trace_sha1: String,
}

impl Bookmark {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"tool\":\"ue-player\",\"version\":1,\"utoc_len\":{},\"toc_version\":{},\"chunk_count\":{},\"index_sha1\":\"{}\",\"map\":\"{}\",\"at\":{},\"trace_sha1\":\"{}\"}}",
            self.utoc_len,
            self.toc_version,
            self.chunk_count,
            self.index_sha1,
            escape_json(&self.map),
            self.at,
            self.trace_sha1,
        )
    }

    pub fn from_json(text: &str) -> Result<Bookmark> {
        let num = |key: &str| -> Result<u64> {
            let needle = format!("\"{key}\":");
            let at = text
                .find(&needle)
                .ok_or_else(|| UeError::BookmarkMismatch(format!("missing field {key}")))?;
            let rest = &text[at + needle.len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits
                .parse::<u64>()
                .map_err(|_| UeError::BookmarkMismatch(format!("bad number for {key}")))
        };
        let string = |key: &str| -> Result<String> {
            let needle = format!("\"{key}\":\"");
            let at = text
                .find(&needle)
                .ok_or_else(|| UeError::BookmarkMismatch(format!("missing field {key}")))?;
            let rest = &text[at + needle.len()..];
            let mut out = String::new();
            let mut chars = rest.chars();
            loop {
                match chars.next() {
                    None => return Err(UeError::BookmarkMismatch("unterminated string".into())),
                    Some('"') => break,
                    Some('\\') => match chars.next() {
                        Some(c) => out.push(c),
                        None => return Err(UeError::BookmarkMismatch("bad escape".into())),
                    },
                    Some(c) => out.push(c),
                }
            }
            Ok(out)
        };
        if string("tool")? != "ue-player" || num("version")? != 1 {
            return Err(UeError::BookmarkMismatch(
                "not a ue-player v1 bookmark".into(),
            ));
        }
        Ok(Bookmark {
            utoc_len: num("utoc_len")?,
            toc_version: num("toc_version")? as u32,
            chunk_count: num("chunk_count")? as usize,
            index_sha1: string("index_sha1")?,
            map: string("map")?,
            at: num("at")? as usize,
            trace_sha1: string("trace_sha1")?,
        })
    }
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmark_round_trip() {
        let b = Bookmark {
            utoc_len: 12345,
            toc_version: 5,
            chunk_count: 668,
            index_sha1: "ab".repeat(20),
            map: "HypnoGen/Content/HypnoGenMap.umap".to_string(),
            at: 7,
            trace_sha1: "cd".repeat(20),
        };
        let parsed = Bookmark::from_json(&b.to_json()).expect("round trip");
        assert_eq!(parsed.utoc_len, 12345);
        assert_eq!(parsed.map, b.map);
        assert_eq!(parsed.at, 7);
        assert_eq!(parsed.trace_sha1, b.trace_sha1);
        assert!(Bookmark::from_json("{}").is_err());
        assert!(Bookmark::from_json("{\"tool\":\"other\",\"version\":1}").is_err());
    }
}
