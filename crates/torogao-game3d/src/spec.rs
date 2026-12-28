//! The five `game3d/1` document kinds (spec §1–§5, §7):
//! field-strict parsing over `serde_json::Value` — an
//! unknown field, a missing required field, an unknown
//! component/verb/condition, or an over-bound count is a
//! named refusal, never a silent default.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::error::{Game3dError, Result};

pub const FORMAT: &str = "game3d/1";
pub const MAX_ENTITIES: usize = 4096;
pub const MAX_PIECES: usize = 8192;
pub const MAX_STEPS: usize = 10_000;
pub const MAX_STATES: usize = 256;
pub const MAX_ID_BYTES: usize = 128;
pub const MAX_PARENT_DEPTH: usize = 32;

// ---------- small parse helpers ----------

fn obj<'a>(v: &'a Value, doc: &str, field: &str) -> Result<&'a Map<String, Value>> {
    v.as_object().ok_or_else(|| Game3dError::BadType {
        doc: doc.into(),
        field: field.into(),
        want: "an object".into(),
    })
}

/// Refuse any key outside the closed field set.
fn strict(o: &Map<String, Value>, doc: &str, allowed: &[&str]) -> Result<()> {
    for k in o.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(Game3dError::UnknownField {
                doc: doc.into(),
                field: k.clone(),
            });
        }
    }
    Ok(())
}

fn req<'a>(o: &'a Map<String, Value>, doc: &str, field: &str) -> Result<&'a Value> {
    o.get(field).ok_or_else(|| Game3dError::MissingField {
        doc: doc.into(),
        field: field.into(),
    })
}

fn str_field(o: &Map<String, Value>, doc: &str, field: &str) -> Result<String> {
    req(o, doc, field)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "a string".into(),
        })
}

fn opt_str(o: &Map<String, Value>, doc: &str, field: &str) -> Result<Option<String>> {
    match o.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_string()))
            .ok_or_else(|| Game3dError::BadType {
                doc: doc.into(),
                field: field.into(),
                want: "a string or null".into(),
            }),
    }
}

fn f64_field(o: &Map<String, Value>, doc: &str, field: &str) -> Result<f64> {
    req(o, doc, field)?
        .as_f64()
        .ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "a number".into(),
        })
}

fn opt_f64(o: &Map<String, Value>, doc: &str, field: &str, default: f64) -> Result<f64> {
    match o.get(field) {
        None => Ok(default),
        Some(v) => v.as_f64().ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "a number".into(),
        }),
    }
}

fn u32_field(o: &Map<String, Value>, doc: &str, field: &str) -> Result<u32> {
    let n = req(o, doc, field)?
        .as_u64()
        .ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "a non-negative integer".into(),
        })?;
    u32::try_from(n).map_err(|_| Game3dError::BadType {
        doc: doc.into(),
        field: field.into(),
        want: "an integer in u32 range".into(),
    })
}

fn bool_field(o: &Map<String, Value>, doc: &str, field: &str) -> Result<bool> {
    req(o, doc, field)?
        .as_bool()
        .ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "a boolean".into(),
        })
}

fn arr<'a>(o: &'a Map<String, Value>, doc: &str, field: &str) -> Result<&'a Vec<Value>> {
    req(o, doc, field)?
        .as_array()
        .ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "an array".into(),
        })
}

fn vec3(v: &Value, doc: &str, field: &str) -> Result<[f64; 3]> {
    let a = v.as_array().ok_or_else(|| Game3dError::BadType {
        doc: doc.into(),
        field: field.into(),
        want: "a [f64; 3] array".into(),
    })?;
    if a.len() != 3 {
        return Err(Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "exactly 3 numbers".into(),
        });
    }
    Ok([
        a[0].as_f64().ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "numbers".into(),
        })?,
        a[1].as_f64().ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "numbers".into(),
        })?,
        a[2].as_f64().ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "numbers".into(),
        })?,
    ])
}

fn vec4(v: &Value, doc: &str, field: &str) -> Result<[f64; 4]> {
    let a = v.as_array().ok_or_else(|| Game3dError::BadType {
        doc: doc.into(),
        field: field.into(),
        want: "a [f64; 4] array".into(),
    })?;
    if a.len() != 4 {
        return Err(Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "exactly 4 numbers".into(),
        });
    }
    let mut out = [0.0; 4];
    for (i, x) in a.iter().enumerate() {
        out[i] = x.as_f64().ok_or_else(|| Game3dError::BadType {
            doc: doc.into(),
            field: field.into(),
            want: "numbers".into(),
        })?;
    }
    Ok(out)
}

fn check_id(doc: &str, id: &str) -> Result<()> {
    if id.len() > MAX_ID_BYTES {
        return Err(Game3dError::IdTooLong {
            doc: doc.into(),
            id: id.into(),
        });
    }
    Ok(())
}

fn header(o: &Map<String, Value>, doc: &str, kind: &str) -> Result<()> {
    let fmt = str_field(o, doc, "format")?;
    if fmt != FORMAT {
        return Err(Game3dError::BadToken {
            doc: doc.into(),
            field: "format".into(),
            found: fmt,
        });
    }
    let k = str_field(o, doc, "kind")?;
    if k != kind {
        return Err(Game3dError::BadToken {
            doc: doc.into(),
            field: "kind".into(),
            found: k,
        });
    }
    Ok(())
}

fn parse_json(bytes: &[u8], doc: &str) -> Result<Value> {
    serde_json::from_slice(bytes).map_err(|e| Game3dError::Json {
        doc: doc.into(),
        msg: e.to_string(),
    })
}

/// Canonical serialisation (spec §1): sorted keys, no
/// insignificant whitespace — plain `serde_json` output over
/// `Value` trees built from `BTreeMap`s.
pub fn canonical(value: &Value) -> String {
    serde_json::to_string(value).expect("serialising a Value cannot fail")
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

// ---------- shared value types ----------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub t: [f64; 3],
    pub r: [f64; 4],
    pub s: [f64; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            t: [0.0; 3],
            r: [0.0, 0.0, 0.0, 1.0],
            s: [1.0; 3],
        }
    }
}

