//! The synthetic fixture: an estate-authored drive signal for
//! gating the bridge's own machinery.
//!
//! This is NOT Audio2Face output and never claims to be. It is a
//! deterministic, hand-shaped performance — a syllable envelope on
//! the jaw, timed blinks, a smile arc, a brow raise, a gaze sweep
//! — used to prove the importer, the adapters and the census on
//! data whose ground truth is known exactly. The real proposer's
//! anime-face quality is a separate, eye-gated question; the
//! fixture answers only "does the bridge move what it is told to
//! move, where it is told to move it".
//!
//! SFW by construction: the fixture encodes no performance of any
//! real line; the companion test WAV is a synthetic sentence
//! rendered by estate TTS at gate time, filed beside the fixture.

use crate::curves::{ARKIT_52, BONE_CHANNELS, Channel, ChannelKind, CurveSet, Provenance};
use crate::error::BridgeError;

pub const FIXTURE_FPS: u32 = 30;
pub const FIXTURE_FRAMES: usize = 90; // 3.0 s at 30 fps

fn put(
    values: &mut std::collections::BTreeMap<String, Vec<f32>>,
    name: &str,
    frame: usize,
    v: f32,
) {
    values
        .get_mut(name)
        .unwrap_or_else(|| panic!("fixture channel {name} not seeded"))[frame] = v;
}

fn envelope(t: f32, start: f32, end: f32, peak: f32) -> f32 {
    if t < start || t > end {
        0.0
    } else {
        let mid = (start + end) / 2.0;
        let half = (end - start) / 2.0;
        let x = (t - mid) / half; // -1..1
        peak * (1.0 - x * x).max(0.0)
    }
}

/// A 3-second performance at 30 fps:
/// - 0.2–2.6 s: syllable train on jawOpen (5 syllables, 2 Hz-ish)
///   with mouthClose counter-phase and a funnel/pucker alternation.
/// - 0.9 s and 2.1 s: 4-frame blinks (both eyes).
/// - 1.2–2.8 s: smile arc rising to 0.8, cheeks squinting along.
/// - 2.2–2.9 s: browInnerUp + outer brow raise (the "oh!" beat).
/// - gaze: eyes pitch down->up across the whole take (bone
///   channels — see the axis note at the sweep), jaw bone
///   counter-rotates slightly with jawOpen.
pub fn fixture() -> Result<CurveSet, BridgeError> {
    let n = FIXTURE_FRAMES;
    let mut set = CurveSet::new(
        FIXTURE_FPS,
        n,
        Provenance {
            source: "synthetic-fixture".into(),
            source_detail: "torogao-a2f-bridge fixture v1 (estate-authored drive signal; NOT Audio2Face output)".into(),
            input_sha256: "fixture-v1".into(),
            converter: format!("torogao-a2f-bridge {}", env!("CARGO_PKG_VERSION")),
        },
    );

    let mut values: std::collections::BTreeMap<String, Vec<f32>> =
        std::collections::BTreeMap::new();
    for name in ARKIT_52 {
        values.insert(name.to_string(), vec![0.0; n]);
    }
    for name in BONE_CHANNELS {
        values.insert(name.to_string(), vec![0.0; n]);
    }

    for f in 0..n {
        let t = f as f32 / FIXTURE_FPS as f32;
        // Syllable train: five gaussian-ish bumps.
        let mut jaw = 0.0f32;
        for s in 0..5 {
            let c = 0.45 + 0.45 * s as f32;
            jaw += envelope(t, c - 0.16, c + 0.16, 0.75);
        }
        jaw = jaw.min(1.0);
        put(&mut values, "jawOpen", f, jaw);
        put(&mut values, "mouthClose", f, (0.55 * jaw).min(1.0));
        put(&mut values, "mouthFunnel", f, envelope(t, 0.8, 1.3, 0.6));
        put(&mut values, "mouthPucker", f, envelope(t, 1.7, 2.2, 0.6));
        // Blinks: 4-frame pulses at 0.9 s and 2.1 s.
        for c in [27usize, 63usize] {
            if f >= c && f < c + 4 {
                let ph = [0.4, 1.0, 1.0, 0.4][f - c];
                put(&mut values, "eyeBlinkLeft", f, ph);
                put(&mut values, "eyeBlinkRight", f, ph);
            }
        }
        // Smile arc.
        let smile = envelope(t, 1.2, 2.95, 0.8);
        put(&mut values, "mouthSmileLeft", f, smile);
        put(&mut values, "mouthSmileRight", f, smile);
        put(&mut values, "cheekSquintLeft", f, smile * 0.5);
        put(&mut values, "cheekSquintRight", f, smile * 0.5);
        // Brow beat.
        let brow = envelope(t, 2.2, 2.95, 0.7);
        put(&mut values, "browInnerUp", f, brow);
        put(&mut values, "browOuterUpLeft", f, brow * 0.8);
        put(&mut values, "browOuterUpRight", f, brow * 0.8);
        put(&mut values, "eyeWideLeft", f, brow * 0.6);
        put(&mut values, "eyeWideRight", f, brow * 0.6);
        // Gaze sweep on the bone channels: -0.3 .. +0.3 rad.
        //
        // AXIS SEMANTICS — measured, never re-derive from the
        // channel names. The registry's per-eye pair is
        // (rotation.x, rotation.y); which component carries gaze
        // depends on the rig's eye-bone orientation. The bridge
        // test face (adapters/blender/a2f_testface.py) points its
        // eye bones forward, local Y along the gaze axis: there
        // rotation.x is pitch — real gaze travel — and
        // rotation.y is roll about the gaze axis, which displaces
        // the iris not at all (measured 0.00° at +0.3 rad; see
        // GAZE-SOURCE-20261205.md §1). This sweep therefore rides
        // rotation.x. On vertical eye bones (local Y up — e.g.
        // the authored Wrenna rig) the same pair reads
        // rotation.y = yaw, rotation.x = pitch. A sweep's name is
        // never evidence of what it moves; this pairing is proven
        // by measuring iris travel on the test face itself
        // (CROSSWALK-CURE-20261205.md).
        let sweep = -0.3 + 0.6 * (f as f32 / (n - 1) as f32);
        put(&mut values, "eyeLeft.rotation.x", f, sweep);
        put(&mut values, "eyeRight.rotation.x", f, sweep);
        put(&mut values, "jaw.rotation.x", f, jaw * 0.12);
    }

    for (name, vals) in values {
        let kind = if ARKIT_52.contains(&name.as_str()) {
            ChannelKind::Blendshape
        } else {
            ChannelKind::Bone
        };
        set.push(Channel {
            name,
            kind,
            values: vals,
        })?;
    }
    set.validate()?;
    Ok(set)
}
