//! The parameter evaluator: parameter values in, evaluated
//! drawables out. Each drawable's keyforms form a grid over
//! its bound parameters (keyform order: the first-listed
//! binding's key index varies slowest); evaluation is
//! multilinear interpolation over that grid, for vertex
//! positions, opacity, and draw order alike.
//!
//! A binding applies to a drawable under the estate
//! convention — the binding's target is the drawable, its
//! keyform begin is the drawable's own keyform begin, and
//! key values are present (in-file, or supplied from the
//! authoring spec). Every other binding is counted in the
//! report with its reason; nothing is silently dropped.
//! Drawables parented to a deformer evaluate at their
//! art-mesh keyform positions (the deformer transform is not
//! applied — its data sections are unrecovered) and are
//! counted in the report.

use std::collections::BTreeMap;

use crate::moc3::Moc3;

/// One drawable after evaluation.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluatedDrawable {
    /// Drawable index in the model.
    pub index: usize,
    /// Evaluated vertex positions, one (x, y) pair per vertex.
    pub positions: Vec<f32>,
    pub opacity: f32,
    pub draw_order: f32,
}

/// The outcome of an evaluation: the evaluated drawables in
/// drawable order, plus the report of what applied and what
/// did not.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    pub drawables: Vec<EvaluatedDrawable>,
    /// Bindings that drove a drawable's grid.
    pub applied_bindings: usize,
    /// Bindings recovered but not applicable, with the count
    /// per reason ("no key values in file", "target is not a
    /// drawable under the estate convention", "keyform begin
    /// mismatch").
    pub unapplied_bindings: BTreeMap<&'static str, usize>,
    /// Drawables whose parent is a deformer (rendered at
    /// their keyform positions; deformer transform not
    /// applied).
    pub deformer_parented_drawables: usize,
    /// Drawables carrying a real clipping mask (parsed; the
    /// v1 rasterizer does not apply masks).
    pub masked_drawables: usize,
}

/// One axis of a drawable's grid: the segment the parameter
/// value falls in, and the blend factor within it.
struct Axis {
    low: usize,
    high: usize,
    t: f32,
}

fn axis_for(keys: &[f32], value: f32) -> Axis {
    if keys.len() == 1 {
        return Axis {
            low: 0,
            high: 0,
            t: 0.0,
        };
    }
    let value = value.clamp(keys[0], keys[keys.len() - 1]);
    let mut segment = keys.len() - 2;
    for index in 0..keys.len() - 1 {
        if value <= keys[index + 1] {
            segment = index;
            break;
        }
    }
    let span = keys[segment + 1] - keys[segment];
    let t = if span > 0.0 {
        (value - keys[segment]) / span
    } else {
        0.0
    };
    Axis {
        low: segment,
        high: segment + 1,
        t,
    }
}

