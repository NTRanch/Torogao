//! Full BIN_ (SKFE) node-tree decoder: the visual half of the E1
//! Effekseer route.
//!
//! `parse` in `lib.rs` treats the compiled node payload as an opaque
//! sized, hashed remainder. This module decodes it: the BIN_ body
//! header (resource lists, dynamic inputs and equations, rendering
//! node counts, magnification, default seed, culling) and the whole
//! node tree (common values, translation / rotation / scaling,
//! generation location, renderer-common block, per-type renderer
//! parameters, sounds, children), for SKFE versions 15, 1500 and
//! 1610.
//!
//! The grammar mirrors the upstream Effekseer runtime loader
//! (EffectImplemented::LoadBody, EffectNodeImplemented::LoadParameter
//! and the per-type LoadRendererParameter functions), recovered from
//! the open-source runtime and validated against the corpus: all 521
//! specimen files (374 loose + 147 HNP) consume their primary BIN_
//! body exactly to the last byte under this walk. Refusals name the
//! exact cause. Dual-payload files are decoded from their primary
//! (first) BIN_ body, the payload of record; `decode_body` is public
//! so a caller can walk a fallback body too.
//!
//! Bounds are checked on every read; counts are capped before use.
#![forbid(unsafe_code)]

/// SKFE versions this decoder supports (same set as E1's parser).
pub const SUPPORTED_SKFE_VERSIONS: [i32; 3] = [15, 1500, 1610];

const MAX_RESOURCES_PER_LIST: i32 = 1024;
const MAX_PATH_CHARS: i32 = 1024;
const MAX_DYNAMIC_INPUTS: i32 = 1024;
const MAX_DYNAMIC_EQUATIONS: i32 = 1024;
const MAX_EQUATION_BYTES: i32 = 102400;
const MAX_CHILDREN: i32 = 1024;
const MAX_GENERATION_DEPTH: u32 = 255;
const MAX_FCURVE_KEYS: i32 = 65536;
const MAX_MATERIAL_ITEMS: i32 = 1024;
const MAX_FORCE_FIELDS: i32 = 4;

/// A float range as stored: `{ max, min }` on disk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RandF {
    pub min: f32,
    pub max: f32,
}

impl RandF {
    pub const ZERO: RandF = RandF { min: 0.0, max: 0.0 };
    pub const ONE: RandF = RandF { min: 1.0, max: 1.0 };
    pub fn mean(&self) -> f32 {
        (self.min + self.max) / 2.0
    }
}

/// An int range as stored: `{ max, min }` on disk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RandI {
    pub min: i32,
    pub max: i32,
}

impl RandI {
    pub fn mean(&self) -> f32 {
        (self.min + self.max) as f32 / 2.0
    }
}

/// A Vec3 range as stored: `{ max, min }` on disk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RandV3 {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl RandV3 {
    pub const ZERO: RandV3 = RandV3 {
        min: [0.0; 3],
        max: [0.0; 3],
    };
    pub fn mean(&self) -> [f32; 3] {
        [
            (self.min[0] + self.max[0]) / 2.0,
            (self.min[1] + self.max[1]) / 2.0,
            (self.min[2] + self.max[2]) / 2.0,
        ]
    }
}

/// A Vec2 range as stored: `{ max, min }` on disk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RandV2 {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Translation {
    Fixed([f32; 3]),
    Pva {
        loc: RandV3,
        vel: RandV3,
        acc: RandV3,
    },
    Easing {
        start: RandV3,
        end: RandV3,
    },
    /// FCurve / NurbsCurve / ViewOffset / None: decoded for
    /// consumption, not evaluated by the stage-1 simulation.
    Other,
}

