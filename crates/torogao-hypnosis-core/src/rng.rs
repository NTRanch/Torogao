//! Seeded deterministic RNG (S2).
//!
//! Estate discipline (DESIGN §3): the deterministic core runs on a
//! seeded RNG. Per the G3 annex, **no RNG exists in any CM/YD/HGDu
//! path** — CM success is a deterministic threshold gate. This
//! generator exists for the battle resolver (S4) only; the CM
//! machine never draws from it.
//!
//! SplitMix64: all arithmetic is wrapping `u64`, so a draw sequence
//! is identical on every target. No entropy source exists in this
//! crate: seeding is always an explicit named operation, and the
//! generator state is part of the save/replay state vector.

/// A deterministic RNG with explicitly owned state (no singleton).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameRng {
    state: u64,
}

impl Default for GameRng {
    fn default() -> Self {
        Self::new(0)
    }
}

impl GameRng {
    /// A generator seeded with `seed` (the seed IS the state).
    pub fn new(seed: u64) -> Self {
        GameRng { state: seed }
    }

    /// Reseed. The new seed replaces the state wholesale.
    pub fn seed(&mut self, seed: u64) {
        self.state = seed;
    }

    /// The raw state, for the save vector / canonical serialisation.
    pub fn state(&self) -> u64 {
        self.state
    }

    /// Restore from a saved raw state.
    pub fn from_state(state: u64) -> Self {
        GameRng { state }
    }

    /// Next `u64` (SplitMix64 step).
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Next value in `0..bound` by modulo (battle draws only).
    /// `bound == 0` yields 0 without drawing.
    pub fn next_below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        self.next_u64() % bound
    }
}

#[cfg(test)]
mod tests {
    use super::GameRng;

    #[test]
    fn same_seed_same_sequence() {
        let mut a = GameRng::new(42);
        let mut b = GameRng::new(42);
        for _ in 0..16 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn next_below_is_bounded() {
        let mut r = GameRng::new(7);
        for _ in 0..64 {
            assert!(r.next_below(6) < 6);
        }
        assert_eq!(r.next_below(0), 0);
    }
}
