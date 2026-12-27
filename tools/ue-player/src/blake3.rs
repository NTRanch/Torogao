//! BLAKE3 (hash mode, 32-byte digest), hand-rolled from the
//! published reference algorithm: the tools/ form is
//! zero-dependency. IoStore TOC v5/6/8 chunk metas carry the
//! first 20 bytes of this digest.

const IV: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];
const MSG_PERMUTATION: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
const CHUNK_START: u32 = 1 << 0;
const CHUNK_END: u32 = 1 << 1;
const PARENT: u32 = 1 << 2;
const ROOT: u32 = 1 << 3;
const BLOCK_LEN: usize = 64;
const CHUNK_LEN: usize = 1024;

fn g(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, mx: u32, my: u32) {
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(mx);
    state[d] = (state[d] ^ state[a]).rotate_right(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(12);
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(my);
    state[d] = (state[d] ^ state[a]).rotate_right(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(7);
}

fn round_fn(state: &mut [u32; 16], m: &[u32; 16]) {
    g(state, 0, 4, 8, 12, m[0], m[1]);
    g(state, 1, 5, 9, 13, m[2], m[3]);
    g(state, 2, 6, 10, 14, m[4], m[5]);
    g(state, 3, 7, 11, 15, m[6], m[7]);
    g(state, 0, 5, 10, 15, m[8], m[9]);
    g(state, 1, 6, 11, 12, m[10], m[11]);
    g(state, 2, 7, 8, 13, m[12], m[13]);
    g(state, 3, 4, 9, 14, m[14], m[15]);
}

fn permute(m: &mut [u32; 16]) {
    let old = *m;
    for (i, &p) in MSG_PERMUTATION.iter().enumerate() {
        m[i] = old[p];
    }
}

fn compress(
    cv: &[u32; 8],
    block_words: &[u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u32; 16] {
    let mut state = [
        cv[0],
        cv[1],
        cv[2],
        cv[3],
        cv[4],
        cv[5],
        cv[6],
        cv[7],
        IV[0],
        IV[1],
        IV[2],
        IV[3],
        counter as u32,
        (counter >> 32) as u32,
        block_len,
        flags,
    ];
    let mut m = *block_words;
    round_fn(&mut state, &m);
    for _ in 0..6 {
        permute(&mut m);
        round_fn(&mut state, &m);
    }
    for i in 0..8 {
        state[i] ^= state[i + 8];
        state[i + 8] ^= cv[i];
    }
    state
}

fn words_from_block(block: &[u8]) -> [u32; 16] {
    let mut words = [0u32; 16];
    for (i, w) in words.iter_mut().enumerate() {
        *w = u32::from_le_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    words
}

#[derive(Clone)]
struct Output {
    input_cv: [u32; 8],
    block_words: [u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
}

impl Output {
    fn chaining_value(&self) -> [u32; 8] {
        let out = compress(
            &self.input_cv,
            &self.block_words,
            self.counter,
            self.block_len,
            self.flags,
        );
        let mut cv = [0u32; 8];
        cv.copy_from_slice(&out[..8]);
        cv
    }

    fn root_bytes_32(&self) -> [u8; 32] {
        // Root output words are the compression function's
        // first eight output words, serialized little-endian.
        let out = compress(
            &self.input_cv,
            &self.block_words,
            self.counter,
            self.block_len,
            self.flags | ROOT,
        );
        let mut bytes = [0u8; 32];
        for i in 0..8 {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&out[i].to_le_bytes());
        }
        bytes
    }
}

struct ChunkState {
    cv: [u32; 8],
    chunk_counter: u64,
    buf: [u8; BLOCK_LEN],
    buf_len: usize,
    blocks_compressed: u8,
}

impl ChunkState {
    fn new(chunk_counter: u64) -> Self {
        ChunkState {
            cv: IV,
            chunk_counter,
            buf: [0u8; BLOCK_LEN],
            buf_len: 0,
            blocks_compressed: 0,
        }
    }

    fn len(&self) -> usize {
        self.blocks_compressed as usize * BLOCK_LEN + self.buf_len
    }

    fn start_flag(&self) -> u32 {
        if self.blocks_compressed == 0 {
            CHUNK_START
        } else {
            0
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            if self.buf_len == BLOCK_LEN {
                let out = compress(
                    &self.cv,
                    &words_from_block(&self.buf),
                    self.chunk_counter,
                    BLOCK_LEN as u32,
                    self.start_flag(),
                );
                self.cv.copy_from_slice(&out[..8]);
                self.blocks_compressed += 1;
                self.buf_len = 0;
            }
            let want = BLOCK_LEN - self.buf_len;
            let take = want.min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
        }
    }

    fn output(&self) -> Output {
        let mut block = [0u8; BLOCK_LEN];
        block[..self.buf_len].copy_from_slice(&self.buf[..self.buf_len]);
        Output {
            input_cv: self.cv,
            block_words: words_from_block(&block),
            counter: self.chunk_counter,
            block_len: self.buf_len as u32,
            flags: self.start_flag() | CHUNK_END,
        }
    }
}

pub struct Blake3 {
    chunk_state: ChunkState,
    cv_stack: Vec<[u32; 8]>,
}

impl Blake3 {
    pub fn new() -> Self {
        Blake3 {
            chunk_state: ChunkState::new(0),
            cv_stack: Vec::new(),
        }
    }

    fn push_chunk_cv(&mut self, mut cv: [u32; 8], mut total_chunks: u64) {
        while total_chunks & 1 == 0 {
            let left = self.cv_stack.pop().expect("stack underflow in tree merge");
            cv = parent_cv(&left, &cv);
            total_chunks >>= 1;
        }
        self.cv_stack.push(cv);
    }

    pub fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            if self.chunk_state.len() == CHUNK_LEN {
                let cv = self.chunk_state.output().chaining_value();
                let total = self.chunk_state.chunk_counter + 1;
                self.push_chunk_cv(cv, total);
                self.chunk_state = ChunkState::new(total);
            }
            let want = CHUNK_LEN - self.chunk_state.len();
            let take = want.min(data.len());
            self.chunk_state.update(&data[..take]);
            data = &data[take..];
        }
    }

    pub fn finalize(self) -> [u8; 32] {
        let mut output = self.chunk_state.output();
        let mut i = self.cv_stack.len();
        while i > 0 {
            i -= 1;
            output = parent_output_from(&self.cv_stack[i], &output.chaining_value());
        }
        output.root_bytes_32()
    }
}

fn parent_cv(left: &[u32; 8], right: &[u32; 8]) -> [u32; 8] {
    parent_output_from(left, right).chaining_value()
}

fn parent_output_from(left: &[u32; 8], right: &[u32; 8]) -> Output {
    // A parent block packs both child CVs (64 bytes total).
    let mut words = [0u32; 16];
    words[..8].copy_from_slice(left);
    words[8..].copy_from_slice(right);
    Output {
        input_cv: IV,
        block_words: words,
        counter: 0,
        block_len: BLOCK_LEN as u32,
        flags: PARENT,
    }
}

pub fn blake3_20(data: &[u8]) -> [u8; 20] {
    let mut h = Blake3::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = [0u8; 20];
    out.copy_from_slice(&digest[..20]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest_hex(data: &[u8]) -> String {
        let mut h = Blake3::new();
        h.update(data);
        crate::hex(&h.finalize())
    }

    #[test]
    fn b3sum_vectors() {
        // b3sum over the i % 251 pattern (primo, 2026-12-27).
        let pat: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        assert_eq!(
            digest_hex(&pat[..0]),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
        assert_eq!(
            digest_hex(&pat[..1]),
            "2d3adedff11b61f14c886e35afa036736dcd87a74d27b5c1510225d0f592e213"
        );
        assert_eq!(
            digest_hex(&pat[..55]),
            "d04ec5f6f5e7daf5ced7a1671fbe912580a56576c8bf6a2ed4b80e35548f9c13"
        );
        assert_eq!(
            digest_hex(&pat[..56]),
            "60f238116f2936698a88cda03d8df79d7431249373b048ee7a063849fe6e9742"
        );
        assert_eq!(
            digest_hex(&pat[..64]),
            "4eed7141ea4a5cd4b788606bd23f46e212af9cacebacdc7d1f4c6dc7f2511b98"
        );
        assert_eq!(
            digest_hex(&pat[..65]),
            "de1e5fa0be70df6d2be8fffd0e99ceaa8eb6e8c93a63f2d8d1c30ecb6b263dee"
        );
        assert_eq!(
            digest_hex(&pat[..1000]),
            "b43670a52d1af24abdac5d2c3ed19ff4e62b60a618e823ad555888b1b0b91cff"
        );
        assert_eq!(
            digest_hex(&pat[..1024]),
            "42214739f095a406f3fc83deb889744ac00df831c10daa55189b5d121c855af7"
        );
        assert_eq!(
            digest_hex(&pat[..1025]),
            "d00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444"
        );
        assert_eq!(
            digest_hex(&pat[..4097]),
            "9b4052b38f1c5fc8b1f9ff7ac7b27cd242487b3d890d15c96a1c25b8aa0fb995"
        );
        assert_eq!(
            digest_hex(&pat),
            "d93c23eedaf165a7e0be908ba86f1a7a520d568d2d13cde787c8580c5c72cc54"
        );
    }

    #[test]
    fn split_updates_match_whole() {
        let pat: Vec<u8> = (0..4097u32).map(|i| (i % 251) as u8).collect();
        let mut h = Blake3::new();
        for chunk in pat.chunks(13) {
            h.update(chunk);
        }
        assert_eq!(
            crate::hex(&h.finalize()),
            "9b4052b38f1c5fc8b1f9ff7ac7b27cd242487b3d890d15c96a1c25b8aa0fb995"
        );
    }
}
