//! Original-format replay start-state interop (0.551): byte-level
//! NRBF (BinaryFormatter) serialization of `ReplayStartState`,
//! recovered from real captures of the original build.
//!
//! The original `ReplayStartState.Capture()` emits
//! `Base64(GZip(NRBF(Blob)))` where `Blob` holds `data_version`,
//! the `Pla` master record, and the ten `ArrayList` category
//! tables. This module reads and writes that format byte-for-byte
//! in the dialect Unity's Mono BinaryFormatter actually emits,
//! which differs from textbook MS-NRBF in ways only real bytes
//! settle (all rules below were proven against 44 captured
//! streams: 2 replay payloads + 42 save files, each reproduced
//! byte-identically from the semantic model):
//!
//! - Member type bytes: 0 Primitive, 1 String, 3 Object
//!   (ClassTypeInfo = name only), 4 Object (ClassTypeInfo = name
//!   \+ LibraryId), 5 ObjectArray (no additional info), 6
//!   StringArray, 7 PrimitiveArray (+ PrimitiveTypeEnum).
//! - Object ids are assigned in a breadth-first pre-pass by
//!   instance identity; the Assembly-CSharp library pseudo-object
//!   takes the next id when the first game class is scanned.
//! - Records are written in id order. Strings are written inline
//!   with value-based deduplication: a string instance whose value
//!   was already emitted becomes a `MemberReference` to the first
//!   emission, orphaning the id the pre-pass gave it (the source
//!   of the "phantom" ids in original streams). Classes and
//!   arrays are deferred: a `MemberReference` in the parent, the
//!   record itself in id order.
//! - `ArrayList` writes `_items` as a deferred `object[]` record
//!   whose length is the list capacity; null runs compress to one
//!   `ObjectNullMultiple256` (run <= 255) or `ObjectNullMultiple`
//!   (run > 255) record.
//! - `Pla.extraData` is always the empty
//!   `Dictionary<string, object>`: the decompiled game has no
//!   producer or consumer for it (only the field declaration
//!   survives), so its emission is the fixed three-member form
//!   (Version / Comparer / HashSize) with a zero-member
//!   `GenericEqualityComparer<string>`.
//!
//! The GZip member is an envelope only (the original
//! compressor's DEFLATE choices are not part of the format); byte
//! identity is claimed at the NRBF layer.
//!
//! This is the interop layer for original-game replays. The
//! estate's own save format lives in [`crate::save`] and is a
//! different, estate-owned encoding.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::rc::Rc;

use crate::save::{SaveError, gzip_compress, gzip_decompress};

mod schema;
use schema::PLA_MEMBERS;

/// The BinaryLibrary name Unity Mono writes for the game assembly.
pub const ASSEMBLY_CSHARP_LIB: &str =
    "Assembly-CSharp, Version=0.0.0.0, Culture=neutral, PublicKeyToken=null";
const MSCORLIB_ARRAYLIST: &str = "System.Collections.ArrayList";
const DICTIONARY_NAME: &str = "System.Collections.Generic.Dictionary`2[[System.String, mscorlib, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089],[System.Object, mscorlib, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089]]";
const COMPARER_NAME: &str = "System.Collections.Generic.GenericEqualityComparer`1[[System.String, mscorlib, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089]]";

/// A failure in the NRBF / text-envelope / detreplay layers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NrbfError {
    message: String,
}

impl NrbfError {
    fn new(message: impl Into<String>) -> NrbfError {
        NrbfError {
            message: message.into(),
        }
    }
}

impl fmt::Display for NrbfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "nrbf0551: {}", self.message)
    }
}

impl std::error::Error for NrbfError {}

impl From<SaveError> for NrbfError {
    fn from(e: SaveError) -> NrbfError {
        NrbfError::new(e.to_string())
    }
}

/// Result alias for this module.
pub type NrbfResult<T> = Result<T, NrbfError>;

// ---------------------------------------------------------------------
// Primitive values
// ---------------------------------------------------------------------

/// A primitive value, tagged by its NRBF PrimitiveTypeEnum byte.
#[derive(Debug, Clone, PartialEq)]
pub enum PrimVal {
    Bool(bool),
    Byte(u8),
    Char(String),
    Decimal(String),
    Double(f64),
    Int16(i16),
    Int32(i32),
    Int64(i64),
    SByte(i8),
    Single(f32),
    TimeSpan(i64),
    DateTime(u64),
    UInt16(u16),
    UInt32(u32),
    UInt64(u64),
    Str(String),
}

