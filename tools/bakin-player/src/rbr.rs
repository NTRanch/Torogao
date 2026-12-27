//! `.rbr` serialized-ROM reader (Yukar.Common, romVersion 74).
//!
//! Grammar of record (GT15-DESIGN.md), derived from the ILSpy
//! decompilation of the specimen's `common.dll` and proven
//! byte-exact against all 60 specimen files: a file is `"YUKAR"`
//! plus chunks to EOF; a chunk is an i32 payload length, an i16
//! signature, and the payload. The first chunk is the system
//! container (sig 1: i16 romVersion + i32 lastUsedSwitch). Inner
//! chunks are i32-length-prefixed payloads parsed on a sub-stream,
//! so unknown inner content is skipped by length, never guessed.
//! Primitives are .NET BinaryReader: strings are
//! 7-bit-encoded-length + UTF-8, GUIDs are 16 raw bytes in
//! `Guid.ToByteArray()` order, bool is one byte, numbers are LE.

/// Chunk signatures the player interprets.
pub mod sig {
    pub const SYSTEM: i16 = 1;
    pub const GAME_SETTINGS: i16 = 256;
    pub const MAP: i16 = 768;
    pub const EVENT: i16 = 1792;
    pub const SCRIPT: i16 = 1808;
}

/// Script triggers (Yukar.Common.Rom.Script.Trigger).
pub mod trigger {
    pub const NONE: i32 = 0;
    pub const AUTO: i32 = 1;
    pub const AUTO_REPEAT: i32 = 5;
    pub const AUTO_PARALLEL: i32 = 8;
    pub const INIT: i32 = 13;
}

/// Command function codes the stepper treats specially.
pub mod func {
    pub const END: i32 = 8;
    pub const MESSAGE: i32 = 29;
    pub const CHOICES: i32 = 30;
    pub const PLMOVE: i32 = 20;
}

/// Caps: a corrupt count fails by name instead of allocating or
/// looping without bound.
const MAX_COUNT: usize = 1_000_000;
const MAX_ATTR_DEPTH: usize = 8;

#[derive(Debug, PartialEq, Eq)]
pub enum RbrError {
    BadMagic,
    Truncated(&'static str),
    ChunkOverrun,
    BadString,
    CountTooLarge(&'static str),
    UnknownAttrType(u8),
    AttrUnterminated,
    AttrTooDeep,
    /// A parsed item did not consume its chunk payload exactly.
    NotEndExact(&'static str),
}

impl std::fmt::Display for RbrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RbrError::BadMagic => write!(f, "bad magic (not a YUKAR file)"),
            RbrError::Truncated(what) => write!(f, "rbr truncated at {what}"),
            RbrError::ChunkOverrun => write!(f, "chunk length overruns the file"),
            RbrError::BadString => write!(f, "malformed length-prefixed string"),
            RbrError::CountTooLarge(what) => write!(f, "count too large at {what}"),
            RbrError::UnknownAttrType(t) => write!(f, "unknown attribute type {t}"),
            RbrError::AttrUnterminated => write!(f, "attribute list is not terminated"),
            RbrError::AttrTooDeep => write!(f, "attribute nesting too deep"),
            RbrError::NotEndExact(what) => write!(f, "{what} did not consume its payload exactly"),
        }
    }
}

impl std::error::Error for RbrError {}

