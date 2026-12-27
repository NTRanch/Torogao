//! The estate flat-rig spec: the authoring and editing form
//! for a Cubism model (the same shape fathom's C2 writer
//! consumes). A spec is validated whole — closed key sets,
//! named refusals — before anything is emitted from it, and
//! edits are named operations over the validated structure.
//!
//! A spec naming deformers is refused by name: the deformer
//! keyform data sections are not covered by the recovered
//! format evidence, and a rig a runtime cannot pose is worse
//! than no deformer support (see the crate contract).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Live2dError, Result};

/// ID slot width in the moc3 tables (64-byte NUL-padded slots).
pub const ID_SLOT_BYTES: usize = 64;

// Bounds the recovered reader enforces; a spec past them could
// not be read back, so the writer refuses it up front.
const PARTS_MAX: usize = 100_000;
const PARAMETERS_MAX: usize = 100_000;
const DRAWABLES_MAX: usize = 100_000;
const ART_MESH_KEYFORMS_MAX: usize = 1_000_000;
const KEYFORM_POSITIONS_MAX: usize = 33_554_432;
const UV_VALUES_MAX: usize = 33_554_432;
const POSITION_INDICES_MAX: usize = 33_554_432;
const DRAWABLE_MASKS_MAX: usize = 33_554_432;

/// The spec's canvas: pixels-per-unit and pixel dimensions.
/// The moc3 origin is the canvas centre, as the recovered
/// reader's centre check expects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasSpec {
    pub pixels_per_unit: f32,
    pub width: f32,
    pub height: f32,
}

/// One part of the rig hierarchy (`parent` is a part index,
/// -1 = root).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartSpec {
    pub id: String,
    pub parent: i32,
}

/// One parameter with its range and default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterSpec {
    pub id: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

/// One keyform of a drawable: vertex positions (one (x, y)
/// pair per vertex, in the drawable's vertex order), opacity,
/// and draw order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyformSpec {
    pub positions: Vec<f32>,
    pub opacity: f32,
    pub draw_order: f32,
}

/// One art-mesh drawable. Its keyform count is the product of
/// its bound parameters' key counts (the format's own
/// combinatorics); keyforms are ordered with the first-listed
/// binding's key index varying slowest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawableSpec {
    pub id: String,
    pub part: i32,
    pub texture: i32,
    pub flags: u8,
    pub uvs: Vec<f32>,
    pub indices: Vec<i32>,
    #[serde(default)]
    pub masks: Vec<i32>,
    pub keyforms: Vec<KeyformSpec>,
}

/// One parameter → drawable binding, with the parameter values
/// at which the drawable's keyforms sit along this axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BindingSpec {
    pub parameter: usize,
    pub drawable: usize,
    pub keys: Vec<f32>,
}

/// One object of a draw-order group (`kind` is "drawable" or
/// "part" in the spec form).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawOrderObjectSpec {
    #[serde(rename = "type")]
    pub kind: String,
    pub index: i32,
}

/// One draw-order group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawOrderGroupSpec {
    pub min: i32,
    pub max: i32,
    pub objects: Vec<DrawOrderObjectSpec>,
}

/// The model3.json parameter groups.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupsSpec {
    #[serde(default)]
    pub eye_blink: Vec<String>,
    #[serde(default)]
    pub lip_sync: Vec<String>,
}

/// A motion or expression companion: its document is carried
/// as JSON (the companion schemas are evidence-complete; no
/// binary guessing is involved).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanionSpec {
    #[serde(default)]
    pub group: Option<String>,
    pub name: String,
    pub file: String,
    pub document: Value,
}

/// The whole flat-rig spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub name: String,
    pub canvas: CanvasSpec,
    #[serde(default)]
    pub textures: Vec<String>,
    pub parts: Vec<PartSpec>,
    #[serde(default)]
    pub parameters: Vec<ParameterSpec>,
    pub drawables: Vec<DrawableSpec>,
    #[serde(default)]
    pub bindings: Vec<BindingSpec>,
    #[serde(default)]
    pub draw_order_groups: Vec<DrawOrderGroupSpec>,
    #[serde(default)]
    pub groups: GroupsSpec,
    #[serde(default)]
    pub physics: Option<Value>,
    #[serde(default)]
    pub motions: Vec<CompanionSpec>,
    #[serde(default)]
    pub expressions: Vec<CompanionSpec>,
    /// Present only so a spec naming deformers is refused by
    /// name instead of failing on an unknown key.
    #[serde(default)]
    pub deformers: Option<Value>,
}

