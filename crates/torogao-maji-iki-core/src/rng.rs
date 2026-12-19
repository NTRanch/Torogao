//! Seeded deterministic RNG (census A8: `GameRng`).
//!
//! Behaviour characterised by the code census: a single `u32`
//! state, a default seed used when the requested seed is zero,
//! an additive-plus-mix next-value step, and range draws by
//! modulo. All arithmetic is wrapping `u32`, so a draw sequence
//! is identical on every target. No entropy source exists in
//! this crate: seeding is always an explicit named operation.

/// The census default seed, substituted whenever seed 0 is given.
pub const DEFAULT_SEED: u32 = 2_654_435_769;

/// The census additive step of the generator.
const STEP: u32 = 1_831_565_813;

/// A deterministic RNG with explicitly owned state (no singleton, X4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameRng {
    state: u32,
    last_seed: u32,
}

impl Default for GameRng {
    fn default() -> Self {
        Self::new()
    }
}

impl GameRng {
    /// A generator in the census default-seed state.
    pub fn new() -> Self {
        GameRng {
            state: DEFAULT_SEED,
            last_seed: DEFAULT_SEED,
        }
    }

    /// Reseed. Seed 0 substitutes the default seed (census rule).
    pub fn seed(&mut self, seed: u32) {
        self.state = if seed == 0 { DEFAULT_SEED } else { seed };
        self.last_seed = self.state;
    }

    /// The raw state (the census `StateRaw`, part of replay checksums).
    pub fn state_raw(&self) -> u32 {
        self.state
    }

    /// The last seed actually applied (after zero substitution).
    pub fn last_seed(&self) -> u32 {
        self.last_seed
    }

    /// Advance and return the next `u32` (census mix, wrapping).
    pub fn next_u32(&mut self) -> u32 {
        self.state = self.state.wrapping_add(STEP);
        let mut n = self.state;
        n = (n ^ (n >> 15)).wrapping_mul(n | 1);
        n ^= n.wrapping_add((n ^ (n >> 7)).wrapping_mul(n | 0x3D));
        n ^ (n >> 14)
    }

    /// A draw in `[0, 1)` as a fixed-point fraction numerator over
    /// 2^24 (the census takes the top 24 bits of a draw). Integer
    /// only: no float ever enters deterministic state.
    pub fn next_fraction24(&mut self) -> u32 {
        self.next_u32() >> 8
    }

    /// A draw in `[min, max)`; `max <= min` returns `min`
    /// without drawing (census rule).
    pub fn range_int(&mut self, min: i64, max: i64) -> i64 {
        if max <= min {
            return min;
        }
        let span = (max - min) as u64;
        min + (self.next_u32() as u64 % span) as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_seed_substitutes_the_default() {
        let mut rng = GameRng::new();
        rng.seed(0);
        assert_eq!(rng.state_raw(), DEFAULT_SEED);
        assert_eq!(rng.last_seed(), DEFAULT_SEED);
    }

    #[test]
    fn same_seed_same_sequence() {
        let mut a = GameRng::new();
        let mut b = GameRng::new();
        a.seed(42);
        b.seed(42);
        for _ in 0..64 {
            assert_eq!(a.next_u32(), b.next_u32());
        }
    }

    #[test]
    fn range_int_respects_bounds_and_degenerate_span() {
        let mut rng = GameRng::new();
        rng.seed(7);
        assert_eq!(rng.range_int(5, 5), 5);
        assert_eq!(rng.range_int(9, 3), 9);
        for _ in 0..128 {
            let v = rng.range_int(-3, 11);
            assert!((-3..11).contains(&v));
        }
    }
}
