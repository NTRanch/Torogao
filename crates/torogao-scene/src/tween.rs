//! A deterministic Tween: the runtime form of Godot's
//! `create_tween()` — property tweens, intervals, and
//! callbacks chained in sequence or in parallel, eased by the
//! transition/ease curve pairs the format names.
//!
//! A tween is data plus a clock. The host advances it with
//! explicit dt steps against the tree; the same step sequence
//! yields the same values and the same callback order, bit for
//! bit. Callbacks are delivered as events (a tag the host
//! interprets), never as closures — the core holds no host
//! code.

use crate::tree::{NodeId, SceneError, SceneTree};
use crate::value::Value;

/// Transition curve families (Godot's `Tween::TransitionType`,
/// by the numbers the API uses).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transition {
    Linear,
    Sine,
    Quint,
    Quart,
    Quad,
    Expo,
    Elastic,
    Cubic,
    Circ,
    Bounce,
    Back,
    Spring,
}

/// Ease direction (Godot's `Tween::EaseType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    In,
    Out,
    InOut,
    OutIn,
}

/// Evaluate a transition/ease pair at `t` in [0, 1]. The
/// formulas are the standard easing equations Godot documents
/// for these names.
pub fn ease(transition: Transition, ease: Ease, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    // Every easing curve in this family passes exactly through
    // (0, 0) and (1, 1); snap the endpoints so float rounding
    // in the polynomial forms cannot drift them.
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    match transition {
        Transition::Linear => t,
        Transition::Sine => match ease {
            Ease::In => 1.0 - (t * std::f64::consts::FRAC_PI_2).cos(),
            Ease::Out => (t * std::f64::consts::FRAC_PI_2).sin(),
            Ease::InOut => -((std::f64::consts::PI * t).cos() - 1.0) / 2.0,
            Ease::OutIn => out_in(t, |x| (x * std::f64::consts::FRAC_PI_2).sin()),
        },
        Transition::Quad => poly(2.0, ease, t),
        Transition::Cubic => poly(3.0, ease, t),
        Transition::Quart => poly(4.0, ease, t),
        Transition::Quint => poly(5.0, ease, t),
        Transition::Expo => match ease {
            Ease::In => {
                if t <= 0.0 {
                    0.0
                } else {
                    2f64.powf(10.0 * t - 10.0)
                }
            }
            Ease::Out => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2f64.powf(-10.0 * t)
                }
            }
            Ease::InOut => {
                if t <= 0.0 {
                    0.0
                } else if t >= 1.0 {
                    1.0
                } else if t < 0.5 {
                    2f64.powf(20.0 * t - 10.0) / 2.0
                } else {
                    (2.0 - 2f64.powf(-20.0 * t + 10.0)) / 2.0
                }
            }
            Ease::OutIn => out_in(t, |x| 1.0 - 2f64.powf(-10.0 * x)),
        },
        Transition::Circ => match ease {
            Ease::In => 1.0 - (1.0 - t * t).sqrt(),
            Ease::Out => (1.0 - (t - 1.0) * (t - 1.0)).sqrt(),
            Ease::InOut => {
                if t < 0.5 {
                    (1.0 - (1.0 - 2.0 * t).powi(2).max(0.0).sqrt()) / 2.0
                } else {
                    ((1.0 - (-2.0 * t + 2.0).powi(2)).max(0.0).sqrt() + 1.0) / 2.0
                }
            }
            Ease::OutIn => out_in(t, |x| (1.0 - (x - 1.0) * (x - 1.0)).sqrt()),
        },
        Transition::Back => {
            const C1: f64 = 1.70158;
            const C3: f64 = C1 + 1.0;
            match ease {
                Ease::In => C3 * t * t * t - C1 * t * t,
                Ease::Out => 1.0 + C3 * (t - 1.0).powi(3) + C1 * (t - 1.0).powi(2),
                Ease::InOut => {
                    const C2: f64 = C1 * 1.525;
                    if t < 0.5 {
                        ((2.0 * t).powi(2) * ((C2 + 1.0) * 2.0 * t - C2)) / 2.0
                    } else {
                        ((2.0 * t - 2.0).powi(2) * ((C2 + 1.0) * (2.0 * t - 2.0) + C2) + 2.0) / 2.0
                    }
                }
                Ease::OutIn => out_in(t, |x| 1.0 + C3 * (x - 1.0).powi(3) + C1 * (x - 1.0).powi(2)),
            }
        }
        Transition::Bounce => match ease {
            Ease::Out => bounce_out(t),
            Ease::In => 1.0 - bounce_out(1.0 - t),
            Ease::InOut => {
                if t < 0.5 {
                    (1.0 - bounce_out(1.0 - 2.0 * t)) / 2.0
                } else {
                    (1.0 + bounce_out(2.0 * t - 1.0)) / 2.0
                }
            }
            Ease::OutIn => out_in(t, bounce_out),
        },
        Transition::Elastic => match ease {
            Ease::Out => elastic_out(t),
            Ease::In => 1.0 - elastic_out(1.0 - t),
            Ease::InOut => {
                if t < 0.5 {
                    (1.0 - elastic_out(1.0 - 2.0 * t)) / 2.0
                } else {
                    (1.0 + elastic_out(2.0 * t - 1.0)) / 2.0
                }
            }
            Ease::OutIn => out_in(t, elastic_out),
        },
        Transition::Spring => {
            // A damped spring approximation of Godot's spring
            // transition (its exact solver is a physics
            // integration; this closed form matches the curve's
            // endpoints and overshoot character).
            if t >= 1.0 {
                1.0
            } else {
                1.0 - (-6.0 * t).exp() * (8.0 * t * std::f64::consts::PI).cos()
            }
        }
    }
}