// ---------------------------------------------------------------------
// Byte reader / writer
// ---------------------------------------------------------------------

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data, pos: 0 }
    }
    fn read(&mut self, n: usize) -> NrbfResult<&'a [u8]> {
        if self.pos + n > self.data.len() {
            return Err(NrbfError::new("unexpected end of NRBF stream"));
        }
        let b = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(b)
    }
    fn u8(&mut self) -> NrbfResult<u8> {
        Ok(self.read(1)?[0])
    }
    fn i32(&mut self) -> NrbfResult<i32> {
        Ok(i32::from_le_bytes(self.read(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> NrbfResult<i64> {
        Ok(i64::from_le_bytes(self.read(8)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> NrbfResult<u64> {
        Ok(u64::from_le_bytes(self.read(8)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> NrbfResult<i16> {
        Ok(i16::from_le_bytes(self.read(2)?.try_into().unwrap()))
    }
    fn u16(&mut self) -> NrbfResult<u16> {
        Ok(u16::from_le_bytes(self.read(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> NrbfResult<u32> {
        Ok(u32::from_le_bytes(self.read(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> NrbfResult<f32> {
        Ok(f32::from_le_bytes(self.read(4)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> NrbfResult<f64> {
        Ok(f64::from_le_bytes(self.read(8)?.try_into().unwrap()))
    }
    fn varint(&mut self) -> NrbfResult<u32> {
        let mut result: u32 = 0;
        let mut shift = 0;
        loop {
            let b = self.u8()?;
            result |= u32::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift > 28 {
                return Err(NrbfError::new("varint too long"));
            }
        }
        Ok(result)
    }
    fn lps(&mut self) -> NrbfResult<String> {
        let n = self.varint()? as usize;
        let bytes = self.read(n)?;
        String::from_utf8(bytes.to_vec())
            .map_err(|_| NrbfError::new("invalid UTF-8 in NRBF string"))
    }
    fn read_prim(&mut self, pt: u8) -> NrbfResult<PrimVal> {
        Ok(match pt {
            1 => PrimVal::Bool(self.u8()? != 0),
            2 => PrimVal::Byte(self.u8()?),
            3 => {
                // Char: one UTF-8 encoded character.
                let b0 = self.u8()?;
                if b0 < 0x80 {
                    PrimVal::Char((b0 as char).to_string())
                } else {
                    let n = if b0 & 0xE0 == 0xC0 {
                        2
                    } else if b0 & 0xF0 == 0xE0 {
                        3
                    } else {
                        4
                    };
                    let mut buf = vec![b0];
                    buf.extend_from_slice(self.read(n - 1)?);
                    PrimVal::Char(
                        String::from_utf8(buf).map_err(|_| NrbfError::new("invalid UTF-8 char"))?,
                    )
                }
            }
            5 => PrimVal::Decimal(self.lps()?),
            6 => PrimVal::Double(self.f64()?),
            7 => PrimVal::Int16(self.i16()?),
            8 => PrimVal::Int32(self.i32()?),
            9 => PrimVal::Int64(self.i64()?),
            10 => PrimVal::SByte(self.u8()? as i8),
            11 => PrimVal::Single(self.f32()?),
            12 => PrimVal::TimeSpan(self.i64()?),
            13 => PrimVal::DateTime(self.u64()?),
            14 => PrimVal::UInt16(self.u16()?),
            15 => PrimVal::UInt32(self.u32()?),
            16 => PrimVal::UInt64(self.u64()?),
            18 => PrimVal::Str(self.lps()?),
            _ => return Err(NrbfError::new(format!("primitive type {pt}"))),
        })
    }
}

#[derive(Default)]
struct ByteWriter {
    buf: Vec<u8>,
}

impl ByteWriter {
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn varint(&mut self, mut v: u32) {
        loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                self.u8(b | 0x80);
            } else {
                self.u8(b);
                break;
            }
        }
    }
    fn lps(&mut self, s: &str) {
        self.varint(s.len() as u32);
        self.buf.extend_from_slice(s.as_bytes());
    }
    fn write_prim(&mut self, v: &PrimVal) {
        match v {
            PrimVal::Bool(b) => self.u8(u8::from(*b)),
            PrimVal::Byte(b) => self.u8(*b),
            PrimVal::Char(s) => self.buf.extend_from_slice(s.as_bytes()),
            PrimVal::Decimal(s) => self.lps(s),
            PrimVal::Double(x) => self.f64(*x),
            PrimVal::Int16(x) => self.i16(*x),
            PrimVal::Int32(x) => self.i32(*x),
            PrimVal::Int64(x) => self.i64(*x),
            PrimVal::SByte(x) => self.u8(*x as u8),
            PrimVal::Single(x) => self.f32(*x),
            PrimVal::TimeSpan(x) => self.i64(*x),
            PrimVal::DateTime(x) => self.u64(*x),
            PrimVal::UInt16(x) => self.u16(*x),
            PrimVal::UInt32(x) => self.u32(*x),
            PrimVal::UInt64(x) => self.u64(*x),
            PrimVal::Str(s) => self.lps(s),
        }
    }
}

// ---------------------------------------------------------------------
// NRBF record tree (parse level; mirrors the capture-proven grammar)
// ---------------------------------------------------------------------

/// Additional info carried by a member type byte.
#[derive(Debug, Clone, PartialEq)]
pub enum Addl {
    None,
    Prim(u8),
    ClassName(String),
    ClassNameLib(String, i32),
}

/// Class metadata from a class record header.
#[derive(Debug, Clone)]
struct ClassInfo {
    name: String,
    members: Vec<String>,
    types: Vec<u8>,
    addls: Vec<Addl>,
    lib: Option<i32>,
}

/// A member value at the parse level.
#[derive(Debug, Clone)]
enum Val {
    Prim(u8, PrimVal),
    Rec(Box<Rec>),
}

/// One NRBF record.
#[derive(Debug, Clone)]
enum Rec {
    Class {
        rec: u8,
        id: i32,
        info: Rc<ClassInfo>,
        values: Vec<Val>,
    },
    ClassWithId {
        id: i32,
        meta: i32,
        info: Rc<ClassInfo>,
        values: Vec<Val>,
    },
    Str {
        id: i32,
        value: String,
    },
    Ref(i32),
    Null,
    NullMulti(u32),
    ArrPrim {
        id: i32,
        pt: u8,
        values: Vec<PrimVal>,
    },
    ArrObj {
        id: i32,
        values: Vec<Rec>,
    },
    ArrStr {
        id: i32,
        values: Vec<Rec>,
    },
    BinArray {
        id: i32,
        values: Vec<Val>,
    },
    PrimTyped(u8, PrimVal),
    Library(i32, String),
    MessageEnd,
}

struct ParseCtx {
    classes: HashMap<i32, Rc<ClassInfo>>,
}

fn parse_addl(r: &mut Reader<'_>, ty: u8) -> NrbfResult<Addl> {
    Ok(match ty {
        0 => Addl::Prim(r.u8()?),
        7 => Addl::Prim(r.u8()?),
        3 => Addl::ClassName(r.lps()?),
        4 => {
            let name = r.lps()?;
            let lib = r.i32()?;
            Addl::ClassNameLib(name, lib)
        }
        _ => Addl::None,
    })
}

fn parse_value(r: &mut Reader<'_>, ctx: &mut ParseCtx, ty: u8, addl: &Addl) -> NrbfResult<Val> {
    if ty == 0 {
        let pt = match addl {
            Addl::Prim(p) => *p,
            _ => return Err(NrbfError::new("primitive member without type")),
        };
        return Ok(Val::Prim(pt, r.read_prim(pt)?));
    }
    Ok(Val::Rec(Box::new(parse_record(r, ctx)?)))
}

fn parse_elements(
    r: &mut Reader<'_>,
    ctx: &mut ParseCtx,
    total: usize,
    mut one: impl FnMut(&mut Reader<'_>, &mut ParseCtx) -> NrbfResult<Rec>,
) -> NrbfResult<Vec<Rec>> {
    let mut vals = Vec::new();
    let mut slots = 0usize;
    while slots < total {
        let node = one(r, ctx)?;
        slots += match &node {
            Rec::NullMulti(n) => *n as usize,
            _ => 1,
        };
        vals.push(node);
    }
    if slots != total {
        return Err(NrbfError::new("array element slots != length"));
    }
    Ok(vals)
}

fn parse_class_body(r: &mut Reader<'_>, ctx: &mut ParseCtx, rec: u8) -> NrbfResult<Rec> {
    let id = r.i32()?;
    let name = r.lps()?;
    let count = r.i32()?;
    if !(0..=100_000).contains(&count) {
        return Err(NrbfError::new("implausible member count"));
    }
    let count = count as usize;
    let mut members = Vec::with_capacity(count);
    for _ in 0..count {
        members.push(r.lps()?);
    }
    let mut types = Vec::with_capacity(count);
    for _ in 0..count {
        types.push(r.u8()?);
    }
    let mut addls = Vec::with_capacity(count);
    for &t in &types {
        addls.push(parse_addl(r, t)?);
    }
    let lib = if rec == 0x05 { Some(r.i32()?) } else { None };
    let info = Rc::new(ClassInfo {
        name,
        members,
        types,
        addls,
        lib,
    });
    ctx.classes.insert(id, info.clone());
    let mut values = Vec::with_capacity(count);
    for i in 0..count {
        values.push(parse_value(r, ctx, info.types[i], &info.addls[i])?);
    }
    Ok(Rec::Class {
        rec,
        id,
        info,
        values,
    })
}

fn parse_record(r: &mut Reader<'_>, ctx: &mut ParseCtx) -> NrbfResult<Rec> {
    let t = r.u8()?;
    Ok(match t {
        0x01 => {
            let id = r.i32()?;
            let meta = r.i32()?;
            let info = ctx
                .classes
                .get(&meta)
                .cloned()
                .ok_or_else(|| NrbfError::new("ClassWithId with unknown metadata id"))?;
            let mut values = Vec::with_capacity(info.members.len());
            for i in 0..info.members.len() {
                values.push(parse_value(r, ctx, info.types[i], &info.addls[i])?);
            }
            Rec::ClassWithId {
                id,
                meta,
                info,
                values,
            }
        }
        0x02..=0x05 => parse_class_body(r, ctx, t)?,
        0x06 => Rec::Str {
            id: r.i32()?,
            value: r.lps()?,
        },
        0x07 => {
            let id = r.i32()?;
            let atype = r.u8()?;
            let rank = r.i32()?;
            if !(0..=32).contains(&rank) {
                return Err(NrbfError::new("implausible array rank"));
            }
            let rank = rank as usize;
            let mut lengths = Vec::with_capacity(rank);
            for _ in 0..rank {
                lengths.push(r.i32()?);
            }
            let _lower = if atype == 2 {
                let mut lo = Vec::with_capacity(rank);
                for _ in 0..rank {
                    lo.push(r.i32()?);
                }
                Some(lo)
            } else {
                None
            };
            let elem_type = r.u8()?;
            let addl = parse_addl(r, elem_type)?;
            let mut total: usize = 1;
            for &l in &lengths {
                if l < 0 {
                    return Err(NrbfError::new("negative array length"));
                }
                total = total
                    .checked_mul(l as usize)
                    .ok_or_else(|| NrbfError::new("array too large"))?;
            }
            let mut values = Vec::new();
            let mut slots = 0usize;
            while slots < total {
                let v = parse_value(r, ctx, elem_type, &addl)?;
                slots += match &v {
                    Val::Rec(rec) => match **rec {
                        Rec::NullMulti(n) => n as usize,
                        _ => 1,
                    },
                    _ => 1,
                };
                values.push(v);
            }
            if slots != total {
                return Err(NrbfError::new("binary array slots != length"));
            }
            Rec::BinArray { id, values }
        }
        0x08 => {
            let pt = r.u8()?;
            Rec::PrimTyped(pt, r.read_prim(pt)?)
        }
        0x09 => Rec::Ref(r.i32()?),
        0x0A => Rec::Null,
        0x0D => Rec::NullMulti(u32::from(r.u8()?)),
        0x0E => {
            let n = r.i32()?;
            if n < 0 {
                return Err(NrbfError::new("negative null count"));
            }
            Rec::NullMulti(n as u32)
        }
        0x0F => {
            let id = r.i32()?;
            let length = r.i32()?;
            if length < 0 {
                return Err(NrbfError::new("negative array length"));
            }
            let pt = r.u8()?;
            let mut values = Vec::with_capacity(length as usize);
            for _ in 0..length {
                values.push(r.read_prim(pt)?);
            }
            Rec::ArrPrim { id, pt, values }
        }
        0x10 => {
            let id = r.i32()?;
            let length = r.i32()?;
            if length < 0 {
                return Err(NrbfError::new("negative array length"));
            }
            let values = parse_elements(r, ctx, length as usize, parse_record)?;
            Rec::ArrObj { id, values }
        }
        0x11 => {
            let id = r.i32()?;
            let length = r.i32()?;
            if length < 0 {
                return Err(NrbfError::new("negative array length"));
            }
            let values = parse_elements(r, ctx, length as usize, parse_record)?;
            Rec::ArrStr { id, values }
        }
        _ => {
            return Err(NrbfError::new(format!(
                "unknown record type 0x{t:02x} at offset {}",
                r.pos - 1
            )));
        }
    })
}

/// A parsed NRBF stream: header + top-level records.
struct ParsedStream {
    root_id: i32,
    records: Vec<Rec>,
}

fn parse_stream(data: &[u8]) -> NrbfResult<ParsedStream> {
    let mut r = Reader::new(data);
    let mut ctx = ParseCtx {
        classes: HashMap::new(),
    };
    if r.u8()? != 0x00 {
        return Err(NrbfError::new("missing NRBF stream header"));
    }
    let root_id = r.i32()?;
    let header_id = r.i32()?;
    let major = r.i32()?;
    let minor = r.i32()?;
    let mut records = Vec::new();
    loop {
        let t = r.u8()?;
        match t {
            0x0B => {
                records.push(Rec::MessageEnd);
                break;
            }
            0x0C => {
                let id = r.i32()?;
                let name = r.lps()?;
                records.push(Rec::Library(id, name));
            }
            _ => {
                r.pos -= 1;
                records.push(parse_record(&mut r, &mut ctx)?);
            }
        }
    }
    if r.pos != data.len() {
        return Err(NrbfError::new("trailing bytes after MessageEnd"));
    }
    if header_id != -1 || major != 1 || minor != 0 {
        return Err(NrbfError::new(
            "unexpected NRBF header id or version (want -1, 1.0)",
        ));
    }
    Ok(ParsedStream { root_id, records })
}

// ---------------------------------------------------------------------
// Object graph (semantic level)
// ---------------------------------------------------------------------

/// A class schema: name, record type, whether it lives in the
/// game assembly, and its members in serialization order.
#[derive(Debug, Clone)]
pub struct Schema {
    pub name: String,
    pub rec: u8,
    pub in_game_lib: bool,
    pub members: Vec<MemberDef>,
}

/// One schema member.
#[derive(Debug, Clone)]
pub struct MemberDef {
    pub name: String,
    pub ty: u8,
    pub addl: Addl,
}

/// A value in the object graph.
#[derive(Debug, Clone, PartialEq)]
pub enum GValue {
    Prim(u8, PrimVal),
    Node(u32),
    Null,
}

/// One object in the graph arena.
#[derive(Debug, Clone)]
pub enum Node {
    Class {
        schema: Rc<Schema>,
        members: Vec<GValue>,
        /// Per member: the source node was a MemberReference to a
        /// string record (a phantom-candidate slot).
        slot_ref_str: Vec<bool>,
    },
    Str(String),
    ArrPrim {
        pt: u8,
        values: Vec<PrimVal>,
    },
    ArrObj {
        elements: Vec<GValue>,
        elem_ref_str: Vec<bool>,
    },
    ArrStr {
        elements: Vec<GValue>,
    },
}

/// The object graph: an arena of nodes plus the root and the
/// record id each node carried in the source stream (0 for
/// estate-built graphs).
#[derive(Debug, Clone)]
pub struct NrbfGraph {
    pub nodes: Vec<Node>,
    pub root: u32,
    pub library_name: Option<String>,
    pub source_ids: Vec<i32>,
}

impl NrbfGraph {
    fn push(&mut self, node: Node, source_id: i32) -> u32 {
        self.nodes.push(node);
        self.source_ids.push(source_id);
        (self.nodes.len() - 1) as u32
    }
}

fn schema_of(info: &ClassInfo, rec: u8) -> Schema {
    Schema {
        name: info.name.clone(),
        rec,
        in_game_lib: info.lib.is_some(),
        members: info
            .members
            .iter()
            .enumerate()
            .map(|(i, name)| MemberDef {
                name: name.clone(),
                ty: info.types[i],
                addl: info.addls[i].clone(),
            })
            .collect(),
    }
}

fn record_id(rec: &Rec) -> Option<i32> {
    match rec {
        Rec::Class { id, .. }
        | Rec::ClassWithId { id, .. }
        | Rec::Str { id, .. }
        | Rec::ArrPrim { id, .. }
        | Rec::ArrObj { id, .. }
        | Rec::ArrStr { id, .. }
        | Rec::BinArray { id, .. } => Some(*id),
        _ => None,
    }
}

fn index_records(rec: &Rec, index: &mut HashMap<i32, Rec>) {
    if let Some(id) = record_id(rec) {
        index.insert(id, rec.clone());
    }
    match rec {
        Rec::Class { values, .. } | Rec::ClassWithId { values, .. } => {
            for v in values {
                if let Val::Rec(r) = v {
                    index_records(r, index);
                }
            }
        }
        Rec::ArrObj { values, .. } | Rec::ArrStr { values, .. } => {
            for v in values {
                index_records(v, index);
            }
        }
        Rec::BinArray { values, .. } => {
            for v in values {
                if let Val::Rec(r) = v {
                    index_records(r, index);
                }
            }
        }
        _ => {}
    }
}

/// Builds the object graph from a parsed stream. References are
/// resolved through a whole-stream record index, so the Mono
/// writer's forward references (a member reference whose record
/// appears later in the stream) resolve to shared nodes and
/// instance identity is preserved.
struct GraphBuilder {
    index: HashMap<i32, Rec>,
    by_record: HashMap<i32, u32>,
}

impl GraphBuilder {
    fn build(stream: &ParsedStream) -> NrbfResult<NrbfGraph> {
        let mut index = HashMap::new();
        let mut library_name = None;
        for rec in &stream.records {
            if let Rec::Library(_id, name) = rec {
                library_name = Some(name.clone());
            }
            index_records(rec, &mut index);
        }
        let mut builder = GraphBuilder {
            index,
            by_record: HashMap::new(),
        };
        let mut graph = NrbfGraph {
            nodes: Vec::new(),
            root: 0,
            library_name,
            source_ids: Vec::new(),
        };
        graph.root = builder.node_by_id(&mut graph, stream.root_id)?;
        Ok(graph)
    }

    fn is_string_record(&self, rid: i32) -> bool {
        matches!(self.index.get(&rid), Some(Rec::Str { .. }))
    }

    fn node_by_id(&mut self, graph: &mut NrbfGraph, rid: i32) -> NrbfResult<u32> {
        if let Some(&n) = self.by_record.get(&rid) {
            return Ok(n);
        }
        let rec = self
            .index
            .get(&rid)
            .cloned()
            .ok_or_else(|| NrbfError::new(format!("record id {rid} not in stream")))?;
        match &rec {
            Rec::Str { value, .. } => {
                let idx = graph.push(Node::Str(value.clone()), rid);
                self.by_record.insert(rid, idx);
                Ok(idx)
            }
            Rec::ArrPrim { pt, values, .. } => {
                let idx = graph.push(
                    Node::ArrPrim {
                        pt: *pt,
                        values: values.clone(),
                    },
                    rid,
                );
                self.by_record.insert(rid, idx);
                Ok(idx)
            }
            Rec::ArrObj { values, .. } => {
                let idx = graph.push(
                    Node::ArrObj {
                        elements: Vec::new(),
                        elem_ref_str: Vec::new(),
                    },
                    rid,
                );
                self.by_record.insert(rid, idx);
                let mut elements = Vec::new();
                let mut elem_ref_str = Vec::new();
                for v in values {
                    match v {
                        Rec::NullMulti(n) => {
                            for _ in 0..*n {
                                elements.push(GValue::Null);
                                elem_ref_str.push(false);
                            }
                        }
                        _ => {
                            elem_ref_str
                                .push(matches!(v, Rec::Ref(t) if self.is_string_record(*t)));
                            elements.push(self.value_of_rec(graph, v)?);
                        }
                    }
                }
                graph.nodes[idx as usize] = Node::ArrObj {
                    elements,
                    elem_ref_str,
                };
                Ok(idx)
            }
            Rec::ArrStr { values, .. } => {
                let idx = graph.push(
                    Node::ArrStr {
                        elements: Vec::new(),
                    },
                    rid,
                );
                self.by_record.insert(rid, idx);
                let mut elements = Vec::new();
                for v in values {
                    match v {
                        Rec::NullMulti(n) => {
                            for _ in 0..*n {
                                elements.push(GValue::Null);
                            }
                        }
                        _ => elements.push(self.value_of_rec(graph, v)?),
                    }
                }
                graph.nodes[idx as usize] = Node::ArrStr { elements };
                Ok(idx)
            }
            Rec::Class {
                rec: rec_ty,
                info,
                values,
                ..
            } => self.class_node(graph, rid, *rec_ty, info, values),
            Rec::ClassWithId {
                meta, info, values, ..
            } => {
                // The full header's record type comes from the
                // metadata record itself.
                let rec_ty = match self.index.get(meta) {
                    Some(Rec::Class { rec, .. }) => *rec,
                    _ => 0x05,
                };
                self.class_node(graph, rid, rec_ty, info, values)
            }
            Rec::BinArray { .. } => Err(NrbfError::new(
                "BinaryArray records are outside the 0.551 corpus universe",
            )),
            _ => Err(NrbfError::new("record without object id in graph position")),
        }
    }

    fn class_node(
        &mut self,
        graph: &mut NrbfGraph,
        rid: i32,
        rec_ty: u8,
        info: &Rc<ClassInfo>,
        values: &[Val],
    ) -> NrbfResult<u32> {
        let idx = graph.push(
            Node::Class {
                schema: Rc::new(schema_of(info, rec_ty)),
                members: Vec::new(),
                slot_ref_str: Vec::new(),
            },
            rid,
        );
        self.by_record.insert(rid, idx);
        let mut members = Vec::with_capacity(values.len());
        let mut slot_ref_str = Vec::with_capacity(values.len());
        for v in values {
            slot_ref_str.push(match v {
                Val::Rec(r) => matches!(&**r, Rec::Ref(t) if self.is_string_record(*t)),
                _ => false,
            });
            members.push(self.value_of_val(graph, v)?);
        }
        if let Node::Class {
            members: m,
            slot_ref_str: s,
            ..
        } = &mut graph.nodes[idx as usize]
        {
            *m = members;
            *s = slot_ref_str;
        }
        Ok(idx)
    }

    fn value_of_rec(&mut self, graph: &mut NrbfGraph, rec: &Rec) -> NrbfResult<GValue> {
        Ok(match rec {
            Rec::Ref(t) => GValue::Node(self.node_by_id(graph, *t)?),
            Rec::Null => GValue::Null,
            Rec::PrimTyped(pt, v) => GValue::Prim(*pt, v.clone()),
            Rec::Str { .. }
            | Rec::ArrPrim { .. }
            | Rec::ArrObj { .. }
            | Rec::ArrStr { .. }
            | Rec::Class { .. }
            | Rec::ClassWithId { .. } => {
                GValue::Node(self.node_by_id(graph, record_id(rec).unwrap())?)
            }
            _ => return Err(NrbfError::new("unexpected element record")),
        })
    }

    fn value_of_val(&mut self, graph: &mut NrbfGraph, val: &Val) -> NrbfResult<GValue> {
        Ok(match val {
            Val::Prim(pt, v) => GValue::Prim(*pt, v.clone()),
            Val::Rec(rec) => self.value_of_rec(graph, rec)?,
        })
    }
}

// ---------------------------------------------------------------------
// Phantom reconstruction
// ---------------------------------------------------------------------

fn children_of(graph: &NrbfGraph, node: u32) -> Vec<u32> {
    let mut out = Vec::new();
    match &graph.nodes[node as usize] {
        Node::Class { members, .. } => {
            for v in members {
                if let GValue::Node(n) = v {
                    out.push(*n);
                }
            }
        }
        Node::ArrObj { elements, .. } => {
            for v in elements {
                if let GValue::Node(n) = v {
                    out.push(*n);
                }
            }
        }
        Node::ArrStr { elements } => {
            for v in elements {
                if let GValue::Node(n) = v {
                    out.push(*n);
                }
            }
        }
        _ => {}
    }
    out
}

/// Reconstructs the phantom string instances of a parsed graph:
/// simulates the Phase-A id assignment against the source record
/// ids, and wherever the source id of the next object exceeds the
/// simulated id, splits that many reference-to-string member slots
/// (most recent first) into distinct string instances with the
/// same value. After this pass the graph's instance structure
/// reproduces the source stream's id assignment exactly.
fn reconstruct_phantoms(graph: &mut NrbfGraph) -> NrbfResult<()> {
    let actual: HashMap<u32, i32> = graph
        .source_ids
        .iter()
        .enumerate()
        .map(|(i, &id)| (i as u32, id))
        .collect();
    let mut counter: i32 = 0;
    let mut seen: Vec<bool> = vec![false; graph.nodes.len()];
    let give = |_graph: &NrbfGraph,
                counter: &mut i32,
                seen: &mut Vec<bool>,
                node: u32|
     -> NrbfResult<()> {
        *counter += 1;
        seen[node as usize] = true;
        if actual[&node] != *counter {
            return Err(NrbfError::new(format!(
                "id assignment mismatch: source {} simulated {}",
                actual[&node], counter
            )));
        }
        Ok(())
    };
    give(graph, &mut counter, &mut seen, graph.root)?;
    let mut lib_given = false;
    let mut queue: VecDeque<u32> = VecDeque::new();
    queue.push_back(graph.root);
    // (owner node, member/element index) slots eligible for phantom splits
    let mut unattributed: Vec<(u32, usize)> = Vec::new();
    while let Some(obj) = queue.pop_front() {
        if !lib_given {
            if let Node::Class { schema, .. } = &graph.nodes[obj as usize] {
                if schema.in_game_lib {
                    lib_given = true;
                    counter += 1;
                    let lib_actual = graph
                        .library_name
                        .as_ref()
                        .map(|_| source_library_id(graph));
                    if let Some(Some(lid)) = lib_actual {
                        if lid != counter {
                            return Err(NrbfError::new("library id mismatch"));
                        }
                    }
                }
            }
        }
        // Collect this object's slots in scan order.
        enum Slot {
            RefStr(u32, usize),
            Child(u32),
        }
        let mut slots: Vec<Slot> = Vec::new();
        match &graph.nodes[obj as usize] {
            Node::Class {
                members,
                slot_ref_str,
                ..
            } => {
                for (i, v) in members.iter().enumerate() {
                    if slot_ref_str[i] {
                        if let GValue::Node(n) = v {
                            slots.push(Slot::RefStr(obj, i));
                            let _ = n;
                        }
                    } else if let GValue::Node(n) = v {
                        slots.push(Slot::Child(*n));
                    }
                }
            }
            Node::ArrObj {
                elements,
                elem_ref_str,
            } => {
                for (i, v) in elements.iter().enumerate() {
                    if elem_ref_str[i] {
                        slots.push(Slot::RefStr(obj, i));
                    } else if let GValue::Node(n) = v {
                        slots.push(Slot::Child(*n));
                    }
                }
            }
            Node::ArrStr { elements } => {
                for v in elements {
                    if let GValue::Node(n) = v {
                        slots.push(Slot::Child(*n));
                    }
                }
            }
            _ => {}
        }
        for slot in slots {
            match slot {
                Slot::RefStr(owner, idx) => unattributed.push((owner, idx)),
                Slot::Child(child) => {
                    if seen[child as usize] {
                        continue;
                    }
                    let gap = actual[&child] - (counter + 1);
                    if gap < 0 {
                        return Err(NrbfError::new(
                            "negative id gap during phantom reconstruction",
                        ));
                    }
                    for _ in 0..gap {
                        let (owner, idx) = unattributed.pop().ok_or_else(|| {
                            NrbfError::new("id gap with no reference-string slot to split")
                        })?;
                        phantomize(graph, owner, idx);
                        counter += 1;
                    }
                    give(graph, &mut counter, &mut seen, child)?;
                    queue.push_back(child);
                }
            }
        }
    }
    Ok(())
}

fn source_library_id(graph: &NrbfGraph) -> Option<i32> {
    // The library record id is the one positive id in the stream
    // not carried by any node: recover it as the smallest positive
    // source-id gap below the first game class's members. In the
    // corpus it is always 2 (root = 1). We validate the counter
    // against it only when it can be derived unambiguously.
    let mut ids: Vec<i32> = graph
        .source_ids
        .iter()
        .copied()
        .filter(|&i| i > 0)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    // ids are 1..=max with exactly the library id and phantom ids
    // missing from node ids; the library is the missing id that
    // Phase A assigns first, i.e. the smallest missing positive id
    // that is < the second-smallest node id when root == 1.
    let mut candidate = 1;
    for &id in &ids {
        if id == candidate {
            candidate += 1;
        } else if id > candidate {
            return Some(candidate);
        }
    }
    None
}

fn phantomize(graph: &mut NrbfGraph, owner: u32, idx: usize) {
    let target = match &graph.nodes[owner as usize] {
        Node::Class { members, .. } => members[idx].clone(),
        Node::ArrObj { elements, .. } => elements[idx].clone(),
        _ => GValue::Null,
    };
    if let GValue::Node(n) = target {
        if let Node::Str(value) = graph.nodes[n as usize].clone() {
            let fresh = graph.push(Node::Str(value), 0);
            match &mut graph.nodes[owner as usize] {
                Node::Class { members, .. } => members[idx] = GValue::Node(fresh),
                Node::ArrObj { elements, .. } => elements[idx] = GValue::Node(fresh),
                _ => {}
            }
        }
    }
}

// ---------------------------------------------------------------------
// Writer (Phase A id assignment + Phase B emission)
// ---------------------------------------------------------------------

/// Assigns stream ids breadth-first by instance identity.
/// Returns (per-node stream id, order) where `order` lists node
/// indices and `None` (the library pseudo-object) in id order.
fn assign_ids(graph: &NrbfGraph) -> (HashMap<u32, i32>, Vec<Option<u32>>) {
    let mut id_of: HashMap<u32, i32> = HashMap::new();
    let mut order: Vec<Option<u32>> = Vec::new();
    let give = |id_of: &mut HashMap<u32, i32>, order: &mut Vec<Option<u32>>, node: u32| {
        if let std::collections::hash_map::Entry::Vacant(e) = id_of.entry(node) {
            e.insert((order.len() + 1) as i32);
            order.push(Some(node));
        }
    };
    give(&mut id_of, &mut order, graph.root);
    let mut lib_given = false;
    let mut queue: VecDeque<u32> = VecDeque::new();
    queue.push_back(graph.root);
    while let Some(obj) = queue.pop_front() {
        if !lib_given {
            if let Node::Class { schema, .. } = &graph.nodes[obj as usize] {
                if schema.in_game_lib {
                    lib_given = true;
                    order.push(None);
                }
            }
        }
        for child in children_of(graph, obj) {
            if !id_of.contains_key(&child) {
                give(&mut id_of, &mut order, child);
                queue.push_back(child);
            }
        }
    }
    // Renumber after the library insertion.
    let mut id_of: HashMap<u32, i32> = HashMap::new();
    for (i, o) in order.iter().enumerate() {
        if let Some(n) = o {
            id_of.insert(*n, (i + 1) as i32);
        }
    }
    (id_of, order)
}

struct Emitter<'g> {
    graph: &'g NrbfGraph,
    id_of: HashMap<u32, i32>,
    order: Vec<Option<u32>>,
    emitted_strings: HashMap<String, i32>,
    emitted_headers: HashMap<String, i32>,
    lib_emitted: bool,
}

impl<'g> Emitter<'g> {
    fn oid(&self, node: u32) -> i32 {
        self.id_of[&node]
    }
    fn lib_id(&self) -> NrbfResult<i32> {
        for (i, o) in self.order.iter().enumerate() {
            if o.is_none() {
                return Ok((i + 1) as i32);
            }
        }
        Err(NrbfError::new("graph has no library object"))
    }

    fn emit_string_or_ref(&mut self, w: &mut ByteWriter, node: u32, value: &str) {
        if let Some(&first) = self.emitted_strings.get(value) {
            w.u8(0x09);
            w.i32(first);
        } else {
            let rid = self.oid(node);
            self.emitted_strings.insert(value.to_string(), rid);
            w.u8(0x06);
            w.i32(rid);
            w.lps(value);
        }
    }

    fn emit_member_value(&mut self, w: &mut ByteWriter, v: &GValue) {
        match v {
            GValue::Prim(_pt, val) => w.write_prim(val),
            GValue::Null => w.u8(0x0A),
            GValue::Node(n) => match &self.graph.nodes[*n as usize] {
                Node::Str(s) => {
                    let s = s.clone();
                    self.emit_string_or_ref(w, *n, &s);
                }
                _ => {
                    w.u8(0x09);
                    w.i32(self.oid(*n));
                }
            },
        }
    }

    fn emit_elements(&mut self, w: &mut ByteWriter, elements: &[GValue]) {
        let mut i = 0;
        while i < elements.len() {
            match &elements[i] {
                GValue::Null => {
                    let mut j = i;
                    while j < elements.len() && matches!(elements[j], GValue::Null) {
                        j += 1;
                    }
                    let run = j - i;
                    if run == 1 {
                        w.u8(0x0A);
                    } else if run <= 255 {
                        w.u8(0x0D);
                        w.u8(run as u8);
                    } else {
                        w.u8(0x0E);
                        w.i32(run as i32);
                    }
                    i = j;
                }
                GValue::Prim(pt, val) => {
                    w.u8(0x08);
                    w.u8(*pt);
                    w.write_prim(val);
                    i += 1;
                }
                GValue::Node(n) => {
                    let n = *n;
                    match &self.graph.nodes[n as usize] {
                        Node::Str(s) => {
                            let s = s.clone();
                            self.emit_string_or_ref(w, n, &s);
                        }
                        _ => {
                            w.u8(0x09);
                            w.i32(self.oid(n));
                        }
                    }
                    i += 1;
                }
            }
        }
    }

    fn emit_class_record(&mut self, w: &mut ByteWriter, node: u32) -> NrbfResult<()> {
        let (schema, members) = match &self.graph.nodes[node as usize] {
            Node::Class {
                schema, members, ..
            } => (schema.clone(), members.clone()),
            _ => return Err(NrbfError::new("deferred record for non-class node")),
        };
        if let Some(&meta) = self.emitted_headers.get(&schema.name) {
            w.u8(0x01);
            w.i32(self.oid(node));
            w.i32(meta);
            for v in &members {
                self.emit_member_value(w, v);
            }
            return Ok(());
        }
        self.emitted_headers
            .insert(schema.name.clone(), self.oid(node));
        w.u8(schema.rec);
        w.i32(self.oid(node));
        w.lps(&schema.name);
        w.i32(schema.members.len() as i32);
        for m in &schema.members {
            w.lps(&m.name);
        }
        for m in &schema.members {
            w.u8(m.ty);
        }
        for m in &schema.members {
            match &m.addl {
                Addl::Prim(p) => w.u8(*p),
                Addl::ClassName(name) => w.lps(name),
                Addl::ClassNameLib(name, _lib) => {
                    w.lps(name);
                    w.i32(self.lib_id()?);
                }
                Addl::None => {}
            }
        }
        if schema.rec == 0x05 {
            w.i32(self.lib_id()?);
        }
        for v in &members {
            self.emit_member_value(w, v);
        }
        Ok(())
    }

    fn emit_record_for(&mut self, w: &mut ByteWriter, node: u32) -> NrbfResult<()> {
        match &self.graph.nodes[node as usize] {
            Node::Class { .. } => self.emit_class_record(w, node),
            Node::ArrPrim { pt, values } => {
                let (pt, values) = (*pt, values.clone());
                w.u8(0x0F);
                w.i32(self.oid(node));
                w.i32(values.len() as i32);
                w.u8(pt);
                for v in &values {
                    w.write_prim(v);
                }
                Ok(())
            }
            Node::ArrObj { elements, .. } => {
                let elements = elements.clone();
                w.u8(0x10);
                w.i32(self.oid(node));
                w.i32(elements.len() as i32);
                self.emit_elements(w, &elements);
                Ok(())
            }
            Node::ArrStr { elements } => {
                let elements = elements.clone();
                w.u8(0x11);
                w.i32(self.oid(node));
                w.i32(elements.len() as i32);
                self.emit_elements(w, &elements);
                Ok(())
            }
            Node::Str(_) => Ok(()), // strings are always inline
        }
    }

    fn emit(mut self) -> NrbfResult<Vec<u8>> {
        let mut w = ByteWriter::default();
        w.u8(0x00);
        w.i32(self.oid(self.graph.root));
        w.i32(-1);
        w.i32(1);
        w.i32(0);
        let deferred: Vec<u32> = self
            .order
            .iter()
            .filter_map(|o| *o)
            .filter(|n| !matches!(self.graph.nodes[*n as usize], Node::Str(_)))
            .collect();
        for node in deferred {
            if !self.lib_emitted {
                if let Node::Class { schema, .. } = &self.graph.nodes[node as usize] {
                    if schema.in_game_lib {
                        self.lib_emitted = true;
                        let lib_name = self
                            .graph
                            .library_name
                            .clone()
                            .unwrap_or_else(|| ASSEMBLY_CSHARP_LIB.to_string());
                        w.u8(0x0C);
                        w.i32(self.lib_id()?);
                        w.lps(&lib_name);
                    }
                }
            }
            self.emit_record_for(&mut w, node)?;
        }
        w.u8(0x0B);
        Ok(w.buf)
    }
}

/// Parses an NRBF stream into the object graph, reconstructing
/// phantom string instances so the graph re-emits byte-identical
/// bytes.
pub fn read_nrbf(bytes: &[u8]) -> NrbfResult<NrbfGraph> {
    let stream = parse_stream(bytes)?;
    let mut graph = GraphBuilder::build(&stream)?;
    reconstruct_phantoms(&mut graph)?;
    Ok(graph)
}

/// Emits a graph as an NRBF stream in the Mono dialect.
pub fn write_nrbf(graph: &NrbfGraph) -> NrbfResult<Vec<u8>> {
    let (id_of, order) = assign_ids(graph);
    let emitter = Emitter {
        graph,
        id_of,
        order,
        emitted_strings: HashMap::new(),
        emitted_headers: HashMap::new(),
        lib_emitted: false,
    };
    emitter.emit()
}

// ---------------------------------------------------------------------
// Semantic layer: ReplayStartState
// ---------------------------------------------------------------------

/// The ten Blob category lists, in Blob member order.
pub const LIST_NAMES: [&str; 10] = [
    "skill",
    "gacya",
    "dungeon",
    "story",
    "memories",
    "pass",
    "sexroom",
    "fadv",
    "yokukaiwa",
    "kinstock",
];

/// The element kind of a category list (census-proven).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Int,
    Bool,
    Text,
}

/// The element kind for the list at `idx` in Blob member order.
pub fn list_kind(idx: usize) -> ListKind {
    match idx {
        1 => ListKind::Bool, // gacya
        9 => ListKind::Text, // kinstock
        _ => ListKind::Int,
    }
}

/// One element of a category list.
#[derive(Debug, Clone, PartialEq)]
pub enum ListElem {
    Bool(bool),
    Int(i32),
    /// Index into the start state's string-instance arena.
    Text(u32),
    Null,
}

/// One `ArrayList` category table: the `_items` backing array
/// (its length is the capacity; elements at and beyond `size`
/// are null in the original's emission), `_size`, `_version`.
#[derive(Debug, Clone, PartialEq)]
pub struct ListState {
    pub size: usize,
    pub version: i32,
    pub elements: Vec<ListElem>,
}

/// One Pla field value, aligned to the 249-member schema.
#[derive(Debug, Clone, PartialEq)]
pub enum PlaField {
    Bool(bool),
    Int(i32),
    Float(f32),
    /// Index into the start state's string-instance arena.
    Text(u32),
    IntArray(Option<Vec<i32>>),
    /// Instance-arena indices, per element.
    TextArray(Option<Vec<u32>>),
    /// `extraData`: always the empty dictionary in the original
    /// (no producer or consumer exists in the decompiled game).
    ExtraDataEmpty,
}

/// A decoded `ReplayStartState` blob: the state an original-game
/// replay was recorded from.
///
/// String values live in `string_instances`, an arena of string
/// instances: two fields holding the same arena index held the
/// same string instance in the original's object graph, and two
/// fields with equal values at different indices held distinct
/// instances. The distinction is part of the format (it drives
/// the stream's id assignment) and is preserved exactly.
#[derive(Debug, Clone, PartialEq)]
pub struct StartState {
    pub data_version: i32,
    pub pla_fields: Vec<PlaField>,
    pub lists: Vec<ListState>,
    pub string_instances: Vec<String>,
}

fn member(name: &str, ty: u8, addl: Addl) -> MemberDef {
    MemberDef {
        name: name.to_string(),
        ty,
        addl,
    }
}

fn blob_schema() -> Schema {
    let mut members = vec![
        member("data_version", 0, Addl::Prim(8)),
        member("pla", 4, Addl::ClassNameLib("Pla".to_string(), 0)),
    ];
    for name in LIST_NAMES {
        members.push(member(
            name,
            3,
            Addl::ClassName(MSCORLIB_ARRAYLIST.to_string()),
        ));
    }
    Schema {
        name: "ReplayStartState+Blob".to_string(),
        rec: 0x05,
        in_game_lib: true,
        members,
    }
}

fn arraylist_schema() -> Schema {
    Schema {
        name: MSCORLIB_ARRAYLIST.to_string(),
        rec: 0x04,
        in_game_lib: false,
        members: vec![
            member("_items", 5, Addl::None),
            member("_size", 0, Addl::Prim(8)),
            member("_version", 0, Addl::Prim(8)),
        ],
    }
}

fn dictionary_schema() -> Schema {
    Schema {
        name: DICTIONARY_NAME.to_string(),
        rec: 0x04,
        in_game_lib: false,
        members: vec![
            member("Version", 0, Addl::Prim(8)),
            member("Comparer", 3, Addl::ClassName(COMPARER_NAME.to_string())),
            member("HashSize", 0, Addl::Prim(8)),
        ],
    }
}

fn comparer_schema() -> Schema {
    Schema {
        name: COMPARER_NAME.to_string(),
        rec: 0x04,
        in_game_lib: false,
        members: Vec::new(),
    }
}

fn pla_schema() -> Schema {
    let members = PLA_MEMBERS
        .iter()
        .map(|&(name, ty, pt)| {
            let addl = match ty {
                0 | 7 => Addl::Prim(pt),
                3 => Addl::ClassName(DICTIONARY_NAME.to_string()),
                _ => Addl::None,
            };
            MemberDef {
                name: name.to_string(),
                ty,
                addl,
            }
        })
        .collect();
    Schema {
        name: "Pla".to_string(),
        rec: 0x05,
        in_game_lib: true,
        members,
    }
}

/// The expected Pla field kind for schema position `i`.
fn pla_kind(ty: u8, pt: u8) -> &'static str {
    match (ty, pt) {
        (0, 1) => "bool",
        (0, 8) => "int",
        (0, 11) => "float",
        (1, _) => "text",
        (7, _) => "int-array",
        (6, _) => "text-array",
        (3, _) => "extra-data",
        _ => "unknown",
    }
}

// ---------- graph -> StartState ----------

struct SemanticReader<'g> {
    graph: &'g NrbfGraph,
    instances: Vec<String>,
    instance_of: HashMap<u32, u32>,
}

impl<'g> SemanticReader<'g> {
    fn instance(&mut self, node: u32) -> NrbfResult<u32> {
        if let Some(&i) = self.instance_of.get(&node) {
            return Ok(i);
        }
        match &self.graph.nodes[node as usize] {
            Node::Str(s) => {
                let idx = self.instances.len() as u32;
                self.instances.push(s.clone());
                self.instance_of.insert(node, idx);
                Ok(idx)
            }
            _ => Err(NrbfError::new("expected a string node")),
        }
    }

    fn class_members(&self, node: u32) -> NrbfResult<(&Rc<Schema>, &[GValue])> {
        match &self.graph.nodes[node as usize] {
            Node::Class {
                schema, members, ..
            } => Ok((schema, members)),
            _ => Err(NrbfError::new("expected a class node")),
        }
    }

    fn prim_int(&self, v: &GValue) -> NrbfResult<i32> {
        match v {
            GValue::Prim(8, PrimVal::Int32(x)) => Ok(*x),
            _ => Err(NrbfError::new("expected an Int32 primitive")),
        }
    }

    fn read_pla(&mut self, node: u32) -> NrbfResult<Vec<PlaField>> {
        let (schema, members) = self.class_members(node)?;
        if schema.name != "Pla" || members.len() != PLA_MEMBERS.len() {
            return Err(NrbfError::new("Pla schema mismatch"));
        }
        let members = members.to_vec();
        let mut fields = Vec::with_capacity(members.len());
        for (i, v) in members.iter().enumerate() {
            let (name, ty, pt) = PLA_MEMBERS[i];
            let _ = name;
            let field = match pla_kind(ty, pt) {
                "bool" => match v {
                    GValue::Prim(1, PrimVal::Bool(b)) => PlaField::Bool(*b),
                    _ => return Err(NrbfError::new("Pla bool field type mismatch")),
                },
                "int" => PlaField::Int(self.prim_int(v)?),
                "float" => match v {
                    GValue::Prim(11, PrimVal::Single(x)) => PlaField::Float(*x),
                    _ => return Err(NrbfError::new("Pla float field type mismatch")),
                },
                "text" => match v {
                    GValue::Node(n) => PlaField::Text(self.instance(*n)?),
                    GValue::Null => {
                        return Err(NrbfError::new("Pla text field is null (outside corpus)"));
                    }
                    _ => return Err(NrbfError::new("Pla text field type mismatch")),
                },
                "int-array" => match v {
                    GValue::Null => PlaField::IntArray(None),
                    GValue::Node(n) => match &self.graph.nodes[*n as usize] {
                        Node::ArrPrim { pt: 8, values } => PlaField::IntArray(Some(
                            values
                                .iter()
                                .map(|x| match x {
                                    PrimVal::Int32(v) => Ok(*v),
                                    _ => Err(NrbfError::new("int array element type mismatch")),
                                })
                                .collect::<NrbfResult<Vec<i32>>>()?,
                        )),
                        _ => return Err(NrbfError::new("Pla int-array field type mismatch")),
                    },
                    _ => return Err(NrbfError::new("Pla int-array field type mismatch")),
                },
                "text-array" => match v {
                    GValue::Null => PlaField::TextArray(None),
                    GValue::Node(n) => match &self.graph.nodes[*n as usize] {
                        Node::ArrStr { elements } => {
                            let elements = elements.clone();
                            let mut out = Vec::with_capacity(elements.len());
                            for e in &elements {
                                match e {
                                    GValue::Node(sn) => out.push(self.instance(*sn)?),
                                    GValue::Null => {
                                        return Err(NrbfError::new(
                                            "null element in Pla text array (outside corpus)",
                                        ));
                                    }
                                    _ => {
                                        return Err(NrbfError::new(
                                            "Pla text-array element type mismatch",
                                        ));
                                    }
                                }
                            }
                            PlaField::TextArray(Some(out))
                        }
                        _ => return Err(NrbfError::new("Pla text-array field type mismatch")),
                    },
                    _ => return Err(NrbfError::new("Pla text-array field type mismatch")),
                },
                "extra-data" => match v {
                    GValue::Node(n) => {
                        let (dschema, dmembers) = self.class_members(*n)?;
                        if dschema.name != DICTIONARY_NAME || dmembers.len() != 3 {
                            return Err(NrbfError::new("extraData dictionary shape mismatch"));
                        }
                        PlaField::ExtraDataEmpty
                    }
                    _ => return Err(NrbfError::new("extraData is not a dictionary node")),
                },
                _ => return Err(NrbfError::new("unknown Pla field kind")),
            };
            fields.push(field);
        }
        Ok(fields)
    }

    fn read_list(&mut self, node: u32, kind: ListKind) -> NrbfResult<ListState> {
        let (schema, members) = self.class_members(node)?;
        if schema.name != MSCORLIB_ARRAYLIST || members.len() != 3 {
            return Err(NrbfError::new("ArrayList schema mismatch"));
        }
        let members = members.to_vec();
        let size = self.prim_int(&members[1])? as usize;
        let version = self.prim_int(&members[2])?;
        let items_node = match &members[0] {
            GValue::Node(n) => *n,
            _ => return Err(NrbfError::new("ArrayList _items is not an array node")),
        };
        let elements = match &self.graph.nodes[items_node as usize] {
            Node::ArrObj { elements, .. } => elements.clone(),
            _ => return Err(NrbfError::new("ArrayList _items is not an object array")),
        };
        let mut out = Vec::with_capacity(elements.len());
        for e in &elements {
            out.push(match (kind, e) {
                (_, GValue::Null) => ListElem::Null,
                (ListKind::Int, GValue::Prim(8, PrimVal::Int32(x))) => ListElem::Int(*x),
                (ListKind::Bool, GValue::Prim(1, PrimVal::Bool(b))) => ListElem::Bool(*b),
                (ListKind::Text, GValue::Node(n)) => ListElem::Text(self.instance(*n)?),
                _ => return Err(NrbfError::new("ArrayList element kind mismatch")),
            });
        }
        Ok(ListState {
            size,
            version,
            elements: out,
        })
    }
}

/// Decodes a `ReplayStartState` blob from its NRBF bytes.
pub fn deserialize_start_state(bytes: &[u8]) -> NrbfResult<StartState> {
    let graph = read_nrbf(bytes)?;
    let mut reader = SemanticReader {
        graph: &graph,
        instances: Vec::new(),
        instance_of: HashMap::new(),
    };
    let (schema, members) = reader.class_members(graph.root)?;
    if schema.name != "ReplayStartState+Blob" || members.len() != 12 {
        return Err(NrbfError::new("root is not a ReplayStartState Blob"));
    }
    let members = members.to_vec();
    let data_version = reader.prim_int(&members[0])?;
    let pla_node = match &members[1] {
        GValue::Node(n) => *n,
        _ => return Err(NrbfError::new("Blob.pla is not a class node")),
    };
    let pla_fields = reader.read_pla(pla_node)?;
    let mut lists = Vec::with_capacity(10);
    for i in 0..10 {
        let node = match &members[2 + i] {
            GValue::Node(n) => *n,
            _ => return Err(NrbfError::new("Blob list member is not a class node")),
        };
        lists.push(reader.read_list(node, list_kind(i))?);
    }
    Ok(StartState {
        data_version,
        pla_fields,
        lists,
        string_instances: reader.instances,
    })
}

// ---------- StartState -> graph ----------

struct GraphWriter {
    nodes: Vec<Node>,
}

impl GraphWriter {
    fn push(&mut self, node: Node) -> u32 {
        self.nodes.push(node);
        (self.nodes.len() - 1) as u32
    }
}

fn build_graph(state: &StartState) -> NrbfResult<NrbfGraph> {
    if state.pla_fields.len() != PLA_MEMBERS.len() {
        return Err(NrbfError::new(
            "pla_fields does not match the 249-member schema",
        ));
    }
    if state.lists.len() != 10 {
        return Err(NrbfError::new("a start state carries exactly ten lists"));
    }
    let mut w = GraphWriter { nodes: Vec::new() };
    // One string node per instance-arena entry.
    let mut str_nodes = Vec::with_capacity(state.string_instances.len());
    for s in &state.string_instances {
        str_nodes.push(w.push(Node::Str(s.clone())));
    }
    let text = |idx: u32| -> NrbfResult<u32> {
        str_nodes
            .get(idx as usize)
            .copied()
            .ok_or_else(|| NrbfError::new("string instance index out of range"))
    };
    // Pla members.
    let mut pla_members: Vec<GValue> = Vec::with_capacity(PLA_MEMBERS.len());
    for (i, field) in state.pla_fields.iter().enumerate() {
        let (_name, ty, pt) = PLA_MEMBERS[i];
        let v = match (pla_kind(ty, pt), field) {
            ("bool", PlaField::Bool(b)) => GValue::Prim(1, PrimVal::Bool(*b)),
            ("int", PlaField::Int(x)) => GValue::Prim(8, PrimVal::Int32(*x)),
            ("float", PlaField::Float(x)) => GValue::Prim(11, PrimVal::Single(*x)),
            ("text", PlaField::Text(idx)) => GValue::Node(text(*idx)?),
            ("int-array", PlaField::IntArray(None)) => GValue::Null,
            ("int-array", PlaField::IntArray(Some(vals))) => {
                let node = w.push(Node::ArrPrim {
                    pt: 8,
                    values: vals.iter().map(|&x| PrimVal::Int32(x)).collect(),
                });
                GValue::Node(node)
            }
            ("text-array", PlaField::TextArray(None)) => GValue::Null,
            ("text-array", PlaField::TextArray(Some(idxs))) => {
                let mut elements = Vec::with_capacity(idxs.len());
                for &idx in idxs {
                    elements.push(GValue::Node(text(idx)?));
                }
                let node = w.push(Node::ArrStr { elements });
                GValue::Node(node)
            }
            ("extra-data", PlaField::ExtraDataEmpty) => {
                let comparer = w.push(Node::Class {
                    schema: Rc::new(comparer_schema()),
                    members: Vec::new(),
                    slot_ref_str: Vec::new(),
                });
                let dict = w.push(Node::Class {
                    schema: Rc::new(dictionary_schema()),
                    members: vec![
                        GValue::Prim(8, PrimVal::Int32(0)),
                        GValue::Node(comparer),
                        GValue::Prim(8, PrimVal::Int32(0)),
                    ],
                    slot_ref_str: vec![false, false, false],
                });
                GValue::Node(dict)
            }
            _ => return Err(NrbfError::new("Pla field does not match the schema kind")),
        };
        pla_members.push(v);
    }
    let pla_node = w.push(Node::Class {
        schema: Rc::new(pla_schema()),
        members: pla_members,
        slot_ref_str: vec![false; PLA_MEMBERS.len()],
    });
    // Lists.
    let mut blob_members: Vec<GValue> = vec![
        GValue::Prim(8, PrimVal::Int32(state.data_version)),
        GValue::Node(pla_node),
    ];
    for list in &state.lists {
        let mut elements = Vec::with_capacity(list.elements.len());
        for e in &list.elements {
            elements.push(match e {
                ListElem::Bool(b) => GValue::Prim(1, PrimVal::Bool(*b)),
                ListElem::Int(x) => GValue::Prim(8, PrimVal::Int32(*x)),
                ListElem::Text(idx) => GValue::Node(text(*idx)?),
                ListElem::Null => GValue::Null,
            });
        }
        let items = w.push(Node::ArrObj {
            elem_ref_str: vec![false; elements.len()],
            elements,
        });
        let list_node = w.push(Node::Class {
            schema: Rc::new(arraylist_schema()),
            members: vec![
                GValue::Node(items),
                GValue::Prim(8, PrimVal::Int32(list.size as i32)),
                GValue::Prim(8, PrimVal::Int32(list.version)),
            ],
            slot_ref_str: vec![false, false, false],
        });
        blob_members.push(GValue::Node(list_node));
    }
    let root = w.push(Node::Class {
        schema: Rc::new(blob_schema()),
        members: blob_members,
        slot_ref_str: vec![false; 12],
    });
    let node_count = w.nodes.len();
    Ok(NrbfGraph {
        nodes: w.nodes,
        root,
        library_name: Some(ASSEMBLY_CSHARP_LIB.to_string()),
        source_ids: vec![0; node_count],
    })
}

/// Serializes a start state to the original's NRBF bytes.
pub fn serialize_start_state(state: &StartState) -> NrbfResult<Vec<u8>> {
    let graph = build_graph(state)?;
    write_nrbf(&graph)
}

// ---------------------------------------------------------------------
// Text envelope: Base64(GZip(NRBF))
// ---------------------------------------------------------------------

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes exactly as `Convert.ToBase64String`: standard
/// alphabet, padded, no line breaks.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(B64_ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(B64_ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64_ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn b64_value(byte: u8) -> Option<u32> {
    match byte {
        b'A'..=b'Z' => Some(u32::from(byte - b'A')),
        b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decodes as `Convert.FromBase64String` does: ASCII whitespace
/// is ignored; anything else outside the alphabet is an error.
pub fn base64_decode(text: &str) -> NrbfResult<Vec<u8>> {
    let clean: Vec<u8> = text
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .collect();
    if clean.len() % 4 != 0 {
        return Err(NrbfError::new("base64 length is not a multiple of 4"));
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let mut vals = [0u32; 4];
        let mut pad = 0;
        for (i, &b) in chunk.iter().enumerate() {
            if b == b'=' {
                pad += 1;
                vals[i] = 0;
            } else {
                if pad > 0 {
                    return Err(NrbfError::new("base64 padding in mid-quantum"));
                }
                vals[i] = b64_value(b).ok_or_else(|| NrbfError::new("invalid base64 byte"))?;
            }
        }
        if pad > 2 {
            return Err(NrbfError::new("invalid base64 padding"));
        }
        let n = (vals[0] << 18) | (vals[1] << 12) | (vals[2] << 6) | vals[3];
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

/// `ReplayStartState.Capture()`'s text form of a start state.
pub fn start_state_to_text(state: &StartState) -> NrbfResult<String> {
    let nrbf = serialize_start_state(state)?;
    Ok(base64_encode(&gzip_compress(&nrbf)))
}

/// Decodes a `#start_state=` payload captured from the original.
pub fn start_state_from_text(text: &str) -> NrbfResult<StartState> {
    let gz = base64_decode(text)?;
    let nrbf = gzip_decompress(&gz)?;
    deserialize_start_state(&nrbf)
}

// ---------------------------------------------------------------------
// Original .detreplay files
// ---------------------------------------------------------------------

/// One body line of an original replay file.
#[derive(Debug, Clone, PartialEq)]
pub enum ReplayLine {
    /// `F <x> <y> <mask> <count>`: an input run held for
    /// `count` frames (x/y keep their source text; the original
    /// formats them round-trip).
    Frame {
        x: String,
        y: String,
        mask: i64,
        count: u32,
    },
    /// `R <roll>`: a recorded game-event roll.
    Roll(String),
    /// `M <op>`: a recorded mouse operation.
    MouseOp(String),
    /// `C <pick>`: a recorded cursor pick.
    Pick(String),
    /// `K <snapshot>`: a recorded state snapshot check.
    Snapshot(String),
}

/// A complete original-recorded replay (`.detreplay.gz`),
/// decoded end to end: header, start state, and every body line.
#[derive(Debug, Clone, PartialEq)]
pub struct DetReplay {
    /// Header `#key=value` pairs in file order (the
    /// `#DETREPLAY v2-run` version line is not a pair).
    pub header: Vec<(String, String)>,
    pub start_state: StartState,
    pub body: Vec<ReplayLine>,
}

impl DetReplay {
    /// A header value by key.
    #[must_use]
    pub fn header_get(&self, key: &str) -> Option<&str> {
        self.header
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn header_int(&self, key: &str) -> Option<i64> {
        self.header_get(key)?.parse().ok()
    }

    /// `#stage=`.
    #[must_use]
    pub fn stage(&self) -> Option<i64> {
        self.header_int("stage")
    }

    /// `#seed=`.
    #[must_use]
    pub fn seed(&self) -> Option<i64> {
        self.header_int("seed")
    }

    /// `#frames=`: the run's total frame count.
    #[must_use]
    pub fn frames_total(&self) -> Option<u64> {
        self.header_get("frames")?.parse().ok()
    }

    /// The sum of the frame counts over all `F` body lines;
    /// equals [`DetReplay::frames_total`] in a well-formed file.
    #[must_use]
    pub fn frame_input_total(&self) -> u64 {
        self.body
            .iter()
            .map(|l| match l {
                ReplayLine::Frame { count, .. } => u64::from(*count),
                _ => 0,
            })
            .sum()
    }

    /// Decodes a complete `.detreplay.gz` file's bytes.
    pub fn from_gz_bytes(gz: &[u8]) -> NrbfResult<DetReplay> {
        let text = gzip_decompress(gz)?;
        let text =
            String::from_utf8(text).map_err(|_| NrbfError::new("detreplay text is not UTF-8"))?;
        Self::from_text(&text)
    }

    /// Decodes a gunzipped `.detreplay` text.
    pub fn from_text(text: &str) -> NrbfResult<DetReplay> {
        let mut header = Vec::new();
        let mut start_state: Option<StartState> = None;
        let mut body = Vec::new();
        let mut lines = text.lines();
        match lines.next() {
            Some("#DETREPLAY v2-run") => {}
            _ => return Err(NrbfError::new("missing #DETREPLAY v2-run header line")),
        }
        for line in lines {
            if let Some(rest) = line.strip_prefix('#') {
                let (key, value) = rest
                    .split_once('=')
                    .ok_or_else(|| NrbfError::new("malformed detreplay header line"))?;
                if key == "start_state" {
                    start_state = Some(start_state_from_text(value)?);
                }
                header.push((key.to_string(), value.to_string()));
            } else if let Some(rest) = line.strip_prefix("F ") {
                let parts: Vec<&str> = rest.split(' ').collect();
                if parts.len() != 4 {
                    return Err(NrbfError::new("malformed F line in detreplay"));
                }
                body.push(ReplayLine::Frame {
                    x: parts[0].to_string(),
                    y: parts[1].to_string(),
                    mask: parts[2].parse().map_err(|_| NrbfError::new("bad F mask"))?,
                    count: parts[3]
                        .parse()
                        .map_err(|_| NrbfError::new("bad F count"))?,
                });
            } else if let Some(rest) = line.strip_prefix("R ") {
                body.push(ReplayLine::Roll(rest.to_string()));
            } else if let Some(rest) = line.strip_prefix("M ") {
                body.push(ReplayLine::MouseOp(rest.to_string()));
            } else if let Some(rest) = line.strip_prefix("C ") {
                body.push(ReplayLine::Pick(rest.to_string()));
            } else if let Some(rest) = line.strip_prefix("K ") {
                body.push(ReplayLine::Snapshot(rest.to_string()));
            } else {
                return Err(NrbfError::new(format!(
                    "unknown detreplay body line: {line:.40}"
                )));
            }
        }
        let start_state =
            start_state.ok_or_else(|| NrbfError::new("detreplay has no #start_state line"))?;
        Ok(DetReplay {
            header,
            start_state,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips() {
        for data in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
            assert_eq!(base64_decode(&base64_encode(data)).unwrap(), data);
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_decode("Zm9v YmFy\n").unwrap(), b"foobar");
    }
}
