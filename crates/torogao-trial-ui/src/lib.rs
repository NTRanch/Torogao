//! torogao-trial-ui: the freeform trial surface for
//! torogao's native models (BRIEF 2026-11-29) — the
//! Cubism-Viewer step the authoring loop was missing: load a
//! model, scrub its parameters by hand, play its motions,
//! poke at it.
//!
//! Two modes over one generated slider list:
//! - Mode A (puppet): an INP model via `torogao-rig` —
//!   census = the model's own params, one slider per param
//!   component, CPU rasterizer frames.
//! - VAT playback (headless modes of the binary): a
//!   skeletal TRS cache texture plus its bake manifest
//!   (see [`vat`]) — texture in, sampled pose out;
//!   skinning is deferred to the consumer, so this leg
//!   carries no model and renders nothing.
//! - Mode B (rig): a GLB plus a `torogao-motion-clip/2`
//!   clip (read by this crate's own small /2 reader — see
//!   [`clip2`] for why) and an optional
//!   `torogao-facecurves/1` document, rendered as stills
//!   through `torogao-render3d`'s Vulkan backend at the
//!   clip's own authored rate.
//!
//! PREVIEW-ONLY INVARIANT: this crate has no save/export/
//! write path for models, clips, or curves. Its only file
//! writes are its own shot/scratch outputs under a
//! caller-supplied out/scratch directory (see [`shot`]);
//! the invariant is test-asserted by scanning the crate's
//! sources for write call sites.
//!
//! Bloch: origin_lane NTRanch, content_label sfw — tooling
//! and mechanism; the Lana assets are test data inside the
//! NTRanch tree and never leave primo / the NTRanch repo.

// No crate-level `forbid(unsafe_code)`: the Slint-generated
// module carries its own `allow(unsafe_code)` items, which a
// crate-level forbid would reject (the creator-ui precedent
// likewise carries none). Every hand-written module below
// forbids unsafe at module scope instead.
pub mod census;
pub mod clip2;
pub mod face;
pub mod puppet;
pub mod rig;
pub mod shot;
pub mod vat;

slint::include_modules!();

/// One generated slider row: everything the surface needs,
/// traced from a census entry — never hardcoded.
#[derive(Debug, Clone, PartialEq)]
pub struct SliderSpec {
    /// Stable slider id (`param:<name>`, `morph:<name>`,
    /// `joint:<name>|<property>|<component>`, `face:<name>`,
    /// or a puppet `<name>.x` / `<name>.y`).
    pub id: String,
    /// Display label.
    pub label: String,
    /// Group heading the row belongs to.
    pub group: String,
    /// Range minimum (the channel's own, per the census).
    pub min: f64,
    /// Range maximum.
    pub max: f64,
    /// Current value (evaluated, or the override).
    pub value: f64,
    /// True while a slider override holds this channel.
    pub overridden: bool,
}

/// The crate's typed error: expected failures are values,
/// never panics.
#[derive(Debug)]
pub enum TrialError {
    /// A document (clip, facecurves, census input) is invalid.
    Document(String),
    /// The puppet importer/evaluator refused.
    Rig(String),
    /// The 3D loader/backend refused or failed.
    Render(String),
    /// Filesystem failure on a read, or on a shot/scratch write.
    Io(String),
}

impl std::fmt::Display for TrialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrialError::Document(d) => write!(f, "document: {d}"),
            TrialError::Rig(d) => write!(f, "puppet: {d}"),
            TrialError::Render(d) => write!(f, "render: {d}"),
            TrialError::Io(d) => write!(f, "io: {d}"),
        }
    }
}

impl std::error::Error for TrialError {}

/// One loaded subject under trial, either mode.
pub enum Session {
    /// Mode A. Boxed: sessions are heavy state, held
    /// one at a time behind this enum.
    Puppet(Box<puppet::PuppetSession>),
    /// Mode B. Boxed: the rig session carries the whole
    /// GLB; the puppet session is small.
    Rig(Box<rig::RigSession>),
}

impl Session {
    /// Slider specs for the current state.
    #[must_use]
    pub fn sliders(&self) -> Vec<SliderSpec> {
        match self {
            Session::Puppet(s) => s.sliders(),
            Session::Rig(s) => s.sliders(),
        }
    }

    /// Set one slider (clamped to its own range); returns the
    /// clamped value.
    ///
    /// # Errors
    /// [`TrialError::Document`] on an unknown slider id.
    pub fn set_slider(&mut self, id: &str, value: f64) -> Result<f64, TrialError> {
        match self {
            Session::Puppet(s) => s.set_slider(id, value),
            Session::Rig(s) => s.set_slider(id, value),
        }
    }

