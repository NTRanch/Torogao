//! The crate's seeded noise generator of record: improved Perlin
//! gradient noise (Perlin's reference algorithm) over a permutation
//! table built by a SplitMix64-seeded Fisher–Yates shuffle.
//!
//! This is a mechanism adaptation, NOT a bit-reproduction of Godot's
//! FastNoiseLite: the contract is the studied one — a deterministic,
//! integer-seeded noise source whose 2D samples lie in [-1, 1] (the
//! documented range of the studied `get_noise_2d`), scaled by the
//! noise resource's amplitude. The clamp at the end of
//! [`NoiseGen::perlin2`] enforces that range by construction.

/// SplitMix64: a small, fast, fully deterministic integer generator.
/// Used only to shuffle the permutation table at construction; the
/// noise itself is a pure function of (seed, coordinates).
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A seeded 2D Perlin gradient-noise source.
#[derive(Debug, Clone)]
pub struct NoiseGen {
    perm: [u8; 512],
}

impl NoiseGen {
    /// Build the generator for an integer seed. Identical seeds build
    /// identical tables on every platform (integer arithmetic only).
    pub fn new(seed: i64) -> NoiseGen {
        let mut table: [u8; 256] = [0; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            *slot = u8::try_from(i).expect("0..256 fits in u8");
        }
        let mut state = (seed as u64) ^ 0xA076_1D64_78BD_642F;
        // Fisher–Yates, descending, driven by SplitMix64.
        for i in (1..256usize).rev() {
            let j = (splitmix64(&mut state) % (i as u64 + 1)) as usize;
            table.swap(i, j);
        }
        let mut perm = [0u8; 512];
        for i in 0..512 {
            perm[i] = table[i & 255];
        }
        NoiseGen { perm }
    }

    fn fade(t: f64) -> f64 {
        t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
    }

    fn grad(hash: u8, x: f64, y: f64) -> f64 {
        // Perlin's reference 2D gradient selection: one of the four
        // diagonal gradients, chosen by the low two hash bits.
        match hash & 3 {
            0 => x + y,
            1 => -x + y,
            2 => x - y,
            _ => -x - y,
        }
    }

    /// Sample the noise at (x, y). The result is clamped to [-1, 1]
    /// (the studied sample range); raw improved-Perlin output in 2D
    /// is scaled by sqrt(2) first, which centres its natural range
    /// on that interval.
    pub fn perlin2(&self, x: f64, y: f64) -> f64 {
        let xi = x.floor();
        let yi = y.floor();
        let xf = x - xi;
        let yf = y - yi;
        // Lattice coordinates wrap through the permutation table,
        // exactly like the reference algorithm's 256-period lattice.
        let x0 = (xi as i64).rem_euclid(256) as usize;
        let y0 = (yi as i64).rem_euclid(256) as usize;
        let x1 = (x0 + 1) & 255;
        let y1 = (y0 + 1) & 255;
        let u = NoiseGen::fade(xf);
        let v = NoiseGen::fade(yf);
        let p = &self.perm;
        let aa = p[p[x0] as usize + y0];
        let ab = p[p[x0] as usize + y1];
        let ba = p[p[x1] as usize + y0];
        let bb = p[p[x1] as usize + y1];
        let n00 = NoiseGen::grad(aa, xf, yf);
        let n10 = NoiseGen::grad(ba, xf - 1.0, yf);
        let n01 = NoiseGen::grad(ab, xf, yf - 1.0);
        let n11 = NoiseGen::grad(bb, xf - 1.0, yf - 1.0);
        let nx0 = n00 + u * (n10 - n00);
        let nx1 = n01 + u * (n11 - n01);
        let value = (nx0 + v * (nx1 - nx0)) * std::f64::consts::SQRT_2;
        value.clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_seeds_produce_identical_samples() {
        let a = NoiseGen::new(1234);
        let b = NoiseGen::new(1234);
        for i in 0..64 {
            let (x, y) = (i as f64 * 0.37, i as f64 * 1.13);
            assert_eq!(a.perlin2(x, y), b.perlin2(x, y));
        }
    }

    #[test]
    fn different_seeds_usually_differ() {
        let a = NoiseGen::new(1);
        let b = NoiseGen::new(2);
        let mut differences = 0;
        for i in 0..64 {
            let (x, y) = (i as f64 * 0.5, i as f64 * 0.25);
            if a.perlin2(x, y) != b.perlin2(x, y) {
                differences += 1;
            }
        }
        assert!(differences > 32, "only {differences} differing samples");
    }

    #[test]
    fn samples_stay_in_documented_range() {
        let generator = NoiseGen::new(-99);
        for i in 0..2000 {
            let (x, y) = (i as f64 * 0.618_033_988_75, i as f64 * 0.381_966_011_25);
            let s = generator.perlin2(x, y);
            assert!((-1.0..=1.0).contains(&s), "sample {s} out of range");
        }
    }

    #[test]
    fn lattice_points_are_zero() {
        // Gradient noise vanishes at integer lattice points.
        let generator = NoiseGen::new(7);
        assert_eq!(generator.perlin2(3.0, 5.0), 0.0);
        assert_eq!(generator.perlin2(-2.0, 11.0), 0.0);
    }
}
