// SPDX-License-Identifier: BSD-2-Clause
// Copyright (c) 2026, Nice Thoughts Ranch

//! Shared style tables: the paint-side reader for
//! `lumen-style-table/1` documents (OpenToonz adaptation
//! inventory SS2.9, Item 9).
//!
//! A style table holds named styles — a colour or a
//! texture reference — in a studio scope (shared across a
//! production) or a scene scope. The canonical
//! implementation of the format lives in the shared core
//! (`lumen-style`); this module is torogao's own reader for
//! the same document, the estate's standing pattern for
//! shared formats: the document is the contract, each
//! engine reads it with its own code, and equivalence is
//! proven by cross-checks, never assumed.
//!
//! Paint's use of the table is deliberately narrow (the
//! adapter's recorded scope): a [`crate::Palette`] swatch
//! may name a shared style id, and the palette resolves
//! that swatch through the table (see
//! [`crate::Palette::resolve_shared`]). The document-local
//! palette remains the record for local styles; the op log
//! still carries concrete colours, so a table edit governs
//! the palette a document is painted and re-opened
//! against — it does not rewrite recorded ops.

use serde_json::Value;

use crate::error::{PaintError, PaintResult};

/// The format stamp this reader accepts.
pub const SHARED_STYLE_FORMAT: &str = "lumen-style-table/1";
/// Maximum styles in one table.
pub const SHARED_STYLES_MAX: usize = 1024;
/// Maximum keys in one style's animation curve.
pub const SHARED_CURVE_KEYS_MAX: usize = 512;
/// Maximum absolute frame a curve key may name.
pub const SHARED_FRAME_ABS_MAX: i64 = 36_000;

/// One key of an animation curve: the style's colour at
/// `frame`. Between keys the colour is piecewise-linear;
/// outside the key range the nearest key's colour holds —
/// the same evaluation the canonical implementation
/// performs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SharedCurveKey {
    /// Frame this key sits on.
    pub frame: i64,
    /// RGBA colour, each component in `[0, 1]`.
    pub color: [f64; 4],
}

/// What a shared style names.
#[derive(Debug, Clone, PartialEq)]
pub enum SharedKind {
    /// A flat RGBA colour, optionally keyframed over time.
    Color {
        /// The colour at rest.
        color: [f64; 4],
        /// The animation curve, when the style is animated.
        curve: Option<Vec<SharedCurveKey>>,
    },
    /// A reference to a texture asset, by ID.
    Texture {
        /// The referenced texture asset's ID.
        texture: String,
    },
}

/// One named style in a shared table.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedStyle {
    /// Style id (unique within the table).
    pub id: String,
    /// What the style names.
    pub kind: SharedKind,
}

/// A shared style resolved at a frame.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedShared {
    /// An RGBA colour, each component in `[0, 1]`.
    Color([f64; 4]),
    /// A texture asset ID.
    Texture(String),
}

/// A parsed `lumen-style-table/1` document.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedStyleTable {
    name: String,
    scope: String,
    styles: Vec<SharedStyle>,
}

