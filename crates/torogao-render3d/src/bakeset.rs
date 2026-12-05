//! The C-3 character bake-set spec and the vertex-colour
//! control convention for the toon route (TOOLING-MAP T6;
//! derivation: the Pure Onyx study's ADAPTATION verdict
//! V5). The finding that transfers: a commercial title's
//! character look is a commodity toon shader fed by a
//! disciplined per-character texture set, plus vertex
//! colour used as a control channel. What lands here is
//! the texture-set discipline and the control convention
//! as estate data and estate semantics — the shader stays
//! the estate's own G1 toon model; no commercial shader,
//! texture, or datum crosses (Bloch law: mechanism only).
//!
//! ## The nine slots
//!
//! A character bake-set is nine shading slots; two of
//! them pair a texture with its mask, so the set carries
//! eleven named texture inputs:
//!
//! | slot | inputs | absent means |
//! |---|---|---|
//! | diffuse | `diffuse` | white (no authored albedo) |
//! | normal | `normal` | flat (128,128,255) |
//! | shadow-tint | `shadow_tint` | white (no tint shift) |
//! | shadow-colour | `shadow_color` | white |
//! | pattern | `pattern` | white (no print) |
//! | gloss | `gloss` + `gloss_mask` | black / mask open |
//! | self-lit mask | `self_lit_mask` | black (nothing self-lit) |
//! | fake-reflection | `fake_reflection` + `fake_reflection_mask` | black / mask open |
//! | outline-width | `outline_width` | white (full width) |
//!
//! Every input is optional-with-default: a partial set
//! degrades gracefully, and the degradation is measurable
//! — [`CharacterBakeSet::missing`] names what is absent
//! and [`ResolvedBakeSet::substituted`] names what the
//! render actually used in its place. Default rule:
//! multiplicative inputs default white (neutral), effect
//! inputs default black (absent), and a mask paired with
//! a texture defaults white (fully open — the mask gates
//! its texture, it is not itself an effect). The one
//! unpaired mask, `self_lit_mask`, defaults black: it IS
//! the effect gate.
//!
//! All present inputs of one set share one dimension pair
//! (the source discipline authors uniform bake sets);
//! a mismatch is a typed error naming the slot, here and
//! in the conformance report.
//!
//! Bake-set textures sample in TEXCOORD_0 (the authoring
//! space Family B already uses for part atlases).
//!
//! ## The vertex-colour control convention
//!
//! Per-vertex control rides the dedicated `_CONTROL`
//! vertex attribute (VEC4, or VEC3 when the format
//! carries no alpha) — never a paint set: COLOR_0 and
//! COLOR_1 already have owners (paint; COLOR_0's alpha
//! is Amendment A4's coarse outline width), and a control
//! channel that shares storage with paint cannot be
//! checked independently of it. The channel assignment
//! is fixed by this spec:
//!
//! - **R — outline width scale.** Multiplies the outline
//!   width (scene setting x A4 COLOR_0 alpha x the
//!   `outline_width` texel x R). Neutral 1.0.
//! - **G — self-shadow threshold.** Pivots the toon
//!   ramp's contrast around its midpoint (see
//!   `bake_shadow_pivot` in `shaders/bakeset.glsl`):
//!   G above the neutral 0.5 steepens the terminator
//!   (shadow claims more of the surface), below softens
//!   it. Identity at 0.5.
//! - **B — smooth-normal blend.** 0 shades with the
//!   geometric normal, 1 with the smoothed outline
//!   normal (the A4 second normal set). Neutral 0.0.
//! - **A — self-lit scale.** Multiplies the self-lit
//!   mask's contribution. Neutral 1.0. Absent when the
//!   attribute is VEC3; the decode then yields 1.0.
//!
//! [`NEUTRAL_CONTROL`] is the row a vertex with no
//! authored control behaves as, and the value the loader
//! packs for meshes without `_CONTROL`.
//!
//! ## Conformance
//!
//! [`check_character_set`] validates one character
//! material set against this spec and returns a
//! [`BakeSetReport`]: missing slots by name (degradation,
//! not failure), the substitutions a render would make,
//! and every conformance problem by name — a channel
//! assignment that differs from the canonical table, a
//! control channel declared on a paint set, control data
//! absent while an assignment claims it, a control value
//! outside 0..=1, a slot dimension mismatch. The check
//! runs standalone (`render3d-bakeset-check`) and in the
//! crate's test flow, over the estate-authored fixture
//! this module builds ([`fixture_character_set`]).

