//! The bundle's primitive binary codec.
//!
//! Tiger-style rules: every length is a `u32` with a hard bound
//! checked *before* allocation, every read is bounds-checked, and a
//! decode must consume its input exactly ([`Reader::finish`]).
//! Integers are little-endian. Strings are `u32` byte length + UTF-8
//! bytes. Collections are `u32` count + items.
//!
//! The writer is infallible-looking by design: it records the first
//! bound violation in a sticky slot and turns subsequent writes into
//! no-ops, so encoding code stays linear while the error still
//! surfaces exactly once, at [`Writer::finish`].

use crate::error::{DataError, DataResult};

/// Hard bound on any single length/count prefix (strings, byte
/// blobs). The largest legitimate value in the corpus is a tile
/// layer count in the low millions; 2^28 leaves generous headroom
/// while keeping a corrupt prefix from demanding a huge allocation.
pub const MAX_LEN: u64 = 1 << 28;

/// Hard bound on the number of sections in one bundle.
pub const MAX_SECTIONS: u64 = 64;

/// Append-only byte writer with a sticky first error.
#[derive(Default)]
pub struct Writer {
    buf: Vec<u8>,
    err: Option<DataError>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    fn record(&mut self, e: DataError) {
        if self.err.is_none() {
            self.err = Some(e);
        }
    }

    /// Check a length/count against [`MAX_LEN`]; on violation the
    /// error is recorded and `false` returned so the caller skips
    /// the payload write.
    fn len_ok(&mut self, what: &'static str, n: usize) -> bool {
        if (n as u64) > MAX_LEN {
            self.record(DataError::TooLarge {
                what,
                value: n as u64,
                max: MAX_LEN,
            });
            false
        } else {
            true
        }
    }

    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn boolean(&mut self, v: bool) {
        self.u8(u8::from(v));
    }

    pub fn bytes32(&mut self, v: &[u8; 32]) {
        self.buf.extend_from_slice(v);
    }

    /// Raw bytes with a `u32` length prefix.
    pub fn blob(&mut self, v: &[u8]) {
        if self.len_ok("blob", v.len()) {
            self.u32(v.len() as u32);
            self.buf.extend_from_slice(v);
        }
    }

    /// A string as `u32` byte length + UTF-8 bytes.
    pub fn string(&mut self, v: &str) {
        self.blob(v.as_bytes());
    }

    /// A `u32` element count for a collection whose items the caller
    /// writes next.
    pub fn count(&mut self, what: &'static str, n: usize) {
        if self.len_ok(what, n) {
            self.u32(n as u32);
        }
    }

    /// Consume the writer, surfacing the first recorded error.
    pub fn finish(self) -> DataResult<Vec<u8>> {
        match self.err {
            Some(e) => Err(e),
            None => Ok(self.buf),
        }
    }
}

/// Bounds-checked cursor over a byte slice.
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    what: &'static str,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], what: &'static str) -> Self {
        Reader { data, pos: 0, what }
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    fn take(&mut self, n: usize) -> DataResult<&'a [u8]> {
        if self.remaining() < n {
            return Err(DataError::UnexpectedEof {
                what: self.what,
                needed: n,
                remaining: self.remaining(),
            });
        }
        let out = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    pub fn u8(&mut self) -> DataResult<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> DataResult<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u64(&mut self) -> DataResult<u64> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn i64(&mut self) -> DataResult<i64> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn boolean(&mut self) -> DataResult<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            v => Err(DataError::InvalidTag {
                what: self.what,
                value: u64::from(v),
            }),
        }
    }

    pub fn bytes32(&mut self) -> DataResult<[u8; 32]> {
        let b = self.take(32)?;
        let mut out = [0u8; 32];
        out.copy_from_slice(b);
        Ok(out)
    }

    /// A `u32` length prefix, bound-checked before any allocation.
    fn len_prefix(&mut self) -> DataResult<usize> {
        let n = u64::from(self.u32()?);
        if n > MAX_LEN {
            return Err(DataError::TooLarge {
                what: self.what,
                value: n,
                max: MAX_LEN,
            });
        }
        Ok(n as usize)
    }

    /// Raw bytes written by [`Writer::blob`].
    pub fn blob(&mut self) -> DataResult<&'a [u8]> {
        let n = self.len_prefix()?;
        self.take(n)
    }

    /// A string written by [`Writer::string`]; the bytes are copied
    /// into an owned `String` after a UTF-8 check.
    pub fn string(&mut self) -> DataResult<String> {
        let b = self.blob()?;
        match std::str::from_utf8(b) {
            Ok(s) => Ok(s.to_owned()),
            Err(_) => Err(DataError::InvalidUtf8 { what: self.what }),
        }
    }

    /// A `u32` element count, bound-checked.
    pub fn count(&mut self) -> DataResult<usize> {
        self.len_prefix()
    }

    /// Verify the value consumed its input exactly.
    pub fn finish(self) -> DataResult<()> {
        if self.remaining() != 0 {
            return Err(DataError::TrailingBytes {
                what: self.what,
                remaining: self.remaining(),
            });
        }
        Ok(())
    }
}