fn poly(power: f64, ease: Ease, t: f64) -> f64 {
    match ease {
        Ease::In => t.powf(power),
        Ease::Out => 1.0 - (1.0 - t).powf(power),
        Ease::InOut => {
            if t < 0.5 {
                2f64.powf(power - 1.0) * t.powf(power)
            } else {
                1.0 - (-2.0 * t + 2.0).powf(power) / 2.0
            }
        }
        Ease::OutIn => out_in(t, |x| 1.0 - (1.0 - x).powf(power)),
    }
}

fn out_in(t: f64, out_fn: impl Fn(f64) -> f64) -> f64 {
    if t < 0.5 {
        out_fn(2.0 * t) / 2.0
    } else {
        (1.0 + (1.0 - out_fn(2.0 * (1.0 - t)))) / 2.0
    }
}

fn bounce_out(t: f64) -> f64 {
    const N1: f64 = 7.5625;
    const D1: f64 = 2.75;
    if t < 1.0 / D1 {
        N1 * t * t
    } else if t < 2.0 / D1 {
        let t = t - 1.5 / D1;
        N1 * t * t + 0.75
    } else if t < 2.5 / D1 {
        let t = t - 2.25 / D1;
        N1 * t * t + 0.9375
    } else {
        let t = t - 2.625 / D1;
        N1 * t * t + 0.984375
    }
}

fn elastic_out(t: f64) -> f64 {
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        let c4 = 2.0 * std::f64::consts::PI / 3.0;
        2f64.powf(-10.0 * t) * ((t * 10.0 - 0.75) * c4).sin() + 1.0
    }
}

/// One step of a tween.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Property {
        node: NodeId,
        property: String,
        sub: Option<String>,
        to: Value,
        duration: f64,
        transition: Transition,
        ease: Ease,
        delay: f64,
    },
    Interval {
        duration: f64,
    },
    Callback {
        tag: String,
    },
}

/// A callback a running tween reached, delivered to the host.
#[derive(Clone, Debug, PartialEq)]
pub enum TweenEvent {
    Callback { tag: String },
    Finished,
}

/// A running tween: an ordered chain of steps, each step
/// either sequential (the default) or parallel with the
/// previous step.
#[derive(Clone, Debug, Default)]
pub struct Tween {
    steps: Vec<(Step, bool)>, // (step, parallel_with_previous)
    // Runtime state.
    group_start: f64,
    elapsed_in_group: f64,
    current_group: usize,
    started_props: Vec<Option<Value>>,
    running: bool,
    events: Vec<TweenEvent>,
}

impl Tween {
    pub fn new() -> Tween {
        Tween {
            running: true,
            ..Tween::default()
        }
    }

    fn push(&mut self, step: Step, parallel: bool) {
        self.steps.push((step, parallel));
        self.started_props.push(None);
    }

    /// Tween `node`'s property to `to` over `duration`
    /// seconds. The start value is captured when the step
    /// begins, not when the tween is built (Godot's contract).
    pub fn tween_property(
        &mut self,
        node: NodeId,
        property: &str,
        to: Value,
        duration: f64,
    ) -> &mut Tween {
        let (property_name, sub) = match property.split_once(':') {
            Some((p, s)) => (p.to_string(), Some(s.to_string())),
            None => (property.to_string(), None),
        };
        self.push(
            Step::Property {
                node,
                property: property_name,
                sub,
                to,
                duration: duration.max(0.0),
                transition: Transition::Linear,
                ease: Ease::InOut,
                delay: 0.0,
            },
            false,
        );
        self
    }