use crate::error::RenderError;
use crate::toon::ToonImage;

/// One named texture input of the bake-set. The
/// declaration order is the shader binding order
/// (bindings 27..=37 in `character.frag`); do not
/// reorder without updating `shaders/bakeset.glsl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BakeSlot {
    Diffuse,
    Normal,
    ShadowTint,
    ShadowColor,
    Pattern,
    Gloss,
    GlossMask,
    SelfLitMask,
    FakeReflection,
    FakeReflectionMask,
    OutlineWidth,
}

impl BakeSlot {
    /// All eleven inputs, in binding order.
    pub const ALL: [BakeSlot; 11] = [
        BakeSlot::Diffuse,
        BakeSlot::Normal,
        BakeSlot::ShadowTint,
        BakeSlot::ShadowColor,
        BakeSlot::Pattern,
        BakeSlot::Gloss,
        BakeSlot::GlossMask,
        BakeSlot::SelfLitMask,
        BakeSlot::FakeReflection,
        BakeSlot::FakeReflectionMask,
        BakeSlot::OutlineWidth,
    ];

    /// The estate name of the input (the field name in
    /// [`CharacterBakeSet`], the name reports use).
    pub fn name(self) -> &'static str {
        match self {
            BakeSlot::Diffuse => "diffuse",
            BakeSlot::Normal => "normal",
            BakeSlot::ShadowTint => "shadow_tint",
            BakeSlot::ShadowColor => "shadow_color",
            BakeSlot::Pattern => "pattern",
            BakeSlot::Gloss => "gloss",
            BakeSlot::GlossMask => "gloss_mask",
            BakeSlot::SelfLitMask => "self_lit_mask",
            BakeSlot::FakeReflection => "fake_reflection",
            BakeSlot::FakeReflectionMask => "fake_reflection_mask",
            BakeSlot::OutlineWidth => "outline_width",
        }
    }

    /// The 1x1 pixel a render substitutes for an absent
    /// input (the spec table above, as data).
    pub fn default_pixel(self) -> [u8; 4] {
        match self {
            // Multiplicative inputs: white is neutral.
            BakeSlot::Diffuse
            | BakeSlot::ShadowTint
            | BakeSlot::ShadowColor
            | BakeSlot::Pattern
            | BakeSlot::OutlineWidth => [255, 255, 255, 255],
            // Flat tangent-space normal.
            BakeSlot::Normal => [128, 128, 255, 255],
            // Effect inputs: black is absent.
            BakeSlot::Gloss | BakeSlot::FakeReflection => [0, 0, 0, 255],
            // Paired masks: white is fully open.
            BakeSlot::GlossMask | BakeSlot::FakeReflectionMask => [255, 255, 255, 255],
            // The unpaired mask is its own effect gate.
            BakeSlot::SelfLitMask => [0, 0, 0, 255],
        }
    }

    /// The texture this mask gates, when this input is a
    /// paired mask.
    pub fn gates(self) -> Option<BakeSlot> {
        match self {
            BakeSlot::GlossMask => Some(BakeSlot::Gloss),
            BakeSlot::FakeReflectionMask => Some(BakeSlot::FakeReflection),
            _ => None,
        }
    }
}