impl Transform {
    pub fn parse(v: &Value, doc: &str) -> Result<Transform> {
        let o = obj(v, doc, "transform")?;
        strict(o, doc, &["t", "r", "s"])?;
        Ok(Transform {
            t: match o.get("t") {
                None => [0.0; 3],
                Some(x) => vec3(x, doc, "t")?,
            },
            r: match o.get("r") {
                None => [0.0, 0.0, 0.0, 1.0],
                Some(x) => vec4(x, doc, "r")?,
            },
            s: match o.get("s") {
                None => [1.0; 3],
                Some(x) => vec3(x, doc, "s")?,
            },
        })
    }
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("t".into(), Value::from(self.t.to_vec()));
        m.insert("r".into(), Value::from(self.r.to_vec()));
        m.insert("s".into(), Value::from(self.s.to_vec()));
        Value::Object(m)
    }
    pub fn mat4(&self) -> torogao_render3d::math::Mat4 {
        torogao_render3d::math::Mat4::from_trs(self.t, self.r, self.s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    pub albedo: [f64; 3],
    pub roughness: f64,
    pub emission: [f64; 3],
    pub emission_strength: f64,
    /// Toon finish binding (E4); absent keeps the material's
    /// pieces on the legacy shading path, bit-identical.
    pub toon: Option<MaterialToon>,
}

/// A material's toon binding: the same shape the env-set
/// loader already authors (`render3d::envset` —
/// `{material_id, ao, spec, metal}`), validated by the same
/// registry rule, so a game3d scene and an env-set scene
/// name the ramp identically.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialToon {
    /// Ramp row in render3d's shared material-ID registry.
    pub material_id: u8,
    /// Ambient-occlusion constant (packed R role, per piece).
    pub ao: f64,
    /// Specular mask constant (packed G).
    pub spec: f64,
    /// Metalness constant (packed B).
    pub metal: f64,
    /// Inverted-hull outline width in metres (P4);
    /// optional in the document, default 0 = no outline.
    /// The bound is the character contract's own
    /// (render3d `ToonSettings`, 0..=0.05).
    pub outline_width: f64,
    /// Outline ink colour, linear RGB (P4); optional in
    /// the document, default black. Channels in [0, 1].
    pub outline_color: [f64; 3],
}

impl MaterialToon {
    pub fn parse(v: &Value, doc: &str) -> Result<MaterialToon> {
        let o = obj(v, doc, "toon")?;
        strict(
            o,
            doc,
            &[
                "material_id",
                "ao",
                "spec",
                "metal",
                "outline_width",
                "outline_color",
            ],
        )?;
        let id = req(o, doc, "material_id")?
            .as_u64()
            .ok_or_else(|| Game3dError::BadType {
                doc: doc.into(),
                field: "material_id".into(),
                want: "a non-negative integer".into(),
            })?;
        let material_id = u8::try_from(id).map_err(|_| Game3dError::BadType {
            doc: doc.into(),
            field: "material_id".into(),
            want: "an integer in u8 range".into(),
        })?;
        if !torogao_render3d::envset::registry_allows_set_piece(material_id) {
            return Err(Game3dError::BadType {
                doc: doc.into(),
                field: "material_id".into(),
                want: "a set-piece ramp row (0..=15, not the character-only rows 1 and 2)".into(),
            });
        }
        let unit = |field: &str| -> Result<f64> {
            let x = f64_field(o, doc, field)?;
            if !(0.0..=1.0).contains(&x) {
                return Err(Game3dError::BadType {
                    doc: doc.into(),
                    field: field.into(),
                    want: "a number in [0, 1]".into(),
                });
            }
            Ok(x)
        };
        // Outline (P4): both keys optional — a binding
        // authored before P4 means no outline — and both
        // fail closed outside the character contract's
        // bounds when present.
        let outline_width = opt_f64(o, doc, "outline_width", 0.0)?;
        if !(0.0..=0.05).contains(&outline_width) {
            return Err(Game3dError::BadType {
                doc: doc.into(),
                field: "outline_width".into(),
                want: "a number in [0, 0.05]".into(),
            });
        }
        let outline_color = match o.get("outline_color") {
            None | Some(Value::Null) => [0.0; 3],
            Some(x) => {
                let c = vec3(x, doc, "outline_color")?;
                if c.iter().any(|ch| !(0.0..=1.0).contains(ch)) {
                    return Err(Game3dError::BadType {
                        doc: doc.into(),
                        field: "outline_color".into(),
                        want: "linear RGB channels in [0, 1]".into(),
                    });
                }
                c
            }
        };
        Ok(MaterialToon {
            material_id,
            ao: unit("ao")?,
            spec: unit("spec")?,
            metal: unit("metal")?,
            outline_width,
            outline_color,
        })
    }
}