/// Encode/decode contract for every type stored in a bundle section.
pub trait BundleCodec: Sized {
    fn encode(&self, w: &mut Writer);
    fn decode(r: &mut Reader<'_>) -> DataResult<Self>;
}

impl BundleCodec for String {
    fn encode(&self, w: &mut Writer) {
        w.string(self);
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        r.string()
    }
}

impl BundleCodec for i64 {
    fn encode(&self, w: &mut Writer) {
        w.i64(*self);
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        r.i64()
    }
}

impl<T: BundleCodec> BundleCodec for Vec<T> {
    fn encode(&self, w: &mut Writer) {
        w.count("vec", self.len());
        for item in self {
            item.encode(w);
        }
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        let n = r.count()?;
        let mut out = Vec::with_capacity(n.min(1 << 16));
        for _ in 0..n {
            out.push(T::decode(r)?);
        }
        Ok(out)
    }
}

impl<T: BundleCodec> BundleCodec for Option<T> {
    fn encode(&self, w: &mut Writer) {
        match self {
            None => w.u8(0),
            Some(v) => {
                w.u8(1);
                v.encode(w);
            }
        }
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        match r.u8()? {
            0 => Ok(None),
            1 => Ok(Some(T::decode(r)?)),
            v => Err(DataError::InvalidTag {
                what: "option",
                value: u64::from(v),
            }),
        }
    }
}

impl<A: BundleCodec, B: BundleCodec> BundleCodec for (A, B) {
    fn encode(&self, w: &mut Writer) {
        self.0.encode(w);
        self.1.encode(w);
    }
    fn decode(r: &mut Reader<'_>) -> DataResult<Self> {
        Ok((A::decode(r)?, B::decode(r)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_primitives() {
        let mut w = Writer::new();
        w.u8(7);
        w.u32(70_000);
        w.u64(1 << 40);
        w.i64(-48);
        w.boolean(true);
        w.string("藍華");
        w.blob(&[1, 2, 3]);
        let bytes = w.finish().unwrap();
        let mut r = Reader::new(&bytes, "test");
        assert_eq!(r.u8().unwrap(), 7);
        assert_eq!(r.u32().unwrap(), 70_000);
        assert_eq!(r.u64().unwrap(), 1 << 40);
        assert_eq!(r.i64().unwrap(), -48);
        assert!(r.boolean().unwrap());
        assert_eq!(r.string().unwrap(), "藍華");
        assert_eq!(r.blob().unwrap(), &[1, 2, 3]);
        r.finish().unwrap();
    }

    #[test]
    fn truncated_input_is_an_error_not_a_panic() {
        let bytes = [0x05, 0x00];
        let mut r = Reader::new(&bytes, "test");
        assert!(r.u32().is_err());
        let mut r = Reader::new(&bytes, "test");
        assert!(r.string().is_err());
    }

    #[test]
    fn oversized_prefix_is_rejected_before_allocation() {
        let mut w = Writer::new();
        w.u32(u32::MAX);
        let bytes = w.finish().unwrap();
        let mut r = Reader::new(&bytes, "test");
        assert!(matches!(r.blob(), Err(DataError::TooLarge { .. })));
    }

    #[test]
    fn trailing_bytes_are_an_error() {
        let mut w = Writer::new();
        w.u8(1);
        w.u8(2);
        let bytes = w.finish().unwrap();
        let mut r = Reader::new(&bytes, "test");
        assert_eq!(r.u8().unwrap(), 1);
        assert!(matches!(r.finish(), Err(DataError::TrailingBytes { .. })));
    }
}