impl SharedStyleTable {
    /// Parse a style-table document. Field-strict, like
    /// the canonical implementation: unknown fields,
    /// duplicate ids, out-of-range colours, and malformed
    /// curves are refusals, never repairs.
    pub fn parse(text: &str) -> PaintResult<SharedStyleTable> {
        let document: Value = serde_json::from_str(text)
            .map_err(|err| PaintError::format(format!("style table is not valid JSON: {err}")))?;
        let root = document
            .as_object()
            .ok_or_else(|| PaintError::format("style table root is not an object"))?;
        check_fields(root, &["format", "name", "scope", "styles"], "style table")?;
        let format = root
            .get("format")
            .and_then(Value::as_str)
            .ok_or_else(|| PaintError::format("style table format is missing or not a string"))?;
        if format != SHARED_STYLE_FORMAT {
            return Err(PaintError::format(format!(
                "style table format stamp is {format:?}, not {SHARED_STYLE_FORMAT:?}"
            )));
        }
        let name = root
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| PaintError::format("style table name is missing or not a string"))?
            .to_string();
        if name.is_empty() || name.len() > 128 {
            return Err(PaintError::format("style table name is empty or too long"));
        }
        let scope = root
            .get("scope")
            .and_then(Value::as_str)
            .ok_or_else(|| PaintError::format("style table scope is missing or not a string"))?;
        if scope != "studio" && scope != "scene" {
            return Err(PaintError::format(format!(
                "style table scope is {scope:?}, not \"studio\" or \"scene\""
            )));
        }
        let styles_raw = root
            .get("styles")
            .and_then(Value::as_array)
            .ok_or_else(|| PaintError::format("style table styles is missing or not an array"))?;
        if styles_raw.len() > SHARED_STYLES_MAX {
            return Err(PaintError::limit(
                "shared styles",
                styles_raw.len() as u64,
                SHARED_STYLES_MAX as u64,
            ));
        }
        let mut styles: Vec<SharedStyle> = Vec::new();
        for (index, raw) in styles_raw.iter().enumerate() {
            let style = parse_shared_style(raw, index)?;
            if styles.iter().any(|s: &SharedStyle| s.id == style.id) {
                return Err(PaintError::format(format!(
                    "duplicate shared style id {:?}",
                    style.id
                )));
            }
            styles.push(style);
        }
        Ok(SharedStyleTable {
            name,
            scope: scope.to_string(),
            styles,
        })
    }

    /// The table's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The table's scope token ("studio" or "scene").
    pub fn scope(&self) -> &str {
        &self.scope
    }

    /// The styles, in document order.
    pub fn styles(&self) -> &[SharedStyle] {
        &self.styles
    }

    /// Whether the table carries the id at all.
    pub fn contains(&self, id: &str) -> bool {
        self.styles.iter().any(|s| s.id == id)
    }

    /// Resolve an id at `frame`. Resolution is a pure
    /// function of (table, id, frame). An unknown id is a
    /// refusal naming the id — never a default colour.
    pub fn resolve(&self, id: &str, frame: i64) -> PaintResult<ResolvedShared> {
        let style = self.styles.iter().find(|s| s.id == id).ok_or_else(|| {
            PaintError::invalid(format!(
                "shared style id {id:?} is not in table {:?}",
                self.name
            ))
        })?;
        Ok(match &style.kind {
            SharedKind::Texture { texture } => ResolvedShared::Texture(texture.clone()),
            SharedKind::Color { color, curve } => match curve {
                None => ResolvedShared::Color(*color),
                Some(keys) => ResolvedShared::Color(evaluate_curve(keys, frame)),
            },
        })
    }
}

/// Piecewise-linear curve evaluation, held outside the
/// key range. Plain `f64` arithmetic in a fixed operation
/// order, as in the canonical implementation.
fn evaluate_curve(keys: &[SharedCurveKey], frame: i64) -> [f64; 4] {
    debug_assert!(!keys.is_empty());
    if frame <= keys[0].frame {
        return keys[0].color;
    }
    let last = keys[keys.len() - 1];
    if frame >= last.frame {
        return last.color;
    }
    for pair in keys.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if frame >= a.frame && frame <= b.frame {
            let t = (frame - a.frame) as f64 / (b.frame - a.frame) as f64;
            let mut out = [0.0f64; 4];
            for (c, slot) in out.iter_mut().enumerate() {
                *slot = a.color[c] + (b.color[c] - a.color[c]) * t;
            }
            return out;
        }
    }
    last.color
}

/// Quantise a shared colour to a palette swatch's RGB:
/// each component `v` in `[0, 1]` maps to `v * 255`
/// rounded half-up — the rounding rule the rest of the
/// paint core states for its divisions. The alpha channel
/// is not carried into a swatch: swatches are opaque
/// records, and stroke alpha is a deposit parameter.
pub fn color_to_swatch_rgb(color: [f64; 4]) -> [u8; 3] {
    let quantise = |v: f64| -> u8 { (v.clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8 };
    [quantise(color[0]), quantise(color[1]), quantise(color[2])]
}

fn parse_shared_style(raw: &Value, index: usize) -> PaintResult<SharedStyle> {
    let at = format!("styles[{index}]");
    let obj = raw
        .as_object()
        .ok_or_else(|| PaintError::format(format!("{at} is not an object")))?;
    for key in obj.keys() {
        if !["color", "curve", "id", "kind", "texture"].contains(&key.as_str()) {
            return Err(PaintError::format(format!(
                "{at} carries unknown field {key:?}"
            )));
        }
    }
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| PaintError::format(format!("{at}.id is missing or not a string")))?
        .to_string();
    if id.is_empty() || id.len() > 64 {
        return Err(PaintError::format(format!("{at}.id is empty or too long")));
    }
    let kind = match obj.get("kind").and_then(Value::as_str) {
        Some("color") => {
            if obj.contains_key("texture") {
                return Err(PaintError::format(format!(
                    "{at} is a color style but carries texture"
                )));
            }
            let color = parse_shared_color(obj.get("color"), &at)?;
            let curve = match obj.get("curve") {
                None => None,
                Some(raw_curve) => Some(parse_shared_curve(raw_curve, &at)?),
            };
            SharedKind::Color { color, curve }
        }
        Some("texture") => {
            if obj.contains_key("color") || obj.contains_key("curve") {
                return Err(PaintError::format(format!(
                    "{at} is a texture style but carries color/curve"
                )));
            }
            let texture = obj
                .get("texture")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    PaintError::format(format!("{at}.texture is missing or not a string"))
                })?
                .to_string();
            if texture.is_empty() || texture.len() > 128 {
                return Err(PaintError::format(format!(
                    "{at}.texture is empty or too long"
                )));
            }
            SharedKind::Texture { texture }
        }
        other => {
            return Err(PaintError::format(format!(
                "{at}.kind is {other:?}, not \"color\" or \"texture\""
            )));
        }
    };
    Ok(SharedStyle { id, kind })
}

