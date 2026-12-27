//! The `.strings.bank` directory: GUID → path.
//!
//! A strings bank is a RIFF/`FEV ` file whose single `STDT`
//! chunk carries the project's path directory in four
//! sections: a radix path-tree stream, a GUID table, a
//! string blob of path fragments, and two lookup maps. The
//! tree, the table and the maps are three statements of the
//! same directory; this decoder requires all three to agree
//! exactly (children ranges tile the node set, leaf GUID
//! indices permute `0..G`, GUIDs are distinct, fragment
//! offsets land on fragment starts with matching first
//! characters, both lookup maps equal the tree-derived maps,
//! and the chunk is consumed to the byte). Any disagreement
//! is a named refusal; no partial table is ever served.
//!
//! Layout recovered estate-side from the Delilah specimen
//! (994 entries) and proven against the title's own
//! serialized GUIDs; this is torogao's own implementation
//! of that map.

use std::collections::{BTreeMap, BTreeSet};

use crate::guid::Guid;
use crate::{Cursor, Error, Result, malformed};

/// The one STDT format version this decoder has proven.
const STDT_VERSION: u32 = 1;

/// One directory row: a GUID and the path it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StringsEntry {
    /// The GUID, file byte order.
    pub guid: Guid,
    /// The full path assembled from the root chain
    /// (`event:/…`, `bus:/…`, `snapshot:/…`,
    /// `parameter:/…`, `bank:/…`).
    pub path: String,
}

/// A fully cross-validated strings-bank decode.
#[derive(Clone, Debug)]
pub struct StringsBank {
    /// Directory rows in GUID-table order.
    pub entries: Vec<StringsEntry>,
    /// Total tree nodes, root included.
    pub node_count: usize,
    /// Fragments in the string blob.
    pub fragment_count: usize,
    /// The STDT header field (8 in the specimen): reported,
    /// not interpreted.
    pub header_field: u16,
    /// The tree stream's trailing word, verbatim.
    pub tree_trailing_word: u32,
}

impl StringsBank {
    /// Look a path up by GUID.
    pub fn path_of(&self, guid: Guid) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.guid == guid)
            .map(|e| e.path.as_str())
    }

    /// Look a GUID up by exact path.
    pub fn guid_of(&self, path: &str) -> Option<Guid> {
        self.entries
            .iter()
            .find(|e| e.path == path)
            .map(|e| e.guid)
    }

    /// Count entries by path class (the text before `:`).
    pub fn class_counts(&self) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for e in &self.entries {
            let class = e.path.split(':').next().unwrap_or("").to_string();
            *counts.entry(class).or_insert(0) += 1;
        }
        counts
    }
}

/// Decode a whole `.strings.bank` file.
pub fn parse_bank(bytes: &[u8]) -> Result<StringsBank> {
    let stdt = find_stdt(bytes)?;
    parse_stdt(stdt)
}

/// Walk one chunk sequence, recursing one level into
/// `LIST` chunks, collecting `STDT` payloads.
fn collect_stdt<'a>(
    bytes: &'a [u8],
    start: usize,
    end: usize,
    depth: usize,
    found: &mut Vec<&'a [u8]>,
) -> Result<()> {
    let mut pos = start;
    while pos < end {
        if end - pos < 8 {
            return Err(malformed(format!(
                "chunk_overrun:trailing {} bytes in chunk sequence",
                end - pos
            )));
        }
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]])
            as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.checked_add(size).filter(|e| *e <= end).ok_or_else(|| {
            malformed(format!(
                "chunk_overrun:{} declares {size} bytes past its sequence",
                String::from_utf8_lossy(id)
            ))
        })?;
        let payload = &bytes[payload_start..payload_end];
        if id == b"STDT" {
            found.push(payload);
        } else if id == b"LIST" && depth == 0 && payload.len() >= 4 {
            collect_stdt(bytes, payload_start + 4, payload_end, depth + 1, found)?;
        }
        pos = payload_end + (size & 1);
    }
    if pos != end {
        return Err(malformed(format!(
            "chunk_overrun:chunk sequence ends {pos} != {end}"
        )));
    }
    Ok(())
}

/// Extract the single `STDT` payload of a strings bank, or
/// refuse.
fn find_stdt(bytes: &[u8]) -> Result<&[u8]> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" {
        return Err(Error::BadMagic { section: "riff" });
    }
    if &bytes[8..12] != b"FEV " {
        return Err(Error::BadMagic { section: "fev_form" });
    }
    let riff_size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let riff_end = riff_size
        .checked_add(8)
        .ok_or_else(|| malformed("riff_size_mismatch: RIFF size overflows the file"))?;
    if riff_end != bytes.len() {
        return Err(malformed(format!(
            "riff_size_mismatch: RIFF declares end {riff_end}, file is {} bytes",
            bytes.len()
        )));
    }
    let mut found: Vec<&[u8]> = Vec::new();
    collect_stdt(bytes, 12, riff_end, 0, &mut found)?;
    match found.len() {
        0 => Err(malformed(
            "stdt_not_found: the bank carries no STDT chunk",
        )),
        1 => Ok(found[0]),
        n => Err(malformed(format!(
            "stdt_duplicate: the bank carries {n} STDT chunks"
        ))),
    }
}