/// A bounded reader over one (sub-)stream.
#[derive(Clone)]
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Reader<'a> {
        Reader {
            buf,
            pos: 0,
            end: buf.len(),
        }
    }

    /// A reader over `buf[pos..pos+len]`, for chunk payloads.
    fn sub(&self, pos: usize, len: usize) -> Result<Reader<'a>, RbrError> {
        if pos > self.end || len > self.end - pos {
            return Err(RbrError::ChunkOverrun);
        }
        Ok(Reader {
            buf: self.buf,
            pos,
            end: pos + len,
        })
    }

    pub fn is_eos(&self) -> bool {
        self.pos >= self.end
    }

    pub fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], RbrError> {
        if n > self.end - self.pos {
            return Err(RbrError::Truncated(what));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn i32(&mut self) -> Result<i32, RbrError> {
        let s = self.take(4, "i32")?;
        Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub fn i64(&mut self) -> Result<i64, RbrError> {
        let s = self.take(8, "i64")?;
        Ok(i64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }

    pub fn f32(&mut self) -> Result<f32, RbrError> {
        let s = self.take(4, "f32")?;
        Ok(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub fn boolean(&mut self) -> Result<bool, RbrError> {
        Ok(self.take(1, "bool")?[0] != 0)
    }

    /// A GUID in .NET string form.
    pub fn guid(&mut self) -> Result<String, RbrError> {
        let b = self.take(16, "guid")?;
        let d1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let d2 = u16::from_le_bytes([b[4], b[5]]);
        let d3 = u16::from_le_bytes([b[6], b[7]]);
        Ok(format!(
            "{d1:08x}-{d2:04x}-{d3:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
        ))
    }

    /// A .NET BinaryReader string: 7-bit-encoded length + UTF-8.
    pub fn string(&mut self) -> Result<String, RbrError> {
        let mut len: usize = 0;
        let mut shift = 0;
        loop {
            if shift >= 35 {
                return Err(RbrError::BadString);
            }
            let byte = self.take(1, "string length")?[0];
            len |= ((byte & 0x7f) as usize) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
        }
        let bytes = self.take(len, "string bytes")?;
        String::from_utf8(bytes.to_vec()).map_err(|_| RbrError::BadString)
    }

    /// Read an inner chunk (i32 length + payload) and hand its
    /// payload to `parse`, then continue after the payload
    /// regardless of how much `parse` consumed — the readChunk law.
    pub fn chunk<T>(
        &mut self,
        parse: impl FnOnce(&mut Reader<'a>) -> Result<T, RbrError>,
    ) -> Result<T, RbrError> {
        let len = self.i32()?;
        if len < 0 {
            return Err(RbrError::ChunkOverrun);
        }
        let mut sub = self.sub(self.pos, len as usize)?;
        let out = parse(&mut sub)?;
        self.pos += len as usize;
        Ok(out)
    }

    /// Skip one inner chunk by length.
    pub fn skip_chunk(&mut self) -> Result<(), RbrError> {
        self.chunk(|_| Ok(()))
    }

    fn count(&mut self, what: &'static str) -> Result<usize, RbrError> {
        let n = self.i32()?;
        if n < 0 || n as usize > MAX_COUNT {
            return Err(RbrError::CountTooLarge(what));
        }
        Ok(n as usize)
    }
}

/// One top-level chunk: signature and payload span.
#[derive(Debug, Clone, Copy)]
pub struct Chunk {
    pub sig: i16,
    pub offset: usize,
    pub len: usize,
}

/// Walk a whole `.rbr` file: magic, then chunks exactly to EOF.
/// Returns the romVersion from the system chunk and the chunks.
pub fn walk(data: &[u8]) -> Result<(i16, Vec<Chunk>), RbrError> {
    if !data.starts_with(b"YUKAR") {
        return Err(RbrError::BadMagic);
    }
    let mut r = Reader {
        buf: data,
        pos: 5,
        end: data.len(),
    };
    let mut chunks = Vec::new();
    let mut version = None;
    while !r.is_eos() {
        let len = r.i32()?;
        if len < 0 {
            return Err(RbrError::ChunkOverrun);
        }
        let sig_bytes = r.take(2, "chunk signature")?;
        let sig = i16::from_le_bytes([sig_bytes[0], sig_bytes[1]]);
        let offset = r.pos;
        if (len as usize) > r.end - r.pos {
            return Err(RbrError::ChunkOverrun);
        }
        if sig == sig::SYSTEM {
            let mut sr = r.sub(offset, len as usize)?;
            let v = sr.take(2, "rom version")?;
            version = Some(i16::from_le_bytes([v[0], v[1]]));
        }
        chunks.push(Chunk {
            sig,
            offset,
            len: len as usize,
        });
        r.pos += len as usize;
    }
    let version = version.ok_or(RbrError::Truncated("system chunk"))?;
    Ok((version, chunks))
}

/// The header every RomItem body opens with (romVersion >= 23).
#[derive(Debug, Clone)]
pub struct RomBase {
    pub guid: String,
    pub name: String,
    pub tags: String,
    pub category: String,
}

pub fn rom_base(r: &mut Reader<'_>) -> Result<RomBase, RbrError> {
    Ok(RomBase {
        guid: r.guid()?,
        name: r.string()?,
        tags: r.string()?,
        category: r.string()?,
    })
}

/// GameSettings opening fields: party, money, start position and
/// start map (the rest of the body is settings chunks the player
/// does not interpret).
#[derive(Debug)]
pub struct GameHead {
    pub base: RomBase,
    pub party: Vec<String>,
    pub money: i32,
    pub start_x: i32,
    pub start_z: i32,
    pub start_map: String,
}

pub fn game_head(payload: &[u8]) -> Result<GameHead, RbrError> {
    let mut r = Reader::new(payload);
    let base = rom_base(&mut r)?;
    let party_n = r.count("party")?;
    let mut party = Vec::with_capacity(party_n);
    for _ in 0..party_n {
        party.push(r.guid()?);
    }
    let inv_n = r.count("inventory")?;
    for _ in 0..inv_n {
        let _ = r.guid()?;
        let _ = r.i32()?;
    }
    let money = r.i32()?;
    let start_x = r.i32()?;
    let start_z = r.i32()?;
    let start_map = r.guid()?;
    Ok(GameHead {
        base,
        party,
        money,
        start_x,
        start_z,
        start_map,
    })
}

/// One script command attribute.
#[derive(Debug, Clone, PartialEq)]
pub enum Attr {
    Int(i32),
    Guid(String),
    Str(String),
    Var(String),
    LocalVar(String),
    Spot { map: String, id: i32, pos: [f32; 3] },
    Array(String, Box<Attr>),
    Float(f32),
}

fn attr_payload(r: &mut Reader<'_>, tag: u8, depth: usize) -> Result<Attr, RbrError> {
    if depth > MAX_ATTR_DEPTH {
        return Err(RbrError::AttrTooDeep);
    }
    Ok(match tag {
        1 => Attr::Int(r.i32()?),
        2 => Attr::Guid(r.guid()?),
        3 => Attr::Str(r.string()?),
        4 => Attr::Var(r.string()?),
        5 => Attr::LocalVar(r.string()?),
        6 => {
            let map = r.guid()?;
            let id = r.i32()?;
            let _discarded = r.string()?;
            let pos = [r.f32()?, r.f32()?, r.f32()?];
            Attr::Spot { map, id, pos }
        }
        7 => {
            let name = r.string()?;
            let nested = r.i32()?;
            if !(0..=8).contains(&nested) || nested == 0 {
                return Err(RbrError::UnknownAttrType(nested as u8));
            }
            Attr::Array(name, Box::new(attr_payload(r, nested as u8, depth + 1)?))
        }
        8 => Attr::Float(r.f32()?),
        other => return Err(RbrError::UnknownAttrType(other)),
    })
}

/// An AttrList: u8 type tags (0-terminated), then the payloads in
/// tag order.
pub fn attr_list(r: &mut Reader<'_>) -> Result<Vec<Attr>, RbrError> {
    let mut tags = Vec::new();
    loop {
        if r.is_eos() {
            return Err(RbrError::AttrUnterminated);
        }
        let tag = r.take(1, "attribute tag")?[0];
        if tag == 0 {
            break;
        }
        tags.push(tag);
        if tags.len() > 255 {
            return Err(RbrError::AttrUnterminated);
        }
    }
    let mut out = Vec::with_capacity(tags.len());
    for tag in tags {
        out.push(attr_payload(r, tag, 0)?);
    }
    Ok(out)
}

/// One script command.
#[derive(Debug, Clone)]
pub struct Command {
    pub func: i32,
    pub indent: i32,
    pub attrs: Vec<Attr>,
}

/// A Script chunk (sig 1808), parsed end-exact.
#[derive(Debug)]
pub struct Script {
    pub base: RomBase,
    pub trigger: i32,
    pub commands: Vec<Command>,
}

pub fn script(payload: &[u8]) -> Result<Script, RbrError> {
    let mut r = Reader::new(payload);
    let base = rom_base(&mut r)?;
    let trigger = r.i32()?;
    let n = r.count("script commands")?;
    let mut commands = Vec::with_capacity(n);
    for _ in 0..n {
        let func = r.i32()?;
        let indent = r.i32()?;
        let attrs = attr_list(&mut r)?;
        commands.push(Command {
            func,
            indent,
            attrs,
        });
    }
    let _ignore_height = r.boolean()?;
    let _expand_area = r.boolean()?;
    if !r.is_eos() {
        return Err(RbrError::NotEndExact("script"));
    }
    Ok(Script {
        base,
        trigger,
        commands,
    })
}

/// One event-sheet condition.
#[derive(Debug, Clone)]
pub struct Condition {
    pub cond_type: i32,
    pub comparison: i32,
    pub index: i32,
    pub option: i32,
    pub ref_guid: String,
    pub name: String,
    pub local: bool,
}

fn condition(r: &mut Reader<'_>) -> Result<Condition, RbrError> {
    let cond_type = r.i32()?;
    let comparison = r.i32()?;
    let index = r.i32()?;
    let option = r.i32()?;
    let ref_guid = r.guid()?;
    let name = r.string()?;
    let local = r.boolean()?;
    // COND_TYPE_ARRAY_SW (10) / ARRAY_VAR (11) carry a pointer.
    if cond_type == 10 || cond_type == 11 {
        let _pointer = r.i32()?;
        let _pointer_name = r.string()?;
    }
    // COND_TYPE_BATTLE (9) with option > 2 carries an AttrList.
    if cond_type == 9 && option > 2 {
        let _ = attr_list(r)?;
    }
    Ok(Condition {
        cond_type,
        comparison,
        index,
        option,
        ref_guid,
        name,
        local,
    })
}

/// One event sheet: conditions plus the script it selects.
#[derive(Debug, Clone)]
pub struct Sheet {
    pub name: String,
    pub script: String,
    pub conditions: Vec<Condition>,
}

fn sheet(r: &mut Reader<'_>) -> Result<Sheet, RbrError> {
    let n = r.count("sheet conditions")?;
    let mut conditions = Vec::with_capacity(n);
    for _ in 0..n {
        conditions.push(condition(r)?);
    }
    let name = r.string()?;
    let _graphic = r.guid()?;
    let _direction = r.i32()?;
    let _priority = r.i32()?;
    let _collidable = r.boolean()?;
    let _move_speed = r.i32()?;
    let _fix_direction = r.boolean()?;
    let _move_type = r.i32()?;
    let _move_timing = r.i32()?;
    let script = r.guid()?;
    let _graphic_motion = r.string()?;
    // romVersion >= 12: moving-limit and collision-area sub-chunks,
    // then flags, then a stream-end-gated optional tail.
    r.skip_chunk()?;
    r.skip_chunk()?;
    let _lift_mode = r.boolean()?;
    let _camera_link = r.boolean()?;
    if !r.is_eos() {
        let _through_from_bottom = r.boolean()?;
        if !r.is_eos() {
            let _weight = r.f32()?;
            if !r.is_eos() {
                let _event_collidable = r.boolean()?;
                let _use_physics = r.boolean()?;
                if !r.is_eos() {
                    let _fix_pos = r.boolean()?;
                    if !r.is_eos() {
                        let _sheet_type = r.i32()?;
                    }
                }
            }
        }
    }
    if !r.is_eos() {
        let _map_icon_image_id = r.i32()?;
    }
    if !r.is_eos() {
        return Err(RbrError::NotEndExact("event sheet"));
    }
    Ok(Sheet {
        name,
        script,
        conditions,
    })
}

/// An Event chunk (sig 1792), parsed end-exact.
#[derive(Debug)]
pub struct Event {
    pub base: RomBase,
    pub sheets: Vec<Sheet>,
}

pub fn event(payload: &[u8]) -> Result<Event, RbrError> {
    let mut r = Reader::new(payload);
    let base = rom_base(&mut r)?;
    let n = r.count("event sheets")?;
    let mut sheets = Vec::with_capacity(n);
    for _ in 0..n {
        sheets.push(r.chunk(|sub| sheet(sub))?);
    }
    let _template_type = r.guid()?;
    let _template_info = r.string()?;
    // romVersion >= 24: parent guid + property sub-chunk.
    let _parent = r.guid()?;
    r.skip_chunk()?;
    if !r.is_eos() {
        let _valid = r.boolean()?;
        let _parent_valid = r.boolean()?;
        if !r.is_eos() {
            let _symbol_color = r.i32()?;
        }
    }
    if !r.is_eos() {
        return Err(RbrError::NotEndExact("event"));
    }
    Ok(Event { base, sheets })
}

/// One placed-event reference from a Map chunk.
#[derive(Debug, Clone)]
pub struct EventRef {
    pub event_guid: String,
    pub pos: [f32; 3],
    pub name: String,
}

fn event_ref(r: &mut Reader<'_>, version: i16) -> Result<EventRef, RbrError> {
    // MapObjectBase.load: at romVersion >= 72 an option sub-chunk
    // precedes the fields.
    if version >= 72 {
        r.skip_chunk()?;
    }
    let _pos_x_int = r.i32()?;
    let _pos_z_int = r.i32()?;
    let _pos_y_int = r.i32()?;
    let event_guid = r.guid()?;
    let _category = r.string()?;
    let _scale_x = r.f32()?;
    let pos = [r.f32()?, r.f32()?, r.f32()?];
    let _scale_y = r.f32()?;
    let _scale_z = r.f32()?;
    let mut name = String::new();
    if !r.is_eos() {
        let _rot = [r.f32()?, r.f32()?, r.f32()?];
        name = r.string()?;
        if !r.is_eos() {
            let _floated = r.boolean()?;
            if !r.is_eos() {
                let _base_id = r.guid()?;
                if !r.is_eos() {
                    let _cast_guid = r.guid()?;
                    if version >= 72 {
                        let _save_position = r.boolean()?;
                    }
                }
            }
        }
    }
    Ok(EventRef {
        event_guid,
        pos,
        name,
    })
}

/// A Map chunk's identity plus its placed-event references. The
/// rest of the payload (terrain, objects, stairs) is walked past,
/// not interpreted — the smallest player's named bound.
pub fn map_event_refs(payload: &[u8], version: i16) -> Result<(RomBase, Vec<EventRef>), RbrError> {
    let mut r = Reader::new(payload);
    let base = rom_base(&mut r)?;
    let format = r.i32()?;
    if format >= 6 {
        let _category = r.string()?;
    }
    if format >= 4 {
        let _modified = r.i64()?;
    }
    let n = r.count("map event refs")?;
    let mut refs = Vec::with_capacity(n);
    for _ in 0..n {
        refs.push(r.chunk(|sub| event_ref(sub, version))?);
    }
    Ok((base, refs))
}

/// The FuncType name table (Yukar.Common.Rom.Script.FuncType,
/// 175 values, in enum order).
pub const FUNC_NAMES: [&str; 175] = [
    "IF",
    "LOOP",
    "LABEL",
    "JUMP",
    "BREAK",
    "EXEC",
    "PAUSE",
    "RESUME",
    "END",
    "WAIT",
    "ROTATE",
    "WALK",
    "WALKSPEED",
    "PRIORITY",
    "GRAPHIC",
    "MOVE",
    "PLROTATE",
    "PLWALK",
    "SW_PLLOCK",
    "SW_PLLOCKROTATE",
    "PLMOVE",
    "PLAYBGM",
    "PLAYSE",
    "SPHIDE",
    "SPMOVE",
    "SPPICTURE",
    "SPTEXT",
    "EFFECT",
    "SCREEN",
    "MESSAGE",
    "CHOICES",
    "VARIABLE",
    "SWITCH",
    "ITEM",
    "MONEY",
    "STATUS",
    "BATTLE",
    "SHOP",
    "INN",
    "SAVE",
    "EXIT",
    "FIELD",
    "PARTY",
    "DIALOGUE",
    "TELOP",
    "EMOTE",
    "IFSWITCH",
    "IFVARIABLE",
    "IFITEM",
    "IFMONEY",
    "IFPARTY",
    "PLHIDE",
    "EVHIDE",
    "CAMERA_OLD",
    "PLPRIORITY",
    "CHG_EXP",
    "CHG_SKILL",
    "CHG_STTAILM",
    "CHG_HPMP",
    "FULLRECOV",
    "SCREEN_FADE",
    "SCREEN_COLOR",
    "SCREEN_SHAKE",
    "SCREEN_FLASH",
    "PLAYJINGLE",
    "BOSSBATTLE",
    "SW_ENCOUNTING",
    "SW_SAVE",
    "SW_MENU",
    "PLGRAPHIC",
    "HLVARIABLE",
    "ELSE",
    "ENDIF",
    "ENDLOOP",
    "BRANCH",
    "BLANK",
    "STOPSE",
    "SW_CAMLOCK",
    "SW_DASH",
    "PLWALKSPEED",
    "SCRIPT_CS",
    "DEBUGFUNC",
    "CHANGE_HERO_NAME",
    "STRING_VARIABLE",
    "IF_STRING_VARIABLE",
    "CHANGE_STRING_VARIABLE",
    "ROUTE_MOVE",
    "IF_INVENTORY_EMPTY",
    "ITEM_THROW_OUT",
    "WALK_IN_ROWS",
    "WALK_IN_ROWS_ORDER",
    "CHANGE_GAMEOVER_ACTION",
    "CHANGE_PLAYER_HEIGHT",
    "CHANGE_HEIGHT",
    "FALL_PLAYER",
    "FALL_EVENT",
    "CHANGE_PLAYER_MOVABLE",
    "CHANGE_MOVABLE",
    "SW_JUMP",
    "JUMP_CONFIG",
    "JOINT_WEAPON",
    "SHOT_EVENT_OLD",
    "DESTROY_EVENT",
    "CHANGE_PLAYER_SCALE",
    "CHANGE_SCALE",
    "SHOT_EVENT",
    "INVINCIBLE",
    "GET_TERRAIN",
    "PLSNAP",
    "EVSNAP",
    "CAM_PROJ",
    "CAM_POSANGLE",
    "CAM_OPTION",
    "MODIFY_MATERIAL",
    "PLWALK_TGT",
    "EVWALK_TGT",
    "BTL_SW_UI",
    "BTL_HEAL",
    "BTL_SELECTOR",
    "BTL_ACTION",
    "BTL_STATUS",
    "BTL_STOP",
    "BTL_APPEAR",
    "BTL_VARIABLE",
    "BTL_IFBATTLE",
    "EQUIP",
    "COMMENT",
    "BTL_IFMONSTER",
    "BTL_SW_CAMERA",
    "WEBBROWSER",
    "FACEEMOTION",
    "CHANGE_JOB",
    "CAM_ANIMATION",
    "PLAYMOVIE",
    "PLAYBGS",
    "SHOW_SCORE_BOARD",
    "COL_CONTACT",
    "COL_RAYCAST",
    "CHANGE_LAYOUT",
    "ITEMMENU",
    "ROTATE_XYZ",
    "ROTATEPL_XYZ",
    "ADDFORCE",
    "ADDFORCEPL",
    "HLSTRVARIABLE",
    "CHANGE_RENDER",
    "REPLACE_STRING_VARIABLE",
    "BTL_SPEED",
    "PLMOTION",
    "MOTION",
    "PLSUBGRP",
    "SUBGRP",
    "SHOW_TITLE",
    "SHOW_MENU",
    "SHOW_LAYOUT",
    "EV_SELECTOR",
    "CAM_POSE",
    "ENHANCE_ITEM",
    "CHANGE_ITEM_NAME",
    "CHG_CONTROL",
    "SW_WALK",
    "ELIF",
    "STEPSOUND",
    "MINICODE",
    "CALL_CS",
    "ADVANCED_ENHANCE_ITEM",
    "CHANGE_GROWTH_FACTOR",
    "GET_CAST_STATUS",
    "GET_ITEM_PARAMETER",
    "COMMENT_OUT",
    "CHANGE_BATTLE_CAMERA",
    "CHG_EVHPMP",
    "PLBLENDSHAPE",
    "BLENDSHAPE",
    "CHANGE_SKIT_CAMERA",
];

/// Name a command function code; unknown codes stay numeric.
pub fn func_name(func: i32) -> String {
    if (0..FUNC_NAMES.len() as i32).contains(&func) {
        FUNC_NAMES[func as usize].to_string()
    } else {
        format!("FUNC_{func}")
    }
}

/// Name a script trigger; unknown codes stay numeric.
pub fn trigger_name(trigger: i32) -> String {
    match trigger {
        0 => "NONE".into(),
        1 => "AUTO".into(),
        2 => "TALK".into(),
        3 => "HIT".into(),
        4 => "HIT_FROM_EV".into(),
        5 => "AUTO_REPEAT".into(),
        6 => "PARALLEL".into(),
        7 => "PARALLEL_MV".into(),
        8 => "AUTO_PARALLEL".into(),
        9 => "BATTLE_START".into(),
        10 => "BATTLE_TURN".into(),
        11 => "BATTLE_PARALLEL".into(),
        12 => "BATTLE_END".into(),
        13 => "INIT".into(),
        14 => "TERM".into(),
        15 => "GETITEM".into(),
        other => format!("TRIGGER_{other}"),
    }
}
