//! Typed refusals for `segment-manifest/1`. Every refusal names
//! the offending segment / field in its message.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegError {
    pub code: &'static str,
    pub message: String,
}

impl SegError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        SegError {
            code,
            message: message.into(),
        }
    }
    pub fn format(m: impl Into<String>) -> Self {
        Self::new("SEG-FORMAT", m)
    }
    pub fn missing_segment(m: impl Into<String>) -> Self {
        Self::new("SEG-MISSING-SEGMENT", m)
    }
    pub fn loop_range(m: impl Into<String>) -> Self {
        Self::new("SEG-LOOP-RANGE", m)
    }
    pub fn kind(m: impl Into<String>) -> Self {
        Self::new("SEG-KIND", m)
    }
    pub fn clip(m: impl Into<String>) -> Self {
        Self::new("SEG-CLIP", m)
    }
    pub fn camera(m: impl Into<String>) -> Self {
        Self::new("SEG-CAMERA", m)
    }
    pub fn clamp(m: impl Into<String>) -> Self {
        Self::new("SEG-CLAMP", m)
    }
    pub fn duration(m: impl Into<String>) -> Self {
        Self::new("SEG-DURATION", m)
    }
    pub fn duplicate(m: impl Into<String>) -> Self {
        Self::new("SEG-DUPLICATE", m)
    }
    pub fn transition(m: impl Into<String>) -> Self {
        Self::new("SEG-TRANSITION", m)
    }
    pub fn freeze_mismatch(m: impl Into<String>) -> Self {
        Self::new("SEG-FREEZE-MISMATCH", m)
    }
    pub fn limit(m: impl Into<String>) -> Self {
        Self::new("SEG-LIMIT", m)
    }
    pub fn play(m: impl Into<String>) -> Self {
        Self::new("SEG-PLAY", m)
    }
}

impl fmt::Display for SegError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for SegError {}
pub type SegResult<T> = Result<T, SegError>;
