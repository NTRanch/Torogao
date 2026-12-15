//! Torogao's side of the `motion-scene-core` clip seam: the
//! shared state and scene layers run over this crate's own
//! motion-clip/2 stack. The adapter forwards; it does not
//! reinterpret.

use motion_scene_core::clip_seam::{
    ChannelHead, ChannelKind, ClipEngine, ClipFacts, ClipFault, ClipPlayback,
};
use serde_json::Value;

use crate::motion_clip::{freeze_hash, validate_clip};
use crate::motion_clip_eval::{Clip2, TargetKind, parse_clip2};

/// This crate's motion-clip/2 stack behind the shared seam.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormatClipEngine;

impl ClipEngine for FormatClipEngine {
    fn freeze_hash(&self, doc: &Value) -> String {
        freeze_hash(doc)
    }

    fn inspect_clip(&self, bytes: &[u8]) -> Result<ClipFacts, ClipFault> {
        let report = validate_clip(bytes).map_err(|e| ClipFault::new(e.code(), e.message()))?;
        Ok(ClipFacts {
            name: report.name,
            rig: report.rig,
            freeze_sha256: report.freeze_sha256,
        })
    }

    fn open_clip(&self, bytes: &[u8]) -> Result<Box<dyn ClipPlayback>, ClipFault> {
        let clip = parse_clip2(bytes).map_err(|e| ClipFault::new(e.code(), e.message()))?;
        let heads = clip
            .channels
            .iter()
            .map(|channel| ChannelHead {
                kind: match channel.target.kind {
                    TargetKind::Joint => ChannelKind::Joint,
                    TargetKind::Morph => ChannelKind::Morph,
                    TargetKind::Parameter => ChannelKind::Parameter,
                    TargetKind::PartSet => ChannelKind::PartSet,
                },
                name: channel.target.name.clone(),
                property: channel.target.property.clone(),
                components: channel.components(),
            })
            .collect();
        Ok(Box::new(FormatPlayback { clip, heads }))
    }
}

#[derive(Debug)]
struct FormatPlayback {
    clip: Clip2,
    heads: Vec<ChannelHead>,
}

impl ClipPlayback for FormatPlayback {
    fn frame_span(&self) -> (i64, i64) {
        (self.clip.range.start, self.clip.range.end)
    }

    fn has_loop(&self) -> bool {
        self.clip.loop_range.is_some()
    }

    fn effective_frame(&self, frame: i64) -> i64 {
        // Integer frames stay integers through the wrap and the
        // clamp, so the round trip is exact.
        self.clip.effective_frame(frame as f64) as i64
    }

    fn channels(&self) -> &[ChannelHead] {
        &self.heads
    }

    fn sample(&self, channel: usize, t: f64) -> Vec<f64> {
        self.clip.channels[channel].sample(t)
    }
}
