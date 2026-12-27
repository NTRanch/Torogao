//! GUIDs as the banks store them: 16 raw bytes in
//! strings-bank file order (four little-endian components).
//! The same byte string keys the strings table, the bean
//! payloads, and a title's own serialized references, so one
//! representation serves every join in the crate.

use std::fmt;

/// A 16-byte FMOD GUID, file byte order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    /// The all-zero GUID: FMOD's "no reference" value.
    pub const ZERO: Guid = Guid([0u8; 16]);

    /// Copy a GUID out of a byte slice; `None` when the slice
    /// is shorter than 16 bytes.
    pub fn from_slice(bytes: &[u8]) -> Option<Guid> {
        let arr: [u8; 16] = bytes.get(..16)?.try_into().ok()?;
        Some(Guid(arr))
    }

    /// Whether this is the zero GUID.
    pub fn is_zero(&self) -> bool {
        *self == Guid::ZERO
    }

    /// The GUID as 32 lowercase hex characters, file order —
    /// the form the estate's records and tables carry.
    pub fn hex(&self) -> String {
        let mut out = String::with_capacity(32);
        for b in self.0 {
            out.push(char::from_digit(u32::from(b >> 4), 16).unwrap_or('?'));
            out.push(char::from_digit(u32::from(b & 0xF), 16).unwrap_or('?'));
        }
        out
    }

    /// Parse the 32-character hex form; `None` on any other
    /// shape.
    pub fn parse_hex(text: &str) -> Option<Guid> {
        if text.len() != 32 {
            return None;
        }
        let mut bytes = [0u8; 16];
        for (i, pair) in text.as_bytes().chunks_exact(2).enumerate() {
            let s = std::str::from_utf8(pair).ok()?;
            bytes[i] = u8::from_str_radix(s, 16).ok()?;
        }
        Some(Guid(bytes))
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex())
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Guid({})", self.hex())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let g = Guid([
            0x90, 0x0c, 0xad, 0x00, 0xf3, 0x1f, 0x18, 0x40, 0x91, 0x8e, 0x7b, 0xe1, 0x04, 0xdc,
            0x50, 0xad,
        ]);
        assert_eq!(g.hex(), "900cad00f31f1840918e7be104dc50ad");
        assert_eq!(Guid::parse_hex(&g.hex()), Some(g));
        assert_eq!(Guid::parse_hex("900cad"), None);
        assert_eq!(Guid::parse_hex("zz0cad00f31f1840918e7be104dc50ad"), None);
        assert!(Guid::ZERO.is_zero());
        assert!(!g.is_zero());
    }
}
