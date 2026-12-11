// The seeded random source for the turtle's `~` operator.
//!
//! Seed contract (estate-defined): the stream is SplitMix64
//! seeded once from the turtle parameters' `seed`; each `~`
//! symbol consumes three draws in string order (one per axis),
//! each draw mapped to `[0, 1)`. The same (string, seed) pair
//! therefore always produces the same geometry — the D-1397
//! determinism the engine promises — while different seeds
//! produce different draws.
//!
//! Named divergence: the artefact draws `~` rotations from
//! Blender's Random Value node, whose hash of (seed, point id)
//! is a Blender implementation detail this engine does not
//! reproduce. Parity for `~` is therefore contract-level (same
//! seed → same output; draws inside the stated range), not
//! value-level against the artefact. No censused preset uses
//! `~`.

/// A SplitMix64 stream. Chosen because it is small, fully
/// specified here (no external crate), and stable across
/// platforms and compiler versions — float mapping below uses
/// only the top 53 bits, so results are bit-identical anywhere.
#[derive(Debug, Clone)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    /// Start a stream from `seed`.
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next 64-bit value in the stream.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next draw in `[0, 1)`, from the value's top 53 bits.
    pub fn next_unit_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        // 2^53 spacing: the division is exact for every output.
        (bits as f64) / ((1u64 << 53) as f64)
    }
}