fn check_id(id: &str, what: &str) -> Result<()> {
    if id.is_empty()
        || id.len() >= ID_SLOT_BYTES
        || !id.bytes().all(|byte| (0x20..=0x7E).contains(&byte))
    {
        return Err(Live2dError::invalid_spec(format!(
            "{what} ID '{id}' does not fit a moc3 ID slot (printable ASCII, 1–63 bytes)"
        )));
    }
    Ok(())
}

fn check_unique(ids: &[String], what: &str) -> Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(Live2dError::invalid_spec(format!(
                "{what} ID '{id}' is duplicated"
            )));
        }
    }
    Ok(())
}

fn check_file_name(name: &str, what: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 128
        || name.starts_with('.')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(Live2dError::invalid_spec(format!(
            "{what} '{name}' is not a plain file name ([A-Za-z0-9._-], no leading dot)"
        )));
    }
    Ok(())
}

impl Spec {
    /// Parse a spec from its JSON form. Parse only — call
    /// [`Spec::validate`] before emitting or editing.
    pub fn from_json(value: &Value) -> Result<Spec> {
        Ok(serde_json::from_value(value.clone())?)
    }

    /// Parse a spec from JSON text.
    pub fn from_json_str(text: &str) -> Result<Spec> {
        Ok(serde_json::from_str(text)?)
    }

