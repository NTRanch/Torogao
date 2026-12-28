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
//!
//! Deformer-parented drawables then pass through their
//! deformer chain (innermost parent first, up to the root)
//! when the file's deformer keyform data was recovered
//! (`Moc3::deformer_data`). Deformer keyforms interpolate
//! over the deformer's own keyform binding under the
//! shipped layout (first-listed axis fastest — the
//! opposite order from the drawable convention above,
//! because the two keyform orders are different tables of
//! the format).
//!
//! The stage semantics are the ones verified against the
//! commercial runtime (Cubism Core 5.1.0) on atomholly;
//! the gate of record is the Core-truth comparator in the
//! gate tests, and the B3a account in the animation-effect
//! gaps programme carries the numbers. A warp deformer
//! takes each point as grid fractions and reads the
//! current grid (the grid interpolated at the current
//! parameter values) bilinearly: the cell is the clamped
//! floor cell and the local coordinates are not clamped,
//! so points outside the grid extrapolate through the
//! edge cells. A rotation deformer maps p to
//! O + s * D * R(theta) * p: the point rotates about the
//! local origin by theta (base angle + interpolated
//! keyform angle), the result is expressed through D,
//! scaled by the interpolated entry-65 scale s, and
//! translated by the interpolated origin O. D is the
//! inverse of the ancestor warp segment's rest chart:
//! walking up from the rotation's parent, collecting
//! warps until the first rotation ancestor, each warp
//! contributes the least-squares affine lattice fit of
//! its rest grid (the grid at parameter defaults),
//! composed outermost-first. Deformer opacity (warp
//! entry 59, rotation entry 61) multiplies down the
//! chain.
//!
//! One warp-stage refinement is part of the verified
//! model (the B3 mechanism programme, leg 2). When a
//! drawable's chain reaches a warp whose nearest
//! rotation descendant is connected to it only through
//! warps that sit at their rest grid in the current
//! state, the runtime does not read the warp's current
//! grid bilinearly at the incoming point. It transports
//! the rotation's frame through the warp: with O the
//! rotation's interpolated origin pushed up through the
//! intervening warps' rest stages, the stage is the
//! affine map p -> B(O) + A * R * (p - O), where B is
//! the plain bilinear read of the current grid, A is
//! the warp's rest lattice fit, and R is a rotation in
//! the segment metric: R = [[c, s], [-k * s, c]] with
//! k the squared axis ratio of the composed rest fits
//! of the warp segment above the stage (the stage's own
//! warp up to the first rotation ancestor), s = a / A_x
//! with a the anchor shear defined below, and
//! c = sqrt(1 - k * s^2). The anchor shear a is a fixed
//! three-cell weighted average of the current grid's
//! x-displacement slopes (displacement against the rest
//! grid, per unit grid fraction in y) over the anchor's
//! own cell row and the two rows above it, the weights
//! a function of the anchor's in-cell fraction v:
//! (5/6) v on the anchor's cell, 5/6 - (5/6) max(0,
//! v - 1/5) on the row above, and 1/6 - (5/6) min(v,
//! 1/5) on the row above that. Every other warp stage
//! (no rotation descendant, or a transport path that is
//! itself posed) keeps the plain bilinear read. Deformers that cannot apply are counted in the
//! report with their reason.
//!
//! After every drawable's chain, the glue layer applies
//! (`Moc3::glues`, recovered in the moc3 reader): in file
//! order, each glued follower vertex moves toward its
//! target drawable's evaluated vertex by the glue's
//! intensity times the pair's target weight; target
//! vertices never move. Glue is part of the applied
//! evaluation (the deformer-off baseline does not apply
//! it). This stage is what the B3a account recorded as
//! residual (1) — a mirrored drawable pair 0.0082 off the
//! runtime at defaults through a chain the model otherwise
//! reproduced exactly: the pair is glued (follower
//! vertices at target weight 1.0), and with glue applied
//! the defaults comparator is exact on all 128 drawables.
//!
//! One residual is named, not hidden. The posed
//! (off-default) discrepancy the earlier model showed in
//! deformer-bearing chains (bounded by 0.056 model
//! units) is the anchor transport above: identified
//! against the commercial runtime and cured wherever
//! the transport configuration is the verified one.
//! What remains posed is confined to chains the
//! transport does not cover — a warp with no rotation
//! descendant, or one whose transport path is itself
//! posed — where the plain stage stands; the gate holds
//! that bound (the head-chain posed state).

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
    /// Drawables whose parent is a deformer.
    pub deformer_parented_drawables: usize,
    /// Deformers whose transform was applied to at least
    /// one drawable vertex in this evaluation.
    pub deformers_applied: usize,
    /// Deformers recovered but not applicable, with the
    /// count per reason ("deformer keyform data not
    /// recovered", "no keyform binding layer", "keyform
    /// binding out of range", "no key values in file",
    /// "keyform grid does not match the keyform count",
    /// "deformer chain does not terminate", "degenerate
    /// warp grid", "deformer rest chart unavailable",
    /// "singular rest chart").
    pub deformer_unapplied: BTreeMap<&'static str, usize>,
    /// Drawables carrying a real clipping mask.
    pub masked_drawables: usize,
    /// Glue pairs applied in this evaluation (0 when the
    /// glue layer was not recovered or the deformer stage
    /// is off).
    pub glued_vertices: usize,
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
/// as a runtime clamps them. Deformer transforms apply.
pub fn evaluate(moc3: &Moc3, overrides: &BTreeMap<String, f32>) -> Evaluation {
    evaluate_with(moc3, overrides, true)
}