/// One character's bake-set: the eleven named inputs,
/// each optional-with-default. Construct with
/// `CharacterBakeSet { diffuse: Some(..), ..Default::default() }`.
#[derive(Debug, Clone, Default)]
pub struct CharacterBakeSet {
    pub diffuse: Option<ToonImage>,
    pub normal: Option<ToonImage>,
    pub shadow_tint: Option<ToonImage>,
    pub shadow_color: Option<ToonImage>,
    pub pattern: Option<ToonImage>,
    pub gloss: Option<ToonImage>,
    pub gloss_mask: Option<ToonImage>,
    pub self_lit_mask: Option<ToonImage>,
    pub fake_reflection: Option<ToonImage>,
    pub fake_reflection_mask: Option<ToonImage>,
    pub outline_width: Option<ToonImage>,
}

impl CharacterBakeSet {
    /// The input for one slot.
    pub fn get(&self, slot: BakeSlot) -> Option<&ToonImage> {
        match slot {
            BakeSlot::Diffuse => self.diffuse.as_ref(),
            BakeSlot::Normal => self.normal.as_ref(),
            BakeSlot::ShadowTint => self.shadow_tint.as_ref(),
            BakeSlot::ShadowColor => self.shadow_color.as_ref(),
            BakeSlot::Pattern => self.pattern.as_ref(),
            BakeSlot::Gloss => self.gloss.as_ref(),
            BakeSlot::GlossMask => self.gloss_mask.as_ref(),
            BakeSlot::SelfLitMask => self.self_lit_mask.as_ref(),
            BakeSlot::FakeReflection => self.fake_reflection.as_ref(),
            BakeSlot::FakeReflectionMask => self.fake_reflection_mask.as_ref(),
            BakeSlot::OutlineWidth => self.outline_width.as_ref(),
        }
    }

    /// Slots carrying an authored texture, in binding
    /// order.
    pub fn present(&self) -> Vec<BakeSlot> {
        BakeSlot::ALL
            .into_iter()
            .filter(|&s| self.get(s).is_some())
            .collect()
    }

    /// Slots with no authored texture, in binding order:
    /// the degradation a render of this set carries,
    /// named.
    pub fn missing(&self) -> Vec<BakeSlot> {
        BakeSlot::ALL
            .into_iter()
            .filter(|&s| self.get(s).is_none())
            .collect()
    }

    /// The shared dimension pair of the present inputs,
    /// when any input is present. The first present input
    /// (binding order) sets it.
    pub fn dimensions(&self) -> Option<(u32, u32)> {
        BakeSlot::ALL
            .into_iter()
            .find_map(|s| self.get(s).map(|img| (img.width, img.height)))
    }

    /// Slots whose dimensions differ from the set's
    /// shared pair, as (slot, found) pairs.
    fn dimension_outliers(&self) -> Vec<(BakeSlot, (u32, u32))> {
        let Some(want) = self.dimensions() else {
            return Vec::new();
        };
        BakeSlot::ALL
            .into_iter()
            .filter_map(|s| {
                self.get(s).and_then(|img| {
                    let found = (img.width, img.height);
                    (found != want).then_some((s, found))
                })
            })
            .collect()
    }

    /// Spec validity beyond per-image validity (which
    /// `ToonImage::new` already checks): one shared
    /// dimension pair across the present inputs.
    pub fn validate(&self) -> Result<(), RenderError> {
        if let Some((slot, found)) = self.dimension_outliers().into_iter().next() {
            let want = self.dimensions().unwrap_or((0, 0));
            return Err(RenderError::Document(format!(
                "bake-set slot {} is {}x{}, set dimensions are {}x{}",
                slot.name(),
                found.0,
                found.1,
                want.0,
                want.1
            )));
        }
        Ok(())
    }