    /// The spec as JSON (the authoring form round-trips).
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).expect("a parsed spec serializes")
    }

    /// Validate the whole spec. Every identity the recovered
    /// reader checks holds by construction for a spec that
    /// passes here: totals are the sums of the per-item
    /// tables, keyform windows partition their arrays, and
    /// binding ranges partition the binding total.
    pub fn validate(&self) -> Result<()> {
        // The fail-closed deformer refusal: named, never a
        // silent drop (see the crate contract).
        if let Some(deformers) = &self.deformers
            && deformers.as_array().is_some_and(|list| !list.is_empty())
        {
            return Err(Live2dError::unsupported(
                "spec names deformers; the moc3 deformer keyform data sections are not \
                 covered by the recovered format evidence, so torogao-live2d refuses \
                 deformers rather than writing a rig a runtime cannot pose",
            ));
        }
        check_file_name(&self.name, "spec name")?;
        let canvas = &self.canvas;
        if canvas.pixels_per_unit <= 0.0 || canvas.width <= 0.0 || canvas.height <= 0.0 {
            return Err(Live2dError::invalid_spec(
                "canvas pixels_per_unit, width, and height must be positive",
            ));
        }
        for (index, path) in self.textures.iter().enumerate() {
            if path.is_empty()
                || path.starts_with('/')
                || path.split('/').any(|part| part == ".." || part.is_empty())
            {
                return Err(Live2dError::invalid_spec(format!(
                    "spec textures[{index}] '{path}' is not a plain relative texture path"
                )));
            }
        }

        if self.parts.is_empty() {
            return Err(Live2dError::invalid_spec(
                "spec must name at least one part",
            ));
        }
        if self.parts.len() > PARTS_MAX {
            return Err(Live2dError::invalid_spec(format!(
                "spec names {} parts, over the reader bound ({PARTS_MAX})",
                self.parts.len()
            )));
        }
        for (index, part) in self.parts.iter().enumerate() {
            check_id(&part.id, "part")?;
            if part.parent < -1
                || (part.parent >= 0
                    && (part.parent as usize >= self.parts.len() || part.parent == index as i32))
            {
                return Err(Live2dError::invalid_spec(format!(
                    "part '{}' parent {} does not name another part (or -1 for root)",
                    part.id, part.parent
                )));
            }
        }
        check_unique(
            &self
                .parts
                .iter()
                .map(|part| part.id.clone())
                .collect::<Vec<_>>(),
            "part",
        )?;

        if self.parameters.len() > PARAMETERS_MAX {
            return Err(Live2dError::invalid_spec(format!(
                "spec names {} parameters, over the reader bound ({PARAMETERS_MAX})",
                self.parameters.len()
            )));
        }
        for parameter in &self.parameters {
            check_id(&parameter.id, "parameter")?;
            if !parameter.min.is_finite()
                || !parameter.max.is_finite()
                || !parameter.default.is_finite()
            {
                return Err(Live2dError::invalid_spec(format!(
                    "parameter '{}' range values must be finite",
                    parameter.id
                )));
            }
            if parameter.min > parameter.max
                || parameter.default < parameter.min
                || parameter.default > parameter.max
            {
                return Err(Live2dError::invalid_spec(format!(
                    "parameter '{}' default {} is outside [{}, {}]",
                    parameter.id, parameter.default, parameter.min, parameter.max
                )));
            }
        }
        check_unique(
            &self
                .parameters
                .iter()
                .map(|parameter| parameter.id.clone())
                .collect::<Vec<_>>(),
            "parameter",
        )?;

        // Bindings before drawables: a drawable's keyform
        // count is the product of its bound parameters' key
        // counts, so the bindings decide what the drawables
        // must supply.
        {
            let mut pairs = std::collections::BTreeSet::new();
            for (index, binding) in self.bindings.iter().enumerate() {
                let what = format!("spec bindings[{index}]");
                if binding.parameter >= self.parameters.len() {
                    return Err(Live2dError::invalid_spec(format!(
                        "{what} parameter index {} is out of range",
                        binding.parameter
                    )));
                }
                if binding.drawable >= self.drawables.len() {
                    return Err(Live2dError::invalid_spec(format!(
                        "{what} drawable index {} is out of range",
                        binding.drawable
                    )));
                }
                if binding.keys.is_empty() {
                    return Err(Live2dError::invalid_spec(format!(
                        "{what} keys must not be empty"
                    )));
                }
                let range = &self.parameters[binding.parameter];
                if binding
                    .keys
                    .iter()
                    .any(|key| !key.is_finite() || *key < range.min || *key > range.max)
                    || binding.keys.windows(2).any(|pair| pair[0] >= pair[1])
                {
                    return Err(Live2dError::invalid_spec(format!(
                        "{what} keys must be strictly increasing inside the parameter's [{}, {}]",
                        range.min, range.max
                    )));
                }
                if !pairs.insert((binding.parameter, binding.drawable)) {
                    return Err(Live2dError::invalid_spec(format!(
                        "parameter {} is bound to drawable {} twice",
                        binding.parameter, binding.drawable
                    )));
                }
            }
        }

        if self.drawables.is_empty() {
            return Err(Live2dError::invalid_spec(
                "spec must name at least one drawable",
            ));
        }
        if self.drawables.len() > DRAWABLES_MAX {
            return Err(Live2dError::invalid_spec(format!(
                "spec names {} drawables, over the reader bound ({DRAWABLES_MAX})",
                self.drawables.len()
            )));
        }
        let mut keyform_total = 0_usize;
        let mut position_total = 0_usize;
        let mut uv_total = 0_usize;
        let mut index_total = 0_usize;
        let mut mask_total = 0_usize;
        for (index, drawable) in self.drawables.iter().enumerate() {
            let what = format!("spec drawables[{index}]");
            check_id(&drawable.id, "drawable")?;
            if drawable.uvs.len() < 2 || drawable.uvs.len() % 2 != 0 {
                return Err(Live2dError::invalid_spec(format!(
                    "{what} uvs must hold at least one (x, y) pair"
                )));
            }
            let vertex_count = drawable.uvs.len() / 2;
            if vertex_count > 32_767 {
                return Err(Live2dError::invalid_spec(format!(
                    "{what} holds {vertex_count} vertices; moc3 position indices are i16, \
                     so a drawable holds at most 32767 vertices"
                )));
            }
            if drawable.indices.is_empty() || drawable.indices.len() % 3 != 0 {
                return Err(Live2dError::invalid_spec(format!(
                    "{what} indices must be a non-empty triangle list (a multiple of 3)"
                )));
            }
            if drawable
                .indices
                .iter()
                .any(|vertex| *vertex < 0 || *vertex as usize >= vertex_count)
            {
                return Err(Live2dError::invalid_spec(format!(
                    "{what} indices name a vertex outside its own {vertex_count} vertices"
                )));
            }
            if drawable.part < -1
                || (drawable.part >= 0 && drawable.part as usize >= self.parts.len())
            {
                return Err(Live2dError::invalid_spec(format!(
                    "{what} part {} is out of range",
                    drawable.part
                )));
            }
            if drawable.texture < 0 || drawable.texture as usize >= self.textures.len().max(1) {
                return Err(Live2dError::invalid_spec(format!(
                    "{what} texture {} does not name a spec texture",
                    drawable.texture
                )));
            }
            for mask in &drawable.masks {
                if *mask < -1 || (*mask >= 0 && *mask as usize >= self.drawables.len()) {
                    return Err(Live2dError::invalid_spec(format!(
                        "drawable '{}' masks name a drawable outside the spec (or below -1)",
                        drawable.id
                    )));
                }
            }
            for (kf_index, keyform) in drawable.keyforms.iter().enumerate() {
                if keyform.positions.len() != drawable.uvs.len() {
                    return Err(Live2dError::invalid_spec(format!(
                        "{what} keyforms[{kf_index}] positions hold {} values; the drawable \
                         has {vertex_count} vertices ({} values)",
                        keyform.positions.len(),
                        drawable.uvs.len()
                    )));
                }
                if !keyform.positions.iter().all(|value| value.is_finite())
                    || !keyform.opacity.is_finite()
                    || !keyform.draw_order.is_finite()
                {
                    return Err(Live2dError::invalid_spec(format!(
                        "{what} keyforms[{kf_index}] carries a non-finite value"
                    )));
                }
            }
            let expected: usize = self
                .bindings
                .iter()
                .filter(|binding| binding.drawable == index)
                .map(|binding| binding.keys.len())
                .product::<usize>()
                .max(1);
            if drawable.keyforms.len() != expected {
                return Err(Live2dError::invalid_spec(format!(
                    "{what} supplies {} keyforms; its bindings require {expected} \
                     (the product of its bound parameters' key counts)",
                    drawable.keyforms.len()
                )));
            }
            keyform_total += drawable.keyforms.len();
            position_total += drawable
                .keyforms
                .iter()
                .map(|keyform| keyform.positions.len())
                .sum::<usize>();
            uv_total += drawable.uvs.len();
            index_total += drawable.indices.len();
            mask_total += drawable.masks.len();
        }
        check_unique(
            &self
                .drawables
                .iter()
                .map(|drawable| drawable.id.clone())
                .collect::<Vec<_>>(),
            "drawable",
        )?;
        if keyform_total > ART_MESH_KEYFORMS_MAX
            || position_total > KEYFORM_POSITIONS_MAX
            || uv_total > UV_VALUES_MAX
            || index_total > POSITION_INDICES_MAX
            || mask_total > DRAWABLE_MASKS_MAX
        {
            return Err(Live2dError::invalid_spec(
                "spec geometry exceeds a bound the recovered reader enforces",
            ));
        }

        for (index, group) in self.draw_order_groups.iter().enumerate() {
            let what = format!("spec draw_order_groups[{index}]");
            if group.min > group.max {
                return Err(Live2dError::invalid_spec(format!(
                    "{what} min {} exceeds max {}",
                    group.min, group.max
                )));
            }
            for (obj_index, object) in group.objects.iter().enumerate() {
                let bound = match object.kind.as_str() {
                    "drawable" => self.drawables.len(),
                    "part" => self.parts.len(),
                    other => {
                        return Err(Live2dError::invalid_spec(format!(
                            "{what} objects[{obj_index}] type '{other}' is not 'drawable' or 'part'"
                        )));
                    }
                };
                if object.index < 0 || object.index as usize >= bound {
                    return Err(Live2dError::invalid_spec(format!(
                        "{what} objects[{obj_index}] index {} is out of range",
                        object.index
                    )));
                }
            }
        }

        for (key, ids) in [
            ("eye_blink", &self.groups.eye_blink),
            ("lip_sync", &self.groups.lip_sync),
        ] {
            for id in ids {
                if !self.parameters.iter().any(|parameter| &parameter.id == id) {
                    return Err(Live2dError::invalid_spec(format!(
                        "spec groups {key} names '{id}', which is not a spec parameter"
                    )));
                }
            }
        }
        if let Some(physics) = &self.physics
            && !physics.is_object()
        {
            return Err(Live2dError::invalid_spec(
                "spec physics must be a physics3 JSON object",
            ));
        }
        for (what, companions) in [
            ("motions", &self.motions),
            ("expressions", &self.expressions),
        ] {
            for (index, companion) in companions.iter().enumerate() {
                check_file_name(&companion.file, &format!("spec {what}[{index}] file"))?;
                if !companion.document.is_object() {
                    return Err(Live2dError::invalid_spec(format!(
                        "spec {what}[{index}] document must be a JSON object"
                    )));
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------
    // Editing: named operations over the spec form. Each applies
    // to the in-memory spec; callers re-validate before emitting
    // (`apply_edits` does), so an edit that breaks an identity
    // (e.g. changing a key count without changing the keyform
    // count) is refused at the edit, not at some later load.
    // ------------------------------------------------------------

    /// Replace the keys of the (parameter, drawable) binding.
    /// Changing the key *count* changes the drawable's required
    /// keyform count; the edit is validated as a whole, so a
    /// count change without the matching keyforms is refused.
    pub fn set_binding_keys(
        &mut self,
        parameter: usize,
        drawable: usize,
        keys: Vec<f32>,
    ) -> Result<()> {
        let binding = self
            .bindings
            .iter_mut()
            .find(|binding| binding.parameter == parameter && binding.drawable == drawable)
            .ok_or_else(|| {
                Live2dError::invalid_spec(format!(
                    "no binding of parameter {parameter} to drawable {drawable} to edit"
                ))
            })?;
        binding.keys = keys;
        Ok(())
    }

    /// Replace one keyform's vertex positions.
    pub fn set_keyform_positions(
        &mut self,
        drawable: usize,
        keyform: usize,
        positions: Vec<f32>,
    ) -> Result<()> {
        let target = self
            .drawables
            .get_mut(drawable)
            .and_then(|drawable| drawable.keyforms.get_mut(keyform))
            .ok_or_else(|| {
                Live2dError::invalid_spec(format!(
                    "no keyform {keyform} on drawable {drawable} to edit"
                ))
            })?;
        target.positions = positions;
        Ok(())
    }

    /// Set one keyform's opacity and draw order.
    pub fn set_keyform_appearance(
        &mut self,
        drawable: usize,
        keyform: usize,
        opacity: f32,
        draw_order: f32,
    ) -> Result<()> {
        let target = self
            .drawables
            .get_mut(drawable)
            .and_then(|drawable| drawable.keyforms.get_mut(keyform))
            .ok_or_else(|| {
                Live2dError::invalid_spec(format!(
                    "no keyform {keyform} on drawable {drawable} to edit"
                ))
            })?;
        target.opacity = opacity;
        target.draw_order = draw_order;
        Ok(())
    }

    /// Set a parameter's default value.
    pub fn set_parameter_default(&mut self, parameter: usize, default: f32) -> Result<()> {
        let target = self.parameters.get_mut(parameter).ok_or_else(|| {
            Live2dError::invalid_spec(format!("no parameter {parameter} to edit"))
        })?;
        target.default = default;
        Ok(())
    }

    /// Apply a JSON list of edit operations, then validate.
    /// Operation objects (closed set):
    /// `{op: "set_binding_keys", parameter, drawable, keys}`,
    /// `{op: "set_keyform_positions", drawable, keyform, positions}`,
    /// `{op: "set_keyform_appearance", drawable, keyform, opacity, draw_order}`,
    /// `{op: "set_parameter_default", parameter, default}`.
    /// An unknown op is refused by name.
    pub fn apply_edits(&mut self, edits: &Value) -> Result<()> {
        let list = edits
            .as_array()
            .ok_or_else(|| Live2dError::invalid_spec("edits must be a JSON array of operations"))?;
        for (index, edit) in list.iter().enumerate() {
            let what = format!("edits[{index}]");
            let obj = edit
                .as_object()
                .ok_or_else(|| Live2dError::invalid_spec(format!("{what} must be an object")))?;
            let op = obj
                .get("op")
                .and_then(Value::as_str)
                .ok_or_else(|| Live2dError::invalid_spec(format!("{what} is missing 'op'")))?;
            let usize_field = |key: &str| -> Result<usize> {
                obj.get(key)
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| {
                        Live2dError::invalid_spec(format!("{what} '{key}' must be an index"))
                    })
            };
            let f32_field = |key: &str| -> Result<f32> {
                obj.get(key)
                    .and_then(Value::as_f64)
                    .map(|value| value as f32)
                    .ok_or_else(|| {
                        Live2dError::invalid_spec(format!("{what} '{key}' must be a number"))
                    })
            };
            let f32_array = |key: &str| -> Result<Vec<f32>> {
                let array = obj.get(key).and_then(Value::as_array).ok_or_else(|| {
                    Live2dError::invalid_spec(format!("{what} '{key}' must be an array"))
                })?;
                array
                    .iter()
                    .map(|value| {
                        value.as_f64().map(|number| number as f32).ok_or_else(|| {
                            Live2dError::invalid_spec(format!(
                                "{what} '{key}' must hold only numbers"
                            ))
                        })
                    })
                    .collect()
            };
            match op {
                "set_binding_keys" => self.set_binding_keys(
                    usize_field("parameter")?,
                    usize_field("drawable")?,
                    f32_array("keys")?,
                )?,
                "set_keyform_positions" => self.set_keyform_positions(
                    usize_field("drawable")?,
                    usize_field("keyform")?,
                    f32_array("positions")?,
                )?,
                "set_keyform_appearance" => self.set_keyform_appearance(
                    usize_field("drawable")?,
                    usize_field("keyform")?,
                    f32_field("opacity")?,
                    f32_field("draw_order")?,
                )?,
                "set_parameter_default" => {
                    self.set_parameter_default(usize_field("parameter")?, f32_field("default")?)?
                }
                other => {
                    return Err(Live2dError::invalid_spec(format!(
                        "{what} op '{other}' is not a known edit operation"
                    )));
                }
            }
        }
        self.validate()
    }
}
