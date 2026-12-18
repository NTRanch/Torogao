//! The value model for Godot text resources.
//!
//! One enum covers every value shape the Godot 4 text scene /
//! resource format writes: scalars, math types, resource
//! references, packed arrays, and the two composite shapes
//! (array, dictionary). Values are plain data — no behaviour
//! beyond interpolation between two values of the same shape,
//! which the animation and tween systems share.

/// A 2D vector (Godot `Vector2`), f64 components.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

/// An RGBA colour (Godot `Color`), f64 components.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

/// A value as written in a Godot text resource file.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// A `&"name"` string-name literal.
    StringName(String),
    /// A bare identifier (an enum name written without quotes).
    EnumName(String),
    Vector2(Vec2),
    Vector3([f64; 3]),
    Vector4([f64; 4]),
    /// `Vector2i(x, y)` — the integer vector form.
    Vector2i([i64; 2]),
    /// `Vector3i(x, y, z)` — the integer vector form.
    Vector3i([i64; 3]),
    Colour(Colour),
    /// `Rect2(x, y, w, h)`.
    Rect2 {
        pos: Vec2,
        size: Vec2,
    },
    /// `Transform2D(xx, xy, yx, yy, ox, oy)` in file order.
    Transform2D([f64; 6]),
    /// `AABB(x, y, z, sx, sy, sz)`.
    Aabb([f64; 6]),
    NodePath(String),
    ExtResource(String),
    SubResource(String),
    PackedFloat32Array(Vec<f64>),
    PackedByteArray(Vec<u8>),
    PackedStringArray(Vec<String>),
    PackedColourArray(Vec<Colour>),
    Array(Vec<Value>),
    Dict(Vec<(Value, Value)>),
}

impl Value {
    /// The dictionary entry for `key`, when this value is a
    /// dictionary holding that string key.
    pub fn dict_get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(entries) => entries
                .iter()
                .find(|(k, _)| matches!(k, Value::Str(s) if s == key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// This value as an f64, when it is numeric.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    /// This value as a string slice, when it is a string or a
    /// string-name.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) | Value::StringName(s) => Some(s),
            _ => None,
        }
    }

    /// Linear interpolation toward `other` by `weight` in
    /// [0, 1]. Shapes that cannot interpolate (or mismatched
    /// shapes) step: the result is `self` below weight 1 and
    /// `other` at weight 1 — Godot's discrete behaviour for
    /// non-interpolable value-track keys.
    pub fn interpolate(&self, other: &Value, weight: f64) -> Value {
        let w = weight.clamp(0.0, 1.0);
        match (self, other) {
            (Value::Float(a), Value::Float(b)) => Value::Float(a + (b - a) * w),
            (Value::Int(a), Value::Int(b)) => {
                Value::Float(*a as f64 + (*b as f64 - *a as f64) * w)
            }
            (Value::Float(a), Value::Int(b)) => Value::Float(a + (*b as f64 - a) * w),
            (Value::Int(a), Value::Float(b)) => Value::Float(*a as f64 + (b - *a as f64) * w),
            (Value::Vector2(a), Value::Vector2(b)) => Value::Vector2(Vec2 {
                x: a.x + (b.x - a.x) * w,
                y: a.y + (b.y - a.y) * w,
            }),
            (Value::Vector3(a), Value::Vector3(b)) => {
                let mut out = [0.0; 3];
                for (o, (x, y)) in out.iter_mut().zip(a.iter().zip(b.iter())) {
                    *o = x + (y - x) * w;
                }
                Value::Vector3(out)
            }
            (Value::Vector4(a), Value::Vector4(b)) => {
                let mut out = [0.0; 4];
                for (o, (x, y)) in out.iter_mut().zip(a.iter().zip(b.iter())) {
                    *o = x + (y - x) * w;
                }
                Value::Vector4(out)
            }
            (Value::Colour(a), Value::Colour(b)) => Value::Colour(Colour {
                r: a.r + (b.r - a.r) * w,
                g: a.g + (b.g - a.g) * w,
                b: a.b + (b.b - a.b) * w,
                a: a.a + (b.a - a.a) * w,
            }),
            (Value::Rect2 { pos: p1, size: s1 }, Value::Rect2 { pos: p2, size: s2 }) => {
                Value::Rect2 {
                    pos: Vec2 {
                        x: p1.x + (p2.x - p1.x) * w,
                        y: p1.y + (p2.y - p1.y) * w,
                    },
                    size: Vec2 {
                        x: s1.x + (s2.x - s1.x) * w,
                        y: s1.y + (s2.y - s1.y) * w,
                    },
                }
            }
            _ => {
                if w >= 1.0 {
                    other.clone()
                } else {
                    self.clone()
                }
            }
        }
    }
}