    /// Release one slider override.
    pub fn release(&mut self, id: &str) {
        match self {
            Session::Puppet(s) => s.release(id),
            Session::Rig(s) => s.release(id),
        }
    }

    /// Release every override.
    pub fn reset_all(&mut self) {
        match self {
            Session::Puppet(s) => s.reset_all(),
            Session::Rig(s) => s.reset_all(),
        }
    }

    /// Render the current state: `(rgba, width, height)`.
    ///
    /// # Errors
    /// [`TrialError::Render`] when the Vulkan backend fails
    /// (rig mode; puppet rendering is infallible CPU work).
    pub fn render(&mut self) -> Result<(Vec<u8>, u32, u32), TrialError> {
        match self {
            Session::Puppet(s) => Ok(s.render()),
            Session::Rig(s) => s.render(),
        }
    }

    /// The census as a JSON value (the census of record).
    ///
    /// # Errors
    /// [`TrialError::Document`] if serialization fails.
    pub fn census_json(&self) -> Result<serde_json::Value, TrialError> {
        match self {
            Session::Puppet(s) => serde_json::to_value(s.census())
                .map_err(|e| TrialError::Document(format!("census serialize: {e}"))),
            Session::Rig(s) => serde_json::to_value(s.census())
                .map_err(|e| TrialError::Document(format!("census serialize: {e}"))),
        }
    }

    /// Human-readable census text for the surface's panel:
    /// the binding-check facts, one per line, including every
    /// unresolved target and unrouted facecurves channel.
    #[must_use]
    pub fn census_text(&self) -> String {
        match self {
            Session::Puppet(s) => {
                let c = s.census();
                format!(
                    "mode: puppet\nmodel: {}\nparams: {} ({} component sliders)\n\
                     census = the model's own params, in file order",
                    c.model, c.params_total, c.sliders_total
                )
            }
            Session::Rig(s) => rig_census_text(s),
        }
    }

    /// Transport line for the surface: frame + authored rate.
    #[must_use]
    pub fn transport_text(&self) -> String {
        match self {
            Session::Puppet(_) => "puppet: single-frame trial (no clip transport)".to_string(),
            Session::Rig(s) => match s.clip() {
                Some(clip) => format!(
                    "frame {} of {}..{} · authored rate {}/{} ({} fps) · loop {}..{}",
                    s.frame,
                    clip.range.start,
                    clip.range.end,
                    clip.rate.num,
                    clip.rate.den,
                    clip.rate.fps(),
                    clip.loop_range.start,
                    clip.loop_range.end
                ),
                None => "rig: no clip loaded (rest pose)".to_string(),
            },
        }
    }
}

fn rig_census_text(s: &rig::RigSession) -> String {
    let c = s.census();
    let mut lines = vec![
        format!("mode: rig\nmodel: {}", c.model),
        format!("GLB: {} nodes, {} skin joints", c.glb_nodes, c.glb_joints),
    ];
    if let Some(format) = &c.clip_format {
        lines.push(format!(
            "clip format: {format} ({})",
            if c.format_ok { "accepted" } else { "REFUSED" }
        ));
        lines.push(format!(
            "channels: {} total ({} joint / {} parameter)",
            c.channels_total, c.joint_channels, c.parameter_channels
        ));
        lines.push(format!(
            "rate: {}/{} · range {}..{} · loop {}..{}",
            c.rate_num.unwrap_or(0),
            c.rate_den.unwrap_or(0),
            c.range_start.unwrap_or(0),
            c.range_end.unwrap_or(0),
            c.loop_start.unwrap_or(0),
            c.loop_end.unwrap_or(0)
        ));
        lines.push(format!(
            "rig check: {:?} (clip {} vs pin {}) · playback {}",
            c.rig_check,
            c.clip_rig.as_deref().unwrap_or("-"),
            c.expected_rig_pin.as_deref().unwrap_or("none supplied"),
            if c.playback_allowed {
                "allowed"
            } else {
                "REFUSED"
            }
        ));
    }
    if c.unresolved_targets.is_empty() {
        lines.push("unresolved targets: none".to_string());
    } else {
        lines.push(format!(
            "unresolved targets (excluded from playback): {}",
            c.unresolved_targets.join(", ")
        ));
    }
    let state_only: Vec<&str> = c
        .channels
        .iter()
        .filter(|ch| ch.route == Some(census::ParamRoute::StateOnly))
        .map(|ch| ch.name.as_str())
        .collect();
    if !state_only.is_empty() {
        lines.push(format!(
            "state-only parameters (no morph carrier): {}",
            state_only.join(", ")
        ));
    }
    if !c.facecurves_unrouted.is_empty() {
        lines.push(format!(
            "facecurves unrouted: {}",
            c.facecurves_unrouted.join(", ")
        ));
    }
    lines.join("\n")
}
