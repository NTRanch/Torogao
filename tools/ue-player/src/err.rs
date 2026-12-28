//! Typed errors for ue-player. Every failure a caller can hit is
//! one of these variants; external data never panics the tool.

use std::fmt;

#[derive(Debug)]
pub enum UeError {
    /// A byte range the format requires is not present.
    Truncated {
        section: &'static str,
        needed: usize,
        have: usize,
    },
    /// The .utoc magic is wrong.
    BadMagic,
    /// TOC version outside the measured set {2, 3, 5, 6, 8}.
    UnsupportedTocVersion(u32),
    /// A count field exceeds the tool's named cap.
    CountOverCap {
        what: &'static str,
        count: u64,
        cap: u64,
    },
    /// The container declares more than one .ucas partition.
    MultiPartition(u32),
    /// The directory index does not parse and the container
    /// carries the Encrypted flag: the index is AES-encrypted
    /// and this tool never hunts keys.
    ContainerEncrypted,
    /// The directory index does not parse (unencrypted container).
    MalformedIndex(String),
    /// A chunk index outside the TOC's chunk count.
    ChunkOutOfRange(u32),
    /// A block's compression-method index names no method.
    MethodOutOfRange(u8),
    /// A compression method this tool does not decode.
    UnsupportedCompression(String),
    /// The block names Oodle but no decoder was configured.
    DecoderUnavailable,
    /// The external Oodle decoder failed or returned a size
    /// other than the block's declared uncompressed size.
    DecoderFailed { expected: usize, got: usize },
    /// A chunk's bytes do not match its TOC meta hash.
    HashMismatch { chunk: u32 },
    /// A byte stream is not a Zen package in either dialect.
    NotZenPackage(String),
    /// A pak file too small to carry any footer form.
    PakTooSmall,
    /// The pak footer magic is absent from every footer window.
    BadPakMagic,
    /// Pak footer version outside the supported set
    /// {5, 8, 9, 11, 12}.
    UnsupportedPakVersion(u32),
    /// The pak index region's SHA-1 does not match the footer.
    PakIndexHashMismatch,
    /// A pak auxiliary index region's SHA-1 does not match
    /// the hash the primary index states for it.
    PakAuxHashMismatch(&'static str),
    /// An encoded pak index carries no full directory index:
    /// entry paths cannot be established (fathom's posture).
    PakNoDirectoryIndex,
    /// A pak index or entry record is structurally lying.
    PakMalformed(String),
    /// An entry's data-area header disagrees with its index
    /// record (legacy twin check, or the encoded cross-check).
    PakHeaderMismatch(String),
    /// An entry's stored bytes fail SHA-1 verification
    /// against its data-area header.
    PakEntryHashMismatch(String),
    /// An entry carries the encrypted bit; this tool never
    /// hunts keys, so the entry is refused by name.
    PakEntryEncrypted(String),
    /// The bytes are not a legacy .uasset/.umap package.
    NotLegacyPackage(String),
    /// A Zen package field is inconsistent (offsets, counts).
    MalformedPackage(String),
    /// An export's outer chain cycles or runs too deep.
    OuterChain,
    /// The title directory holds no game .utoc.
    NoContainer(String),
    /// The requested map is not in the container's index.
    MapNotFound(String),
    /// A bookmark does not match the recomputed trace.
    BookmarkMismatch(String),
    /// Filesystem failure.
    Io(std::io::Error),
    /// Command-line misuse.
    Usage(String),
}

impl fmt::Display for UeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UeError::Truncated {
                section,
                needed,
                have,
            } => {
                write!(
                    f,
                    "truncated: {section} needs {needed} bytes, input has {have}"
                )
            }
            UeError::BadMagic => write!(f, "bad_magic: not an IoStore .utoc"),
            UeError::UnsupportedTocVersion(v) => {
                write!(
                    f,
                    "unsupported_toc_version: {v} (measured set is 2, 3, 5, 6, 8)"
                )
            }
            UeError::CountOverCap { what, count, cap } => {
                write!(f, "count_over_cap: {what} count {count} exceeds cap {cap}")
            }
            UeError::MultiPartition(n) => {
                write!(
                    f,
                    "multi_partition_container: {n} partitions (stage one reads one)"
                )
            }
            UeError::ContainerEncrypted => write!(
                f,
                "container_encrypted: directory index is encrypted; no key is hunted by this tool"
            ),
            UeError::MalformedIndex(m) => write!(f, "malformed_index: {m}"),
            UeError::ChunkOutOfRange(i) => write!(f, "chunk_out_of_range: {i}"),
            UeError::MethodOutOfRange(m) => write!(f, "method_out_of_range: {m}"),
            UeError::UnsupportedCompression(m) => {
                write!(f, "unsupported_compression: {m}")
            }
            UeError::DecoderUnavailable => write!(
                f,
                "decoder_unavailable: Oodle block but no ooz decoder configured (--ooz or UE_PLAYER_OOZ)"
            ),
            UeError::DecoderFailed { expected, got } => {
                write!(
                    f,
                    "decoder_failed: expected {expected} bytes, decoder gave {got}"
                )
            }
            UeError::HashMismatch { chunk } => {
                write!(
                    f,
                    "hash_mismatch: chunk {chunk} failed TOC meta verification"
                )
            }
            UeError::NotZenPackage(m) => write!(f, "not_zen_package: {m}"),
            UeError::PakTooSmall => {
                write!(f, "pak_too_small: file too small to carry a pak footer")
            }
            UeError::BadPakMagic => write!(
                f,
                "bad_pak_magic: missing pak footer magic (expected e1126f5a)"
            ),
            UeError::UnsupportedPakVersion(v) => {
                write!(
                    f,
                    "unsupported_pak_version: {v} (supported: 5, 8, 9, 11, 12)"
                )
            }
            UeError::PakIndexHashMismatch => write!(
                f,
                "pak_index_hash_mismatch: pak index SHA-1 does not match the footer; nothing is claimed from the index"
            ),
            UeError::PakAuxHashMismatch(which) => write!(
                f,
                "pak_aux_hash_mismatch: pak {which} SHA-1 does not match the index; nothing is claimed from it"
            ),
            UeError::PakNoDirectoryIndex => write!(
                f,
                "pak_no_directory_index: pak carries no full directory index; entry paths cannot be established"
            ),
            UeError::PakMalformed(m) => write!(f, "malformed_pak: {m}"),
            UeError::PakHeaderMismatch(p) => write!(
                f,
                "pak_header_mismatch: data-area header of {p} disagrees with the index record"
            ),
            UeError::PakEntryHashMismatch(p) => write!(
                f,
                "pak_entry_hash_mismatch: stored bytes of {p} fail SHA-1 verification"
            ),
            UeError::PakEntryEncrypted(p) => write!(
                f,
                "pak_entry_encrypted: entry {p} carries the encrypted bit; no key is hunted by this tool"
            ),
            UeError::NotLegacyPackage(m) => write!(f, "not_legacy_package: {m}"),
            UeError::MalformedPackage(m) => write!(f, "malformed_package: {m}"),
            UeError::OuterChain => write!(f, "outer_chain: cycle or depth over cap"),
            UeError::NoContainer(d) => write!(f, "no_container: no game .utoc under {d}"),
            UeError::MapNotFound(m) => write!(f, "map_not_found: {m}"),
            UeError::BookmarkMismatch(m) => write!(f, "bookmark_mismatch: {m}"),
            UeError::Io(e) => write!(f, "io: {e}"),
            UeError::Usage(m) => write!(f, "usage: {m}"),
        }
    }
}

impl std::error::Error for UeError {}

impl From<std::io::Error> for UeError {
    fn from(e: std::io::Error) -> Self {
        UeError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, UeError>;