    /// Resolve to the eleven textures a render binds:
    /// the authored texture where present, the slot's
    /// 1x1 default where absent. `substituted` names
    /// every default the render used, so the degradation
    /// of a partial set is a number, not an impression.
    pub fn resolved(&self) -> ResolvedBakeSet {
        let mut images = Vec::with_capacity(BakeSlot::ALL.len());
        let mut substituted = Vec::new();
        for slot in BakeSlot::ALL {
            match self.get(slot) {
                Some(img) => images.push(img.clone()),
                None => {
                    substituted.push(slot);
                    images.push(
                        ToonImage::solid(1, 1, slot.default_pixel())
                            .expect("1x1 bake-set default is well-formed"),
                    );
                }
            }
        }
        ResolvedBakeSet {
            images: images.try_into().expect("eleven slots, eleven images"),
            substituted,
        }
    }
}

/// A bake-set with every input bound: authored textures
/// plus the named defaults for the absent ones. This is
/// what the backend uploads.
#[derive(Debug, Clone)]
pub struct ResolvedBakeSet {
    images: [ToonImage; 11],
    /// Slots the render substituted a default for, in
    /// binding order. Empty for a complete set.
    pub substituted: Vec<BakeSlot>,
}

impl ResolvedBakeSet {
    /// The texture bound for one slot.
    pub fn image(&self, slot: BakeSlot) -> &ToonImage {
        &self.images[BakeSlot::ALL.iter().position(|&s| s == slot).unwrap_or(0)]
    }

    /// All eleven textures, in binding order.
    pub fn images(&self) -> &[ToonImage; 11] {
        &self.images
    }
}

/// The function one control channel carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlChannel {
    OutlineWidth,
    SelfShadowThreshold,
    SmoothNormalBlend,
    SelfLitScale,
}

impl ControlChannel {
    /// The estate name reports use.
    pub fn name(self) -> &'static str {
        match self {
            ControlChannel::OutlineWidth => "outline_width",
            ControlChannel::SelfShadowThreshold => "self_shadow_threshold",
            ControlChannel::SmoothNormalBlend => "smooth_normal_blend",
            ControlChannel::SelfLitScale => "self_lit_scale",
        }
    }
}

/// The canonical channel assignment: R, G, B, A in row
/// order. A set whose declared assignment differs is
/// misassigned, and the conformance check flags it by
/// channel letter.
pub const CONTROL_CHANNELS: [ControlChannel; 4] = [
    ControlChannel::OutlineWidth,
    ControlChannel::SelfShadowThreshold,
    ControlChannel::SmoothNormalBlend,
    ControlChannel::SelfLitScale,
];

/// Channel letters, in row order (report vocabulary).
pub const CONTROL_CHANNEL_LETTERS: [&str; 4] = ["R", "G", "B", "A"];

/// The control row a vertex with no authored control
/// behaves as: full outline scale, midpoint shadow
/// threshold (the pivot identity), geometric normals,
/// full self-lit scale.
pub const NEUTRAL_CONTROL: [f32; 4] = [1.0, 0.5, 0.0, 1.0];

/// R: the outline width scale.
pub fn control_outline_scale(row: [f32; 4]) -> f32 {
    row[0]
}

/// G: the self-shadow threshold.
pub fn control_shadow_threshold(row: [f32; 4]) -> f32 {
    row[1]
}

/// B: the smooth-normal blend.
pub fn control_smooth_normal_blend(row: [f32; 4]) -> f32 {
    row[2]
}

/// A: the self-lit scale (1.0 when the attribute carried
/// no alpha).
pub fn control_self_lit_scale(row: [f32; 4]) -> f32 {
    row[3]
}

/// A glTF colour set, named for the paint-collision
/// check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColourSet {
    Color0,
    Color1,
}

impl ColourSet {
    /// The glTF name reports use.
    pub fn name(self) -> &'static str {
        match self {
            ColourSet::Color0 => "COLOR_0",
            ColourSet::Color1 => "COLOR_1",
        }
    }
}

/// Where a character set declares its control channel
/// rides. The canonical source is the dedicated
/// `_CONTROL` attribute; a colour-set source is
/// expressible precisely so the check can flag it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlSource {
    DedicatedAttribute,
    ColourSet(ColourSet),
}

