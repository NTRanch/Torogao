//! `osm-record` — readers emitting the one record stream of record
//! (BLOSM-READ §4.1): `(kind, id, data, tags)` with
//! `kind ∈ {node, way, relation, bounds}`, plus multi-file snapshot
//! ordering.
//!
//! The XML reader is a bounded streaming pull-parser (elements are
//! consumed and dropped as read, memory-bounded in the original;
//! here the input slice is the bound). The PBF reader lives in
//! [`crate::pbf`] and its records convert into this stream.

use crate::osm_model::{MemberKind, MemberRec, NodeRec, RelationRec, Tags, WayRec};
use crate::pbf::{PbfRecord, ReplicationTimestamp};

/// Maximum accepted XML input size, bytes.
pub const XML_INPUT_BYTES_MAX: usize = 512 * 1024 * 1024;
/// Maximum records emitted from one XML file.
pub const XML_RECORDS_MAX: usize = 64_000_000;

/// One record of the stream (§4.1).
#[derive(Debug, Clone, PartialEq)]
pub enum Record {
    Bounds {
        min_lon: f64,
        min_lat: f64,
        max_lon: f64,
        max_lat: f64,
    },
    Node(NodeRec),
    Way(WayRec),
    Relation(RelationRec),
}

impl From<PbfRecord> for Record {
    fn from(record: PbfRecord) -> Record {
        match record {
            PbfRecord::Bounds {
                min_lon,
                min_lat,
                max_lon,
                max_lat,
            } => Record::Bounds {
                min_lon,
                min_lat,
                max_lon,
                max_lat,
            },
            PbfRecord::Node(n) => Record::Node(n),
            PbfRecord::Way(w) => Record::Way(w),
            PbfRecord::Relation(r) => Record::Relation(r),
        }
    }
}

/// A typed XML failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlError {
    Truncated,
    InputTooLarge,
    RecordLimitExceeded,
    Malformed(String),
    BadNumber(String),
}

impl std::fmt::Display for XmlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            XmlError::Truncated => write!(f, "osm xml: truncated input"),
            XmlError::InputTooLarge => write!(f, "osm xml: input exceeds size cap"),
            XmlError::RecordLimitExceeded => write!(f, "osm xml: record limit exceeded"),
            XmlError::Malformed(why) => write!(f, "osm xml: malformed: {why}"),
            XmlError::BadNumber(text) => write!(f, "osm xml: bad number {text:?}"),
        }
    }
}

impl std::error::Error for XmlError {}

type XmlResult<T> = Result<T, XmlError>;

fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let tail = &rest[idx..];
        let Some(end) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..end];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// A minimal tag scanner over the input: yields
/// `(name, attributes, self_closing)` for start tags and names for
/// end tags. Text content of OSM XML carries no data and is skipped.
struct Scanner<'a> {
    buf: &'a [u8],
    pos: usize,
}

enum Tag<'a> {
    Start {
        name: &'a str,
        attrs: Vec<(&'a str, String)>,
        self_closing: bool,
    },
    End {
        name: &'a str,
    },
}

impl<'a> Scanner<'a> {
    fn next_tag(&mut self) -> XmlResult<Option<Tag<'a>>> {
        // Skip character data up to the next '<'.
        while self.pos < self.buf.len() && self.buf[self.pos] != b'<' {
            self.pos += 1;
        }
        if self.pos >= self.buf.len() {
            return Ok(None);
        }
        // Skip comments, processing instructions, declarations.
        if self.buf[self.pos..].starts_with(b"<!--") {
            let end = find_subslice(&self.buf[self.pos..], b"-->").ok_or(XmlError::Truncated)?;
            self.pos += end + 3;
            return self.next_tag();
        }
        if self.buf[self.pos..].starts_with(b"<?") {
            let end = find_subslice(&self.buf[self.pos..], b"?>").ok_or(XmlError::Truncated)?;
            self.pos += end + 2;
            return self.next_tag();
        }
        if self.buf[self.pos..].starts_with(b"<!") {
            let end = find_byte(&self.buf[self.pos..], b'>').ok_or(XmlError::Truncated)?;
            self.pos += end + 1;
            return self.next_tag();
        }
        let start = self.pos;
        let end = find_byte(&self.buf[start..], b'>').ok_or(XmlError::Truncated)?;
        let inner = &self.buf[start + 1..start + end];
        self.pos = start + end + 1;
        let inner_str = std::str::from_utf8(inner)
            .map_err(|_| XmlError::Malformed("tag is not utf-8".to_string()))?;
        if let Some(name) = inner_str.strip_prefix('/') {
            return Ok(Some(Tag::End { name: name.trim() }));
        }
        let self_closing = inner_str.ends_with('/');
        let inner_str = if self_closing {
            &inner_str[..inner_str.len() - 1]
        } else {
            inner_str
        };
        let mut parts = inner_str.splitn(2, |c: char| c.is_whitespace());
        let name = parts.next().unwrap_or("");
        let attr_text = parts.next().unwrap_or("");
        let mut attrs = Vec::new();
        let mut rest = attr_text.trim();
        while !rest.is_empty() {
            let eq = rest
                .find('=')
                .ok_or_else(|| XmlError::Malformed(format!("attribute without '=' in {name}")))?;
            let key = rest[..eq].trim();
            let after = rest[eq + 1..].trim_start();
            let quote = after
                .chars()
                .next()
                .ok_or_else(|| XmlError::Malformed(format!("attribute without value in {name}")))?;
            if quote != '"' && quote != '\'' {
                return Err(XmlError::Malformed(format!(
                    "attribute value not quoted in {name}"
                )));
            }
            let value_end = after[1..]
                .find(quote)
                .ok_or_else(|| XmlError::Malformed(format!("unterminated attribute in {name}")))?;
            let value = unescape(&after[1..1 + value_end]);
            attrs.push((key, value));
            rest = after[1 + value_end + 1..].trim();
        }
        Ok(Some(Tag::Start {
            name,
            attrs,
            self_closing,
        }))
    }
}