    /// Wait `duration` seconds before the next step.
    pub fn tween_interval(&mut self, duration: f64) -> &mut Tween {
        self.push(
            Step::Interval {
                duration: duration.max(0.0),
            },
            false,
        );
        self
    }

    /// Deliver a callback event with this tag when reached.
    pub fn tween_callback(&mut self, tag: &str) -> &mut Tween {
        self.push(
            Step::Callback {
                tag: tag.to_string(),
            },
            false,
        );
        self
    }

    /// Make the most recently added step run in parallel with
    /// the previous one.
    pub fn parallel(&mut self) -> &mut Tween {
        if let Some(last) = self.steps.last_mut() {
            last.1 = true;
        }
        self
    }

    /// Set the transition/ease/delay of the most recently
    /// added property step.
    pub fn set_trans(&mut self, transition: Transition, ease: Ease) -> &mut Tween {
        if let Some((
            Step::Property {
                transition: tr,
                ease: e,
                ..
            },
            _,
        )) = self.steps.last_mut()
        {
            *tr = transition;
            *e = ease;
        }
        self
    }

    pub fn set_delay(&mut self, delay: f64) -> &mut Tween {
        if let Some((Step::Property { delay: d, .. }, _)) = self.steps.last_mut() {
            *d = delay.max(0.0);
        }
        self
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn kill(&mut self) {
        self.running = false;
    }

    /// The step groups: maximal runs where each step after the
    /// first is marked parallel. A group's duration is the max
    /// of its steps' durations (property duration + delay, or
    /// interval duration; callbacks are instantaneous).
    fn group_bounds(&self) -> Vec<(usize, usize, f64)> {
        let mut groups = Vec::new();
        let mut i = 0;
        while i < self.steps.len() {
            let start = i;
            let mut duration = step_duration(&self.steps[i].0);
            i += 1;
            while i < self.steps.len() && self.steps[i].1 {
                duration = duration.max(step_duration(&self.steps[i].0));
                i += 1;
            }
            groups.push((start, i, duration));
        }
        groups
    }

    /// Advance the tween by `dt` seconds against the tree.
    pub fn advance(&mut self, tree: &mut SceneTree, dt: f64) {
        if !self.running || dt <= 0.0 {
            return;
        }
        let groups = self.group_bounds();
        if self.current_group >= groups.len() {
            self.running = false;
            return;
        }
        self.elapsed_in_group += dt;
        let (start, end, group_duration) = groups[self.current_group];
        // Apply every step in the group at the group's elapsed
        // time (clamped to the group's duration).
        let t = self.elapsed_in_group.min(group_duration);
        for idx in start..end {
            self.apply_step(tree, idx, t);
        }
        if self.elapsed_in_group >= group_duration {
            // Fire any callbacks in this group not yet fired,
            // then move on.
            for idx in start..end {
                if let Step::Callback { tag } = &self.steps[idx].0 {
                    self.events.push(TweenEvent::Callback { tag: tag.clone() });
                }
            }
            self.current_group += 1;
            self.elapsed_in_group = 0.0;
            self.group_start += group_duration;
            if self.current_group >= groups.len() {
                self.running = false;
                self.events.push(TweenEvent::Finished);
            }
        }
    }

    fn apply_step(&mut self, tree: &mut SceneTree, idx: usize, t: f64) {
        let (step, _) = self.steps[idx].clone();
        match step {
            Step::Property {
                node,
                property,
                sub,
                to,
                duration,
                transition,
                ease: ease_mode,
                delay,
            } => {
                if t < delay {
                    return;
                }
                if self.started_props[idx].is_none() {
                    let current = read_prop_path(tree, node, &property, sub.as_deref())
                        .unwrap_or_else(|| to.clone());
                    self.started_props[idx] = Some(current);
                }
                let from = self.started_props[idx].clone().expect("captured above");
                let w = if duration <= 0.0 {
                    1.0
                } else {
                    ease(transition, ease_mode, (t - delay) / duration)
                };
                let value = from.interpolate(&to, w);
                let _ = tree.set_prop_path(node, &property, sub.as_deref(), value);
            }
            Step::Interval { .. } | Step::Callback { .. } => {}
        }
    }

    /// Drain the queued events.
    pub fn take_events(&mut self) -> Vec<TweenEvent> {
        std::mem::take(&mut self.events)
    }
}

fn step_duration(step: &Step) -> f64 {
    match step {
        Step::Property {
            duration, delay, ..
        } => duration + delay,
        Step::Interval { duration } => *duration,
        Step::Callback { .. } => 0.0,
    }
}

/// Read a (possibly sub-addressed) property for capture.
fn read_prop_path(
    tree: &SceneTree,
    node: NodeId,
    property: &str,
    sub: Option<&str>,
) -> Option<Value> {
    let base = tree.get_prop(node, property)?.clone();
    let Some(sub) = sub else {
        return Some(base);
    };
    let component = match (&base, sub) {
        (Value::Vector2(v), "x") => v.x,
        (Value::Vector2(v), "y") => v.y,
        (Value::Vector3(v), "x") => v[0],
        (Value::Vector3(v), "y") => v[1],
        (Value::Vector3(v), "z") => v[2],
        (Value::Colour(c), "r") => c.r,
        (Value::Colour(c), "g") => c.g,
        (Value::Colour(c), "b") => c.b,
        (Value::Colour(c), "a") => c.a,
        _ => return None,
    };
    Some(Value::Float(component))
}

/// A scene error helper for hosts building tweens against
/// paths: resolve `path` from `base` or fail by name.
pub fn resolve_or_err(tree: &SceneTree, base: NodeId, path: &str) -> Result<NodeId, SceneError> {
    tree.get_node_from(base, path)
        .ok_or_else(|| SceneError::NodeNotFound {
            path: path.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Vec2;

    #[test]
    fn easing_endpoints_are_exact() {
        for (tr, e) in [
            (Transition::Linear, Ease::InOut),
            (Transition::Quad, Ease::Out),
            (Transition::Cubic, Ease::In),
            (Transition::Sine, Ease::InOut),
            (Transition::Expo, Ease::Out),
            (Transition::Circ, Ease::In),
            (Transition::Back, Ease::Out),
            (Transition::Bounce, Ease::Out),
        ] {
            assert_eq!(ease(tr, e, 0.0), 0.0, "{tr:?}/{e:?} at 0");
            assert_eq!(ease(tr, e, 1.0), 1.0, "{tr:?}/{e:?} at 1");
        }
    }

    #[test]
    fn tween_moves_a_property_and_finishes() {
        // Build a tree through the scene pipeline.
        let text = "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node2D\"]\n\n[node name=\"Box\" type=\"Node2D\" parent=\".\"]\nposition = Vector2(0, 0)\n";
        let raw = crate::text::parse(text).expect("parse");
        let crate::scene::FileDef::Scene(def) = crate::scene::define(&raw).expect("define") else {
            panic!("scene")
        };
        let registry = crate::registry::Registry::new();
        let mut tree = SceneTree::new();
        tree.instantiate(&def, &registry).expect("instantiate");
        let box_node = tree.get_node("Box").expect("box");
        let mut tween = Tween::new();
        tween.tween_property(
            box_node,
            "position",
            Value::Vector2(Vec2 { x: 10.0, y: 0.0 }),
            1.0,
        );
        tween.advance(&mut tree, 0.5);
        assert_eq!(
            tree.get_prop(box_node, "position"),
            Some(&Value::Vector2(Vec2 { x: 5.0, y: 0.0 }))
        );
        tween.advance(&mut tree, 0.5);
        assert!(!tween.is_running());
        assert_eq!(
            tree.get_prop(box_node, "position"),
            Some(&Value::Vector2(Vec2 { x: 10.0, y: 0.0 }))
        );
    }

    #[test]
    fn callbacks_fire_in_order() {
        let mut tween = Tween::new();
        tween.tween_interval(0.1);
        tween.tween_callback("first");
        tween.tween_interval(0.1);
        tween.tween_callback("second");
        let mut tree = SceneTree::new();
        tween.advance(&mut tree, 0.1);
        tween.advance(&mut tree, 0.1);
        tween.advance(&mut tree, 0.1);
        tween.advance(&mut tree, 0.1);
        let tags: Vec<String> = tween
            .take_events()
            .into_iter()
            .filter_map(|e| match e {
                TweenEvent::Callback { tag } => Some(tag),
                _ => None,
            })
            .collect();
        assert_eq!(tags, vec!["first".to_string(), "second".to_string()]);
    }
}