/// A character set's declared control convention: where
/// the control rows ride and what each channel means.
/// Conformance is equality with
/// [`CANONICAL_CONTROL_ASSIGNMENT`], field by field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlAssignment {
    pub source: ControlSource,
    pub channels: [ControlChannel; 4],
}

/// The assignment this spec fixes.
pub const CANONICAL_CONTROL_ASSIGNMENT: ControlAssignment = ControlAssignment {
    source: ControlSource::DedicatedAttribute,
    channels: CONTROL_CHANNELS,
};

/// One conformance problem, named. A report's problems
/// are the failure list; missing slots are reported
/// separately and are not problems.
#[derive(Debug, Clone, PartialEq)]
pub enum ConformanceProblem {
    /// A declared channel differs from the canonical
    /// assignment for its letter.
    ChannelMisassigned {
        channel: &'static str,
        expected: ControlChannel,
        found: ControlChannel,
    },
    /// Control declared on the very set that carries the
    /// material's paint: the two cannot be checked
    /// independently, so the set cannot conform.
    ControlCarriedByPaintSet { paint: ColourSet },
    /// Control declared on a colour set other than the
    /// dedicated attribute (and not the paint set): the
    /// convention has one home.
    ControlSourceNotDedicated { source: ColourSet },
    /// An assignment is declared but no control rows
    /// were supplied to check.
    ControlDataMissing,
    /// A control value outside 0..=1 (or non-finite).
    ControlValueOutOfRange {
        vertex: usize,
        channel: &'static str,
        value: f32,
    },
    /// More out-of-range values exist than the report
    /// lists individually (the per-vertex list is capped;
    /// this carries the true count).
    ControlValueOverflow { total: usize },
    /// A present slot whose dimensions differ from the
    /// set's shared pair.
    DimensionMismatch {
        slot: BakeSlot,
        expected: (u32, u32),
        found: (u32, u32),
    },
}

/// The outcome of [`check_character_set`]: the named
/// degradation (missing + substituted) and the named
/// problems. `conforming` is problems-only: a partial
/// set conforms and degrades measurably.
#[derive(Debug, Clone, PartialEq)]
pub struct BakeSetReport {
    pub missing: Vec<BakeSlot>,
    pub substituted: Vec<BakeSlot>,
    pub problems: Vec<ConformanceProblem>,
}