impl Material {
    pub fn parse(v: &Value, doc: &str) -> Result<Material> {
        let o = obj(v, doc, "material")?;
        strict(
            o,
            doc,
            &[
                "albedo",
                "roughness",
                "emission",
                "emission_strength",
                "toon",
            ],
        )?;
        Ok(Material {
            albedo: vec3(req(o, doc, "albedo")?, doc, "albedo")?,
            roughness: f64_field(o, doc, "roughness")?,
            emission: match o.get("emission") {
                None => [0.0; 3],
                Some(x) => vec3(x, doc, "emission")?,
            },
            emission_strength: opt_f64(o, doc, "emission_strength", 0.0)?,
            toon: match o.get("toon") {
                None | Some(Value::Null) => None,
                Some(x) => Some(MaterialToon::parse(x, doc)?),
            },
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    Box([f64; 3]),
    /// `"<source>#<mesh-name>"` (spec §2).
    Mesh(String),
}

impl Geometry {
    pub fn parse(v: &Value, doc: &str) -> Result<Geometry> {
        let o = obj(v, doc, "geometry")?;
        strict(o, doc, &["box", "mesh"])?;
        match (o.get("box"), o.get("mesh")) {
            (Some(b), None) => Ok(Geometry::Box(vec3(b, doc, "box")?)),
            (None, Some(m)) => {
                let s = m.as_str().ok_or_else(|| Game3dError::BadType {
                    doc: doc.into(),
                    field: "mesh".into(),
                    want: "a string".into(),
                })?;
                if !s.contains('#') {
                    return Err(Game3dError::BadType {
                        doc: doc.into(),
                        field: "mesh".into(),
                        want: "\"<source>#<mesh-name>\"".into(),
                    });
                }
                Ok(Geometry::Mesh(s.to_string()))
            }
            _ => Err(Game3dError::BadType {
                doc: doc.into(),
                field: "geometry".into(),
                want: "exactly one of `box` / `mesh`".into(),
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Aabb { min: [f64; 3], max: [f64; 3] },
    Sphere { c: [f64; 3], r: f64 },
}

impl Shape {
    pub fn parse(v: &Value, doc: &str) -> Result<Shape> {
        let o = obj(v, doc, "shape")?;
        strict(o, doc, &["aabb", "sphere"])?;
        match (o.get("aabb"), o.get("sphere")) {
            (Some(a), None) => {
                let ao = obj(a, doc, "aabb")?;
                strict(ao, doc, &["min", "max"])?;
                Ok(Shape::Aabb {
                    min: vec3(req(ao, doc, "min")?, doc, "min")?,
                    max: vec3(req(ao, doc, "max")?, doc, "max")?,
                })
            }
            (None, Some(s)) => {
                let so = obj(s, doc, "sphere")?;
                strict(so, doc, &["c", "r"])?;
                Ok(Shape::Sphere {
                    c: vec3(req(so, doc, "c")?, doc, "c")?,
                    r: f64_field(so, doc, "r")?,
                })
            }
            _ => Err(Game3dError::BadType {
                doc: doc.into(),
                field: "shape".into(),
                want: "exactly one of `aabb` / `sphere`".into(),
            }),
        }
    }
    /// The shape's local AABB (a sphere is bounded by its
    /// box — stated in spec §6 step 5's resolution rule).
    pub fn local_aabb(&self) -> ([f64; 3], [f64; 3]) {
        match *self {
            Shape::Aabb { min, max } => (min, max),
            Shape::Sphere { c, r } => (
                [c[0] - r, c[1] - r, c[2] - r],
                [c[0] + r, c[1] + r, c[2] + r],
            ),
        }
    }
}

// ---------- scene ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColliderMode {
    Static,
    Dynamic,
    Hitbox,
    Hurtbox,
    Trigger,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Component {
    SkinnedActor {
        model: String,
        anim: String,
        /// Toon finish binding for the actor (P4), in the
        /// material binding's shape (`MaterialToon`):
        /// non-player actors draw as set pieces and take
        /// the binding as their pieces' binding; the
        /// player's binding fills the packed scene's toon
        /// data so the character hull pass draws. Absent =
        /// legacy path, bit-identical.
        toon: Option<MaterialToon>,
    },
    Mesh {
        geometry: Geometry,
        material: Material,
    },
    Collider {
        shape: Shape,
        mode: ColliderMode,
    },
    Behaviour {
        profile: String,
    },
    SavePoint,
    Player,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub name: String,
    pub geometry: Geometry,
    pub transform: Transform,
    pub material: Material,
    pub collider_box: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub id: String,
    pub parent: Option<String>,
    pub transform: Transform,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirLight {
    pub dir: [f64; 3],
    pub energy: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CameraSpec {
    Follow {
        target: String,
        offset: [f64; 3],
        look_offset: [f64; 3],
        lerp: f64,
        fov_y_deg: f64,
    },
    Fixed {
        pos: [f64; 3],
        look_at: [f64; 3],
        fov_y_deg: f64,
    },
}

impl CameraSpec {
    pub fn mode_name(&self) -> &'static str {
        match self {
            CameraSpec::Follow { .. } => "follow",
            CameraSpec::Fixed { .. } => "fixed",
        }
    }
    pub fn fov_y_deg(&self) -> f64 {
        match *self {
            CameraSpec::Follow { fov_y_deg, .. } | CameraSpec::Fixed { fov_y_deg, .. } => fov_y_deg,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerTuning {
    pub speed: f64,
    pub dash_speed: f64,
    pub dash_ticks: u32,
    pub jump_speed: f64,
}

impl Default for PlayerTuning {
    fn default() -> Self {
        PlayerTuning {
            speed: 3.4,
            dash_speed: 9.0,
            dash_ticks: 12,
            jump_speed: 6.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub id: String,
    pub background: [f64; 3],
    pub sun: DirLight,
    pub fill: DirLight,
    pub gravity: f64,
    pub pieces: Vec<Piece>,
    pub entities: Vec<Entity>,
    pub spawns: Vec<(String, Transform)>,
    pub camera: CameraSpec,
    pub player: PlayerTuning,
    /// Painted-texture authoring for the scene's toon
    /// finish (P5): the bridge fills the packed scene's
    /// toon data from these authored textures. Absent =
    /// no toon data reaches the backend (set pieces
    /// bound by E4 shade by the backend's default ramp),
    /// bit-identical.
    pub toon_textures: Option<torogao_render3d::toon::ToonData>,
    /// Screen-space grade binding (P5): the palette /
    /// paper grade applied over the rendered frame.
    /// Absent = the frame leaves the bridge ungraded,
    /// bit-identical.
    pub grade: Option<crate::grade::GradeSpec>,
}

fn parse_dir_light(v: &Value, doc: &str, field: &str) -> Result<DirLight> {
    let o = obj(v, doc, field)?;
    strict(o, doc, &["dir", "energy"])?;
    Ok(DirLight {
        dir: vec3(req(o, doc, "dir")?, doc, "dir")?,
        energy: f64_field(o, doc, "energy")?,
    })
}

fn parse_component(v: &Value, doc: &str) -> Result<Component> {
    let o = obj(v, doc, "component")?;
    let ty = str_field(o, doc, "type")?;
    match ty.as_str() {
        "skinned_actor" => {
            strict(o, doc, &["type", "model", "anim", "toon"])?;
            Ok(Component::SkinnedActor {
                model: str_field(o, doc, "model")?,
                anim: str_field(o, doc, "anim")?,
                toon: match o.get("toon") {
                    None | Some(Value::Null) => None,
                    Some(x) => Some(MaterialToon::parse(x, doc)?),
                },
            })
        }
        "mesh" => {
            strict(o, doc, &["type", "geometry", "material"])?;
            Ok(Component::Mesh {
                geometry: Geometry::parse(req(o, doc, "geometry")?, doc)?,
                material: Material::parse(req(o, doc, "material")?, doc)?,
            })
        }
        "collider" => {
            strict(o, doc, &["type", "shape", "mode"])?;
            let mode = match str_field(o, doc, "mode")?.as_str() {
                "static" => ColliderMode::Static,
                "dynamic" => ColliderMode::Dynamic,
                "hitbox" => ColliderMode::Hitbox,
                "hurtbox" => ColliderMode::Hurtbox,
                "trigger" => ColliderMode::Trigger,
                other => {
                    return Err(Game3dError::BadToken {
                        doc: doc.into(),
                        field: "mode".into(),
                        found: other.into(),
                    });
                }
            };
            Ok(Component::Collider {
                shape: Shape::parse(req(o, doc, "shape")?, doc)?,
                mode,
            })
        }
        "behaviour" => {
            strict(o, doc, &["type", "profile"])?;
            Ok(Component::Behaviour {
                profile: str_field(o, doc, "profile")?,
            })
        }
        "save_point" => {
            strict(o, doc, &["type"])?;
            Ok(Component::SavePoint)
        }
        "player" => {
            strict(o, doc, &["type"])?;
            Ok(Component::Player)
        }
        other => Err(Game3dError::UnknownComponent {
            doc: doc.into(),
            found: other.into(),
        }),
    }
}

impl Scene {
    pub fn parse(bytes: &[u8]) -> Result<Scene> {
        let doc = "scene";
        let v = parse_json(bytes, doc)?;
        let o = obj(&v, doc, "scene")?;
        strict(
            o,
            doc,
            &[
                "format", "kind", "id", "world", "pieces", "entities", "spawns", "camera", "player",
                "toon_textures", "grade",
            ],
        )?;
        header(o, doc, "scene")?;
        let id = str_field(o, doc, "id")?;
        check_id(doc, &id)?;

        let w = obj(req(o, doc, "world")?, doc, "world")?;
        strict(w, doc, &["background", "sun", "fill", "gravity"])?;
        let background = vec3(req(w, doc, "background")?, doc, "background")?;
        let sun = parse_dir_light(req(w, doc, "sun")?, doc, "sun")?;
        let fill = parse_dir_light(req(w, doc, "fill")?, doc, "fill")?;
        let gravity = opt_f64(w, doc, "gravity", -18.0)?;

        let piece_vals = arr(o, doc, "pieces")?;
        if piece_vals.len() > MAX_PIECES {
            return Err(Game3dError::OverBound {
                doc: doc.into(),
                what: "static pieces".into(),
                limit: MAX_PIECES,
                found: piece_vals.len(),
            });
        }
        let mut pieces = Vec::with_capacity(piece_vals.len());
        for pv in piece_vals {
            let po = obj(pv, doc, "piece")?;
            strict(
                po,
                doc,
                &["name", "geometry", "transform", "material", "collider"],
            )?;
            let collider = match str_field(po, doc, "collider")?.as_str() {
                "box" => true,
                "none" => false,
                other => {
                    return Err(Game3dError::BadToken {
                        doc: doc.into(),
                        field: "collider".into(),
                        found: other.into(),
                    });
                }
            };
            pieces.push(Piece {
                name: str_field(po, doc, "name")?,
                geometry: Geometry::parse(req(po, doc, "geometry")?, doc)?,
                transform: Transform::parse(req(po, doc, "transform")?, doc)?,
                material: Material::parse(req(po, doc, "material")?, doc)?,
                collider_box: collider,
            });
        }

        let ent_vals = arr(o, doc, "entities")?;
        if ent_vals.len() > MAX_ENTITIES {
            return Err(Game3dError::OverBound {
                doc: doc.into(),
                what: "entities".into(),
                limit: MAX_ENTITIES,
                found: ent_vals.len(),
            });
        }
        let mut entities = Vec::with_capacity(ent_vals.len());
        let mut seen: Vec<String> = Vec::new();
        for ev in ent_vals {
            let eo = obj(ev, doc, "entity")?;
            strict(eo, doc, &["id", "parent", "transform", "components"])?;
            let eid = str_field(eo, doc, "id")?;
            check_id(doc, &eid)?;
            if seen.contains(&eid) {
                return Err(Game3dError::DuplicateId {
                    doc: doc.into(),
                    id: eid,
                });
            }
            seen.push(eid.clone());
            let mut components = Vec::new();
            for cv in arr(eo, doc, "components")? {
                components.push(parse_component(cv, doc)?);
            }
            entities.push(Entity {
                id: eid,
                parent: opt_str(eo, doc, "parent")?,
                transform: Transform::parse(req(eo, doc, "transform")?, doc)?,
                components,
            });
        }

        let mut spawns = Vec::new();
        if let Some(sv) = o.get("spawns") {
            for s in sv.as_array().ok_or_else(|| Game3dError::BadType {
                doc: doc.into(),
                field: "spawns".into(),
                want: "an array".into(),
            })? {
                let so = obj(s, doc, "spawn")?;
                strict(so, doc, &["id", "transform"])?;
                spawns.push((
                    str_field(so, doc, "id")?,
                    Transform::parse(req(so, doc, "transform")?, doc)?,
                ));
            }
        }

        let c = obj(req(o, doc, "camera")?, doc, "camera")?;
        let camera = match str_field(c, doc, "mode")?.as_str() {
            "follow" => {
                strict(
                    c,
                    doc,
                    &[
                        "mode",
                        "target",
                        "offset",
                        "look_offset",
                        "lerp",
                        "fov_y_deg",
                    ],
                )?;
                let lerp = f64_field(c, doc, "lerp")?;
                if !(lerp > 0.0 && lerp <= 1.0) {
                    return Err(Game3dError::BadType {
                        doc: doc.into(),
                        field: "lerp".into(),
                        want: "in (0, 1]".into(),
                    });
                }
                CameraSpec::Follow {
                    target: str_field(c, doc, "target")?,
                    offset: vec3(req(c, doc, "offset")?, doc, "offset")?,
                    look_offset: vec3(req(c, doc, "look_offset")?, doc, "look_offset")?,
                    lerp,
                    fov_y_deg: opt_f64(c, doc, "fov_y_deg", 50.0)?,
                }
            }
            "fixed" => {
                strict(c, doc, &["mode", "pos", "look_at", "fov_y_deg"])?;
                CameraSpec::Fixed {
                    pos: vec3(req(c, doc, "pos")?, doc, "pos")?,
                    look_at: vec3(req(c, doc, "look_at")?, doc, "look_at")?,
                    fov_y_deg: opt_f64(c, doc, "fov_y_deg", 50.0)?,
                }
            }
            other => {
                return Err(Game3dError::BadToken {
                    doc: doc.into(),
                    field: "mode".into(),
                    found: other.into(),
                });
            }
        };

        let mut player = PlayerTuning::default();
        if let Some(pv) = o.get("player") {
            let p = obj(pv, doc, "player")?;
            strict(p, doc, &["speed", "dash_speed", "dash_ticks", "jump_speed"])?;
            player = PlayerTuning {
                speed: opt_f64(p, doc, "speed", player.speed)?,
                dash_speed: opt_f64(p, doc, "dash_speed", player.dash_speed)?,
                dash_ticks: match p.get("dash_ticks") {
                    None => player.dash_ticks,
                    Some(x) => u32::try_from(x.as_u64().ok_or_else(|| Game3dError::BadType {
                        doc: doc.into(),
                        field: "dash_ticks".into(),
                        want: "a non-negative integer".into(),
                    })?)
                    .map_err(|_| Game3dError::BadType {
                        doc: doc.into(),
                        field: "dash_ticks".into(),
                        want: "u32 range".into(),
                    })?,
                },
                jump_speed: opt_f64(p, doc, "jump_speed", player.jump_speed)?,
            };
        }

        // Painted-texture authoring (P5): the sub-document
        // is render3d's own `torogao-toontex/1` spec; it is
        // authored into contract textures at parse, so a bad
        // spec refuses the scene whole, by name.
        let toon_textures = match o.get("toon_textures") {
            None | Some(Value::Null) => None,
            Some(x) => Some(
                torogao_render3d::toonauthor::data_from_value(x).map_err(|e| {
                    Game3dError::BadType {
                        doc: doc.into(),
                        field: "toon_textures".into(),
                        want: format!("a torogao-toontex/1 document that authors cleanly ({e})"),
                    }
                })?,
            ),
        };

        // Screen-space grade binding (P5), fail-closed like
        // every other scene field.
        let grade = match o.get("grade") {
            None | Some(Value::Null) => None,
            Some(x) => Some(crate::grade::GradeSpec::parse(x, doc)?),
        };

        Ok(Scene {
            id,
            background,
            sun,
            fill,
            gravity,
            pieces,
            entities,
            spawns,
            camera,
            player,
            toon_textures,
            grade,
        })
    }

    pub fn entity(&self, id: &str) -> Option<&Entity> {
        self.entities.iter().find(|e| e.id == id)
    }
}

// ---------- anim ----------

#[derive(Debug, Clone, PartialEq)]
pub struct ClipRef {
    pub source: String,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub name: String,
    pub clip: String,
    pub from: u32,
    pub to: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StatePlay {
    Clip { clip: String },
    Segments { chain: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimState {
    pub name: String,
    pub play: StatePlay,
    pub loop_: bool,
    /// Optional staging started when this state is entered
    /// (spec §6 step 1 names this binding for the player).
    pub staging: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    pub from: String,
    pub to: String,
    pub on: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimDoc {
    pub id: String,
    pub clips: BTreeMap<String, ClipRef>,
    pub segments: BTreeMap<String, Vec<Segment>>,
    pub states: Vec<AnimState>,
    pub transitions: Vec<Transition>,
    pub initial: String,
    pub blend_ticks: u32,
}

/// The anim condition grammar (spec §3), parsed once at
/// validation so evaluation never re-parses strings.
#[derive(Debug, Clone, PartialEq)]
pub enum AnimCond {
    Trigger(String),
    End,
    SpeedGt(f64),
    SpeedLe(f64),
    Flag(String),
    NoFlag(String),
}

pub fn parse_anim_cond(doc: &str, s: &str) -> Result<AnimCond> {
    if s == "end" {
        return Ok(AnimCond::End);
    }
    if let Some(x) = s.strip_prefix("trigger:") {
        return Ok(AnimCond::Trigger(x.to_string()));
    }
    if let Some(x) = s.strip_prefix("cond:speed_gt:") {
        return x.parse::<f64>().map(AnimCond::SpeedGt).map_err(|_| {
            Game3dError::UnknownCondition {
                doc: doc.into(),
                found: s.into(),
            }
        });
    }
    if let Some(x) = s.strip_prefix("cond:speed_le:") {
        return x.parse::<f64>().map(AnimCond::SpeedLe).map_err(|_| {
            Game3dError::UnknownCondition {
                doc: doc.into(),
                found: s.into(),
            }
        });
    }
    if let Some(x) = s.strip_prefix("cond:flag:") {
        return Ok(AnimCond::Flag(x.to_string()));
    }
    if let Some(x) = s.strip_prefix("cond:noflag:") {
        return Ok(AnimCond::NoFlag(x.to_string()));
    }
    Err(Game3dError::UnknownCondition {
        doc: doc.into(),
        found: s.into(),
    })
}

impl AnimDoc {
    pub fn parse(bytes: &[u8]) -> Result<AnimDoc> {
        let doc = "anim";
        let v = parse_json(bytes, doc)?;
        let o = obj(&v, doc, "anim")?;
        strict(
            o,
            doc,
            &[
                "format",
                "kind",
                "id",
                "clips",
                "segments",
                "states",
                "transitions",
                "initial",
                "blend_ticks",
            ],
        )?;
        header(o, doc, "anim")?;
        let id = str_field(o, doc, "id")?;
        check_id(doc, &id)?;

        let mut clips = BTreeMap::new();
        let co = obj(req(o, doc, "clips")?, doc, "clips")?;
        for (name, cv) in co {
            check_id(doc, name)?;
            let c = obj(cv, doc, "clip")?;
            strict(c, doc, &["source", "sha256"])?;
            clips.insert(
                name.clone(),
                ClipRef {
                    source: str_field(c, doc, "source")?,
                    sha256: opt_str(c, doc, "sha256")?,
                },
            );
        }

        let mut segments = BTreeMap::new();
        if let Some(sv) = o.get("segments") {
            let so = obj(sv, doc, "segments")?;
            for (chain, cv) in so {
                check_id(doc, chain)?;
                let mut segs = Vec::new();
                for s in cv.as_array().ok_or_else(|| Game3dError::BadType {
                    doc: doc.into(),
                    field: "segments".into(),
                    want: "an array".into(),
                })? {
                    let g = obj(s, doc, "segment")?;
                    strict(g, doc, &["name", "clip", "from", "to"])?;
                    let from = u32_field(g, doc, "from")?;
                    let to = u32_field(g, doc, "to")?;
                    if to <= from {
                        return Err(Game3dError::BadType {
                            doc: doc.into(),
                            field: "to".into(),
                            want: "`to` greater than `from` (exclusive end)".into(),
                        });
                    }
                    segs.push(Segment {
                        name: str_field(g, doc, "name")?,
                        clip: str_field(g, doc, "clip")?,
                        from,
                        to,
                    });
                }
                segments.insert(chain.clone(), segs);
            }
        }

        let state_vals = arr(o, doc, "states")?;
        if state_vals.len() > MAX_STATES {
            return Err(Game3dError::OverBound {
                doc: doc.into(),
                what: "anim states".into(),
                limit: MAX_STATES,
                found: state_vals.len(),
            });
        }
        let mut states = Vec::new();
        for sv in state_vals {
            let s = obj(sv, doc, "state")?;
            strict(s, doc, &["name", "clip", "segments", "loop", "staging"])?;
            let play =
                match (s.get("clip"), s.get("segments")) {
                    (Some(c), None) => StatePlay::Clip {
                        clip: c.as_str().map(str::to_string).ok_or_else(|| {
                            Game3dError::BadType {
                                doc: doc.into(),
                                field: "clip".into(),
                                want: "a string".into(),
                            }
                        })?,
                    },
                    (None, Some(g)) => StatePlay::Segments {
                        chain: g.as_str().map(str::to_string).ok_or_else(|| {
                            Game3dError::BadType {
                                doc: doc.into(),
                                field: "segments".into(),
                                want: "a string".into(),
                            }
                        })?,
                    },
                    _ => {
                        return Err(Game3dError::BadType {
                            doc: doc.into(),
                            field: "clip/segments".into(),
                            want: "exactly one of `clip` / `segments`".into(),
                        });
                    }
                };
            states.push(AnimState {
                name: str_field(s, doc, "name")?,
                play,
                loop_: bool_field(s, doc, "loop")?,
                staging: opt_str(s, doc, "staging")?,
            });
        }

        let mut transitions = Vec::new();
        for tv in arr(o, doc, "transitions")? {
            let t = obj(tv, doc, "transition")?;
            strict(t, doc, &["from", "to", "on"])?;
            let on = str_field(t, doc, "on")?;
            parse_anim_cond(doc, &on)?; // grammar checked at parse time
            transitions.push(Transition {
                from: str_field(t, doc, "from")?,
                to: str_field(t, doc, "to")?,
                on,
            });
        }

        let initial = str_field(o, doc, "initial")?;
        let blend_ticks = match o.get("blend_ticks") {
            None => 6,
            Some(x) => u32::try_from(x.as_u64().ok_or_else(|| Game3dError::BadType {
                doc: doc.into(),
                field: "blend_ticks".into(),
                want: "a non-negative integer".into(),
            })?)
            .map_err(|_| Game3dError::BadType {
                doc: doc.into(),
                field: "blend_ticks".into(),
                want: "u32 range".into(),
            })?,
        };
        Ok(AnimDoc {
            id,
            clips,
            segments,
            states,
            transitions,
            initial,
            blend_ticks,
        })
    }

    pub fn state(&self, name: &str) -> Option<&AnimState> {
        self.states.iter().find(|s| s.name == name)
    }
}

// ---------- profile ----------

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileState {
    pub name: String,
    pub anim: String,
    pub move_speed: Option<f64>,
    pub move_target: Option<String>,
    pub staging: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileDoc {
    pub id: String,
    pub states: Vec<ProfileState>,
    pub transitions: Vec<Transition>,
    pub initial: String,
    pub hp: i64,
}

/// The profile condition grammar (spec §4).
#[derive(Debug, Clone, PartialEq)]
pub enum ProfileCond {
    DistLt(f64),
    DistGt(f64),
    Timer(u32),
    AnimEnd,
    HitTaken,
    HpLe(i64),
    HpGt(i64),
    Flag(String),
    NoFlag(String),
}

pub fn parse_profile_cond(doc: &str, s: &str) -> Result<ProfileCond> {
    let bad = || Game3dError::UnknownCondition {
        doc: doc.into(),
        found: s.into(),
    };
    if let Some(x) = s.strip_prefix("dist_lt:") {
        return x.parse::<f64>().map(ProfileCond::DistLt).map_err(|_| bad());
    }
    if let Some(x) = s.strip_prefix("dist_gt:") {
        return x.parse::<f64>().map(ProfileCond::DistGt).map_err(|_| bad());
    }
    if let Some(x) = s.strip_prefix("timer:") {
        return x.parse::<u32>().map(ProfileCond::Timer).map_err(|_| bad());
    }
    if let Some(x) = s.strip_prefix("hp_le:") {
        return x.parse::<i64>().map(ProfileCond::HpLe).map_err(|_| bad());
    }
    if let Some(x) = s.strip_prefix("hp_gt:") {
        return x.parse::<i64>().map(ProfileCond::HpGt).map_err(|_| bad());
    }
    match s {
        "anim_end" => Ok(ProfileCond::AnimEnd),
        "hit_taken" => Ok(ProfileCond::HitTaken),
        _ => {
            if let Some(x) = s.strip_prefix("flag:") {
                return Ok(ProfileCond::Flag(x.to_string()));
            }
            if let Some(x) = s.strip_prefix("noflag:") {
                return Ok(ProfileCond::NoFlag(x.to_string()));
            }
            Err(bad())
        }
    }
}

impl ProfileDoc {
    pub fn parse(bytes: &[u8]) -> Result<ProfileDoc> {
        let doc = "profile";
        let v = parse_json(bytes, doc)?;
        let o = obj(&v, doc, "profile")?;
        strict(
            o,
            doc,
            &[
                "format",
                "kind",
                "id",
                "states",
                "transitions",
                "initial",
                "hp",
            ],
        )?;
        header(o, doc, "profile")?;
        let id = str_field(o, doc, "id")?;
        check_id(doc, &id)?;

        let state_vals = arr(o, doc, "states")?;
        if state_vals.len() > MAX_STATES {
            return Err(Game3dError::OverBound {
                doc: doc.into(),
                what: "profile states".into(),
                limit: MAX_STATES,
                found: state_vals.len(),
            });
        }
        let mut states = Vec::new();
        for sv in state_vals {
            let s = obj(sv, doc, "state")?;
            strict(s, doc, &["name", "anim", "move", "staging"])?;
            let (move_speed, move_target) = match s.get("move") {
                None => (None, None),
                Some(mv) => {
                    let m = obj(mv, doc, "move")?;
                    strict(m, doc, &["toward", "speed"])?;
                    let toward = str_field(m, doc, "toward")?;
                    (
                        Some(f64_field(m, doc, "speed")?),
                        if toward == "target" {
                            None
                        } else {
                            Some(toward)
                        },
                    )
                }
            };
            states.push(ProfileState {
                name: str_field(s, doc, "name")?,
                anim: str_field(s, doc, "anim")?,
                move_speed,
                move_target,
                staging: opt_str(s, doc, "staging")?,
            });
        }
        let mut transitions = Vec::new();
        for tv in arr(o, doc, "transitions")? {
            let t = obj(tv, doc, "transition")?;
            strict(t, doc, &["from", "to", "on"])?;
            let on = str_field(t, doc, "on")?;
            parse_profile_cond(doc, &on)?;
            transitions.push(Transition {
                from: str_field(t, doc, "from")?,
                to: str_field(t, doc, "to")?,
                on,
            });
        }
        let hp = req(o, doc, "hp")?
            .as_i64()
            .ok_or_else(|| Game3dError::BadType {
                doc: doc.into(),
                field: "hp".into(),
                want: "an integer".into(),
            })?;
        Ok(ProfileDoc {
            id,
            states,
            transitions,
            initial: str_field(o, doc, "initial")?,
            hp,
        })
    }

    pub fn state(&self, name: &str) -> Option<&ProfileState> {
        self.states.iter().find(|s| s.name == name)
    }
}

// ---------- staging ----------

#[derive(Debug, Clone, PartialEq)]
pub struct CamKey {
    pub tick: u32,
    pub pos: [f64; 3],
    pub look_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepDo {
    Play {
        target: String,
        state: String,
    },
    HitboxOn {
        target: String,
        collider: String,
        damage: i64,
    },
    HitboxOff {
        target: String,
        collider: String,
    },
    Camera {
        keys: Vec<CamKey>,
    },
    Spawn {
        target: String,
    },
    Despawn {
        target: String,
    },
    Event {
        name: String,
    },
    Flag {
        name: String,
    },
    Unflag {
        name: String,
    },
    /// Runtime time control (addendum §10): freeze
    /// animation + staging advance for `ticks` world
    /// ticks, starting the tick after this step fires.
    Hitstop {
        ticks: u32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub at: u32,
    pub action: StepDo,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StagingDoc {
    pub id: String,
    pub duration_ticks: u32,
    pub steps: Vec<Step>,
}

impl StagingDoc {
    pub fn parse(bytes: &[u8]) -> Result<StagingDoc> {
        let doc = "staging";
        let v = parse_json(bytes, doc)?;
        let o = obj(&v, doc, "staging")?;
        strict(o, doc, &["format", "kind", "id", "duration_ticks", "steps"])?;
        header(o, doc, "staging")?;
        let id = str_field(o, doc, "id")?;
        check_id(doc, &id)?;
        let step_vals = arr(o, doc, "steps")?;
        if step_vals.len() > MAX_STEPS {
            return Err(Game3dError::OverBound {
                doc: doc.into(),
                what: "staging steps".into(),
                limit: MAX_STEPS,
                found: step_vals.len(),
            });
        }
        let mut steps = Vec::new();
        for sv in step_vals {
            let s = obj(sv, doc, "step")?;
            let at = u32_field(s, doc, "at")?;
            let verb = str_field(s, doc, "do")?;
            let action = match verb.as_str() {
                "play" => {
                    strict(s, doc, &["at", "do", "target", "state"])?;
                    StepDo::Play {
                        target: str_field(s, doc, "target")?,
                        state: str_field(s, doc, "state")?,
                    }
                }
                "hitbox_on" => {
                    strict(s, doc, &["at", "do", "target", "collider", "damage"])?;
                    let damage = match s.get("damage") {
                        None => 10,
                        Some(x) => x.as_i64().ok_or_else(|| Game3dError::BadType {
                            doc: doc.into(),
                            field: "damage".into(),
                            want: "an integer".into(),
                        })?,
                    };
                    StepDo::HitboxOn {
                        target: str_field(s, doc, "target")?,
                        collider: str_field(s, doc, "collider")?,
                        damage,
                    }
                }
                "hitbox_off" => {
                    strict(s, doc, &["at", "do", "target", "collider"])?;
                    StepDo::HitboxOff {
                        target: str_field(s, doc, "target")?,
                        collider: str_field(s, doc, "collider")?,
                    }
                }
                "camera" => {
                    strict(s, doc, &["at", "do", "keys"])?;
                    let mut keys = Vec::new();
                    for kv in arr(s, doc, "keys")? {
                        let k = obj(kv, doc, "key")?;
                        strict(k, doc, &["tick", "pos", "look_at"])?;
                        keys.push(CamKey {
                            tick: u32_field(k, doc, "tick")?,
                            pos: vec3(req(k, doc, "pos")?, doc, "pos")?,
                            look_at: str_field(k, doc, "look_at")?,
                        });
                    }
                    StepDo::Camera { keys }
                }
                "spawn" => {
                    strict(s, doc, &["at", "do", "target"])?;
                    StepDo::Spawn {
                        target: str_field(s, doc, "target")?,
                    }
                }
                "despawn" => {
                    strict(s, doc, &["at", "do", "target"])?;
                    StepDo::Despawn {
                        target: str_field(s, doc, "target")?,
                    }
                }
                "event" => {
                    strict(s, doc, &["at", "do", "name"])?;
                    StepDo::Event {
                        name: str_field(s, doc, "name")?,
                    }
                }
                "flag" => {
                    strict(s, doc, &["at", "do", "name"])?;
                    StepDo::Flag {
                        name: str_field(s, doc, "name")?,
                    }
                }
                "unflag" => {
                    strict(s, doc, &["at", "do", "name"])?;
                    StepDo::Unflag {
                        name: str_field(s, doc, "name")?,
                    }
                }
                "hitstop" => {
                    strict(s, doc, &["at", "do", "ticks"])?;
                    StepDo::Hitstop {
                        ticks: u32_field(s, doc, "ticks")?,
                    }
                }
                other => {
                    return Err(Game3dError::UnknownVerb {
                        doc: doc.into(),
                        found: other.into(),
                    });
                }
            };
            steps.push(Step { at, action });
        }
        Ok(StagingDoc {
            id,
            duration_ticks: u32_field(o, doc, "duration_ticks")?,
            steps,
        })
    }
}

// ---------- savestate ----------

#[derive(Debug, Clone, PartialEq)]
pub enum FlagVal {
    Bool(bool),
    Int(i64),
}

impl FlagVal {
    pub fn to_value(&self) -> Value {
        match *self {
            FlagVal::Bool(b) => Value::Bool(b),
            FlagVal::Int(i) => Value::from(i),
        }
    }
    pub fn truthy(&self) -> bool {
        match *self {
            FlagVal::Bool(b) => b,
            FlagVal::Int(i) => i != 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntitySave {
    pub transform: Transform,
    pub anim_state: Option<String>,
    pub anim_tick: u32,
    pub alive: bool,
    pub active: bool,
    pub profile_state: Option<String>,
    pub hp: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Savestate {
    pub scene: String,
    pub tick: u64,
    pub entities: BTreeMap<String, EntitySave>,
    pub flags: BTreeMap<String, FlagVal>,
    pub camera_mode: String,
    /// Remaining hitstop freeze ticks (addendum §10);
    /// 0 = no freeze in progress.
    pub hitstop_ticks: u32,
}

impl Savestate {
    /// The document with the `hash` field omitted — the
    /// exact bytes the state hash covers (spec §1).
    pub fn to_value(&self) -> Value {
        let mut entities = Map::new();
        for (id, e) in &self.entities {
            let mut m = Map::new();
            m.insert("transform".into(), e.transform.to_value());
            if let Some(a) = &e.anim_state {
                m.insert("anim_state".into(), Value::String(a.clone()));
            }
            m.insert("anim_tick".into(), Value::from(e.anim_tick));
            m.insert("alive".into(), Value::Bool(e.alive));
            m.insert("active".into(), Value::Bool(e.active));
            if let Some(p) = &e.profile_state {
                m.insert("profile_state".into(), Value::String(p.clone()));
            }
            if let Some(hp) = e.hp {
                m.insert("hp".into(), Value::from(hp));
            }
            entities.insert(id.clone(), Value::Object(m));
        }
        let mut flags = Map::new();
        for (k, v) in &self.flags {
            flags.insert(k.clone(), v.to_value());
        }
        let mut root = Map::new();
        root.insert("format".into(), Value::String(FORMAT.into()));
        root.insert("kind".into(), Value::String("savestate".into()));
        root.insert("scene".into(), Value::String(self.scene.clone()));
        root.insert("tick".into(), Value::from(self.tick));
        root.insert("entities".into(), Value::Object(entities));
        root.insert("flags".into(), Value::Object(flags));
        root.insert(
            "camera_mode".into(),
            Value::String(self.camera_mode.clone()),
        );
        root.insert("hitstop_ticks".into(), Value::from(self.hitstop_ticks));
        Value::Object(root)
    }

    pub fn hash(&self) -> String {
        sha256_hex(canonical(&self.to_value()).as_bytes())
    }

    /// Serialise with the `hash` field present (§7).
    pub fn to_document(&self) -> String {
        let mut v = self.to_value();
        let hash = self.hash();
        if let Value::Object(m) = &mut v {
            m.insert("hash".into(), Value::String(hash));
        }
        canonical(&v)
    }

    pub fn parse(bytes: &[u8]) -> Result<Savestate> {
        let doc = "savestate";
        let v = parse_json(bytes, doc)?;
        let o = obj(&v, doc, "savestate")?;
        strict(
            o,
            doc,
            &[
                "format",
                "kind",
                "scene",
                "tick",
                "entities",
                "flags",
                "camera_mode",
                "hitstop_ticks",
                "hash",
            ],
        )?;
        header(o, doc, "savestate")?;
        let stated = str_field(o, doc, "hash")?;
        let mut entities = BTreeMap::new();
        let eo = obj(req(o, doc, "entities")?, doc, "entities")?;
        for (id, ev) in eo {
            let e = obj(ev, doc, "entity save")?;
            strict(
                e,
                doc,
                &[
                    "transform",
                    "anim_state",
                    "anim_tick",
                    "alive",
                    "active",
                    "profile_state",
                    "hp",
                ],
            )?;
            entities.insert(
                id.clone(),
                EntitySave {
                    transform: Transform::parse(req(e, doc, "transform")?, doc)?,
                    anim_state: opt_str(e, doc, "anim_state")?,
                    anim_tick: u32_field(e, doc, "anim_tick")?,
                    alive: bool_field(e, doc, "alive")?,
                    active: bool_field(e, doc, "active")?,
                    profile_state: opt_str(e, doc, "profile_state")?,
                    hp: match e.get("hp") {
                        None => None,
                        Some(x) => Some(x.as_i64().ok_or_else(|| Game3dError::BadType {
                            doc: doc.into(),
                            field: "hp".into(),
                            want: "an integer".into(),
                        })?),
                    },
                },
            );
        }
        let mut flags = BTreeMap::new();
        let fo = obj(req(o, doc, "flags")?, doc, "flags")?;
        for (k, fv) in fo {
            flags.insert(
                k.clone(),
                match fv {
                    Value::Bool(b) => FlagVal::Bool(*b),
                    Value::Number(n) => {
                        FlagVal::Int(n.as_i64().ok_or_else(|| Game3dError::BadType {
                            doc: doc.into(),
                            field: "flags".into(),
                            want: "bool or integer flag values".into(),
                        })?)
                    }
                    _ => {
                        return Err(Game3dError::BadType {
                            doc: doc.into(),
                            field: "flags".into(),
                            want: "bool or integer flag values".into(),
                        });
                    }
                },
            );
        }
        let save = Savestate {
            scene: str_field(o, doc, "scene")?,
            tick: req(o, doc, "tick")?
                .as_u64()
                .ok_or_else(|| Game3dError::BadType {
                    doc: doc.into(),
                    field: "tick".into(),
                    want: "a non-negative integer".into(),
                })?,
            entities,
            flags,
            camera_mode: str_field(o, doc, "camera_mode")?,
            hitstop_ticks: u32_field(o, doc, "hitstop_ticks")?,
        };
        if save.hash() != stated {
            return Err(Game3dError::SaveRefused {
                msg: format!(
                    "hash mismatch: document states {stated}, content hashes to {}",
                    save.hash()
                ),
            });
        }
        Ok(save)
    }
}

// ---------- input (spec §6 step 1) ----------

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Input {
    pub move_: [f64; 2],
    pub look: [f64; 2],
    pub jump: bool,
    pub dash: bool,
    pub attack: bool,
    pub interact: bool,
}
