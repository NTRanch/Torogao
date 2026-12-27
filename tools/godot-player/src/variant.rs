//! The Variant value type shared by the RSRC reader, the
//! PackedScene decoder, the text-scene parser and the stepper.
//! Rendering (`render`) is canonical: the same value always renders
//! to the same string, which is what makes play traces hashable.

#[derive(Debug, Clone, PartialEq)]
pub enum Variant {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    StringName(String),
    Vector2([f64; 2]),
    Vector2i([i64; 2]),
    Rect2([f64; 4]),
    Rect2i([i64; 4]),
    Vector3([f64; 3]),
    Vector3i([i64; 3]),
    Vector4([f64; 4]),
    Vector4i([i64; 4]),
    Plane([f64; 4]),
    Quaternion([f64; 4]),
    Aabb([f64; 6]),
    Basis([f64; 9]),
    Transform2d([f64; 6]),
    Transform3d([f64; 12]),
    Projection([f64; 16]),
    Color([f64; 4]),
    NodePath {
        names: Vec<String>,
        subnames: Vec<String>,
        absolute: bool,
    },
    Rid(u64),
    /// RSRC object sub-kind 0: a null object reference.
    ObjectNull,
    /// RSRC object sub-kind 1: a resource named by type and path
    /// (the pre-table form).
    ObjectExternal {
        class: String,
        path: String,
    },
    /// RSRC object sub-kind 2: an internal (sub-)resource index.
    ObjectInternal(usize),
    /// RSRC object sub-kind 3: an external resource table index.
    ObjectExternalIndex(usize),
    /// A value the format carries but this route does not
    /// materialise (InputEvent / Callable / Signal in the RSRC
    /// dialect), named by its type id.
    Opaque(u32),
    Dict(Vec<(Variant, Variant)>),
    Array(Vec<Variant>),
    PackedBytes(Vec<u8>),
    PackedI32(Vec<i32>),
    PackedI64(Vec<i64>),
    PackedF32(Vec<f32>),
    PackedF64(Vec<f64>),
    PackedStrings(Vec<String>),
    PackedV2(Vec<[f64; 2]>),
    PackedV3(Vec<[f64; 3]>),
    PackedV4(Vec<[f64; 4]>),
    PackedColors(Vec<[f64; 4]>),
}

