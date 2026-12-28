//! numpy's SeedSequence + PCG64 + Generator, ported from the numpy
//! 2.3.3 sources (bit_generator.pyx hashmix/mix/mix_entropy/
//! generate_state; pcg64 seeding and step-first XSL-RR output) and
//! verified word-for-word against the numpy oracle on primo for
//! seeds 0, 1 and 7 (state words, raw u64 outputs, doubles, bounded
//! integers, choice indices).
//!
//! Bounded integers follow the observed numpy behaviour for ranges
//! that fit in 32 bits: Lemire's algorithm over the PCG64 uint32
//! stream (low half of each u64 first, high half buffered).

const INIT_A: u32 = 0x43b0_d7e5;
const MULT_A: u32 = 0x931e_8875;
const INIT_B: u32 = 0x8b51_f9dd;
const MULT_B: u32 = 0x58f3_8ded;
const MIX_MULT_L: u32 = 0xca01_f9dd;
const MIX_MULT_R: u32 = 0x4973_f715;
const XSHIFT: u32 = 16;

fn hashmix(mut value: u32, hash_const: &mut u32) -> u32 {
    value ^= *hash_const;
    *hash_const = hash_const.wrapping_mul(MULT_A);
    value = value.wrapping_mul(*hash_const);
    value ^= value >> XSHIFT;
    value
}

fn mix(x: u32, y: u32) -> u32 {
    let mut result = MIX_MULT_L.wrapping_mul(x).wrapping_sub(MIX_MULT_R.wrapping_mul(y));
    result ^= result >> XSHIFT;
    result
}

/// SeedSequence with pool_size 4 and a plain integer seed (the only
/// shape the harnesses use: default_rng(0), (1), (7)).
pub struct SeedSequence {
    pool: [u32; 4],
}

impl SeedSequence {
    pub fn new(seed: u64) -> SeedSequence {
        // _coerce_to_uint32_array for an int: little-endian u32 words,
        // at least one word.
        let mut entropy: Vec<u32> = Vec::new();
        let mut v = seed;
        loop {
            entropy.push((v & 0xffff_ffff) as u32);
            v >>= 32;
            if v == 0 {
                break;
            }
        }
        let mut pool = [0u32; 4];
        let mut hash_const = INIT_A;
        for i in 0..4 {
            let e = if i < entropy.len() { entropy[i] } else { 0 };
            pool[i] = hashmix(e, &mut hash_const);
        }
        for i_src in 0..4 {
            for i_dst in 0..4 {
                if i_src != i_dst {
                    pool[i_dst] = mix(pool[i_dst], hashmix(pool[i_src], &mut hash_const));
                }
            }
        }
        for e in entropy.iter().skip(4) {
            for slot in pool.iter_mut() {
                *slot = mix(*slot, hashmix(*e, &mut hash_const));
            }
        }
        SeedSequence { pool }
    }

    pub fn generate_state_u32(&self, n: usize) -> Vec<u32> {
        let mut hash_const = INIT_B;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let mut data_val = self.pool[i % 4];
            data_val ^= hash_const;
            hash_const = hash_const.wrapping_mul(MULT_B);
            data_val = data_val.wrapping_mul(hash_const);
            data_val ^= data_val >> XSHIFT;
            out.push(data_val);
        }
        out
    }

    pub fn generate_state_u64(&self, n: usize) -> Vec<u64> {
        let words = self.generate_state_u32(2 * n);
        (0..n)
            .map(|i| (words[2 * i] as u64) | ((words[2 * i + 1] as u64) << 32))
            .collect()
    }
}

const PCG_MULT: u128 = 0x2360_ed05_1fc6_5da4_4385_df64_9fcc_f645u128;

/// numpy PCG64: seeded by the srandom dance over
/// generate_state(4, uint64); output steps first, then XSL-RR.
pub struct Pcg64 {
    state: u128,
    inc: u128,
    buffered32: Option<u32>,
}

impl Pcg64 {
    pub fn new(seed: u64) -> Pcg64 {
        let w = SeedSequence::new(seed).generate_state_u64(4);
        let initstate = ((w[0] as u128) << 64) | w[1] as u128;
        let initseq = ((w[2] as u128) << 64) | w[3] as u128;
        let inc = (initseq << 1) | 1;
        let mut state: u128 = 0;
        state = state.wrapping_mul(PCG_MULT).wrapping_add(inc);
        state = state.wrapping_add(initstate);
        state = state.wrapping_mul(PCG_MULT).wrapping_add(inc);
        Pcg64 {
            state,
            inc,
            buffered32: None,
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_mul(PCG_MULT).wrapping_add(self.inc);
        let rot = (self.state >> 122) as u32;
        let x = (((self.state >> 64) ^ self.state) & 0xffff_ffff_ffff_ffffu128) as u64;
        if rot == 0 {
            x
        } else {
            x.rotate_right(rot)
        }
    }

    pub fn next_u32(&mut self) -> u32 {
        if let Some(b) = self.buffered32.take() {
            return b;
        }
        let next = self.next_u64();
        self.buffered32 = Some((next >> 32) as u32);
        next as u32
    }

    pub fn next_double(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9007199254740992.0)
    }
}

/// numpy Generator over PCG64 (default_rng).
pub struct Generator {
    pcg: Pcg64,
}

impl Generator {
    pub fn new(seed: u64) -> Generator {
        Generator {
            pcg: Pcg64::new(seed),
        }
    }

    /// Generator.random(size): successive doubles.
    pub fn random(&mut self, n: usize) -> Vec<f64> {
        (0..n).map(|_| self.pcg.next_double()).collect()
    }

    /// Generator.integers(low, high, size) for ranges fitting in u32:
    /// Lemire over the uint32 stream.
    pub fn integers(&mut self, low: i64, high: i64, n: usize) -> Vec<i64> {
        let range = (high - low) as u64;
        assert!(range > 0 && range <= 0x1_0000_0000, "integers range");
        let range32 = range as u32;
        let mut out = Vec::with_capacity(n);
        if range == 0x1_0000_0000 {
            for _ in 0..n {
                out.push(low + self.pcg.next_u32() as i64);
            }
            return out;
        }
        let threshold = range32.wrapping_neg() % range32;
        for _ in 0..n {
            loop {
                let prod = self.pcg.next_u32() as u64 * range;
                let lo = prod as u32;
                if lo >= threshold {
                    out.push(low + (prod >> 32) as i64);
                    break;
                }
            }
        }
        out
    }

    /// Generator.choice(n, size, p): CDF inversion over successive
    /// doubles, searchsorted side='right'.
    pub fn choice_p(&mut self, p: &[f64], n: usize) -> Vec<usize> {
        let mut cdf: Vec<f64> = Vec::with_capacity(p.len());
        let mut acc = 0.0f64;
        for v in p {
            acc += *v;
            cdf.push(acc);
        }
        let total = *cdf.last().unwrap_or(&1.0);
        for c in cdf.iter_mut() {
            *c /= total;
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let u = self.pcg.next_double();
            // searchsorted(cdf, u, side='right'): count of cdf <= u
            let idx = cdf.partition_point(|&c| c <= u);
            out.push(idx);
        }
        out
    }
}
