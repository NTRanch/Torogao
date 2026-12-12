//! Transition easing: the classic Penner equations, in the catalogue
//! shape of the studied tween resource (TransitionType × EaseType, as
//! implemented by Godot's `Tween.interpolate_value`).
//!
//! Every function is pure, takes `t` clamped to [0, 1], and returns
//! the interpolation factor. Overshooting transitions (BACK, ELASTIC,
//! BOUNCE) may return factors outside [0, 1] mid-flight by design;
//! endpoints are exact: f(0) = 0 and f(1) = 1 for every combination.

use std::f64::consts::PI;

/// The transition curve family (studied: `tween_resource.gd`,
/// `TransitionType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
}

impl Transition {
    /// The format-file name of this transition.
    pub fn name(self) -> &'static str {
        match self {
            Transition::Linear => "linear",
            Transition::Sine => "sine",
            Transition::Quint => "quint",
            Transition::Quart => "quart",
            Transition::Quad => "quad",
            Transition::Expo => "expo",
            Transition::Elastic => "elastic",
            Transition::Cubic => "cubic",
            Transition::Circ => "circ",
            Transition::Bounce => "bounce",
            Transition::Back => "back",
        }
    }

    /// Parse a format-file transition name.
    pub fn from_name(name: &str) -> Option<Transition> {
        Some(match name {
            "linear" => Transition::Linear,
            "sine" => Transition::Sine,
            "quint" => Transition::Quint,
            "quart" => Transition::Quart,
            "quad" => Transition::Quad,
            "expo" => Transition::Expo,
            "elastic" => Transition::Elastic,
            "cubic" => Transition::Cubic,
            "circ" => Transition::Circ,
            "bounce" => Transition::Bounce,
            "back" => Transition::Back,
            _ => return None,
        })
    }
}

/// The ease direction (studied: `tween_resource.gd`, `EaseType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ease {
    In,
    Out,
    InOut,
    OutIn,
}

impl Ease {
    /// The format-file name of this ease.
    pub fn name(self) -> &'static str {
        match self {
            Ease::In => "in",
            Ease::Out => "out",
            Ease::InOut => "in-out",
            Ease::OutIn => "out-in",
        }
    }

    /// Parse a format-file ease name.
    pub fn from_name(name: &str) -> Option<Ease> {
        Some(match name {
            "in" => Ease::In,
            "out" => Ease::Out,
            "in-out" => Ease::InOut,
            "out-in" => Ease::OutIn,
            _ => return None,
        })
    }
}

/// Evaluate the easing factor for `t` in [0, 1] (clamped).
/// The endpoints are exact by construction: the equations are
/// evaluated only on the open interval, because transcendental
/// evaluations at the endpoints round (e.g. `1 - cos(PI/2)` is
/// 0.9999999999999999, not 1) and a completed transition must land
/// exactly on its destination.
pub fn ease_factor(transition: Transition, ease: Ease, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 {
        return 0.0;
    }
    if t == 1.0 {
        return 1.0;
    }
    match ease {
        Ease::In => ease_in(transition, t),
        Ease::Out => ease_out(transition, t),
        Ease::InOut => ease_in_out(transition, t),
        Ease::OutIn => {
            if t < 0.5 {
                ease_out(transition, t * 2.0) * 0.5
            } else {
                0.5 + ease_in(transition, t * 2.0 - 1.0) * 0.5
            }
        }
    }
}

fn ease_in(transition: Transition, t: f64) -> f64 {
    match transition {
        Transition::Linear => t,
        Transition::Sine => 1.0 - (t * PI * 0.5).cos(),
        Transition::Quad => t * t,
        Transition::Cubic => t * t * t,
        Transition::Quart => t * t * t * t,
        Transition::Quint => t * t * t * t * t,
        Transition::Expo => {
            if t == 0.0 {
                0.0
            } else {
                (10.0 * t - 10.0).exp2()
            }
        }
        Transition::Circ => 1.0 - (1.0 - t * t).sqrt(),
        Transition::Back => {
            const C1: f64 = 1.70158;
            const C3: f64 = C1 + 1.0;
            C3 * t * t * t - C1 * t * t
        }
        Transition::Bounce => 1.0 - ease_out(Transition::Bounce, 1.0 - t),
        Transition::Elastic => {
            const C4: f64 = 2.0 * PI / 3.0;
            if t == 0.0 {
                0.0
            } else if t == 1.0 {
                1.0
            } else {
                -(10.0 * t - 10.0).exp2() * ((10.0 * t - 10.75) * C4).sin()
            }
        }
    }
}

fn ease_out(transition: Transition, t: f64) -> f64 {
    match transition {
        Transition::Linear => t,
        Transition::Sine => (t * PI * 0.5).sin(),
        Transition::Quad => 1.0 - (1.0 - t) * (1.0 - t),
        Transition::Cubic => 1.0 - (1.0 - t).powi(3),
        Transition::Quart => 1.0 - (1.0 - t).powi(4),
        Transition::Quint => 1.0 - (1.0 - t).powi(5),
        Transition::Expo => {
            if t == 1.0 {
                1.0
            } else {
                1.0 - (-10.0 * t).exp2()
            }
        }
        Transition::Circ => (1.0 - (t - 1.0) * (t - 1.0)).sqrt(),
        Transition::Back => {
            const C1: f64 = 1.70158;
            const C3: f64 = C1 + 1.0;
            1.0 + C3 * (t - 1.0).powi(3) + C1 * (t - 1.0).powi(2)
        }
        Transition::Bounce => bounce_out(t),
        Transition::Elastic => {
            const C4: f64 = 2.0 * PI / 3.0;
            if t == 0.0 {
                0.0
            } else if t == 1.0 {
                1.0
            } else {
                (-10.0 * t).exp2() * ((10.0 * t - 0.75) * C4).sin() + 1.0
            }
        }
    }
}