impl BakeSetReport {
    /// True when no conformance problem was found.
    pub fn conforming(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Cap on individually listed out-of-range control
/// values; beyond it the report carries the count
/// ([`ConformanceProblem::ControlValueOverflow`]) so a
/// pathological mesh cannot make the report unbounded.
const MAX_LISTED_VALUE_PROBLEMS: usize = 32;

/// Validate one character material set against the C-3
/// spec.
///
/// - `bake_set`: the character's eleven inputs.
/// - `assignment`: the set's declared control
///   convention.
/// - `paint_set`: the colour set the character's
///   materials use as paint (the collision reference).
/// - `control_rows`: the control rows to validate, when
///   the set carries them; `control_has_alpha` says
///   whether the source format carried an alpha channel
///   (VEC3 rows skip the A range check — their A is the
///   decode fill, not authored data).
pub fn check_character_set(
    bake_set: &CharacterBakeSet,
    assignment: &ControlAssignment,
    paint_set: ColourSet,
    control_rows: Option<&[[f32; 4]]>,
    control_has_alpha: bool,
) -> BakeSetReport {
    let mut problems = Vec::new();

    // Dimension discipline across the present slots.
    if let Some(want) = bake_set.dimensions() {
        for (slot, found) in bake_set.dimension_outliers() {
            problems.push(ConformanceProblem::DimensionMismatch {
                slot,
                expected: want,
                found,
            });
        }
    }

    // The channel assignment, letter by letter.
    for (i, (&expected, &found)) in CONTROL_CHANNELS
        .iter()
        .zip(assignment.channels.iter())
        .enumerate()
    {
        if expected != found {
            problems.push(ConformanceProblem::ChannelMisassigned {
                channel: CONTROL_CHANNEL_LETTERS[i],
                expected,
                found,
            });
        }
    }

    // The control channel's home: the dedicated
    // attribute, never a paint set, never the other
    // colour set either.
    match assignment.source {
        ControlSource::DedicatedAttribute => {}
        ControlSource::ColourSet(set) if set == paint_set => {
            problems.push(ConformanceProblem::ControlCarriedByPaintSet { paint: set });
        }
        ControlSource::ColourSet(set) => {
            problems.push(ConformanceProblem::ControlSourceNotDedicated { source: set });
        }
    }

    // The control data itself.
    match control_rows {
        None => problems.push(ConformanceProblem::ControlDataMissing),
        Some(rows) => {
            let mut out_of_range = 0_usize;
            for (vertex, row) in rows.iter().enumerate() {
                let channels = if control_has_alpha { 4 } else { 3 };
                for (c, &value) in row.iter().enumerate().take(channels) {
                    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                        out_of_range += 1;
                        if out_of_range <= MAX_LISTED_VALUE_PROBLEMS {
                            problems.push(ConformanceProblem::ControlValueOutOfRange {
                                vertex,
                                channel: CONTROL_CHANNEL_LETTERS[c],
                                value,
                            });
                        }
                    }
                }
            }
            if out_of_range > MAX_LISTED_VALUE_PROBLEMS {
                problems.push(ConformanceProblem::ControlValueOverflow {
                    total: out_of_range,
                });
            }
        }
    }

    let resolved = bake_set.resolved();
    BakeSetReport {
        missing: bake_set.missing(),
        substituted: resolved.substituted,
        problems,
    }
}

/// The estate-authored fixture character material set:
/// eleven small synthetic textures (4x4, one distinct
/// pattern per slot, authored here — no game texture,
/// datum, or worked example), the canonical control
/// assignment, and four control rows spanning the
/// channels' ranges. The conformance check's subject of
/// record, in the test flow and in the standalone
/// `render3d-bakeset-check` runner alike.
pub fn fixture_character_set() -> (CharacterBakeSet, ControlAssignment, Vec<[f32; 4]>) {
    let tex = |seed: u8| {
        let mut rgba = Vec::with_capacity(4 * 4 * 4);
        for i in 0..16_u8 {
            rgba.extend_from_slice(&[
                seed.wrapping_add(i * 7),
                seed.wrapping_add(255 - i * 5),
                seed.wrapping_add(i * 11),
                255,
            ]);
        }
        ToonImage::new(4, 4, rgba).expect("fixture texture is well-formed")
    };
    let set = CharacterBakeSet {
        diffuse: Some(tex(10)),
        normal: Some(tex(20)),
        shadow_tint: Some(tex(30)),
        shadow_color: Some(tex(40)),
        pattern: Some(tex(50)),
        gloss: Some(tex(60)),
        gloss_mask: Some(tex(70)),
        self_lit_mask: Some(tex(80)),
        fake_reflection: Some(tex(90)),
        fake_reflection_mask: Some(tex(100)),
        outline_width: Some(tex(110)),
    };
    let rows = vec![
        [1.0, 0.5, 0.0, 1.0],
        [0.5, 0.25, 0.5, 0.75],
        [0.25, 0.75, 1.0, 0.5],
        [0.0, 1.0, 0.25, 0.0],
    ];
    (set, CANONICAL_CONTROL_ASSIGNMENT, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_fixture() -> BakeSetReport {
        let (set, assignment, rows) = fixture_character_set();
        check_character_set(&set, &assignment, ColourSet::Color1, Some(&rows), true)
    }

    // -- validation half --------------------------------

    #[test]
    fn fixture_set_conforms_complete() {
        let report = check_fixture();
        assert!(report.conforming(), "problems: {:?}", report.problems);
        assert!(report.missing.is_empty(), "missing: {:?}", report.missing);
        assert!(report.substituted.is_empty());
        let (set, _, _) = fixture_character_set();
        assert!(set.validate().is_ok());
        assert_eq!(set.present().len(), 11);
        assert_eq!(set.dimensions(), Some((4, 4)));
    }

    #[test]
    fn dropped_slot_is_named_and_the_set_still_conforms() {
        // The planted control: remove one slot; the
        // check must name it in both the missing list
        // and the substitution list, and the set still
        // conforms (optional-with-default is the spec).
        let (mut set, assignment, rows) = fixture_character_set();
        set.gloss_mask = None;
        let report = check_character_set(&set, &assignment, ColourSet::Color1, Some(&rows), true);
        assert_eq!(report.missing, vec![BakeSlot::GlossMask]);
        assert_eq!(report.substituted, vec![BakeSlot::GlossMask]);
        assert!(report.conforming(), "problems: {:?}", report.problems);
        // The substituted default is the open mask.
        let resolved = set.resolved();
        assert_eq!(
            resolved.image(BakeSlot::GlossMask).rgba,
            vec![255, 255, 255, 255]
        );
    }

    #[test]
    fn empty_set_reports_every_slot_missing() {
        let set = CharacterBakeSet::default();
        let report = check_character_set(
            &set,
            &CANONICAL_CONTROL_ASSIGNMENT,
            ColourSet::Color0,
            Some(&[NEUTRAL_CONTROL]),
            true,
        );
        assert_eq!(report.missing, BakeSlot::ALL.to_vec());
        assert_eq!(report.substituted, BakeSlot::ALL.to_vec());
        assert!(report.conforming());
    }

    #[test]
    fn slot_defaults_match_the_spec_table() {
        assert_eq!(BakeSlot::Diffuse.default_pixel(), [255, 255, 255, 255]);
        assert_eq!(BakeSlot::Normal.default_pixel(), [128, 128, 255, 255]);
        assert_eq!(BakeSlot::Gloss.default_pixel(), [0, 0, 0, 255]);
        assert_eq!(BakeSlot::GlossMask.default_pixel(), [255, 255, 255, 255]);
        assert_eq!(BakeSlot::SelfLitMask.default_pixel(), [0, 0, 0, 255]);
        assert_eq!(BakeSlot::FakeReflection.default_pixel(), [0, 0, 0, 255]);
        assert_eq!(
            BakeSlot::FakeReflectionMask.default_pixel(),
            [255, 255, 255, 255]
        );
        assert_eq!(BakeSlot::OutlineWidth.default_pixel(), [255, 255, 255, 255]);
        assert_eq!(BakeSlot::GlossMask.gates(), Some(BakeSlot::Gloss));
        assert_eq!(
            BakeSlot::FakeReflectionMask.gates(),
            Some(BakeSlot::FakeReflection)
        );
        assert_eq!(BakeSlot::Diffuse.gates(), None);
    }

    #[test]
    fn control_decode_reads_the_canonical_channels() {
        let row = [0.25, 0.75, 1.0, 0.5];
        assert_eq!(control_outline_scale(row), 0.25);
        assert_eq!(control_shadow_threshold(row), 0.75);
        assert_eq!(control_smooth_normal_blend(row), 1.0);
        assert_eq!(control_self_lit_scale(row), 0.5);
        assert_eq!(NEUTRAL_CONTROL, [1.0, 0.5, 0.0, 1.0]);
    }

    #[test]
    fn vec3_control_rows_skip_the_alpha_check() {
        // A VEC3-carried row's alpha is the decode fill,
        // not authored data: an out-of-range fill must
        // not be flagged when the format carries no
        // alpha, and must be flagged when it does.
        let (set, assignment, _) = fixture_character_set();
        let rows = vec![[0.5, 0.5, 0.5, 7.0]];
        let report = check_character_set(&set, &assignment, ColourSet::Color0, Some(&rows), false);
        assert!(report.conforming(), "problems: {:?}", report.problems);
        let report = check_character_set(&set, &assignment, ColourSet::Color0, Some(&rows), true);
        assert!(!report.conforming());
    }

    // -- adversarial half -------------------------------

    #[test]
    fn swapped_channels_are_flagged_by_letter() {
        // The planted misassignment: R and G trade
        // functions. Both letters must be named.
        let (set, mut assignment, rows) = fixture_character_set();
        assignment.channels.swap(0, 1);
        let report = check_character_set(&set, &assignment, ColourSet::Color1, Some(&rows), true);
        assert!(!report.conforming());
        let letters: Vec<&str> = report
            .problems
            .iter()
            .filter_map(|p| match p {
                ConformanceProblem::ChannelMisassigned { channel, .. } => Some(*channel),
                _ => None,
            })
            .collect();
        assert_eq!(letters, vec!["R", "G"], "problems: {:?}", report.problems);
    }

    #[test]
    fn control_on_the_paint_set_is_flagged() {
        let (set, mut assignment, rows) = fixture_character_set();
        assignment.source = ControlSource::ColourSet(ColourSet::Color1);
        let report = check_character_set(&set, &assignment, ColourSet::Color1, Some(&rows), true);
        assert!(
            report
                .problems
                .contains(&ConformanceProblem::ControlCarriedByPaintSet {
                    paint: ColourSet::Color1
                }),
            "problems: {:?}",
            report.problems
        );
        // The same declaration against the other paint
        // set is still non-canonical, differently named.
        let report = check_character_set(&set, &assignment, ColourSet::Color0, Some(&rows), true);
        assert!(
            report
                .problems
                .contains(&ConformanceProblem::ControlSourceNotDedicated {
                    source: ColourSet::Color1
                }),
            "problems: {:?}",
            report.problems
        );
    }

    #[test]
    fn missing_control_data_is_flagged() {
        let (set, assignment, _) = fixture_character_set();
        let report = check_character_set(&set, &assignment, ColourSet::Color0, None, true);
        assert!(
            report
                .problems
                .contains(&ConformanceProblem::ControlDataMissing)
        );
        assert!(!report.conforming());
    }

    #[test]
    fn out_of_range_control_values_are_flagged_with_vertex_and_channel() {
        let (set, assignment, mut rows) = fixture_character_set();
        rows[2][1] = 1.5;
        rows[3][0] = f32::NAN;
        let report = check_character_set(&set, &assignment, ColourSet::Color0, Some(&rows), true);
        assert!(
            report.problems.iter().any(|p| matches!(
                p,
                ConformanceProblem::ControlValueOutOfRange {
                    vertex: 2,
                    channel: "G",
                    value
                } if *value == 1.5
            )),
            "problems: {:?}",
            report.problems
        );
        assert!(
            report.problems.iter().any(|p| matches!(
                p,
                ConformanceProblem::ControlValueOutOfRange {
                    vertex: 3,
                    channel: "R",
                    value
                } if value.is_nan()
            )),
            "problems: {:?}",
            report.problems
        );
    }

    #[test]
    fn dimension_mismatch_is_named_in_error_and_report() {
        let (mut set, assignment, rows) = fixture_character_set();
        set.pattern = Some(ToonImage::solid(8, 8, [1, 2, 3, 4]).unwrap());
        let err = set
            .validate()
            .expect_err("mismatched set must not validate");
        assert!(
            format!("{err}").contains("pattern"),
            "error names the slot: {err}"
        );
        let report = check_character_set(&set, &assignment, ColourSet::Color0, Some(&rows), true);
        assert!(
            report
                .problems
                .contains(&ConformanceProblem::DimensionMismatch {
                    slot: BakeSlot::Pattern,
                    expected: (4, 4),
                    found: (8, 8),
                }),
            "problems: {:?}",
            report.problems
        );
        assert!(!report.conforming());
    }
}
