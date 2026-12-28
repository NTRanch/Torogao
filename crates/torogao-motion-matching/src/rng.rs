//! numpy SeedSequence + PCG64, ported following the in-tree
//! geofunc_tools rng port (itself verified word-for-word against
//! the numpy oracle), plus the one Generator operation the motion
//! tools use: `permutation`, which numpy implements as a
//! descending Fisher-Yates shuffle drawing bounded indices from
//! the masked uint32 stream. Verified against numpy ground truth
//! captured on primo: default_rng(12345).permutation(21) ==
//! [15,0,6,19,11,12,17,10,5,9,18,4,1,7,3,8,20,14,16,2,13].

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
    let mut result = MIX_MULT_L
        .wrapping_mul(x)
        .wrapping_sub(MIX_MULT_R.wrapping_mul(y));
    result ^= result >> XSHIFT;
    result
}

struct SeedSequence {
    pool: [u32; 4],
}

impl SeedSequence {
    fn new(seed: u64) -> SeedSequence {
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
        SeedSequence { pool }
    }

    fn generate_state_u32(&self, n: usize) -> Vec<u32> {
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

    fn generate_state_u64(&self, n: usize) -> Vec<u64> {
        let words = self.generate_state_u32(2 * n);
        (0..n)
            .map(|i| (words[2 * i] as u64) | ((words[2 * i + 1] as u64) << 32))
            .collect()
    }
}

const PCG_MULT: u128 = 0x2360_ed05_1fc6_5da4_4385_df64_9fcc_f645u128;

/// numpy PCG64 (XSL-RR, step-first output).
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
        if rot == 0 { x } else { x.rotate_right(rot) }
    }

    pub fn next_u32(&mut self) -> u32 {
        if let Some(b) = self.buffered32.take() {
            return b;
        }
        let next = self.next_u64();
        self.buffered32 = Some((next >> 32) as u32);
        next as u32
    }

    /// Bounded draw in [0, bound) by mask rejection over the
    /// uint32 stream (numpy's shuffle path).
    fn bounded32(&mut self, bound: u32) -> u32 {
        assert!(bound > 0, "bounded draw needs bound >= 1");
        if bound == 1 {
            return 0;
        }
        let mask = u32::MAX >> (bound - 1).leading_zeros();
        loop {
            let v = self.next_u32() & mask;
            if v < bound {
                return v;
            }
        }
    }
}

/// `np.random.default_rng(seed).permutation(n)`.
pub fn permutation(seed: u64, n: usize) -> Vec<usize> {
    let mut rng = Pcg64::new(seed);
    let mut a: Vec<usize> = (0..n).collect();
    if n < 2 {
        return a;
    }
    for i in (1..n).rev() {
        let j = rng.bounded32((i + 1) as u32) as usize;
        a.swap(i, j);
    }
    a
}
