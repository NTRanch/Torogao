//! Census: the mechanical comparison two curve sets answer to.
//!
//! A round trip (core -> editor bake -> editor census export ->
//! core) passes only when the channel sets are identical and
//! every shared channel's drift is within tolerance. Channels
//! present on one side only are listed by name — that list is
//! the "zero channels dropped silently" evidence.

use serde::Serialize;

use crate::curves::CurveSet;

#[derive(Debug, Serialize)]
pub struct CensusReport {
    pub only_in_a: Vec<String>,
    pub only_in_b: Vec<String>,
    /// (channel, max abs drift) for shared channels, worst first.
    pub drift: Vec<(String, f32)>,
    pub max_drift: f32,
    pub tolerance: f32,
    pub pass: bool,
}

pub fn census(a: &CurveSet, b: &CurveSet, tolerance: f32) -> CensusReport {
    let mut only_in_a: Vec<String> = Vec::new();
    let mut only_in_b: Vec<String> = Vec::new();
    let mut drift: Vec<(String, f32)> = Vec::new();

    for ch in &a.channels {
        match b.channel(&ch.name) {
            None => only_in_a.push(ch.name.clone()),
            Some(other) => {
                let mut max = 0.0f32;
                for (x, y) in ch.values.iter().zip(other.values.iter()) {
                    let d = (x - y).abs();
                    if d > max {
                        max = d;
                    }
                }
                drift.push((ch.name.clone(), max));
            }
        }
    }
    for ch in &b.channels {
        if a.channel(&ch.name).is_none() {
            only_in_b.push(ch.name.clone());
        }
    }
    drift.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
    let max_drift = drift.first().map(|d| d.1).unwrap_or(0.0);
    let pass = only_in_a.is_empty()
        && only_in_b.is_empty()
        && a.frame_count == b.frame_count
        && max_drift <= tolerance;
    CensusReport {
        only_in_a,
        only_in_b,
        drift,
        max_drift,
        tolerance,
        pass,
    }
}