fn parse_shared_color(raw: Option<&Value>, at: &str) -> PaintResult<[f64; 4]> {
    let arr = raw
        .and_then(Value::as_array)
        .ok_or_else(|| PaintError::format(format!("{at}.color is missing or not an array")))?;
    if arr.len() != 4 {
        return Err(PaintError::format(format!(
            "{at}.color must have exactly 4 components"
        )));
    }
    let mut color = [0.0f64; 4];
    for (c, component) in arr.iter().enumerate() {
        let v = component
            .as_f64()
            .ok_or_else(|| PaintError::format(format!("{at}.color[{c}] is not a number")))?;
        if !v.is_finite() || !(0.0..=1.0).contains(&v) {
            return Err(PaintError::format(format!(
                "{at}.color[{c}] = {v} is outside [0, 1]"
            )));
        }
        color[c] = v;
    }
    Ok(color)
}

fn parse_shared_curve(raw: &Value, at: &str) -> PaintResult<Vec<SharedCurveKey>> {
    let obj = raw
        .as_object()
        .ok_or_else(|| PaintError::format(format!("{at}.curve is not an object")))?;
    check_fields(obj, &["keys"], &format!("{at}.curve"))?;
    let keys_raw = obj
        .get("keys")
        .and_then(Value::as_array)
        .ok_or_else(|| PaintError::format(format!("{at}.curve.keys is missing or not an array")))?;
    if keys_raw.len() < 2 {
        return Err(PaintError::format(format!(
            "{at}.curve has {} keys; an animation curve needs at least 2",
            keys_raw.len()
        )));
    }
    if keys_raw.len() > SHARED_CURVE_KEYS_MAX {
        return Err(PaintError::limit(
            "shared curve keys",
            keys_raw.len() as u64,
            SHARED_CURVE_KEYS_MAX as u64,
        ));
    }
    let mut keys: Vec<SharedCurveKey> = Vec::new();
    for (k, raw_key) in keys_raw.iter().enumerate() {
        let kat = format!("{at}.curve.keys[{k}]");
        let key_obj = raw_key
            .as_object()
            .ok_or_else(|| PaintError::format(format!("{kat} is not an object")))?;
        check_fields(key_obj, &["color", "frame"], &kat)?;
        let frame = key_obj
            .get("frame")
            .and_then(Value::as_i64)
            .ok_or_else(|| PaintError::format(format!("{kat}.frame is not an integer frame")))?;
        if frame.abs() > SHARED_FRAME_ABS_MAX {
            return Err(PaintError::format(format!(
                "{kat}.frame = {frame} is outside the frame bound"
            )));
        }
        if let Some(prev) = keys.last() {
            if frame <= prev.frame {
                return Err(PaintError::format(format!(
                    "{kat}.frame = {frame} does not strictly increase after {}",
                    prev.frame
                )));
            }
        }
        let color = parse_shared_color(key_obj.get("color"), &kat)?;
        keys.push(SharedCurveKey { frame, color });
    }
    Ok(keys)
}

fn check_fields(
    obj: &serde_json::Map<String, Value>,
    allowed: &[&str],
    at: &str,
) -> PaintResult<()> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(PaintError::format(format!(
                "{at} carries unknown field {key:?}"
            )));
        }
    }
    Ok(())
}