/// One raw tree node before path assembly.
struct RawNode {
    fragment_offset: Option<u32>,
    first_char: u8,
    link_x: u16,
    child_count: u8,
}

/// Parse and cross-validate one `STDT` payload. See the
/// module docs for the layout and the fail-closed contract.
pub fn parse_stdt(stdt: &[u8]) -> Result<StringsBank> {
    let mut cur = Cursor::new(stdt);

    // Section 1 header: version, word count, header field.
    let version = cur.u32("header")?;
    if version != STDT_VERSION {
        return Err(malformed(format!(
            "unsupported_stdt_version:{version} (this decoder proves version {STDT_VERSION})"
        )));
    }
    let word_count = cur.u16("header")?;
    let header_field = cur.u16("header")?;
    if word_count == 0 || word_count % 2 == 0 {
        return Err(malformed(format!(
            "stdt_word_count:{word_count} (node records are word pairs plus one trailing word, so the count is odd)"
        )));
    }
    let node_count = (word_count as usize - 1) / 2;
    if node_count == 0 {
        return Err(malformed("stdt_empty_tree: the tree has no root"));
    }
    let tree_bytes = cur.take(word_count as usize * 4, "tree")?;
    let tree_trailing_word = u32::from_le_bytes([
        tree_bytes[tree_bytes.len() - 4],
        tree_bytes[tree_bytes.len() - 3],
        tree_bytes[tree_bytes.len() - 2],
        tree_bytes[tree_bytes.len() - 1],
    ]);

    // Node records: a fragment word and a link word each.
    let mut nodes: Vec<RawNode> = Vec::with_capacity(node_count);
    for i in 0..node_count {
        let frag_word = &tree_bytes[i * 8..i * 8 + 4];
        let link_word = &tree_bytes[i * 8 + 4..i * 8 + 8];
        let offset = u16::from_le_bytes([frag_word[0], frag_word[1]]);
        let marker = frag_word[2];
        let fragment_offset = match (offset, marker) {
            (0xFFFF, 0xFF) => None,
            (_, 0) => Some(u32::from(offset)),
            _ => {
                return Err(malformed(format!(
                    "stdt_node_marker:node {i} pairs offset {offset:#06x} with marker {marker:#04x}"
                )));
            }
        };
        if link_word[2] != 0 {
            return Err(malformed(format!(
                "stdt_node_link_reserved:node {i} carries reserved byte {}",
                link_word[2]
            )));
        }
        nodes.push(RawNode {
            fragment_offset,
            first_char: frag_word[3],
            link_x: u16::from_le_bytes([link_word[0], link_word[1]]),
            child_count: link_word[3],
        });
    }
    if nodes[0].fragment_offset.is_some() {
        return Err(malformed(
            "stdt_node_marker:node 0 (the root) carries a fragment",
        ));
    }

    // Children tiling and leaf GUID indices.
    let mut claims = vec![0u32; node_count];
    let mut parent = vec![u32::MAX; node_count];
    let mut leaf_guid: Vec<(usize, u32)> = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        if node.child_count > 0 {
            let first = node.link_x as usize;
            let end = first + node.child_count as usize;
            if end > node_count {
                return Err(malformed(format!(
                    "stdt_child_range:node {i} claims children {first}..{end} of {node_count} nodes"
                )));
            }
            for child in first..end {
                claims[child] += 1;
                parent[child] = i as u32;
            }
        } else {
            leaf_guid.push((i, u32::from(node.link_x)));
        }
    }
    for (i, claim) in claims.iter().enumerate() {
        let want = if i == 0 { 0 } else { 1 };
        if *claim != want {
            return Err(malformed(format!(
                "stdt_child_tiling:node {i} is claimed {claim} times as a child, want {want}"
            )));
        }
    }
    let guid_count = leaf_guid.len();
    {
        let mut indices: Vec<u32> = leaf_guid.iter().map(|(_, g)| *g).collect();
        indices.sort_unstable();
        for (want, got) in indices.iter().enumerate() {
            if *got != want as u32 {
                return Err(malformed(format!(
                    "stdt_guid_index:leaf GUID indices are not a permutation of 0..{guid_count} (position {want} holds {got})"
                )));
            }
        }
    }
    let node_of_guid: Vec<usize> = {
        let mut inverse = vec![0usize; guid_count];
        for (node, g) in &leaf_guid {
            inverse[*g as usize] = *node;
        }
        inverse
    };

    // Section 2: the GUID table, in GUID-index order.
    let mut guids: Vec<Guid> = Vec::with_capacity(guid_count);
    let mut seen: BTreeSet<Guid> = BTreeSet::new();
    for index in 0..guid_count {
        let raw = cur.take(16, "guid_table")?;
        let guid = Guid::from_slice(raw).ok_or_else(|| malformed("stdt_guid_table:short row"))?;
        if !seen.insert(guid) {
            return Err(malformed(format!(
                "stdt_duplicate_guid:table index {index} repeats an earlier GUID"
            )));
        }
        guids.push(guid);
    }

    // Section 3: the string blob of NUL-terminated fragments.
    let blob_len = cur.u16("string_blob")? as usize;
    let blob = cur.take(blob_len, "string_blob")?;
    let mut fragments: BTreeMap<u32, String> = BTreeMap::new();
    {
        let mut pos = 0usize;
        while pos < blob.len() {
            let nul = blob[pos..].iter().position(|b| *b == 0).ok_or_else(|| {
                malformed("stdt_blob_unterminated:the blob ends mid-fragment")
            })?;
            let frag = &blob[pos..pos + nul];
            if frag.is_empty() {
                return Err(malformed(format!("stdt_blob_empty_fragment:offset {pos}")));
            }
            if !frag.iter().all(|b| (0x20..=0x7E).contains(b)) {
                return Err(malformed(format!(
                    "stdt_blob_fragment_char:offset {pos} carries a non-printable byte"
                )));
            }
            fragments.insert(
                pos as u32,
                String::from_utf8(frag.to_vec())
                    .map_err(|_| malformed(format!("stdt_blob_fragment_char:offset {pos}")))?,
            );
            pos += nul + 1;
        }
    }

    // Fragment offsets and first characters must agree.
    for (i, node) in nodes.iter().enumerate() {
        if let Some(offset) = node.fragment_offset {
            let frag = fragments.get(&offset).ok_or_else(|| {
                malformed(format!(
                    "stdt_fragment_offset:node {i} points at blob offset {offset}, which is not a fragment start"
                ))
            })?;
            let want = frag.as_bytes()[0].to_ascii_lowercase();
            if node.first_char != want {
                return Err(malformed(format!(
                    "stdt_fragment_first_char:node {i} records {:#04x}, fragment starts {:#04x}",
                    node.first_char, want
                )));
            }
        }
    }

    // Path assembly from the root; reachability is proven
    // here (tiling alone does not exclude a detached cycle).
    let mut paths: Vec<String> = vec![String::new(); node_count];
    {
        let mut visited = vec![false; node_count];
        let mut stack: Vec<usize> = vec![0];
        visited[0] = true;
        while let Some(i) = stack.pop() {
            let node = &nodes[i];
            if node.child_count > 0 {
                let first = node.link_x as usize;
                for child in (first..first + node.child_count as usize).rev() {
                    let mut p = paths[i].clone();
                    if let Some(offset) = nodes[child].fragment_offset {
                        p.push_str(&fragments[&offset]);
                    }
                    paths[child] = p;
                    visited[child] = true;
                    stack.push(child);
                }
            }
        }
        for (i, seen) in visited.iter().enumerate() {
            if !seen {
                return Err(malformed(format!(
                    "stdt_unreachable_node:node {i} is not reachable from the root"
                )));
            }
        }
    }

    // Section 4: the lookup maps, cross-checked against the
    // tree-derived maps.
    let lookup_guid_count = cur.u16("lookup_guid_count")? as usize;
    if lookup_guid_count != guid_count {
        return Err(malformed(format!(
            "stdt_lookup_guid_count:{lookup_guid_count} != {guid_count} (the tree's leaf count)"
        )));
    }
    for (g, want_node) in node_of_guid.iter().enumerate() {
        let node = cur.u24("lookup_guid_map")?;
        if node as usize != *want_node {
            return Err(malformed(format!(
                "stdt_lookup_guid_map:guid {g} maps to node {node}, the tree says {want_node}"
            )));
        }
    }
    let lookup_node_count = cur.u16("lookup_node_count")? as usize;
    if lookup_node_count != node_count {
        return Err(malformed(format!(
            "stdt_lookup_node_count:{lookup_node_count} != {node_count}"
        )));
    }
    for (i, derived_parent) in parent.iter().enumerate() {
        let p = cur.u24("lookup_parent_map")?;
        let want = if i == 0 { 0x00FF_FFFF } else { *derived_parent };
        if p != want {
            return Err(malformed(format!(
                "stdt_lookup_parent_map:node {i} has parent {p}, the tree says {want}"
            )));
        }
    }
    if cur.remaining() != 0 {
        return Err(malformed(format!(
            "stdt_trailing_bytes:{} unconsumed bytes after the lookup maps",
            cur.remaining()
        )));
    }

    // Rows in GUID-table order.
    let entries = guids
        .iter()
        .enumerate()
        .map(|(g, guid)| StringsEntry {
            guid: *guid,
            path: paths[node_of_guid[g]].clone(),
        })
        .collect();
    Ok(StringsBank {
        entries,
        node_count,
        fragment_count: fragments.len(),
        header_field,
        tree_trailing_word,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_riff() {
        assert!(parse_bank(b"not a bank at all").is_err());
    }

    #[test]
    fn rejects_truncated_stdt() {
        // A version word alone is not a table.
        let stdt = 1u32.to_le_bytes();
        assert!(parse_stdt(&stdt).is_err());
    }
}