/// Evaluate with the deformer stage switched on or off.
/// The off leg is the measurement baseline: the same
/// evaluation with deformer transforms not applied (the
/// v1 behaviour), so a caller can isolate exactly what the
/// deformer stage contributes. When off, the deformer
/// report fields stay empty.
pub fn evaluate_with(
    moc3: &Moc3,
    overrides: &BTreeMap<String, f32>,
    apply_deformers: bool,
) -> Evaluation {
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
    let default_values: Vec<f32> = moc3
        .parameters
        .iter()
        .map(|parameter| parameter.default.clamp(parameter.min, parameter.max))
        .collect();

    let mut report = Evaluation {
        drawables: Vec::with_capacity(moc3.drawables.len()),
        applied_bindings: 0,
        unapplied_bindings: BTreeMap::new(),
        deformer_parented_drawables: 0,
        deformers_applied: 0,
        deformer_unapplied: BTreeMap::new(),
        masked_drawables: 0,
        glued_vertices: 0,
    };

    // Deformer states for this evaluation (empty when the
    // stage is off). Unapplied deformers are counted once,
    // model-wide, with their reason.
    let states: Vec<DeformerState> = if apply_deformers {
        let states = deformer_states(moc3, &values, &default_values);
        for state in &states {
            if let DeformerState::Unapplied(reason) = state {
                *report.deformer_unapplied.entry(reason).or_insert(0) += 1;
            }
        }
        states
    } else {
        Vec::new()
    };
    let mut applied_flags = vec![false; moc3.deformers.len()];

    // The shipped keyform-binding layer, when the file
    // carries one: drawable grids interpolate through the
    // meshes' entry-34 bindings (first-listed axis
    // fastest), and the estate-convention classification
    // below does not run — entries 72/73 mean something
    // else in a shipped file.
    let shipped = moc3
        .deformer_data
        .as_ref()
        .filter(|data| !data.mesh_keyform_bindings.is_empty());
    // Classify every binding once: applicable to a drawable,
    // or unapplied with a named reason. A binding counts as
    // applied only when its drawable's whole grid forms —
    // the convention checks passing for one binding of a
    // grid that never forms would overclaim the sweep.
    let mut axes_by_drawable: Vec<Vec<(usize, &crate::moc3::Binding)>> =
        vec![Vec::new(); moc3.drawables.len()];
    for binding in &moc3.bindings {
        if shipped.is_some() {
            continue;
        }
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
        // The shipped layer's grid for this drawable, when
        // its entry-34 binding resolves.
        let mut shipped_grid: Option<(Vec<f32>, f32, f32)> = None;
        if let Some(data) = shipped {
            match binding_axes(
                moc3,
                data,
                data.mesh_keyform_bindings[index],
                drawable.keyforms.len(),
                &values,
            ) {
                Ok(axes) => {
                    report.applied_bindings += axes.len();
                    let key_counts: Vec<usize> = axes.iter().map(|(_, count)| *count).collect();
                    let axis_only: Vec<Axis> = axes
                        .iter()
                        .map(|(axis, _)| Axis {
                            low: axis.low,
                            high: axis.high,
                            t: axis.t,
                        })
                        .collect();
                    let mut positions = vec![0.0_f32; drawable.keyforms[0].positions.len()];
                    let mut opacity = 0.0_f32;
                    let mut draw_order = 0.0_f32;
                    for (keyform_index, weight) in grid_weights(&axis_only, &key_counts) {
                        let keyform = &drawable.keyforms[keyform_index];
                        for (slot, value) in positions.iter_mut().enumerate() {
                            *value += weight * keyform.positions[slot];
                        }
                        opacity += weight * keyform.opacity;
                        draw_order += weight * keyform.draw_order;
                    }
                    shipped_grid = Some((positions, opacity, draw_order));
                }
                Err(reason) => {
                    *report.unapplied_bindings.entry(reason).or_insert(0) += 1;
                }
            }
        }
        if let Some((mut positions, mut opacity, draw_order)) = shipped_grid {
            if apply_deformers && drawable.parent_deformer >= 0 {
                let outcome = apply_chain(
                    moc3,
                    &states,
                    drawable.parent_deformer,
                    &mut positions,
                    &mut opacity,
                    &mut applied_flags,
                );
                if outcome == ChainOutcome::Cycle {
                    *report
                        .deformer_unapplied
                        .entry("deformer chain does not terminate")
                        .or_insert(0) += 1;
                }
            }
            report.drawables.push(EvaluatedDrawable {
                index,
                positions,
                opacity,
                draw_order,
            });
            continue;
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
            let mut positions = keyform.positions.clone();
            let mut opacity = keyform.opacity;
            if apply_deformers && drawable.parent_deformer >= 0 {
                let outcome = apply_chain(
                    moc3,
                    &states,
                    drawable.parent_deformer,
                    &mut positions,
                    &mut opacity,
                    &mut applied_flags,
                );
                if outcome == ChainOutcome::Cycle {
                    *report
                        .deformer_unapplied
                        .entry("deformer chain does not terminate")
                        .or_insert(0) += 1;
                }
            }
            report.drawables.push(EvaluatedDrawable {
                index,
                positions,
                opacity,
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
        if apply_deformers && drawable.parent_deformer >= 0 {
            let outcome = apply_chain(
                moc3,
                &states,
                drawable.parent_deformer,
                &mut positions,
                &mut opacity,
                &mut applied_flags,
            );
            if outcome == ChainOutcome::Cycle {
                *report
                    .deformer_unapplied
                    .entry("deformer chain does not terminate")
                    .or_insert(0) += 1;
            }
        }
        report.drawables.push(EvaluatedDrawable {
            index,
            positions,
            opacity,
            draw_order,
        });
    }
    // Glue applies last, in file order, over the evaluated
    // positions: a follower vertex moves toward its target
    // vertex by intensity * target_weight; targets are read
    // at their current (possibly already glued) positions,
    // which is the order the runtime's outputs reconcile
    // in. Target vertices themselves never move.
    if apply_deformers {
        if let Some(glues) = &moc3.glues {
            for glue in glues {
                let pull = glue.intensity;
                if pull == 0.0 {
                    continue;
                }
                for pair in &glue.pairs {
                    let target = &report.drawables[glue.target].positions;
                    let (tx, ty) = (
                        target[pair.target_vertex as usize * 2],
                        target[pair.target_vertex as usize * 2 + 1],
                    );
                    let positions = &mut report.drawables[glue.drawable].positions;
                    let at = pair.vertex as usize * 2;
                    let t = pull * pair.target_weight;
                    positions[at] += t * (tx - positions[at]);
                    positions[at + 1] += t * (ty - positions[at + 1]);
                    report.glued_vertices += 1;
                }
            }
        }
    }
    report.deformers_applied = applied_flags.iter().filter(|flag| **flag).count();
    report
}

/// One deformer's evaluated state for one evaluation.
enum DeformerState {
    Warp {
        rows: usize,
        cols: usize,
        /// The grid interpolated at the current values.
        current: Vec<f32>,
        /// The grid interpolated at parameter defaults;
        /// rotation chart fits read it.
        rest: Vec<f32>,
        opacity: f32,
    },
    Rotation {
        /// Base angle + interpolated keyform angle, degrees.
        angle_degrees: f32,
        origin_x: f32,
        origin_y: f32,
        scale: f32,
        /// Inverse of the rest chart of the ancestor warp
        /// segment above this deformer ([a, b, c, d] as in
        /// `lattice_linear`); the identity when the segment
        /// is empty.
        chart_inverse: [f32; 4],
        opacity: f32,
    },
    Unapplied(&'static str),
}

/// Corner weights over a keyform grid whose first-listed
/// axis varies fastest (the shipped keyform order): one
/// (keyform index, weight) pair per grid corner.
fn grid_weights(axes: &[Axis], key_counts: &[usize]) -> Vec<(usize, f32)> {
    let mut strides = Vec::with_capacity(key_counts.len());
    let mut stride = 1_usize;
    for count in key_counts {
        strides.push(stride);
        stride *= count;
    }
    let mut out = Vec::with_capacity(1 << axes.len());
    for corner in 0..(1_usize << axes.len()) {
        let mut weight = 1.0_f32;
        let mut index = 0_usize;
        for (axis, stride) in strides.iter().enumerate() {
            let (choice, factor) = if corner & (1 << axis) == 0 {
                (axes[axis].low, 1.0 - axes[axis].t)
            } else {
                (axes[axis].high, axes[axis].t)
            };
            weight *= factor;
            index += choice * stride;
        }
        if weight != 0.0 {
            out.push((index, weight));
        }
    }
    out
}

/// Resolve one keyform binding's axes under the shipped
/// layout: the binding's parameter bindings, with the
/// segment each named parameter value falls in. `Err` is
/// the named reason the binding cannot apply.
fn binding_axes(
    moc3: &Moc3,
    data: &crate::moc3::DeformerKeyformData,
    binding: i32,
    keyform_count: usize,
    values: &[f32],
) -> std::result::Result<Vec<(Axis, usize)>, &'static str> {
    let axes: &[usize] = if binding < 0 {
        &[]
    } else if (binding as usize) < data.keyform_bindings.len() {
        &data.keyform_bindings[binding as usize]
    } else {
        return Err("keyform binding out of range");
    };
    let mut resolved = Vec::with_capacity(axes.len());
    let mut product = 1_usize;
    for axis in axes {
        let binding = &moc3.bindings[*axis];
        let keys = binding.keys.as_deref().ok_or("no key values in file")?;
        product *= binding.key_count;
        resolved.push((axis_for(keys, values[binding.parameter]), binding.key_count));
    }
    if product != keyform_count {
        return Err("keyform grid does not match the keyform count");
    }
    Ok(resolved)
}

/// Resolve one deformer's axes under the shipped layout
/// (its entry-12 keyform binding).
fn deformer_axes(
    moc3: &Moc3,
    data: &crate::moc3::DeformerKeyformData,
    deformer_index: usize,
    keyform_count: usize,
    values: &[f32],
) -> std::result::Result<Vec<(Axis, usize)>, &'static str> {
    if data.deformer_keyform_bindings.is_empty() {
        return Err("no keyform binding layer");
    }
    binding_axes(
        moc3,
        data,
        data.deformer_keyform_bindings[deformer_index],
        keyform_count,
        values,
    )
}

/// Compute every deformer's state for one evaluation.
fn deformer_states(moc3: &Moc3, values: &[f32], default_values: &[f32]) -> Vec<DeformerState> {
    let Some(data) = &moc3.deformer_data else {
        return moc3
            .deformers
            .iter()
            .map(|_| DeformerState::Unapplied("deformer keyform data not recovered"))
            .collect();
    };
    let (mut warp_at, mut rotation_at) = (0_usize, 0_usize);
    let mut states = Vec::with_capacity(moc3.deformers.len());
    for (index, deformer) in moc3.deformers.iter().enumerate() {
        let keyform_count = deformer.keyform_count.max(0) as usize;
        let state = match deformer.kind {
            0 => {
                let ordinal = warp_at;
                warp_at += 1;
                let rows = deformer.grid_rows.unwrap_or(0).max(0) as usize;
                let cols = deformer.grid_cols.unwrap_or(0).max(0) as usize;
                if rows == 0 || cols == 0 {
                    states.push(DeformerState::Unapplied("degenerate warp grid"));
                    continue;
                }
                match deformer_axes(moc3, data, index, keyform_count, values) {
                    Err(reason) => DeformerState::Unapplied(reason),
                    Ok(axes) => {
                        let key_counts: Vec<usize> = axes.iter().map(|(_, count)| *count).collect();
                        let axis_only: Vec<Axis> = axes
                            .iter()
                            .map(|(axis, _)| Axis {
                                low: axis.low,
                                high: axis.high,
                                t: axis.t,
                            })
                            .collect();
                        let weights = grid_weights(&axis_only, &key_counts);
                        let keyforms = &data.warp[ordinal];
                        let grid_len = keyforms[0].grid.len();
                        let mut current = vec![0.0_f32; grid_len];
                        let mut opacity = 0.0_f32;
                        for (keyform, weight) in &weights {
                            for (slot, value) in current.iter_mut().enumerate() {
                                *value += weight * keyforms[*keyform].grid[slot];
                            }
                            opacity += weight * keyforms[*keyform].opacity;
                        }
                        // The rest grid: the same axes at
                        // parameter defaults.
                        let rest =
                            match deformer_axes(moc3, data, index, keyform_count, default_values) {
                                Ok(default_axes) => {
                                    let default_axis_only: Vec<Axis> = default_axes
                                        .iter()
                                        .map(|(axis, _)| Axis {
                                            low: axis.low,
                                            high: axis.high,
                                            t: axis.t,
                                        })
                                        .collect();
                                    let default_weights =
                                        grid_weights(&default_axis_only, &key_counts);
                                    let mut rest = vec![0.0_f32; grid_len];
                                    for (keyform, weight) in &default_weights {
                                        for (slot, value) in rest.iter_mut().enumerate() {
                                            *value += weight * keyforms[*keyform].grid[slot];
                                        }
                                    }
                                    rest
                                }
                                Err(_) => keyforms[0].grid.clone(),
                            };
                        DeformerState::Warp {
                            rows,
                            cols,
                            current,
                            rest,
                            opacity,
                        }
                    }
                }
            }
            1 => {
                let ordinal = rotation_at;
                rotation_at += 1;
                match deformer_axes(moc3, data, index, keyform_count, values) {
                    Err(reason) => DeformerState::Unapplied(reason),
                    Ok(axes) => {
                        let key_counts: Vec<usize> = axes.iter().map(|(_, count)| *count).collect();
                        let axis_only: Vec<Axis> = axes
                            .iter()
                            .map(|(axis, _)| Axis {
                                low: axis.low,
                                high: axis.high,
                                t: axis.t,
                            })
                            .collect();
                        let weights = grid_weights(&axis_only, &key_counts);
                        let keyforms = &data.rotation[ordinal];
                        let blend = |pick: &dyn Fn(&crate::moc3::RotationKeyform) -> f32| {
                            weights
                                .iter()
                                .map(|(keyform, weight)| weight * pick(&keyforms[*keyform]))
                                .sum::<f32>()
                        };
                        DeformerState::Rotation {
                            angle_degrees: deformer.base_angle.unwrap_or(0.0)
                                + blend(&|keyform| keyform.angle_degrees),
                            origin_x: blend(&|keyform| keyform.origin_x),
                            origin_y: blend(&|keyform| keyform.origin_y),
                            scale: blend(&|keyform| keyform.scale),
                            chart_inverse: [1.0, 0.0, 0.0, 1.0],
                            opacity: blend(&|keyform| keyform.opacity),
                        }
                    }
                }
            }
            _ => DeformerState::Unapplied("deformer keyform data not recovered"),
        };
        states.push(state);
    }
    // Rotation chart inverses (see the module note): the
    // chart of the warp segment directly above a rotation
    // — walking up to, but not past, the first rotation
    // ancestor — is the least-squares affine lattice fit
    // of those warps' rest grids, composed
    // outermost-first; the stage applies its inverse.
    let mut chart_inverses: Vec<Option<[f32; 4]>> = vec![None; moc3.deformers.len()];
    let mut chart_failures: Vec<Option<&'static str>> = vec![None; moc3.deformers.len()];
    for (index, deformer) in moc3.deformers.iter().enumerate() {
        if deformer.kind != 1 || !matches!(states[index], DeformerState::Rotation { .. }) {
            continue;
        }
        // The segment above this rotation, innermost first.
        let mut segment: Vec<usize> = Vec::new();
        let mut failure: Option<&'static str> = None;
        let mut at = deformer.parent_deformer;
        let mut steps = 0_usize;
        while at >= 0 {
            if steps > moc3.deformers.len() {
                failure = Some("deformer chain does not terminate");
                break;
            }
            let ancestor = &moc3.deformers[at as usize];
            if ancestor.kind == 1 {
                break;
            }
            if ancestor.kind != 0 {
                failure = Some("deformer rest chart unavailable");
                break;
            }
            segment.push(at as usize);
            at = ancestor.parent_deformer;
            steps += 1;
        }
        if failure.is_none() {
            let mut chart = [1.0_f32, 0.0, 0.0, 1.0];
            for warp_index in segment.iter().rev() {
                match &states[*warp_index] {
                    DeformerState::Warp {
                        rows, cols, rest, ..
                    } => {
                        chart = mat_mul(chart, lattice_linear(rest, *rows, *cols));
                    }
                    _ => {
                        failure = Some("deformer rest chart unavailable");
                        break;
                    }
                }
            }
            if failure.is_none() {
                match mat_inverse(chart) {
                    Some(inverse) => chart_inverses[index] = Some(inverse),
                    None => failure = Some("singular rest chart"),
                }
            }
        }
        chart_failures[index] = failure;
    }
    for (index, failure) in chart_failures.into_iter().enumerate() {
        if let Some(reason) = failure {
            states[index] = DeformerState::Unapplied(reason);
        } else if let Some(inverse) = chart_inverses[index] {
            if let DeformerState::Rotation { chart_inverse, .. } = &mut states[index] {
                *chart_inverse = inverse;
            }
        }
    }
    states
}

#[derive(PartialEq)]
enum ChainOutcome {
    Done,
    Cycle,
}

/// Apply the deformer chain starting at `parent` to a
/// drawable's evaluated positions and opacity, innermost
/// deformer first. An unapplied deformer ends the chain
/// (its ancestors' spaces are unreachable through it).
fn apply_chain(
    moc3: &Moc3,
    states: &[DeformerState],
    parent: i32,
    positions: &mut [f32],
    opacity: &mut f32,
    applied_flags: &mut [bool],
) -> ChainOutcome {
    let mut deformer = parent;
    let mut steps = 0_usize;
    // Deformers already applied in this chain,
    // innermost first: the warp anchor computation
    // reads the chain below the stage it applies to.
    let mut walked: Vec<usize> = Vec::new();
    while deformer >= 0 {
        if steps > moc3.deformers.len() {
            return ChainOutcome::Cycle;
        }
        let index = deformer as usize;
        match &states[index] {
            DeformerState::Warp {
                rows,
                cols,
                current,
                opacity: warp_opacity,
                ..
            } => {
                let anchor = warp_anchor(moc3, states, &walked, index);
                for pair in positions.chunks_exact_mut(2) {
                    let (x, y) = match &anchor {
                        Some(anchor) => anchor_warp_point(anchor, pair[0], pair[1]),
                        None => warp_point(current, *rows, *cols, pair[0], pair[1]),
                    };
                    pair[0] = x;
                    pair[1] = y;
                }
                *opacity *= warp_opacity;
                applied_flags[index] = true;
            }
            DeformerState::Rotation {
                angle_degrees,
                origin_x,
                origin_y,
                scale,
                chart_inverse,
                opacity: rotation_opacity,
            } => {
                let radians = angle_degrees.to_radians();
                let (sin, cos) = (radians.sin(), radians.cos());
                for pair in positions.chunks_exact_mut(2) {
                    // Rotate about the local origin first,
                    // then express the result through the
                    // ancestor warp segment's rest chart.
                    let rx = pair[0] * cos - pair[1] * sin;
                    let ry = pair[0] * sin + pair[1] * cos;
                    let qx = chart_inverse[0] * rx + chart_inverse[1] * ry;
                    let qy = chart_inverse[2] * rx + chart_inverse[3] * ry;
                    pair[0] = origin_x + scale * qx;
                    pair[1] = origin_y + scale * qy;
                }
                *opacity *= rotation_opacity;
                applied_flags[index] = true;
            }
            DeformerState::Unapplied(_) => break,
        }
        walked.push(index);
        deformer = moc3.deformers[index].parent_deformer;
        steps += 1;
    }
    ChainOutcome::Done
}

/// Map one point through a warp deformer. The point is
/// in the deformer's own parameter space: its coordinates
/// are grid fractions. The cell is the clamped floor
/// cell; the local coordinates are NOT clamped, so points
/// outside the grid extrapolate through the edge cells —
/// the behaviour the commercial runtime exhibits
/// (verified against it; see the module note).
fn warp_point(current: &[f32], rows: usize, cols: usize, x: f32, y: f32) -> (f32, f32) {
    let stride = cols + 1;
    let fx = x * cols as f32;
    let fy = y * rows as f32;
    let col = (fx.floor() as i64).clamp(0, cols as i64 - 1) as usize;
    let row = (fy.floor() as i64).clamp(0, rows as i64 - 1) as usize;
    let u = fx - col as f32;
    let v = fy - row as f32;
    let base = row * stride + col;
    let grid_point = |at: usize| (current[at * 2], current[at * 2 + 1]);
    let quad = [
        grid_point(base),
        grid_point(base + 1),
        grid_point(base + stride + 1),
        grid_point(base + stride),
    ];
    bilinear(quad, u, v)
}

/// The anchor-affine transport of one warp stage (see
/// the module note): the stage reads
/// `base + matrix * (p - origin)`, where `origin` is the
/// anchor (the nearest rotation descendant's origin,
/// transported up through the intervening warps' rest
/// stages), `base` is the plain bilinear read of the
/// current grid at the anchor, and `matrix` is the
/// warp's rest lattice fit composed with the segment
/// metric rotation the anchor shear drives.
struct WarpAnchor {
    origin: (f32, f32),
    base: (f32, f32),
    matrix: [f32; 4],
}

/// Compute the anchor transport for the warp at
/// `index`, or None when the verified configuration
/// does not hold for this chain: no rotation among the
/// deformers already applied below the stage (`walked`,
/// innermost first), or a warp on the transport path
/// (between that rotation and this stage) whose grid is
/// not at rest in the current state, or a degenerate
/// rest fit / segment chart along the way.
fn warp_anchor(
    moc3: &Moc3,
    states: &[DeformerState],
    walked: &[usize],
    index: usize,
) -> Option<WarpAnchor> {
    let (rows, cols, current, rest) = match &states[index] {
        DeformerState::Warp {
            rows,
            cols,
            current,
            rest,
            ..
        } => (*rows, *cols, current, rest),
        _ => return None,
    };
    // The nearest rotation descendant is the last
    // rotation among the deformers below this stage.
    let mut rotation_at = None;
    for (position, &below) in walked.iter().enumerate() {
        if matches!(states[below], DeformerState::Rotation { .. }) {
            rotation_at = Some(position);
        }
    }
    let rotation_at = rotation_at?;
    let (mut origin_x, mut origin_y) = match &states[walked[rotation_at]] {
        DeformerState::Rotation {
            origin_x, origin_y, ..
        } => (*origin_x, *origin_y),
        _ => return None,
    };
    // Transport the origin up through the intervening
    // warps' rest stages; the configuration is verified
    // only when every one of them is at its rest grid.
    for &between in &walked[rotation_at + 1..] {
        match &states[between] {
            DeformerState::Warp {
                rows: rest_rows,
                cols: rest_cols,
                current: between_current,
                rest: between_rest,
                ..
            } => {
                if between_current != between_rest {
                    return None;
                }
                let pushed = warp_point(between_rest, *rest_rows, *rest_cols, origin_x, origin_y);
                origin_x = pushed.0;
                origin_y = pushed.1;
            }
            _ => return None,
        }
    }
    // The segment metric: the composed rest lattice
    // fits of the warps from this stage up to (but not
    // past) the first rotation ancestor, composed
    // outermost-first — the same walk the rotation
    // chart performs.
    let mut segment: Vec<usize> = Vec::new();
    let mut at = index as i32;
    let mut steps = 0_usize;
    while at >= 0 {
        if steps > moc3.deformers.len() {
            return None;
        }
        let ancestor = &moc3.deformers[at as usize];
        if ancestor.kind != 0 {
            break;
        }
        segment.push(at as usize);
        at = ancestor.parent_deformer;
        steps += 1;
    }
    let mut chart = [1.0_f32, 0.0, 0.0, 1.0];
    for &warp_index in segment.iter().rev() {
        match &states[warp_index] {
            DeformerState::Warp {
                rows: fit_rows,
                cols: fit_cols,
                rest: fit_rest,
                ..
            } => {
                chart = mat_mul(chart, lattice_linear(fit_rest, *fit_rows, *fit_cols));
            }
            _ => return None,
        }
    }
    if chart[3] == 0.0 {
        return None;
    }
    let ratio = chart[0] / chart[3];
    let kappa = ratio * ratio;
    let rest_fit = lattice_linear(rest, rows, cols);
    if rest_fit[0] == 0.0 {
        return None;
    }
    let shear = anchor_shear(current, rest, rows, cols, (origin_x, origin_y));
    let s = shear / rest_fit[0];
    let c = (1.0 - kappa * s * s).max(0.0).sqrt();
    let matrix = mat_mul(rest_fit, [c, s, -kappa * s, c]);
    let base = warp_point(current, rows, cols, origin_x, origin_y);
    Some(WarpAnchor {
        origin: (origin_x, origin_y),
        base,
        matrix,
    })
}

/// The anchor shear of a warp stage: the weighted
/// average of the current grid's x-displacement slopes
/// (displacement against the rest grid, per unit grid
/// fraction in y) over the anchor's cell row and the
/// two rows above it, sampled at the anchor's x. The
/// weights are the verified kernel of the module note:
/// with v the anchor's in-cell fraction in y, (5/6) v
/// on the anchor's cell, 5/6 - (5/6) max(0, v - 1/5)
/// on the row above, 1/6 - (5/6) min(v, 1/5) on the
/// row above that; rows outside the grid contribute
/// nothing.
fn anchor_shear(
    current: &[f32],
    rest: &[f32],
    rows: usize,
    cols: usize,
    origin: (f32, f32),
) -> f32 {
    let stride = cols + 1;
    let fx = origin.0 * cols as f32;
    let col = (fx.floor() as i64).clamp(0, cols as i64 - 1) as usize;
    let u = fx - col as f32;
    let dx_at = |row: usize| {
        let at = (row * stride + col) * 2;
        let low = current[at] - rest[at];
        let high = current[at + 2] - rest[at + 2];
        low + (high - low) * u
    };
    let t = (origin.1 * rows as f32).clamp(0.0, rows as f32);
    let cell = (t.floor() as i64).clamp(0, rows as i64 - 1);
    let v = (t - cell as f32).min(1.0);
    let taps = [
        (cell, (5.0 / 6.0) * v),
        (cell - 1, 5.0 / 6.0 - (5.0 / 6.0) * (v - 0.2).max(0.0)),
        (cell - 2, 1.0 / 6.0 - (5.0 / 6.0) * v.min(0.2)),
    ];
    let mut shear = 0.0_f32;
    for (at, weight) in taps {
        if at >= 0 && (at as usize) < rows {
            let at = at as usize;
            shear += weight * (dx_at(at + 1) - dx_at(at)) * rows as f32;
        }
    }
    shear
}

/// Map one point through a warp stage's anchor
/// transport: the affine map about the anchor.
fn anchor_warp_point(anchor: &WarpAnchor, x: f32, y: f32) -> (f32, f32) {
    let dx = x - anchor.origin.0;
    let dy = y - anchor.origin.1;
    (
        anchor.base.0 + anchor.matrix[0] * dx + anchor.matrix[1] * dy,
        anchor.base.1 + anchor.matrix[2] * dx + anchor.matrix[3] * dy,
    )
}

/// Bilinear interpolation over a quad ordered
/// (0,0), (1,0), (1,1), (0,1).
fn bilinear(quad: [(f32, f32); 4], u: f32, v: f32) -> (f32, f32) {
    let bottom = (
        quad[0].0 + (quad[1].0 - quad[0].0) * u,
        quad[0].1 + (quad[1].1 - quad[0].1) * u,
    );
    let top = (
        quad[3].0 + (quad[2].0 - quad[3].0) * u,
        quad[3].1 + (quad[2].1 - quad[3].1) * u,
    );
    (
        bottom.0 + (top.0 - bottom.0) * v,
        bottom.1 + (top.1 - bottom.1) * v,
    )
}

/// The least-squares affine fit of a warp grid against
/// its lattice coordinates ((c / cols, r / rows) per
/// point): the linear part only, as [a, b, c, d] mapping
/// (x, y) to (a x + b y, c x + d y). Fitted in f64; the
/// grids this runs on are near-perfect lattices on every
/// specimen, so the fit is near-exact there.
fn lattice_linear(grid: &[f32], rows: usize, cols: usize) -> [f32; 4] {
    let (mut sx, mut sy, mut su, mut sv) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let count = ((rows + 1) * (cols + 1)) as f64;
    for row in 0..=rows {
        for col in 0..=cols {
            let at = row * (cols + 1) + col;
            sx += (col as f64) / (cols as f64);
            sy += (row as f64) / (rows as f64);
            su += grid[at * 2] as f64;
            sv += grid[at * 2 + 1] as f64;
        }
    }
    let (mx, my, mu, mv) = (sx / count, sy / count, su / count, sv / count);
    let (mut sxx, mut syy, mut sxy) = (0.0_f64, 0.0_f64, 0.0_f64);
    let (mut sxu, mut syu, mut sxv, mut syv) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    for row in 0..=rows {
        for col in 0..=cols {
            let at = row * (cols + 1) + col;
            let dx = (col as f64) / (cols as f64) - mx;
            let dy = (row as f64) / (rows as f64) - my;
            let du = grid[at * 2] as f64 - mu;
            let dv = grid[at * 2 + 1] as f64 - mv;
            sxx += dx * dx;
            syy += dy * dy;
            sxy += dx * dy;
            sxu += dx * du;
            syu += dy * du;
            sxv += dx * dv;
            syv += dy * dv;
        }
    }
    let determinant = sxx * syy - sxy * sxy;
    if determinant.abs() < 1e-12 {
        return [0.0; 4];
    }
    [
        ((sxu * syy - syu * sxy) / determinant) as f32,
        ((syu * sxx - sxu * sxy) / determinant) as f32,
        ((sxv * syy - syv * sxy) / determinant) as f32,
        ((syv * sxx - sxv * sxy) / determinant) as f32,
    ]
}

/// Compose two linear maps: `mat_mul(m, n)` applies `n`
/// first, then `m`. Maps are [a, b, c, d] as in
/// `lattice_linear`.
fn mat_mul(m: [f32; 4], n: [f32; 4]) -> [f32; 4] {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
    ]
}

/// Invert a linear map, or None when it is
/// (near-)singular.
fn mat_inverse(m: [f32; 4]) -> Option<[f32; 4]> {
    let determinant = m[0] * m[3] - m[1] * m[2];
    if determinant.abs() < 1e-12 {
        return None;
    }
    Some([
        m[3] / determinant,
        -m[1] / determinant,
        -m[2] / determinant,
        m[0] / determinant,
    ])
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