impl Variant {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Variant::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Variant::Float(f) => Some(*f),
            Variant::Int(i) => Some(*i as f64),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Variant::Str(s) | Variant::StringName(s) => Some(s),
            _ => None,
        }
    }
    /// Dictionary lookup by string key (Str or StringName keys).
    pub fn get(&self, key: &str) -> Option<&Variant> {
        match self {
            Variant::Dict(pairs) => pairs.iter().find_map(|(k, v)| match k {
                Variant::Str(s) | Variant::StringName(s) if s == key => Some(v),
                _ => None,
            }),
            _ => None,
        }
    }
    /// Canonical rendering for traces and state hashes.
    pub fn render(&self) -> String {
        match self {
            Variant::Nil => "nil".to_string(),
            Variant::Bool(b) => b.to_string(),
            Variant::Int(i) => i.to_string(),
            Variant::Float(f) => fmt_f64(*f),
            Variant::Str(s) => format!("\"{}\"", escape(s)),
            Variant::StringName(s) => format!("&\"{}\"", escape(s)),
            Variant::Vector2(v) => format!("Vector2({}, {})", fmt_f64(v[0]), fmt_f64(v[1])),
            Variant::Vector2i(v) => format!("Vector2i({}, {})", v[0], v[1]),
            Variant::Rect2(v) => format!(
                "Rect2({}, {}, {}, {})",
                fmt_f64(v[0]),
                fmt_f64(v[1]),
                fmt_f64(v[2]),
                fmt_f64(v[3])
            ),
            Variant::Rect2i(v) => format!("Rect2i({}, {}, {}, {})", v[0], v[1], v[2], v[3]),
            Variant::Vector3(v) => format!(
                "Vector3({}, {}, {})",
                fmt_f64(v[0]),
                fmt_f64(v[1]),
                fmt_f64(v[2])
            ),
            Variant::Vector3i(v) => format!("Vector3i({}, {}, {})", v[0], v[1], v[2]),
            Variant::Vector4(v) => format!(
                "Vector4({}, {}, {}, {})",
                fmt_f64(v[0]),
                fmt_f64(v[1]),
                fmt_f64(v[2]),
                fmt_f64(v[3])
            ),
            Variant::Vector4i(v) => format!("Vector4i({}, {}, {}, {})", v[0], v[1], v[2], v[3]),
            Variant::Plane(v) => format!(
                "Plane({}, {}, {}, {})",
                fmt_f64(v[0]),
                fmt_f64(v[1]),
                fmt_f64(v[2]),
                fmt_f64(v[3])
            ),
            Variant::Quaternion(v) => format!(
                "Quaternion({}, {}, {}, {})",
                fmt_f64(v[0]),
                fmt_f64(v[1]),
                fmt_f64(v[2]),
                fmt_f64(v[3])
            ),
            Variant::Aabb(v) => format!(
                "AABB({}, {}, {}, {}, {}, {})",
                fmt_f64(v[0]),
                fmt_f64(v[1]),
                fmt_f64(v[2]),
                fmt_f64(v[3]),
                fmt_f64(v[4]),
                fmt_f64(v[5])
            ),
            Variant::Basis(v) => format!(
                "Basis({})",
                v.iter().map(|f| fmt_f64(*f)).collect::<Vec<_>>().join(", ")
            ),
            Variant::Transform2d(v) => format!(
                "Transform2D({})",
                v.iter().map(|f| fmt_f64(*f)).collect::<Vec<_>>().join(", ")
            ),
            Variant::Transform3d(v) => format!(
                "Transform3D({})",
                v.iter().map(|f| fmt_f64(*f)).collect::<Vec<_>>().join(", ")
            ),
            Variant::Projection(v) => format!(
                "Projection({})",
                v.iter().map(|f| fmt_f64(*f)).collect::<Vec<_>>().join(", ")
            ),
            Variant::Color(v) => format!(
                "Color({}, {}, {}, {})",
                fmt_f64(v[0]),
                fmt_f64(v[1]),
                fmt_f64(v[2]),
                fmt_f64(v[3])
            ),
            Variant::NodePath {
                names,
                subnames,
                absolute,
            } => {
                let mut s = String::from("NodePath(\"");
                if *absolute {
                    s.push('/');
                }
                s.push_str(&names.join("/"));
                for sub in subnames {
                    s.push(':');
                    s.push_str(sub);
                }
                s.push_str("\")");
                s
            }
            Variant::Rid(id) => format!("RID({id})"),
            Variant::ObjectNull => "Object(null)".to_string(),
            Variant::ObjectExternal { class, path } => {
                format!("Object({class}, \"{}\")", escape(path))
            }
            Variant::ObjectInternal(i) => format!("SubResource({i})"),
            Variant::ObjectExternalIndex(i) => format!("ExtResource({i})"),
            Variant::Opaque(t) => format!("Opaque({t})"),
            Variant::Dict(pairs) => {
                let inner: Vec<String> = pairs
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k.render(), v.render()))
                    .collect();
                format!("{{{}}}", inner.join(", "))
            }
            Variant::Array(items) => {
                let inner: Vec<String> = items.iter().map(|v| v.render()).collect();
                format!("[{}]", inner.join(", "))
            }
            Variant::PackedBytes(b) => format!("PackedByteArray(len={})", b.len()),
            Variant::PackedI32(v) => format!(
                "PackedInt32Array({})",
                v.iter()
                    .map(|i| i.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Variant::PackedI64(v) => format!(
                "PackedInt64Array({})",
                v.iter()
                    .map(|i| i.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Variant::PackedF32(v) => format!(
                "PackedFloat32Array({})",
                v.iter()
                    .map(|f| fmt_f64(*f as f64))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Variant::PackedF64(v) => format!(
                "PackedFloat64Array({})",
                v.iter().map(|f| fmt_f64(*f)).collect::<Vec<_>>().join(", ")
            ),
            Variant::PackedStrings(v) => format!(
                "PackedStringArray({})",
                v.iter()
                    .map(|s| format!("\"{}\"", escape(s)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Variant::PackedV2(v) => format!("PackedVector2Array(count={})", v.len()),
            Variant::PackedV3(v) => format!("PackedVector3Array(count={})", v.len()),
            Variant::PackedV4(v) => format!("PackedVector4Array(count={})", v.len()),
            Variant::PackedColors(v) => format!("PackedColorArray(count={})", v.len()),
        }
    }
}

/// Stable float rendering: Rust's shortest round-trip form, with
/// -0.0 normalised to 0 (the sign of zero is not scene semantics).
pub fn fmt_f64(f: f64) -> String {
    if f == 0.0 {
        return "0".to_string();
    }
    format!("{f}")
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}