impl Translation {
    /// The static anchor position the simulation composes with.
    pub fn anchor(&self) -> [f32; 3] {
        match self {
            Translation::Fixed(p) => *p,
            Translation::Pva { loc, .. } => loc.mean(),
            Translation::Easing { start, .. } => start.mean(),
            Translation::Other => [0.0; 3],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rotation {
    Fixed([f32; 3]),
    Pva {
        loc: RandV3,
        vel: RandV3,
        acc: RandV3,
    },
    Easing {
        start: RandV3,
        end: RandV3,
    },
    Other,
}

impl Rotation {
    pub fn anchor(&self) -> [f32; 3] {
        match self {
            Rotation::Fixed(p) => *p,
            Rotation::Pva { loc, .. } => loc.mean(),
            Rotation::Easing { start, .. } => start.mean(),
            Rotation::Other => [0.0; 3],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scaling {
    Fixed([f32; 3]),
    Pva {
        loc: RandV3,
        vel: RandV3,
        acc: RandV3,
    },
    Easing {
        start: RandV3,
        end: RandV3,
    },
    SinglePva {
        pos: RandF,
        vel: RandF,
        acc: RandF,
    },
    SingleEasing {
        start: RandF,
        end: RandF,
    },
    Other,
}

impl Scaling {
    pub fn anchor(&self) -> [f32; 3] {
        match self {
            Scaling::Fixed(p) => *p,
            Scaling::Pva { loc, .. } => loc.mean(),
            Scaling::Easing { start, .. } => start.mean(),
            Scaling::SinglePva { pos, .. } => [pos.mean(); 3],
            Scaling::SingleEasing { start, .. } => [start.mean(); 3],
            Scaling::Other => [1.0; 3],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GenLocation {
    Point(RandV3),
    Sphere {
        radius: RandF,
        rot_x: RandF,
        rot_y: RandF,
    },
    Circle {
        division: i32,
        radius: RandF,
        angle_start: RandF,
        angle_end: RandF,
    },
    Line {
        division: i32,
        start: RandV3,
        end: RandV3,
    },
    Model(i32),
    Other,
}

/// All-type color parameter (sprite/ribbon/ring/track/model tint).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AllColor {
    Fixed([u8; 4]),
    Random {
        min: [u8; 4],
        max: [u8; 4],
    },
    Easing {
        start_min: [u8; 4],
        start_max: [u8; 4],
        end_min: [u8; 4],
        end_max: [u8; 4],
    },
    /// FCurve / gradient colors: decoded, not evaluated in stage 1.
    Other,
}

impl AllColor {
    pub fn fixed_or_white(&self) -> [u8; 4] {
        match self {
            AllColor::Fixed(c) => *c,
            _ => [255, 255, 255, 255],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NodeKind {
    Root,
    None,
    Sprite,
    Ribbon,
    Ring,
    Model,
    Track,
}

impl NodeKind {
    pub fn name(&self) -> &'static str {
        match self {
            NodeKind::Root => "root",
            NodeKind::None => "none",
            NodeKind::Sprite => "sprite",
            NodeKind::Ribbon => "ribbon",
            NodeKind::Ring => "ring",
            NodeKind::Model => "model",
            NodeKind::Track => "track",
        }
    }
}

/// One decoded node. Fields the stage-1 simulation does not use are
/// still decoded (consumption is the grammar proof) but not stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub max_generation: i32,
    pub life: RandI,
    pub gen_interval: RandF,
    pub gen_offset: RandF,
    pub translation: Translation,
    pub rotation: Rotation,
    pub scaling: Scaling,
    pub location: GenLocation,
    pub material: i32,
    pub tex_color: i32,
    pub alpha_blend: i32,
    pub billboard: i32,
    pub all_color: AllColor,
    /// Sprite quad corners (ll, lr, ul, ur) when the node carries a
    /// position block (Default with version >= 8, or Fixed).
    pub sprite_corners: Option<[[f32; 2]; 4]>,
    pub model_index: i32,
    pub ring_vertex_count: i32,
    pub children: Vec<Node>,
}

impl Node {
    fn root() -> Node {
        Node {
            kind: NodeKind::Root,
            max_generation: 1,
            life: RandI { min: 1, max: 1 },
            gen_interval: RandF::ONE,
            gen_offset: RandF::ZERO,
            translation: Translation::Other,
            rotation: Rotation::Other,
            scaling: Scaling::Other,
            location: GenLocation::Point(RandV3::ZERO),
            material: 0,
            tex_color: -1,
            alpha_blend: 0,
            billboard: 0,
            all_color: AllColor::Fixed([255, 255, 255, 255]),
            sprite_corners: None,
            model_index: -1,
            ring_vertex_count: 0,
            children: Vec::new(),
        }
    }

    /// Total nodes in this subtree, including this node.
    pub fn subtree_nodes(&self) -> usize {
        1 + self.children.iter().map(Node::subtree_nodes).sum::<usize>()
    }
}

/// A fully decoded BIN_ body.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedEffect {
    pub version: i32,
    pub magnification: f32,
    pub seed: i32,
    pub dynamic_inputs: Vec<f32>,
    pub root: Node,
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    ctx: &'static str,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8], ctx: &'static str) -> Self {
        Reader { bytes, pos: 0, ctx }
    }
    fn left(&self) -> usize {
        self.bytes.len() - self.pos
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.bytes.len())
            .ok_or_else(|| format!("{}: truncated at byte {}", self.ctx, self.pos))?;
        let out = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(out)
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        self.take(n).map(|_| ())
    }
    fn i32(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f32(&mut self) -> Result<f32, String> {
        let b = self.take(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn vec3(&mut self) -> Result<[f32; 3], String> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }
    fn rand_f(&mut self) -> Result<RandF, String> {
        let max = self.f32()?;
        let min = self.f32()?;
        Ok(RandF { min, max })
    }
    fn rand_i(&mut self) -> Result<RandI, String> {
        let max = self.i32()?;
        let min = self.i32()?;
        Ok(RandI { min, max })
    }
    fn rand_v3(&mut self) -> Result<RandV3, String> {
        let max = self.vec3()?;
        let min = self.vec3()?;
        Ok(RandV3 { min, max })
    }
    fn rand_v2(&mut self) -> Result<RandV2, String> {
        let max = [self.f32()?, self.f32()?];
        let min = [self.f32()?, self.f32()?];
        Ok(RandV2 { min, max })
    }
    fn ref_min_max(&mut self) -> Result<RandI, String> {
        // RefMinMax stores { Max, Min } like the random ranges.
        self.rand_i()
    }
    fn color(&mut self) -> Result<[u8; 4], String> {
        let b = self.take(4)?;
        Ok([b[0], b[1], b[2], b[3]])
    }
    /// A bounded sub-reader over the next `n` bytes; the parent
    /// advances by `n` regardless of how much the sub-reader reads.
    fn sub(&mut self, n: usize) -> Result<Reader<'a>, String> {
        let bytes = self.take(n)?;
        Ok(Reader::new(bytes, self.ctx))
    }
}

/// Walk the EFKE container and return its BIN_ bodies in order.
pub fn bin_bodies(bytes: &[u8]) -> Result<Vec<&[u8]>, String> {
    let mut r = Reader::new(bytes, "EFKE");
    if r.take(4)? != b"EFKE" {
        return Err("bad magic: not an EFKE container".to_string());
    }
    let container_version = r.i32()?;
    if container_version != 0 {
        return Err(format!(
            "unsupported EFKE container version {container_version}"
        ));
    }
    let mut bins = Vec::new();
    while r.left() > 0 {
        let tag = r.take(4)?.to_vec();
        let size = r.i32()?;
        if size < 0 {
            return Err(format!("EFKE: negative chunk size {size}"));
        }
        let body = r.take(size as usize)?;
        match tag.as_slice() {
            b"BIN_" => bins.push(body),
            b"INFO" | b"EDIT" => {}
            other => {
                return Err(format!(
                    "EFKE: unknown chunk {:?}",
                    String::from_utf8_lossy(other)
                ));
            }
        }
    }
    if bins.is_empty() {
        return Err("EFKE: no BIN_ chunk".to_string());
    }
    Ok(bins)
}

/// Decode a whole `.efkefc` file from its primary BIN_ body.
pub fn decode_file(bytes: &[u8]) -> Result<DecodedEffect, String> {
    let bins = bin_bodies(bytes)?;
    decode_body(bins[0])
}

fn read_path_list(r: &mut Reader) -> Result<(), String> {
    let count = r.i32()?;
    if !(0..=MAX_RESOURCES_PER_LIST).contains(&count) {
        return Err(format!("{}: resource count {count} out of bounds", r.ctx));
    }
    for _ in 0..count {
        let chars = r.i32()?;
        if !(0..=MAX_PATH_CHARS).contains(&chars) {
            return Err(format!("{}: path char count {chars} out of bounds", r.ctx));
        }
        r.skip((chars as usize) * 2)?;
    }
    Ok(())
}

fn gradient(r: &mut Reader) -> Result<(), String> {
    let colors = r.i32()?;
    if !(0..=8).contains(&colors) {
        return Err(format!(
            "{}: gradient color count {colors} out of bounds",
            r.ctx
        ));
    }
    r.skip(20 * colors as usize)?;
    let alphas = r.i32()?;
    if !(0..=8).contains(&alphas) {
        return Err(format!(
            "{}: gradient alpha count {alphas} out of bounds",
            r.ctx
        ));
    }
    r.skip(8 * alphas as usize)?;
    Ok(())
}

fn procedural_model(r: &mut Reader, version: i32) -> Result<(), String> {
    match r.i32()? {
        0 => {
            // Mesh
            r.skip(8)?; // angle begin/end
            r.skip(8)?; // divisions
            if version >= 1608 {
                r.skip(4)?; // rotate
            }
        }
        1 => {
            // Ribbon
            r.skip(4 + 4 + 4 + 24 + 4)?;
        }
        t => return Err(format!("{}: procedural model type {t} unknown", r.ctx)),
    }
    match r.i32()? {
        0 => r.skip(12)?, // Sphere
        1 => r.skip(8)?,  // Cone
        2 => r.skip(12)?, // Cylinder
        3 => r.skip(32)?, // Spline4
        t => return Err(format!("{}: procedural primitive {t} unknown", r.ctx)),
    }
    r.skip(4)?; // axis type
    r.skip(24 + 36 + 36)?; // tilt / wave / curl noise
    r.skip(24)?; // upper + middle colors
    if version >= 1608 {
        r.skip(12 + 8)?; // lower colors + color center position
    }
    r.skip(8)?; // color center area
    if version >= 1608 {
        r.skip(36 + 16)?; // vertex color noise + uv position/size
    }
    Ok(())
}

fn curves_and_procedural(r: &mut Reader, version: i32) -> Result<(), String> {
    read_path_list(r)?;
    let pm = r.i32()?;
    if !(0..=MAX_RESOURCES_PER_LIST).contains(&pm) {
        return Err(format!(
            "{}: procedural model count {pm} out of bounds",
            r.ctx
        ));
    }
    for _ in 0..pm {
        procedural_model(r, version)?;
    }
    Ok(())
}

/// Decode one BIN_ body (SKFE payload) in full.
pub fn decode_body(body: &[u8]) -> Result<DecodedEffect, String> {
    let mut r = Reader::new(body, "BIN_");
    if r.take(4)? != b"SKFE" {
        return Err("BIN_: bad SKFE magic".to_string());
    }
    let version = r.i32()?;
    if !SUPPORTED_SKFE_VERSIONS.contains(&version) {
        return Err(format!("BIN_: unsupported SKFE version {version}"));
    }
    read_path_list(&mut r)?; // color
    if version >= 9 {
        read_path_list(&mut r)?; // normal
        read_path_list(&mut r)?; // distortion
    }
    if version >= 1 {
        read_path_list(&mut r)?; // sound
    }
    if version >= 6 {
        read_path_list(&mut r)?; // model
    }
    if version >= 15 {
        read_path_list(&mut r)?; // material
    }
    if version >= 1607 {
        curves_and_procedural(&mut r, version)?;
    }
    let mut dynamic_inputs = Vec::new();
    if version >= 14 {
        let n = r.i32()?;
        if !(0..=MAX_DYNAMIC_INPUTS).contains(&n) {
            return Err(format!("BIN_: dynamic input count {n} out of bounds"));
        }
        for _ in 0..n {
            dynamic_inputs.push(r.f32()?);
        }
        let eq = r.i32()?;
        if !(0..=MAX_DYNAMIC_EQUATIONS).contains(&eq) {
            return Err(format!("BIN_: dynamic equation count {eq} out of bounds"));
        }
        for _ in 0..eq {
            let size = r.i32()?;
            if !(0..=MAX_EQUATION_BYTES).contains(&size) {
                return Err(format!("BIN_: dynamic equation size {size} out of bounds"));
            }
            r.skip(size as usize)?;
        }
    }
    if (1600..1607).contains(&version) {
        curves_and_procedural(&mut r, version)?;
    }
    if version >= 13 {
        let count = r.i32()?;
        let threshold = r.i32()?;
        if !(0..=MAX_RESOURCES_PER_LIST).contains(&count)
            || !(0..=MAX_RESOURCES_PER_LIST).contains(&threshold)
        {
            return Err(format!(
                "BIN_: rendering nodes {count}/{threshold} out of bounds"
            ));
        }
    }
    let mut magnification = 1.0f32;
    if version >= 2 {
        magnification = r.f32()?;
    }
    let mut seed = -1i32;
    if version >= 11 {
        seed = r.i32()?;
    }
    if version >= 9 {
        match r.i32()? {
            0 => {}
            1 => r.skip(16)?, // Sphere: radius + location
            s => return Err(format!("BIN_: culling shape {s} unknown")),
        }
    }
    if version >= 1702 {
        r.skip(12)?; // LOD distances (unreachable for supported versions)
    }
    let root = node(&mut r, version, 0)?;
    if r.left() != 0 {
        return Err(format!("BIN_: {} trailing bytes after node tree", r.left()));
    }
    Ok(DecodedEffect {
        version,
        magnification,
        seed,
        dynamic_inputs,
        root,
    })
}

// ---------------- FCurve ----------------

/// One FCurve (no timeline word); returns bytes consumed.
fn fcurve(r: &mut Reader) -> Result<usize, String> {
    let start = r.pos;
    r.skip(8)?; // start/end edge
    r.skip(8)?; // offset max/min
    r.skip(4)?; // offset
    r.skip(4)?; // len
    let freq = r.i32()?;
    let count = r.i32()?;
    if !(0..=MAX_FCURVE_KEYS).contains(&count) {
        return Err(format!("{}: fcurve key count {count} out of bounds", r.ctx));
    }
    if count > 0 && freq <= 0 {
        return Err(format!(
            "{}: fcurve key count {count} with freq {freq}",
            r.ctx
        ));
    }
    r.skip(4 * count as usize)?;
    Ok(r.pos - start)
}

/// Timeline word + `n` FCurves; returns bytes consumed.
fn fcurve_n(r: &mut Reader, n: usize) -> Result<usize, String> {
    let start = r.pos;
    r.skip(4)?; // timeline
    for _ in 0..n {
        fcurve(r)?;
    }
    Ok(r.pos - start)
}

// ---------------- ParameterEasing ----------------

/// Parse a ParameterEasing block of `size` bytes on a sub-reader and
/// return its (start, end) random values of `rand_bytes` each
/// (8 = float, 16 = vec2, 24 = vec3). Consumption is the whole block,
/// as upstream skips to the block end after parsing.
fn easing(
    r: &mut Reader,
    size: i32,
    rand_bytes: usize,
    version: i32,
    min_dyn: i32,
    min_append: i32,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    if !(0..=64 * 1024).contains(&size) {
        return Err(format!("{}: easing size {size} out of bounds", r.ctx));
    }
    let elem_num = rand_bytes / 8;
    let mut sub = r.sub(size as usize)?;
    if version >= min_dyn {
        sub.skip(16)?; // RefEqS + RefEqE
    }
    let start = sub.take(rand_bytes)?.to_vec();
    let end = sub.take(rand_bytes)?.to_vec();
    if version >= min_append {
        if sub.i32()? > 0 {
            sub.skip(8)?; // RefEqM
            sub.skip(rand_bytes)?; // middle
        }
        if sub.i32()? == 0 {
            sub.skip(12)?; // StartEndSpeed params
        }
        sub.skip(4)?; // channel
        if sub.i32()? > 0 {
            sub.skip(4 * elem_num)?; // per-element types
        }
    } else {
        sub.skip(12)?; // params[0..2]
    }
    Ok((start, end))
}

fn easing_f32(
    r: &mut Reader,
    size: i32,
    version: i32,
    min_dyn: i32,
    min_append: i32,
) -> Result<(RandF, RandF), String> {
    let (s, e) = easing(r, size, 8, version, min_dyn, min_append)?;
    let parse = |b: &[u8]| RandF {
        min: f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
        max: f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
    };
    Ok((parse(&s), parse(&e)))
}

fn easing_v3(
    r: &mut Reader,
    size: i32,
    version: i32,
    min_dyn: i32,
    min_append: i32,
) -> Result<(RandV3, RandV3), String> {
    let (s, e) = easing(r, size, 24, version, min_dyn, min_append)?;
    let parse = |b: &[u8]| {
        let mut max = [0.0f32; 3];
        let mut min = [0.0f32; 3];
        for i in 0..3 {
            max[i] = f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
            min[i] = f32::from_le_bytes([
                b[12 + i * 4],
                b[12 + i * 4 + 1],
                b[12 + i * 4 + 2],
                b[12 + i * 4 + 3],
            ]);
        }
        RandV3 { min, max }
    };
    Ok((parse(&s), parse(&e)))
}

/// LoadFloatEasing: size-prefixed ParameterEasing<float> at version
/// >= 1608, else the fixed 28-byte pre-1608 easing_float form.
fn float_easing(r: &mut Reader, version: i32) -> Result<(RandF, RandF), String> {
    if version >= 1608 {
        let size = r.i32()?;
        easing_f32(r, size, version, 1608, 1608)
    } else {
        easing_f32(r, 28, version, 1608, 1608)
    }
}

// ---------------- sized fixed/PVA blocks ----------------

fn sized_sub<'a>(r: &mut Reader<'a>, expect: usize, what: &str) -> Result<Reader<'a>, String> {
    let size = r.i32()?;
    if size != expect as i32 {
        return Err(format!(
            "{}: {what} size {size} != expected {expect}",
            r.ctx
        ));
    }
    r.sub(size as usize)
}

fn translation(r: &mut Reader, version: i32) -> Result<Translation, String> {
    match r.i32()? {
        0 => {
            let mut blk = sized_sub(r, if version >= 14 { 16 } else { 12 }, "translation fixed")?;
            if version >= 14 {
                blk.skip(4)?; // RefEq
            }
            Ok(Translation::Fixed(blk.vec3()?))
        }
        1 => {
            let mut blk = sized_sub(r, if version >= 14 { 96 } else { 72 }, "translation pva")?;
            if version >= 14 {
                blk.ref_min_max()?;
                blk.ref_min_max()?;
                blk.ref_min_max()?;
            }
            Ok(Translation::Pva {
                loc: blk.rand_v3()?,
                vel: blk.rand_v3()?,
                acc: blk.rand_v3()?,
            })
        }
        2 => {
            let size = r.i32()?;
            let (start, end) = easing_v3(r, size, version, 14, 1600)?;
            Ok(Translation::Easing { start, end })
        }
        3 => {
            let size = r.i32()?;
            if !(0..=1024 * 1024).contains(&size) {
                return Err(format!(
                    "{}: translation fcurve size {size} out of bounds",
                    r.ctx
                ));
            }
            let used = fcurve_n(r, 3)?;
            if used != size as usize {
                return Err(format!(
                    "{}: translation fcurve size word {size} != consumed {used}",
                    r.ctx
                ));
            }
            Ok(Translation::Other)
        }
        4 => {
            r.skip(16)?; // NurbsCurve
            Ok(Translation::Other)
        }
        5 => {
            r.rand_f()?; // ViewOffset
            Ok(Translation::Other)
        }
        _ => Ok(Translation::Other), // None / unknown: type word only
    }
}

fn rotation(r: &mut Reader, version: i32) -> Result<Rotation, String> {
    match r.i32()? {
        0 => {
            let mut blk = sized_sub(r, if version >= 14 { 16 } else { 12 }, "rotation fixed")?;
            if version >= 14 {
                blk.skip(4)?;
            }
            Ok(Rotation::Fixed(blk.vec3()?))
        }
        1 => {
            let mut blk = sized_sub(r, if version >= 14 { 96 } else { 72 }, "rotation pva")?;
            if version >= 14 {
                blk.ref_min_max()?;
                blk.ref_min_max()?;
                blk.ref_min_max()?;
            }
            Ok(Rotation::Pva {
                loc: blk.rand_v3()?,
                vel: blk.rand_v3()?,
                acc: blk.rand_v3()?,
            })
        }
        2 => {
            let size = r.i32()?;
            let (start, end) = easing_v3(r, size, version, 14, 1600)?;
            Ok(Rotation::Easing { start, end })
        }
        3 => {
            let mut blk = sized_sub(r, 48, "rotation axis-pva")?;
            let _axis = blk.rand_v3()?;
            let _rot = blk.rand_f()?;
            let _vel = blk.rand_f()?;
            let _acc = blk.rand_f()?;
            Ok(Rotation::Other)
        }
        4 => {
            // AxisEasing: size word, axis, float easing; upstream does
            // NOT skip to the size end afterwards — mirror it.
            let _size = r.i32()?;
            r.rand_v3()?;
            float_easing(r, version)?;
            Ok(Rotation::Other)
        }
        5 => {
            let size = r.i32()?;
            if !(0..=1024 * 1024).contains(&size) {
                return Err(format!(
                    "{}: rotation fcurve size {size} out of bounds",
                    r.ctx
                ));
            }
            let used = fcurve_n(r, 3)?;
            if used != size as usize {
                return Err(format!(
                    "{}: rotation fcurve size word {size} != consumed {used}",
                    r.ctx
                ));
            }
            Ok(Rotation::Other)
        }
        6 => {
            r.i32()?; // RotateToViewpoint: size word only
            Ok(Rotation::Other)
        }
        7 => {
            let size = r.i32()?;
            if size < 4 {
                return Err(format!("{}: rotation velocity size {size} < 4", r.ctx));
            }
            r.i32()?;
            Ok(Rotation::Other)
        }
        _ => Ok(Rotation::Other),
    }
}

fn scaling(r: &mut Reader, version: i32) -> Result<Scaling, String> {
    match r.i32()? {
        0 => {
            let mut blk = sized_sub(r, if version >= 14 { 16 } else { 12 }, "scaling fixed")?;
            if version >= 14 {
                blk.skip(4)?;
            }
            Ok(Scaling::Fixed(blk.vec3()?))
        }
        1 => {
            let mut blk = sized_sub(r, if version >= 14 { 96 } else { 72 }, "scaling pva")?;
            if version >= 14 {
                blk.ref_min_max()?;
                blk.ref_min_max()?;
                blk.ref_min_max()?;
            }
            Ok(Scaling::Pva {
                loc: blk.rand_v3()?,
                vel: blk.rand_v3()?,
                acc: blk.rand_v3()?,
            })
        }
        2 => {
            let size = r.i32()?;
            let (start, end) = easing_v3(r, size, version, 14, 1600)?;
            Ok(Scaling::Easing { start, end })
        }
        3 => {
            let mut blk = sized_sub(r, 24, "scaling single-pva")?;
            Ok(Scaling::SinglePva {
                pos: blk.rand_f()?,
                vel: blk.rand_f()?,
                acc: blk.rand_f()?,
            })
        }
        4 => {
            let size = r.i32()?;
            let (start, end) = easing_f32(r, size, version, 1608, 1608)?;
            Ok(Scaling::SingleEasing { start, end })
        }
        5 => {
            let size = r.i32()?;
            if !(0..=1024 * 1024).contains(&size) {
                return Err(format!(
                    "{}: scaling fcurve size {size} out of bounds",
                    r.ctx
                ));
            }
            let used = fcurve_n(r, 3)?;
            if used != size as usize {
                return Err(format!(
                    "{}: scaling fcurve size word {size} != consumed {used}",
                    r.ctx
                ));
            }
            Ok(Scaling::Other)
        }
        6 => {
            let size = r.i32()?;
            if !(0..=1024 * 1024).contains(&size) {
                return Err(format!(
                    "{}: scaling single-fcurve size {size} out of bounds",
                    r.ctx
                ));
            }
            let used = fcurve_n(r, 1)?;
            if used != size as usize {
                return Err(format!(
                    "{}: scaling single-fcurve size word {size} != consumed {used}",
                    r.ctx
                ));
            }
            Ok(Scaling::Other)
        }
        _ => Ok(Scaling::Other),
    }
}

fn generation_location(r: &mut Reader, version: i32) -> Result<GenLocation, String> {
    r.i32()?; // EffectsRotation
    match r.i32()? {
        0 => Ok(GenLocation::Point(r.rand_v3()?)),
        1 => Ok(GenLocation::Sphere {
            radius: r.rand_f()?,
            rot_x: r.rand_f()?,
            rot_y: r.rand_f()?,
        }),
        2 => {
            if version >= 1602 {
                r.i32()?; // Reference
            }
            let index = r.i32()?;
            r.i32()?; // type
            if version >= 1802 {
                r.i32()?;
            }
            Ok(GenLocation::Model(index))
        }
        3 => {
            let division = r.i32()?;
            let radius = r.rand_f()?;
            let angle_start = r.rand_f()?;
            let angle_end = r.rand_f()?;
            r.i32()?; // type
            r.i32()?; // axis direction
            r.rand_f()?; // angle noize
            Ok(GenLocation::Circle {
                division,
                radius,
                angle_start,
                angle_end,
            })
        }
        4 => {
            let division = r.i32()?;
            let start = r.rand_v3()?;
            let end = r.rand_v3()?;
            r.rand_f()?; // position noize
            r.i32()?; // type
            Ok(GenLocation::Line {
                division,
                start,
                end,
            })
        }
        t => Err(format!("{}: generation location type {t} unknown", r.ctx)),
    }
}

fn force_field(r: &mut Reader, version: i32) -> Result<(), String> {
    if version >= 1500 {
        let count = r.i32()?;
        if !(0..=MAX_FORCE_FIELDS).contains(&count) {
            return Err(format!(
                "{}: force field count {count} out of bounds",
                r.ctx
            ));
        }
        for _ in 0..count {
            let t = r.i32()?;
            if version >= 1600 {
                r.skip(4 + 12 + 12)?; // power, position, rotation
            }
            match t {
                2 => r.skip(4)?, // Force: gravitation flag
                4 => {
                    if version >= 1601 {
                        r.skip(4)?; // Vortex: type
                    }
                }
                1 => {
                    // Turbulence
                    if version >= 1601 {
                        r.skip(4)?; // type
                    }
                    r.skip(4 + 4)?; // seed, scale
                    if version < 1601 {
                        r.skip(4)?; // strength
                    }
                    r.skip(4)?; // octave
                }
                8 | 9 => r.skip(12)?, // Gravity / AttractiveForce
                _ => {}               // Wind, Drag, None, unknown: no payload
            }
            if version >= 1600 {
                match r.i32()? {
                    0 => {}
                    1 => r.skip(12)?,     // Sphere falloff: common only
                    2 | 3 => r.skip(24)?, // Tube / Cone: common + shape
                    f => return Err(format!("{}: force field falloff type {f} unknown", r.ctx)),
                }
            }
        }
    }
    if version <= 1600 {
        // LocationAbs compatibility block.
        match r.i32()? {
            0 => {
                let size = r.i32()?;
                if size != 0 {
                    return Err(format!("{}: location-abs none size {size} != 0", r.ctx));
                }
            }
            1 => {
                let size = r.i32()?;
                if size != 12 {
                    return Err(format!("{}: location-abs gravity size {size} != 12", r.ctx));
                }
                r.skip(12)?;
            }
            2 => {
                let size = r.i32()?;
                if size != 16 {
                    return Err(format!(
                        "{}: location-abs attractive size {size} != 16",
                        r.ctx
                    ));
                }
                r.skip(16)?;
            }
            _ => {} // unknown: upstream consumes only the type word
        }
    }
    Ok(())
}

// ---------------- renderer-common ----------------

fn uv(r: &mut Reader, version: i32, uv_index: i32) -> Result<(), String> {
    match r.i32()? {
        0 => Ok(()),     // Default
        1 => r.skip(16), // Fixed: rectf
        2 => {
            // Animation
            r.skip(16)?; // rectf position
            r.skip(16)?; // frame length, counts, loop type
            r.rand_i()?; // start frame
            if version >= 1600 && uv_index == 0 {
                r.skip(4)?; // interpolation type
            }
            Ok(())
        }
        3 => {
            r.rand_v2()?;
            r.rand_v2()?;
            r.rand_v2()?;
            Ok(())
        }
        4 => {
            fcurve_n(r, 2)?;
            fcurve_n(r, 2)?;
            Ok(())
        }
        t => Err(format!("{}: uv type {t} unknown", r.ctx)),
    }
}

fn random_color(r: &mut Reader, version: i32) -> Result<([u8; 4], [u8; 4]), String> {
    if version >= 4 {
        r.skip(2)?; // mode + reserved
    }
    let max = r.color()?;
    let min = r.color()?;
    Ok((min, max))
}

fn all_type_color(r: &mut Reader, version: i32) -> Result<AllColor, String> {
    match r.i32()? {
        0 => Ok(AllColor::Fixed(r.color()?)),
        1 => {
            let (min, max) = random_color(r, version)?;
            Ok(AllColor::Random { min, max })
        }
        2 => {
            let (smin, smax) = random_color(r, version)?;
            let (emin, emax) = random_color(r, version)?;
            r.skip(12)?; // easing params
            Ok(AllColor::Easing {
                start_min: smin,
                start_max: smax,
                end_min: emin,
                end_max: emax,
            })
        }
        3 => {
            fcurve_n(r, 4)?;
            Ok(AllColor::Other)
        }
        4 => {
            gradient(r)?;
            Ok(AllColor::Other)
        }
        t => Err(format!("{}: all-type color type {t} unknown", r.ctx)),
    }
}

fn custom_data(r: &mut Reader, _version: i32) -> Result<(), String> {
    match r.i32()? {
        0 | 60 => Ok(()), // None / DynamicInput
        20 => r.skip(8),  // Fixed2D
        21 => r.skip(16), // Random2D
        22 => r.skip(44), // Easing2D
        23 => fcurve_n(r, 2).map(|_| ()),
        40 => r.skip(16), // Fixed4D
        53 => fcurve_n(r, 4).map(|_| ()),
        _ => Ok(()), // unknown: upstream asserts in debug, consumes nothing
    }
}

fn renderer_common(r: &mut Reader, version: i32, nd: &mut Node) -> Result<(), String> {
    if version >= 15 {
        let material = r.i32()?;
        nd.material = material;
        if material == 0 || material == 7 {
            // Default / Lighting
            if version >= 1600 {
                r.skip(4)?; // emissive scaling
            }
        }
        if material == 0 || material == 6 || material == 7 {
            // Default / BackDistortion / Lighting
            nd.tex_color = r.i32()?;
            r.i32()?; // normal
            if version >= 1600 {
                r.skip(20)?; // alpha, uv distortion, blend, blend alpha, blend uv distortion
            }
        } else {
            // File (any other value)
            r.i32()?; // material index
            let textures = r.i32()?;
            if !(0..=MAX_MATERIAL_ITEMS).contains(&textures) {
                return Err(format!(
                    "{}: material textures {textures} out of bounds",
                    r.ctx
                ));
            }
            r.skip(8 * textures as usize)?;
            let uniforms = r.i32()?;
            if !(0..=MAX_MATERIAL_ITEMS).contains(&uniforms) {
                return Err(format!(
                    "{}: material uniforms {uniforms} out of bounds",
                    r.ctx
                ));
            }
            r.skip(16 * uniforms as usize)?;
            if version >= 1703 {
                let grads = r.i32()?;
                if !(0..=MAX_MATERIAL_ITEMS).contains(&grads) {
                    return Err(format!(
                        "{}: material gradients {grads} out of bounds",
                        r.ctx
                    ));
                }
                for _ in 0..grads {
                    gradient(r)?;
                }
            }
        }
    } else {
        nd.tex_color = r.i32()?;
    }
    nd.alpha_blend = r.i32()?;
    r.skip(8)?; // texture filter/wrap 0
    if version >= 15 {
        r.skip(8)?; // filter/wrap 1
    }
    if version >= 1600 {
        r.skip(40)?; // filter/wrap 2..6
    }
    if version >= 5 {
        r.skip(8)?; // ztest, zwrite
    }
    if r.i32()? != 0 {
        r.skip(16)?; // fade in
    }
    if r.i32()? != 0 {
        r.skip(16)?; // fade out
    }
    uv(r, version, 0)?;
    if version >= 1600 {
        uv(r, version, 1)?;
        uv(r, version, 2)?;
        r.skip(4)?; // uv distortion intensity
        uv(r, version, 3)?;
        r.skip(4)?; // texture blend type
        uv(r, version, 4)?;
        uv(r, version, 5)?;
        r.skip(4)?; // blend uv distortion intensity
    }
    if version >= 1801 {
        r.skip(4)?; // uv horizontal flip probability
    }
    if version >= 10 {
        r.skip(4)?; // color bind type
    }
    if version >= 9 {
        if version < 15 {
            r.skip(4)?; // distortion flag
        }
        r.skip(4)?; // distortion intensity
    }
    if version >= 15 {
        custom_data(r, version)?;
        custom_data(r, version)?;
    }
    Ok(())
}

fn texture_uv_type(r: &mut Reader) -> Result<(), String> {
    match r.i32()? {
        0 => Ok(()),     // Strech
        1 => r.skip(16), // TilePerParticle
        2 => r.skip(4),  // Tile
        t => Err(format!("{}: texture uv type {t} unknown", r.ctx)),
    }
}

fn alpha_cutoff(r: &mut Reader, version: i32) -> Result<(), String> {
    let t = r.i32()?;
    let size = r.i32()?;
    match t {
        0 => {
            if size != 8 {
                return Err(format!("{}: alpha cutoff fixed size {size} != 8", r.ctx));
            }
            r.skip(8)?;
        }
        1 => {
            if size != 48 {
                return Err(format!("{}: alpha cutoff fpi size {size} != 48", r.ctx));
            }
            r.skip(48)?;
        }
        2 => {
            easing_f32(r, size, version, 1600, 1600)?;
        }
        3 => {
            if !(0..=1024 * 1024).contains(&size) {
                return Err(format!(
                    "{}: alpha cutoff fcurve size {size} out of bounds",
                    r.ctx
                ));
            }
            let start = r.pos;
            fcurve_n(r, 1)?;
            if r.pos - start > size as usize {
                return Err(format!(
                    "{}: alpha cutoff fcurve overran size {size}",
                    r.ctx
                ));
            }
            r.pos = start + size as usize;
        }
        t => return Err(format!("{}: alpha cutoff type {t} unknown", r.ctx)),
    }
    r.skip(4)?; // edge threshold
    r.skip(4)?; // edge color
    r.skip(4)?; // edge color scaling (float >= 1606, int below)
    Ok(())
}

fn sound(r: &mut Reader, version: i32) -> Result<(), String> {
    if version >= 1 && r.i32()? == 1 {
        // Use: wave id, volume, pitch, pan type, pan, distance, delay
        r.skip(4)?;
        r.rand_f()?;
        r.rand_f()?;
        r.skip(4)?;
        r.rand_f()?;
        r.skip(4)?;
        r.rand_i()?;
    }
    Ok(())
}

// ---------------- per-type renderer parameters ----------------

fn ring_single(r: &mut Reader, version: i32) -> Result<(), String> {
    match r.i32()? {
        0 => r.skip(4), // Fixed
        1 => {
            r.rand_f()?;
            Ok(())
        }
        2 => {
            float_easing(r, version)?;
            Ok(())
        }
        t => Err(format!("{}: ring single type {t} unknown", r.ctx)),
    }
}

fn ring_location(r: &mut Reader) -> Result<(), String> {
    match r.i32()? {
        0 => r.skip(8),  // Fixed: vector2d
        1 => r.skip(48), // PVA: 3 x random_vector2d
        2 => r.skip(44), // Easing: easing_vector2d
        t => Err(format!("{}: ring location type {t} unknown", r.ctx)),
    }
}

fn renderer_param(
    r: &mut Reader,
    version: i32,
    kind: NodeKind,
    nd: &mut Node,
) -> Result<(), String> {
    let t = r.i32()?;
    let want = match kind {
        NodeKind::None => 0,
        NodeKind::Sprite => 2,
        NodeKind::Ribbon => 3,
        NodeKind::Ring => 4,
        NodeKind::Model => 5,
        NodeKind::Track => 6,
        NodeKind::Root => -1,
    };
    if t != want {
        return Err(format!(
            "{}: renderer type word {t} != node type {want}",
            r.ctx
        ));
    }
    match kind {
        NodeKind::None | NodeKind::Root => Ok(()),
        NodeKind::Sprite => {
            r.i32()?; // rendering order
            nd.billboard = r.i32()?;
            nd.all_color = all_type_color(r, version)?;
            match r.i32()? {
                0 => {}
                1 => r.skip(16)?, // fixed corner colors
                t => return Err(format!("{}: sprite color type {t} unknown", r.ctx)),
            }
            match r.i32()? {
                0 => {
                    if version >= 8 {
                        let mut corners = [[0.0f32; 2]; 4];
                        for c in &mut corners {
                            *c = [r.f32()?, r.f32()?];
                        }
                        nd.sprite_corners = Some(corners);
                    }
                }
                1 => {
                    let mut corners = [[0.0f32; 2]; 4];
                    for c in &mut corners {
                        *c = [r.f32()?, r.f32()?];
                    }
                    nd.sprite_corners = Some(corners);
                }
                t => return Err(format!("{}: sprite position type {t} unknown", r.ctx)),
            }
            Ok(())
        }
        NodeKind::Ribbon => {
            if version >= 15 {
                texture_uv_type(r)?;
            }
            r.i32()?; // viewpoint dependent
            nd.all_color = all_type_color(r, version)?;
            match r.i32()? {
                0 => {}
                1 => r.skip(8)?,
                t => return Err(format!("{}: ribbon color type {t} unknown", r.ctx)),
            }
            match r.i32()? {
                0 => {
                    if version >= 8 {
                        r.skip(8)?;
                    }
                }
                1 => r.skip(8)?,
                t => return Err(format!("{}: ribbon position type {t} unknown", r.ctx)),
            }
            if version >= 13 {
                r.i32()?; // spline division
            }
            Ok(())
        }
        NodeKind::Ring => {
            r.i32()?; // rendering order
            nd.billboard = r.i32()?;
            if version >= 15 {
                match r.i32()? {
                    0 => {} // Dount
                    1 => {
                        // Cresient
                        r.skip(8)?; // starting/ending fade
                        ring_single(r, version)?;
                        ring_single(r, version)?;
                    }
                    t => return Err(format!("{}: ring shape {t} unknown", r.ctx)),
                }
            }
            nd.ring_vertex_count = r.i32()?;
            ring_single(r, 1500)?; // viewing angle compat, forced Version15
            ring_location(r)?; // outer
            ring_location(r)?; // inner
            ring_single(r, version)?; // center ratio
            nd.all_color = all_type_color(r, version)?;
            all_type_color(r, version)?;
            all_type_color(r, version)?;
            Ok(())
        }
        NodeKind::Model => {
            let mode = if version >= 1602 { r.i32()? } else { 0 };
            match mode {
                0 => {
                    // File
                    if version >= 7 {
                        r.skip(4)?; // magnification
                    }
                    nd.model_index = r.i32()?;
                    if version < 15 {
                        r.i32()?; // normal texture index
                    }
                }
                1 => {
                    nd.model_index = r.i32()?; // Procedural
                }
                2 => {
                    if version >= 1802 {
                        r.i32()?; // External
                    }
                }
                m => return Err(format!("{}: model mode {m} unknown", r.ctx)),
            }
            if version >= 12 {
                nd.billboard = r.i32()?;
            }
            if version < 15 {
                r.i32()?; // lighting
            }
            r.i32()?; // culling
            nd.all_color = all_type_color(r, version)?;
            Ok(())
        }
        NodeKind::Track => {
            if version >= 15 {
                texture_uv_type(r)?;
            }
            for _ in 0..3 {
                match r.i32()? {
                    0 => r.skip(4)?,
                    t => return Err(format!("{}: track size type {t} unknown", r.ctx)),
                }
            }
            if version >= 13 {
                r.i32()?; // spline division
            }
            for _ in 0..6 {
                all_type_color(r, version)?;
            }
            Ok(())
        }
    }
}

// ---------------- node walk ----------------

fn node(r: &mut Reader, version: i32, generation: u32) -> Result<Node, String> {
    if generation > MAX_GENERATION_DEPTH {
        return Err(format!("{}: generation cap 255 exceeded", r.ctx));
    }
    let start = r.pos;
    let type_word = r.i32()?;
    let kind = match type_word {
        -1 => NodeKind::Root,
        0 => NodeKind::None,
        2 => NodeKind::Sprite,
        3 => NodeKind::Ribbon,
        4 => NodeKind::Ring,
        5 => NodeKind::Model,
        6 => NodeKind::Track,
        t => return Err(format!("{}: node type {t} unknown at byte {start}", r.ctx)),
    };
    let mut nd = Node::root();
    nd.kind = kind;
    if kind != NodeKind::Root {
        if version >= 10 {
            r.i32()?; // rendered
        }
        if version >= 13 {
            r.i32()?; // rendering priority
        }
        // CommonValues (size-prefixed; the >= 14 layout is 80 bytes)
        if version >= 14 {
            let mut blk = sized_sub(r, 80, "common values")?;
            blk.i32()?; // RefEqMaxGeneration
            blk.ref_min_max()?; // RefEqLife
            blk.ref_min_max()?; // RefEqGenerationTime
            blk.ref_min_max()?; // RefEqGenerationTimeOffset
            nd.max_generation = blk.i32()?;
            let translation_bind = blk.i32()?;
            blk.i32()?; // rotation bind
            blk.i32()?; // scaling bind
            blk.i32()?; // remove-when life extinct
            blk.i32()?; // remove-when parent removed
            blk.i32()?; // remove-when children extinct
            nd.life = blk.rand_i()?;
            nd.gen_interval = blk.rand_f()?;
            nd.gen_offset = blk.rand_f()?;
            if version >= 1600 && (translation_bind == 4 || translation_bind == 5) {
                r.skip(16)?; // steering behavior
            }
        } else {
            return Err(format!(
                "{}: common values version {version} unsupported",
                r.ctx
            ));
        }
        // Trigger (zero bytes below 1700) and LODs (zero below 1702)
        // consume nothing for the supported versions.
        nd.translation = translation(r, version)?;
        force_field(r, version)?;
        nd.rotation = rotation(r, version)?;
        nd.scaling = scaling(r, version)?;
        nd.location = generation_location(r, version)?;
        if version >= 12 {
            // DepthValues
            r.skip(4)?; // depth offset
            r.skip(8)?; // scaled-with-camera / scaled-with-particle flags
            if version >= 15 {
                r.skip(8)?; // suppression of scaling, depth clipping
            }
            if version >= 13 {
                r.skip(8)?; // z sort, drawing priority
            }
            r.skip(4)?; // soft particle
        }
        // KillParam (zero bytes below 1704) and Collisions (zero
        // below 1801) consume nothing for the supported versions.
        if version >= 3 {
            renderer_common(r, version, &mut nd)?;
        }
        if version >= 1600 {
            let enabled = if version >= 1605 { r.i32()? == 1 } else { true };
            if enabled {
                alpha_cutoff(r, version)?;
            }
        }
        if version >= 1602 && r.i32()? == 1 {
            r.skip(16)?; // falloff parameter
        }
        if version >= 1603 {
            r.skip(4)?; // soft particle distance far
        }
        if version >= 1604 {
            r.skip(8)?; // soft particle distance near + offset
        }
        renderer_param(r, version, kind, &mut nd)?;
        sound(r, version)?;
    }
    let count = r.i32()?;
    if !(0..=MAX_CHILDREN).contains(&count) {
        return Err(format!("{}: child count {count} out of bounds", r.ctx));
    }
    if r.left() < (count as usize) * 8 {
        return Err(format!(
            "{}: child count {count} exceeds remaining bytes",
            r.ctx
        ));
    }
    for _ in 0..count {
        nd.children.push(node(r, version, generation + 1)?);
    }
    Ok(nd)
}