fn find_byte(haystack: &[u8], needle: u8) -> Option<usize> {
    haystack.iter().position(|&b| b == needle)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn attr<'a>(attrs: &'a [(&'a str, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.as_str())
}

fn parse_f64(text: &str) -> XmlResult<f64> {
    text.parse::<f64>()
        .map_err(|_| XmlError::BadNumber(text.to_string()))
}

fn parse_i64(text: &str) -> XmlResult<i64> {
    text.parse::<i64>()
        .map_err(|_| XmlError::BadNumber(text.to_string()))
}

/// Parse an OSM XML document into the record stream (§4.1).
/// Elements with `action="delete"` are skipped, as in the original.
pub fn parse_xml(input: &[u8]) -> XmlResult<Vec<Record>> {
    if input.len() > XML_INPUT_BYTES_MAX {
        return Err(XmlError::InputTooLarge);
    }
    let mut scanner = Scanner { buf: input, pos: 0 };
    let mut records = Vec::new();
    // The element currently being assembled, if any.
    enum Current {
        Node {
            id: i64,
            lat: f64,
            lon: f64,
            tags: Tags,
            deleted: bool,
        },
        Way {
            id: i64,
            refs: Vec<i64>,
            tags: Tags,
            deleted: bool,
        },
        Relation {
            id: i64,
            members: Vec<MemberRec>,
            tags: Tags,
            deleted: bool,
        },
    }
    let mut current: Option<Current> = None;

    while let Some(tag) = scanner.next_tag()? {
        match tag {
            Tag::Start {
                name,
                attrs,
                self_closing,
            } => match name {
                "bounds" => {
                    records.push(Record::Bounds {
                        min_lon: parse_f64(attr(&attrs, "minlon").unwrap_or("0"))?,
                        min_lat: parse_f64(attr(&attrs, "minlat").unwrap_or("0"))?,
                        max_lon: parse_f64(attr(&attrs, "maxlon").unwrap_or("0"))?,
                        max_lat: parse_f64(attr(&attrs, "maxlat").unwrap_or("0"))?,
                    });
                }
                "node" => {
                    let node = Current::Node {
                        id: parse_i64(attr(&attrs, "id").unwrap_or("0"))?,
                        lat: parse_f64(attr(&attrs, "lat").unwrap_or("0"))?,
                        lon: parse_f64(attr(&attrs, "lon").unwrap_or("0"))?,
                        tags: Tags::new(),
                        deleted: attr(&attrs, "action") == Some("delete"),
                    };
                    if self_closing {
                        if let Current::Node {
                            id,
                            lat,
                            lon,
                            tags,
                            deleted,
                        } = node
                            && !deleted
                        {
                            records.push(Record::Node(NodeRec { id, lat, lon, tags }));
                        }
                    } else {
                        current = Some(node);
                    }
                }
                "way" => {
                    let way = Current::Way {
                        id: parse_i64(attr(&attrs, "id").unwrap_or("0"))?,
                        refs: Vec::new(),
                        tags: Tags::new(),
                        deleted: attr(&attrs, "action") == Some("delete"),
                    };
                    if self_closing {
                        if let Current::Way {
                            id,
                            refs,
                            tags,
                            deleted,
                        } = way
                            && !deleted
                        {
                            records.push(Record::Way(WayRec { id, refs, tags }));
                        }
                    } else {
                        current = Some(way);
                    }
                }
                "relation" => {
                    let relation = Current::Relation {
                        id: parse_i64(attr(&attrs, "id").unwrap_or("0"))?,
                        members: Vec::new(),
                        tags: Tags::new(),
                        deleted: attr(&attrs, "action") == Some("delete"),
                    };
                    if self_closing {
                        if let Current::Relation {
                            id,
                            members,
                            tags,
                            deleted,
                        } = relation
                            && !deleted
                        {
                            records.push(Record::Relation(RelationRec { id, members, tags }));
                        }
                    } else {
                        current = Some(relation);
                    }
                }
                "tag" => {
                    let key = attr(&attrs, "k").unwrap_or("").to_string();
                    let value = attr(&attrs, "v").unwrap_or("").to_string();
                    match &mut current {
                        Some(Current::Node { tags, .. })
                        | Some(Current::Way { tags, .. })
                        | Some(Current::Relation { tags, .. }) => {
                            tags.insert(key, value);
                        }
                        None => {}
                    }
                }
                "nd" => {
                    if let Some(Current::Way { refs, .. }) = &mut current {
                        refs.push(parse_i64(attr(&attrs, "ref").unwrap_or("0"))?);
                    }
                }
                "member" => {
                    if let Some(Current::Relation { members, .. }) = &mut current {
                        let kind = match attr(&attrs, "type").unwrap_or("") {
                            "node" => MemberKind::Node,
                            "way" => MemberKind::Way,
                            "relation" => MemberKind::Relation,
                            other => {
                                return Err(XmlError::Malformed(format!(
                                    "unknown member type {other:?}"
                                )));
                            }
                        };
                        members.push(MemberRec {
                            kind,
                            ref_id: parse_i64(attr(&attrs, "ref").unwrap_or("0"))?,
                            role: attr(&attrs, "role").unwrap_or("").to_string(),
                        });
                    }
                }
                _ => {}
            },
            Tag::End { name } => match (name, current.take()) {
                (
                    "node",
                    Some(Current::Node {
                        id,
                        lat,
                        lon,
                        tags,
                        deleted,
                    }),
                ) => {
                    if !deleted {
                        records.push(Record::Node(NodeRec { id, lat, lon, tags }));
                    }
                }
                (
                    "way",
                    Some(Current::Way {
                        id,
                        refs,
                        tags,
                        deleted,
                    }),
                ) => {
                    if !deleted {
                        records.push(Record::Way(WayRec { id, refs, tags }));
                    }
                }
                (
                    "relation",
                    Some(Current::Relation {
                        id,
                        members,
                        tags,
                        deleted,
                    }),
                ) => {
                    if !deleted {
                        records.push(Record::Relation(RelationRec { id, members, tags }));
                    }
                }
                (_, taken) => {
                    current = taken;
                }
            },
        }
        if records.len() > XML_RECORDS_MAX {
            return Err(XmlError::RecordLimitExceeded);
        }
    }
    Ok(records)
}

/// Parse a PBF file into the record stream plus its header
/// replication timestamp.
pub fn parse_pbf_stream(
    input: &[u8],
) -> Result<(Vec<Record>, Option<ReplicationTimestamp>), crate::pbf::PbfError> {
    let (records, timestamp) = crate::pbf::parse_pbf(input)?;
    Ok((records.into_iter().map(Record::from).collect(), timestamp))
}

/// Order multi-file snapshots for processing (§4.1): undated files
/// first, then newest-timestamped first — so dated copies win over
/// undated ones and, under the merge rules of §4.4, the newest copy
/// of an element wins. Input: `(name, Option<timestamp_seconds>)`.
/// Output: names in processing order (stable for equal keys).
pub fn ordered_snapshots(files: &[(String, Option<i64>)]) -> Vec<String> {
    let mut indexed: Vec<(usize, &String, Option<i64>)> = files
        .iter()
        .enumerate()
        .map(|(i, (n, t))| (i, n, *t))
        .collect();
    indexed.sort_by(|a, b| {
        match (a.2, b.2) {
            (None, None) => a.0.cmp(&b.0),
            (None, Some(_)) => std::cmp::Ordering::Less,
            (Some(_), None) => std::cmp::Ordering::Greater,
            // Newest first.
            (Some(ta), Some(tb)) => tb.cmp(&ta).then(a.0.cmp(&b.0)),
        }
    });
    indexed
        .into_iter()
        .map(|(_, name, _)| name.clone())
        .collect()
}
