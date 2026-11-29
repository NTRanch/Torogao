//! Mode A — puppet trial: an INP model through `torogao-rig`.
//! The census is the model's own params in file order; one
//! slider per param COMPONENT (`<name>.x`, plus `<name>.y`
//! for 2D params), ranged and defaulted from the param's own
//! record. Slider values clamp to the param's `[min, max]`
//! (gate 4's control exercises exactly this path).

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::Serialize;
use torogao_rig::math::Vec2;
use torogao_rig::{Evaluator, load_inp};

use crate::{SliderSpec, TrialError};

/// Puppet render width in pixels.
pub const PUPPET_WIDTH: usize = 480;
/// Puppet render height in pixels.
pub const PUPPET_HEIGHT: usize = 640;
/// Fallback render scale when a model reports no extent
/// (the corpus contract scale for INP fixtures).
pub const PUPPET_SCALE_FALLBACK: f32 = 0.15;

/// Census record for one puppet param component.
#[derive(Debug, Clone, Serialize)]
pub struct ParamComponentCensus {
    /// Slider id: `<name>.x` or `<name>.y`.
    pub id: String,
    /// `x` or `y`.
    pub axis: String,
    /// Param range minimum for this component.
    pub min: f32,
    /// Param range maximum for this component.
    pub max: f32,
    /// Param default for this component.
    pub default: f32,
}

/// Census record for one puppet param.
#[derive(Debug, Clone, Serialize)]
pub struct ParamCensus {
    /// Param name, file order.
    pub name: String,
    /// True when the param is 2D (carries a `.y` component).
    pub is_vec2: bool,
    /// Components with sliders.
    pub components: Vec<ParamComponentCensus>,
}

/// The puppet census (Mode A census JSON).
#[derive(Debug, Clone, Serialize)]
pub struct PuppetCensus {
    /// Always `puppet`.
    pub kind: String,
    /// Model path or label.
    pub model: String,
    /// Payload meta name, when present.
    pub model_name: Option<String>,
    /// Param count.
    pub params_total: usize,
    /// Slider (component) count.
    pub sliders_total: usize,
    /// Params in file order.
    pub params: Vec<ParamCensus>,
}

/// A loaded puppet under trial.
pub struct PuppetSession {
    evaluator: Evaluator,
    label: String,
    /// Fit-to-frame render scale, derived from the model's
    /// own vertex extent at defaults (models ship in very
    /// different unit scales — the INP fixtures sit near the
    /// 0.15 corpus scale, creator emissions near 0.92 — so a
    /// single fixed scale either crops or shrinks a subject;
    /// the fit is computed once, at load, from the model).
    scale: f32,
    /// Component overrides by slider id (`<name>.x`).
    overrides: BTreeMap<String, f32>,
}

/// Fit scale: the model's largest absolute vertex coordinate
/// at the default evaluation maps to 45% of the canvas's
/// smaller half-dimension, so the whole figure is in frame.
fn fit_scale(evaluator: &Evaluator) -> f32 {
    let mut extent: f32 = 0.0;
    for node in 0..evaluator.model().nodes.len() {
        for v in evaluator.world_vertices(node) {
            extent = extent.max(v.x.abs()).max(v.y.abs());
        }
    }
    if extent <= 0.0 {
        return PUPPET_SCALE_FALLBACK;
    }
    let half_min = (PUPPET_WIDTH.min(PUPPET_HEIGHT) as f32) * 0.5;
    (half_min * 0.9) / extent
}

impl PuppetSession {
    /// Load an INP model from bytes.
    ///
    /// # Errors
    /// The `torogao-rig` importer's typed errors, verbatim.
    pub fn load(label: &str, bytes: &[u8]) -> Result<PuppetSession, TrialError> {
        let puppet = load_inp(bytes).map_err(|e| TrialError::Rig(e.to_string()))?;
        let evaluator = Evaluator::new(puppet);
        let scale = fit_scale(&evaluator);
        Ok(PuppetSession {
            evaluator,
            label: label.to_string(),
            scale,
            overrides: BTreeMap::new(),
        })
    }

