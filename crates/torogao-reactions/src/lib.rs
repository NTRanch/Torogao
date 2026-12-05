//! torogao-reactions — clean-room reaction/expression mechanisms.
//!
//! Harvest fan-out item ④ (2026-12-05), programme Amendment #3 fences:
//! knowledge / mechanism / grammar only; no source-game assets, code, or
//! content files are reproduced. Parameters in `fixtures` are the values
//! measured and recorded in each game's programme RECORD.md; where the
//! record carries structure but not values, the fixture says so and the
//! gate for that system is scoped to what the evidence carries.
//!
//! All selection is deterministic: a seeded xorshift64* RNG (estate
//! D-1397 discipline), never a global RNG.

pub mod fixtures;
pub mod loyalty;
pub mod portrait;
pub mod skit;
pub mod voice_lottery;
pub mod voicebox;

/// Deterministic seeded RNG (xorshift64*), shared by the selection
/// mechanisms in this crate.
#[derive(Debug, Clone)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    pub fn new(seed: u64) -> Self {
        // A zero state is a fixed point of xorshift; remap it.
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform value in `[0, 1)`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform index in `[0, n)`. Panics if `n == 0`.
    pub fn next_below(&mut self, n: usize) -> usize {
        assert!(n > 0, "next_below(0)");
        (self.next_u64() % n as u64) as usize
    }
}