/// Evaluate the model at the given parameter overrides
/// (parameter ID → value; parameters not named sit at their
/// defaults). Values are clamped to each parameter's range,
/// as a runtime clamps them.
pub fn evaluate(moc3: &Moc3, overrides: &BTreeMap<String, f32>) -> Evaluation {
    let values: Vec<f32> = moc3
        .parameters
        .iter()
        .map(|parameter| {
            let value = overrides
                .get(&parameter.id)
                .copied()
                .unwrap_or(parameter.default);
            value.clamp(parameter.min, parameter.max)
        })
        .collect();

    let mut report = Evaluation {
        drawables: Vec::with_capacity(moc3.drawables.len()),
        applied_bindings: 0,
        unapplied_bindings: BTreeMap::new(),
        deformer_parented_drawables: 0,
        masked_drawables: 0,
    };

    // Classify every binding once: applicable to a drawable,
    // or unapplied with a named reason. A binding counts as
    // applied only when its drawable's whole grid forms —
    // the convention checks passing for one binding of a
    // grid that never forms would overclaim the sweep.
    let mut axes_by_drawable: Vec<Vec<(usize, &crate::moc3::Binding)>> =
        vec![Vec::new(); moc3.drawables.len()];
    for binding in &moc3.bindings {
        let reason = if binding.keys.is_none() {
            Some("no key values in file")
        } else if binding.target < 0 || binding.target as usize >= moc3.drawables.len() {
            Some("target is not a drawable under the estate convention")
        } else if binding.keyform_begin as usize
            != moc3.drawables[binding.target as usize].keyform_begin
        {
            Some("keyform begin mismatch")
        } else {
            None
        };
        match reason {
            Some(reason) => {
                *report.unapplied_bindings.entry(reason).or_insert(0) += 1;
            }
            None => {
                axes_by_drawable[binding.target as usize].push((binding.parameter, binding));
            }
        }
    }
    for (index, bindings) in axes_by_drawable.iter_mut().enumerate() {
        if bindings.is_empty() {
            continue;
        }
        let grid_forms = bindings
            .iter()
            .map(|(_, binding)| binding.key_count)
            .product::<usize>()
            == moc3.drawables[index].keyforms.len();
        if grid_forms {
            report.applied_bindings += bindings.len();
        } else {
            *report
                .unapplied_bindings
                .entry("keyform grid does not match the drawable's keyform count")
                .or_insert(0) += bindings.len();
            bindings.clear();
        }
    }

    for (index, drawable) in moc3.drawables.iter().enumerate() {
        if drawable.parent_deformer >= 0 {
            report.deformer_parented_drawables += 1;
        }
        if drawable.has_real_mask() {
            report.masked_drawables += 1;
        }
        let bindings = &axes_by_drawable[index];
        // The grid is only well-formed when the bindings'
        // key counts multiply to the drawable's keyform
        // count; otherwise the drawable sits at keyform 0
        // (its bindings were still counted above — a
        // malformed grid is a model defect the counts make
        // visible, and the estate writer never emits one).
        let grid_ok = !bindings.is_empty()
            && bindings
                .iter()
                .map(|(_, binding)| binding.key_count)
                .product::<usize>()
                == drawable.keyforms.len();
        if !grid_ok {
            let keyform = &drawable.keyforms[0];
            report.drawables.push(EvaluatedDrawable {
                index,
                positions: keyform.positions.clone(),
                opacity: keyform.opacity,
                draw_order: keyform.draw_order,
            });
            continue;
        }
        // Strides: first-listed binding varies slowest.
        let axes: Vec<Axis> = bindings
            .iter()
            .map(|(parameter, binding)| {
                axis_for(
                    binding
                        .keys
                        .as_deref()
                        .expect("applicable bindings carry keys"),
                    values[*parameter],
                )
            })
            .collect();
        let strides: Vec<usize> = (0..bindings.len())
            .map(|axis| {
                bindings[axis + 1..]
                    .iter()
                    .map(|(_, binding)| binding.key_count)
                    .product()
            })
            .collect();
        let vertex_values = drawable.keyforms[0].positions.len();
        let mut positions = vec![0.0_f32; vertex_values];
        let mut opacity = 0.0_f32;
        let mut draw_order = 0.0_f32;
        for corner in 0..(1_usize << bindings.len()) {
            let mut weight = 1.0_f32;
            let mut keyform_index = 0_usize;
            for (axis, stride) in strides.iter().enumerate() {
                let (choice, factor) = if corner & (1 << axis) == 0 {
                    (axes[axis].low, 1.0 - axes[axis].t)
                } else {
                    (axes[axis].high, axes[axis].t)
                };
                weight *= factor;
                keyform_index += choice * stride;
            }
            if weight == 0.0 {
                continue;
            }
            let keyform = &drawable.keyforms[keyform_index];
            for (slot, value) in positions.iter_mut().enumerate() {
                *value += weight * keyform.positions[slot];
            }
            opacity += weight * keyform.opacity;
            draw_order += weight * keyform.draw_order;
        }
        report.drawables.push(EvaluatedDrawable {
            index,
            positions,
            opacity,
            draw_order,
        });
    }
    report
}

impl Evaluation {
    /// The largest single-vertex displacement between this
    /// evaluation and another of the same model (0 when the
    /// models differ in shape — callers compare evaluations
    /// of one model).
    pub fn max_displacement(&self, other: &Evaluation) -> f32 {
        let mut max = 0.0_f32;
        for (mine, theirs) in self.drawables.iter().zip(other.drawables.iter()) {
            for (a, b) in mine.positions.iter().zip(theirs.positions.iter()) {
                max = max.max((a - b).abs());
            }
        }
        max
    }

    /// Drawables in render order: ascending evaluated draw
    /// order, drawable index as the tiebreak (deterministic).
    pub fn render_order(&self) -> Vec<&EvaluatedDrawable> {
        let mut ordered: Vec<&EvaluatedDrawable> = self.drawables.iter().collect();
        ordered.sort_by(|a, b| {
            a.draw_order
                .partial_cmp(&b.draw_order)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.index.cmp(&b.index))
        });
        ordered
    }
}