    /// The census for this model.
    #[must_use]
    pub fn census(&self) -> PuppetCensus {
        let model = self.evaluator.model();
        let mut params = Vec::with_capacity(model.params.len());
        let mut sliders_total = 0;
        for param in &model.params {
            let mut components = vec![ParamComponentCensus {
                id: format!("{}.x", param.name),
                axis: "x".to_string(),
                min: param.min.x,
                max: param.max.x,
                default: param.defaults.x,
            }];
            if param.is_vec2 {
                components.push(ParamComponentCensus {
                    id: format!("{}.y", param.name),
                    axis: "y".to_string(),
                    min: param.min.y,
                    max: param.max.y,
                    default: param.defaults.y,
                });
            }
            sliders_total += components.len();
            params.push(ParamCensus {
                name: param.name.clone(),
                is_vec2: param.is_vec2,
                components,
            });
        }
        PuppetCensus {
            kind: "puppet".to_string(),
            model: self.label.clone(),
            model_name: model.name.clone(),
            params_total: params.len(),
            sliders_total,
            params,
        }
    }

    /// Slider specs generated from the census, in file order.
    #[must_use]
    pub fn sliders(&self) -> Vec<SliderSpec> {
        let census = self.census();
        let mut out = Vec::with_capacity(census.sliders_total);
        for param in &census.params {
            for comp in &param.components {
                let value = self
                    .overrides
                    .get(&comp.id)
                    .copied()
                    .unwrap_or(comp.default);
                out.push(SliderSpec {
                    id: comp.id.clone(),
                    label: comp.id.clone(),
                    group: "puppet parameters".to_string(),
                    min: f64::from(comp.min),
                    max: f64::from(comp.max),
                    value: f64::from(value),
                    overridden: self.overrides.contains_key(&comp.id),
                });
            }
        }
        out
    }

    /// Set one component slider. The value CLAMPS to the
    /// param's own `[min, max]` for that component; the
    /// clamped value is what is stored and returned.
    ///
    /// # Errors
    /// [`TrialError::Document`] on an unknown slider id.
    pub fn set_slider(&mut self, id: &str, value: f64) -> Result<f64, TrialError> {
        let census = self.census();
        for param in &census.params {
            for comp in &param.components {
                if comp.id == id {
                    let clamped = value.clamp(f64::from(comp.min), f64::from(comp.max));
                    self.overrides.insert(id.to_string(), clamped as f32);
                    return Ok(clamped);
                }
            }
        }
        Err(TrialError::Document(format!(
            "unknown puppet slider {id:?}"
        )))
    }

    /// Release one slider override (back to the param default).
    pub fn release(&mut self, id: &str) {
        self.overrides.remove(id);
    }

    /// Release every override (the Reset button).
    pub fn reset_all(&mut self) {
        self.overrides.clear();
    }

    /// The composed value of one param under the overrides.
    #[must_use]
    pub fn param_value(&self, name: &str) -> Option<Vec2> {
        let model = self.evaluator.model();
        let param = model.params.iter().find(|p| p.name == name)?;
        let x = self
            .overrides
            .get(&format!("{name}.x"))
            .copied()
            .unwrap_or(param.defaults.x);
        let y = self
            .overrides
            .get(&format!("{name}.y"))
            .copied()
            .unwrap_or(param.defaults.y);
        Some(Vec2::new(x, y))
    }

    /// Render the current state: `(rgba, width, height)`.
    /// `dt = 0` — a trial still never steps physics, so the
    /// same state renders byte-identically (gate 5).
    #[must_use]
    pub fn render(&mut self) -> (Vec<u8>, u32, u32) {
        let names: Vec<String> = self
            .evaluator
            .model()
            .params
            .iter()
            .map(|p| p.name.clone())
            .collect();
        self.evaluator.begin_frame();
        for name in &names {
            if let Some(value) = self.param_value(name) {
                // Names come from the model itself; a failure
                // here would be an internal inconsistency.
                let _ = self.evaluator.set_param(name, value);
            }
        }
        self.evaluator.end_frame(0.0);
        let canvas =
            torogao_rig::render_frame(&self.evaluator, PUPPET_WIDTH, PUPPET_HEIGHT, self.scale);
        (canvas.pixels, canvas.width as u32, canvas.height as u32)
    }
}