fn ease_in_out(transition: Transition, t: f64) -> f64 {
    match transition {
        Transition::Linear => t,
        Transition::Sine => -((PI * t).cos() - 1.0) * 0.5,
        Transition::Quad => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) * 0.5
            }
        }
        Transition::Cubic => {
            if t < 0.5 {
                4.0 * t * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
            }
        }
        Transition::Quart => {
            if t < 0.5 {
                8.0 * t.powi(4)
            } else {
                1.0 - (-2.0 * t + 2.0).powi(4) * 0.5
            }
        }
        Transition::Quint => {
            if t < 0.5 {
                16.0 * t.powi(5)
            } else {
                1.0 - (-2.0 * t + 2.0).powi(5) * 0.5
            }
        }
        Transition::Expo => {
            if t == 0.0 {
                0.0
            } else if t == 1.0 {
                1.0
            } else if t < 0.5 {
                (20.0 * t - 10.0).exp2() * 0.5
            } else {
                (2.0 - (-20.0 * t + 10.0).exp2()) * 0.5
            }
        }
        Transition::Circ => {
            if t < 0.5 {
                (1.0 - (1.0 - (2.0 * t).powi(2)).sqrt()) * 0.5
            } else {
                ((1.0 - (-2.0 * t + 2.0).powi(2)).sqrt() + 1.0) * 0.5
            }
        }
        Transition::Back => {
            const C1: f64 = 1.70158;
            const C2: f64 = C1 * 1.525;
            if t < 0.5 {
                ((2.0 * t).powi(2) * ((C2 + 1.0) * 2.0 * t - C2)) * 0.5
            } else {
                ((2.0 * t - 2.0).powi(2) * ((C2 + 1.0) * (2.0 * t - 2.0) + C2) + 2.0) * 0.5
            }
        }
        Transition::Bounce => {
            if t < 0.5 {
                (1.0 - ease_out(Transition::Bounce, 1.0 - 2.0 * t)) * 0.5
            } else {
                (1.0 + ease_out(Transition::Bounce, 2.0 * t - 1.0)) * 0.5
            }
        }
        Transition::Elastic => {
            const C5: f64 = 2.0 * PI / 4.5;
            if t == 0.0 {
                0.0
            } else if t == 1.0 {
                1.0
            } else if t < 0.5 {
                -((20.0 * t - 10.0).exp2() * ((20.0 * t - 11.125) * C5).sin()) * 0.5
            } else {
                ((-20.0 * t + 10.0).exp2() * ((20.0 * t - 11.125) * C5).sin()) * 0.5 + 1.0
            }
        }
    }
}

fn bounce_out(t: f64) -> f64 {
    const N1: f64 = 7.5625;
    const D1: f64 = 2.75;
    if t < 1.0 / D1 {
        N1 * t * t
    } else if t < 2.0 / D1 {
        let u = t - 1.5 / D1;
        N1 * u * u + 0.75
    } else if t < 2.5 / D1 {
        let u = t - 2.25 / D1;
        N1 * u * u + 0.9375
    } else {
        let u = t - 2.625 / D1;
        N1 * u * u + 0.984375
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_TRANSITIONS: [Transition; 11] = [
        Transition::Linear,
        Transition::Sine,
        Transition::Quint,
        Transition::Quart,
        Transition::Quad,
        Transition::Expo,
        Transition::Elastic,
        Transition::Cubic,
        Transition::Circ,
        Transition::Bounce,
        Transition::Back,
    ];
    const ALL_EASES: [Ease; 4] = [Ease::In, Ease::Out, Ease::InOut, Ease::OutIn];

    #[test]
    fn endpoints_are_exact_for_all_combinations() {
        for transition in ALL_TRANSITIONS {
            for ease in ALL_EASES {
                assert_eq!(
                    ease_factor(transition, ease, 0.0),
                    0.0,
                    "{transition:?}/{ease:?}"
                );
                assert_eq!(
                    ease_factor(transition, ease, 1.0),
                    1.0,
                    "{transition:?}/{ease:?}"
                );
            }
        }
    }

    #[test]
    fn anchor_values() {
        // Hand-computed anchors from the Penner equations.
        assert_eq!(ease_factor(Transition::Linear, Ease::InOut, 0.37), 0.37);
        assert_eq!(ease_factor(Transition::Quad, Ease::In, 0.5), 0.25);
        assert_eq!(ease_factor(Transition::Cubic, Ease::Out, 0.5), 0.875);
        let sine_mid = ease_factor(Transition::Sine, Ease::InOut, 0.5);
        assert!((sine_mid - 0.5).abs() < 1e-15, "{sine_mid}");
        let bounce_end = ease_factor(Transition::Bounce, Ease::Out, 0.99);
        assert!(
            bounce_end > 0.98 && bounce_end <= 1.0 + 1e-12,
            "{bounce_end}"
        );
        // BACK overshoots above 1 mid-flight on the out ease.
        let back_mid = ease_factor(Transition::Back, Ease::Out, 0.7);
        assert!(back_mid > 1.0, "{back_mid}");
    }

    #[test]
    fn names_round_trip() {
        for transition in ALL_TRANSITIONS {
            assert_eq!(Transition::from_name(transition.name()), Some(transition));
        }
        for ease in ALL_EASES {
            assert_eq!(Ease::from_name(ease.name()), Some(ease));
        }
    }
}
