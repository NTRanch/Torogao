//! Hashing: file identity (S0 freeze) and geometry identity
//! (the Wrap W-5 correspondence binding).
//!
//! Both are SHA-256. The geometry hash is taken over a canonical
//! byte encoding — little-endian IEEE-754 bit patterns of the
//! position array followed by the index array — so the same
//! geometry hashes identically on every run and machine, and any
//! edit to the geometry invalidates sets derived from it.

use sha2::{Digest, Sha256};

/// SHA-256 of a byte string, lowercase hex, no prefix.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Geometry hash of a position/index pair, formatted
/// `sha256:<hex>` so records can carry it unambiguously.
pub fn geometry_hash(positions: &[[f32; 3]], indices: &[u32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update((positions.len() as u64).to_le_bytes());
    for vertex in positions {
        for component in vertex {
            hasher.update(component.to_bits().to_le_bytes());
        }
    }
    hasher.update((indices.len() as u64).to_le_bytes());
    for index in indices {
        hasher.update(index.to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(71);
    out.push_str("sha256:");
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vector() {
        // FIPS 180-4 example: SHA-256("abc").
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn geometry_hash_is_deterministic_and_sensitive() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let indices = [0, 1, 2];
        let first = geometry_hash(&positions, &indices);
        assert_eq!(first, geometry_hash(&positions, &indices));
        let mut moved = positions;
        moved[1][0] = 1.5;
        assert_ne!(first, geometry_hash(&moved, &indices));
    }
}
