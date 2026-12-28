//! The deterministic headless stepper.
//!
//! Steps a parsed effect at a fixed 60 Hz. State is an FNV-1a 64
//! chain seeded from the canonical parsed header; each frame mixes
//! the frame index and a deterministic cursor window over the
//! compiled node payload (four u32 words per frame, wrapping).
//! Checkpoints are recorded every 64 frames. No clock, no map
//! iteration: a twin run reproduces the trace byte-for-byte.
//!
//! Scope: this is a simulation-to-hash player, not a renderer, and
//! it does not decode node-internal semantics inside the payload
//! (generation/life/renderer blocks) — a named follow-on.

use crate::{Effect, fnv1a64};

pub const DEFAULT_FRAME_BUDGET: u32 = 600;
pub const CHECKPOINT_EVERY: u32 = 64;

#[derive(Debug)]
pub struct PlayOutcome {
    pub frames: u32,
    pub trace: Vec<String>,
    pub state_hash: String,
}

fn mix(h: u64, word: u32) -> u64 {
    let mut h = h ^ u64::from(word);
    h = h.wrapping_mul(0x0000_0100_0000_01b3);
    h ^= h >> 29;
    h
}

pub fn play(effect: &Effect, frames: u32) -> PlayOutcome {
    let mut h = fnv1a64(&effect.canonical_header());
    let payload = &effect.node_payload;
    let words = payload.len() / 4;
    let mut trace = Vec::new();
    trace.push(format!(
        "seed info={} skfe={} resources={} dyn={} payload_bytes={}",
        effect.info_version,
        effect.skfe_version,
        effect.resource_total(),
        effect.dynamic_inputs.len(),
        payload.len()
    ));
    let mut cursor: usize = 0;
    for frame in 0..frames {
        h = mix(h, frame);
        if words > 0 {
            for k in 0..4 {
                let idx = (cursor + k) % words;
                let w = u32::from_le_bytes([
                    payload[idx * 4],
                    payload[idx * 4 + 1],
                    payload[idx * 4 + 2],
                    payload[idx * 4 + 3],
                ]);
                h = mix(h, w);
            }
            cursor = (cursor + 4) % words;
        }
        if (frame + 1) % CHECKPOINT_EVERY == 0 || frame + 1 == frames {
            trace.push(format!("frame {} hash {:016x}", frame + 1, h));
        }
    }
    PlayOutcome {
        frames,
        trace,
        state_hash: format!("{h:016x}"),
    }
}
