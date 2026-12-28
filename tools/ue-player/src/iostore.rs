//! IoStore container reader (.utoc/.ucas), layout as measured
//! against fathom's `iostore.rs` and verified firsthand on
//! corpus containers (HypnoGen v5, Aruna v5, TSYOFT v6,
//! Yuumi v8) in the G-T13 Stage-0 census.
//!
//! TOC header (144 bytes): magic [0..16], version u32 @16,
//! header size @20, chunk count @24, block count @28, chunk-id
//! size @32, compression method count @36, method name length
//! @40, directory index size @48, partition count @52,
//! container flags @80, hash-lookup entry count @84.
//! Sections, in order: chunk ids (12 B each: u64 hash, type
//! byte at +11 — fathom's `chunk.id[11]`, verified against its
//! type census), chunk records (10 B: two big-endian 40-bit fields,
//! uncompressed offset then length), hash-lookup table (4 B per
//! entry, recorded not interpreted), compression blocks (12 B:
//! 5 B LE offset, 3 B compressed size, 3 B uncompressed size,
//! 1 B method index), method names, the legacy signed section
//! (1,028 + 20 x block count, present when the Signed flag is
//! set and the version is not 8), the directory index, and the
//! chunk metas (33 B at v2/3/5/6, 24 B at v8; 20-byte hash
//! first: SHA-1 at v2/3, BLAKE3[:20] at v5/6/8).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::err::{Result, UeError};

pub const MAX_CHUNKS: u64 = 4_000_000;
pub const MAX_BLOCKS: u64 = 16_000_000;
pub const MAX_INDEX_ENTRIES: u64 = 4_000_000;
pub const MAX_STRINGS: u64 = 4_000_000;
pub const MAX_STRING_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_METHODS: u64 = 64;
pub const MAX_CHUNK_BYTES: u64 = 1 << 30;
pub const MAX_UTOC_BYTES: u64 = 512 * 1024 * 1024;

pub const FLAG_COMPRESSED: u32 = 1;
pub const FLAG_ENCRYPTED: u32 = 2;
pub const FLAG_SIGNED: u32 = 4;
pub const FLAG_INDEXED: u32 = 8;

const TOC_HEADER: usize = 144;
const MAGIC: &[u8; 16] = b"-==--==--==--==-";

#[derive(Debug, Clone, Copy)]
pub struct ChunkId {
    pub hash: u64,
    pub chunk_type: u8,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub offset: u64,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub method_index: u8,
}

#[derive(Debug, Clone)]
pub struct ChunkMeta {
    pub hash: [u8; 20],
}

#[derive(Debug)]
pub struct DirIndex {
    pub mount: String,
    pub dir_count: usize,
    pub string_count: usize,
    /// (path, chunk index) in index order.
    pub files: Vec<(String, u32)>,
}

#[derive(Debug)]
pub struct Toc {
    pub version: u32,
    pub flags: u32,
    pub partition_count: u32,
    pub directory_index_size: u32,
    pub chunk_ids: Vec<ChunkId>,
    /// (uncompressed offset, length) per chunk.
    pub chunk_records: Vec<(u64, u64)>,
    pub blocks: Vec<Block>,
    pub methods: Vec<String>,
    pub metas: Vec<ChunkMeta>,
    pub index: DirIndex,
    /// SHA-1 of the raw directory-index bytes (bookmark
    /// fingerprint material).
    pub index_sha1: [u8; 20],
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    section: &'static str,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8], section: &'static str) -> Self {
        Cursor {
            data,
            pos: 0,
            section,
        }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.pos + n > self.data.len() {
            return Err(UeError::Truncated {
                section: self.section,
                needed: self.pos + n,
                have: self.data.len(),
            });
        }
        let out = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    fn be_u40(&mut self) -> Result<u64> {
        let b = self.take(5)?;
        Ok(b.iter().fold(0u64, |acc, &x| (acc << 8) | x as u64))
    }

    /// UE FString: i32 count; positive = ANSI bytes including the
    /// NUL, negative = UTF-16LE code units including the NUL.
    fn fstring(&mut self) -> Result<String> {
        let n = self.i32()?;
        if n == 0 {
            return Ok(String::new());
        }
        if n > 0 {
            if n as u64 > MAX_STRING_BYTES {
                return Err(UeError::CountOverCap {
                    what: "index string",
                    count: n as u64,
                    cap: MAX_STRING_BYTES,
                });
            }
            let bytes = self.take(n as usize)?;
            let body = &bytes[..bytes.len() - 1];
            return String::from_utf8(body.to_vec())
                .map_err(|_| UeError::MalformedIndex("non-UTF-8 ANSI string".to_string()));
        }
        let units = (-n) as usize;
        if units as u64 > MAX_STRING_BYTES / 2 {
            return Err(UeError::CountOverCap {
                what: "index string",
                count: units as u64,
                cap: MAX_STRING_BYTES / 2,
            });
        }
        let bytes = self.take(units * 2)?;
        let mut chars: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        if chars.last() == Some(&0) {
            chars.pop();
        }
        String::from_utf16(&chars)
            .map_err(|_| UeError::MalformedIndex("invalid UTF-16 string".to_string()))
    }
}

fn cap_check(what: &'static str, count: u64, cap: u64) -> Result<()> {
    if count > cap {
        return Err(UeError::CountOverCap { what, count, cap });
    }
    Ok(())
}

impl Toc {
    pub fn parse(utoc: &[u8]) -> Result<Toc> {
        if utoc.len() < TOC_HEADER {
            return Err(UeError::Truncated {
                section: "toc header",
                needed: TOC_HEADER,
                have: utoc.len(),
            });
        }
        if &utoc[..16] != MAGIC {
            return Err(UeError::BadMagic);
        }
        let field = |off: usize| -> u32 {
            u32::from_le_bytes([utoc[off], utoc[off + 1], utoc[off + 2], utoc[off + 3]])
        };
        let version = field(16);
        if !matches!(version, 2 | 3 | 5 | 6 | 8) {
            return Err(UeError::UnsupportedTocVersion(version));
        }
        let chunk_count = field(24) as u64;
        let block_count = field(28) as u64;
        let method_count = field(36) as u64;
        let method_name_len = field(40) as u64;
        let directory_index_size = field(48);
        let partition_count = field(52);
        let flags = field(80);
        let hash_lookup_count = field(84) as u64;
        cap_check("chunk", chunk_count, MAX_CHUNKS)?;
        cap_check("block", block_count, MAX_BLOCKS)?;
        cap_check("compression method", method_count, MAX_METHODS)?;
        cap_check("hash lookup", hash_lookup_count, MAX_BLOCKS)?;
        if method_name_len > 64 {
            return Err(UeError::CountOverCap {
                what: "compression method name length",
                count: method_name_len,
                cap: 64,
            });
        }
        if partition_count > 1 {
            return Err(UeError::MultiPartition(partition_count));
        }

        let mut cur = Cursor::new(utoc, "toc sections");
        cur.pos = TOC_HEADER;

        let mut chunk_ids = Vec::with_capacity(chunk_count as usize);
        for _ in 0..chunk_count {
            let entry = cur.take(12)?;
            let hash = u64::from_le_bytes([
                entry[0], entry[1], entry[2], entry[3], entry[4], entry[5], entry[6], entry[7],
            ]);
            chunk_ids.push(ChunkId {
                hash,
                chunk_type: entry[11],
            });
        }
        let mut chunk_records = Vec::with_capacity(chunk_count as usize);
        for _ in 0..chunk_count {
            let offset = cur.be_u40()?;
            let length = cur.be_u40()?;
            if length > MAX_CHUNK_BYTES {
                return Err(UeError::CountOverCap {
                    what: "chunk length",
                    count: length,
                    cap: MAX_CHUNK_BYTES,
                });
            }
            chunk_records.push((offset, length));
        }
        // Hash-lookup table: recorded by count, not interpreted.
        cur.take((hash_lookup_count * 4) as usize)?;

        let mut blocks = Vec::with_capacity(block_count as usize);
        for _ in 0..block_count {
            let b = cur.take(12)?;
            let offset = b[0] as u64
                | (b[1] as u64) << 8
                | (b[2] as u64) << 16
                | (b[3] as u64) << 24
                | (b[4] as u64) << 32;
            let compressed_size = b[5] as u32 | (b[6] as u32) << 8 | (b[7] as u32) << 16;
            let uncompressed_size = b[8] as u32 | (b[9] as u32) << 8 | (b[10] as u32) << 16;
            blocks.push(Block {
                offset,
                compressed_size,
                uncompressed_size,
                method_index: b[11],
            });
        }
        let mut methods = Vec::with_capacity(method_count as usize);
        for _ in 0..method_count {
            let raw = cur.take(method_name_len as usize)?;
            let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            let name = String::from_utf8(raw[..end].to_vec())
                .map_err(|_| UeError::MalformedIndex("bad method name".to_string()))?;
            methods.push(name);
        }
        if version != 8 && flags & FLAG_SIGNED != 0 {
            let signed_len = 1028usize + 20 * block_count as usize;
            cur.take(signed_len)?;
        }
        let index_bytes = cur.take(directory_index_size as usize)?.to_vec();
        let meta_len = if version == 8 { 24 } else { 33 };
        let mut metas = Vec::with_capacity(chunk_count as usize);
        for _ in 0..chunk_count {
            let m = cur.take(meta_len)?;
            let mut hash = [0u8; 20];
            hash.copy_from_slice(&m[..20]);
            metas.push(ChunkMeta { hash });
        }

        let index = match parse_directory_index(&index_bytes) {
            Ok(index) => index,
            Err(e) => {
                if flags & FLAG_ENCRYPTED != 0 {
                    return Err(UeError::ContainerEncrypted);
                }
                return Err(e);
            }
        };
        let mut index_hasher = crate::sha1::Sha1::new();
        index_hasher.update(&index_bytes);
        let index_sha1 = index_hasher.finalize();

        Ok(Toc {
            version,
            flags,
            partition_count,
            directory_index_size,
            chunk_ids,
            chunk_records,
            blocks,
            methods,
            metas,
            index,
            index_sha1,
        })
    }

    /// First block index and block count per chunk. Blocks in
    /// TOC order are consumed by chunks in uncompressed-offset
    /// order (measured on HypnoGen: TOC block order is not
    /// chunk-index order).
    pub fn block_map(&self) -> Result<Vec<(usize, usize)>> {
        let mut order: Vec<usize> = (0..self.chunk_records.len()).collect();
        order.sort_by_key(|&i| (self.chunk_records[i].0, i));
        let mut map = vec![(0usize, 0usize); self.chunk_records.len()];
        let mut block_pos = 0usize;
        for &ci in &order {
            let (_, length) = self.chunk_records[ci];
            let start = block_pos;
            let mut acc: u64 = 0;
            while acc < length {
                if block_pos >= self.blocks.len() {
                    return Err(UeError::MalformedIndex(
                        "block assignment overruns the block table".to_string(),
                    ));
                }
                acc += self.blocks[block_pos].uncompressed_size as u64;
                block_pos += 1;
            }
            if acc != length {
                return Err(UeError::MalformedIndex(format!(
                    "chunk {ci} blocks total {acc} bytes against a {length}-byte record"
                )));
            }
            map[ci] = (start, block_pos - start);
        }
        if block_pos != self.blocks.len() {
            return Err(UeError::MalformedIndex(format!(
                "block assignment leaves {} of {} blocks unassigned",
                self.blocks.len() - block_pos,
                self.blocks.len()
            )));
        }
        Ok(map)
    }
}

fn parse_directory_index(bytes: &[u8]) -> Result<DirIndex> {
    let mut cur = Cursor::new(bytes, "directory index");
    let mount = cur.fstring()?;
    let dir_count = cur.u32()? as u64;
    cap_check("directory", dir_count, MAX_INDEX_ENTRIES)?;
    let mut dirs: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(dir_count as usize);
    for _ in 0..dir_count {
        dirs.push((cur.u32()?, cur.u32()?, cur.u32()?, cur.u32()?));
    }
    let file_count = cur.u32()? as u64;
    cap_check("file", file_count, MAX_INDEX_ENTRIES)?;
    let mut files: Vec<(u32, u32, u32)> = Vec::with_capacity(file_count as usize);
    for _ in 0..file_count {
        files.push((cur.u32()?, cur.u32()?, cur.u32()?));
    }
    let string_count = cur.u32()? as u64;
    cap_check("index string", string_count, MAX_STRINGS)?;
    let mut strings: Vec<String> = Vec::with_capacity(string_count as usize);
    let mut string_bytes: u64 = 0;
    for _ in 0..string_count {
        let s = cur.fstring()?;
        string_bytes += s.len() as u64;
        if string_bytes > MAX_STRING_BYTES {
            return Err(UeError::CountOverCap {
                what: "index string bytes",
                count: string_bytes,
                cap: MAX_STRING_BYTES,
            });
        }
        strings.push(s);
    }
    if cur.pos != bytes.len() {
        return Err(UeError::MalformedIndex(format!(
            "directory index consumed {} of {} bytes",
            cur.pos,
            bytes.len()
        )));
    }
    let name_of = |idx: u32| -> Result<&str> {
        strings
            .get(idx as usize)
            .map(|s| s.as_str())
            .ok_or_else(|| UeError::MalformedIndex(format!("string index {idx} out of range")))
    };
    // Parent map from the child chains, then paths by walking
    // up. All walks are bounded by the entry counts: a cyclic
    // index is refused, never looped on.
    let mut parent: Vec<Option<usize>> = vec![None; dirs.len()];
    for (di, &(_, first_child, _, _)) in dirs.iter().enumerate() {
        let mut child = first_child;
        let mut steps = 0usize;
        while child != u32::MAX {
            let c = child as usize;
            if c >= dirs.len() || steps > dirs.len() {
                return Err(UeError::MalformedIndex(
                    "directory child chain invalid".to_string(),
                ));
            }
            if parent[c].is_some() {
                return Err(UeError::MalformedIndex(
                    "directory has two parents".to_string(),
                ));
            }
            parent[c] = Some(di);
            child = dirs[c].2;
            steps += 1;
        }
    }
    let mut dir_paths: Vec<String> = vec![String::new(); dirs.len()];
    for (di, slot) in dir_paths.iter_mut().enumerate() {
        let mut parts: Vec<&str> = Vec::new();
        let mut at = di;
        let mut steps = 0usize;
        while at != 0 {
            parts.push(name_of(dirs[at].0)?);
            at = parent[at].ok_or_else(|| {
                UeError::MalformedIndex("directory chain does not reach the root".to_string())
            })?;
            steps += 1;
            if steps > dirs.len() {
                return Err(UeError::MalformedIndex(
                    "directory chain cycles".to_string(),
                ));
            }
        }
        parts.reverse();
        *slot = parts.join("/");
    }
    let mut out_files: Vec<(String, u32)> = Vec::with_capacity(files.len());
    for (di, &(_, _, _, first_file)) in dirs.iter().enumerate() {
        let mut fi = first_file;
        let mut steps = 0usize;
        while fi != u32::MAX {
            let f = fi as usize;
            if f >= files.len() || steps > files.len() {
                return Err(UeError::MalformedIndex("file chain invalid".to_string()));
            }
            let (name_idx, next_file, chunk_idx) = files[f];
            let name = name_of(name_idx)?;
            let path = if dir_paths[di].is_empty() {
                name.to_string()
            } else {
                format!("{}/{}", dir_paths[di], name)
            };
            out_files.push((path, chunk_idx));
            fi = next_file;
            steps += 1;
        }
    }
    if out_files.len() != files.len() {
        return Err(UeError::MalformedIndex(format!(
            "file walk reached {} of {} file entries",
            out_files.len(),
            files.len()
        )));
    }
    Ok(DirIndex {
        mount,
        dir_count: dirs.len(),
        string_count: strings.len(),
        files: out_files,
    })
}

/// An opened container: parsed TOC + the .ucas payload file.
pub struct Container {
    pub toc: Toc,
    pub utoc_path: PathBuf,
    ucas: File,
    block_map: Vec<(usize, usize)>,
}

static OOZ_COUNTER: AtomicU64 = AtomicU64::new(0);

impl Container {
    pub fn open(utoc_path: &Path) -> Result<Container> {
        let mut utoc_file = File::open(utoc_path)?;
        let utoc_len = utoc_file.metadata()?.len();
        if utoc_len > MAX_UTOC_BYTES {
            return Err(UeError::CountOverCap {
                what: "utoc bytes",
                count: utoc_len,
                cap: MAX_UTOC_BYTES,
            });
        }
        let mut utoc = Vec::with_capacity(utoc_len as usize);
        utoc_file.read_to_end(&mut utoc)?;
        let toc = Toc::parse(&utoc)?;
        let block_map = toc.block_map()?;
        let ucas_path = utoc_path.with_extension("ucas");
        let ucas = File::open(&ucas_path)?;
        Ok(Container {
            toc,
            utoc_path: utoc_path.to_path_buf(),
            ucas,
            block_map,
        })
    }

    /// Extract one chunk and verify it against its TOC meta
    /// hash. A chunk that fails verification is refused, never
    /// returned.
    pub fn extract_chunk(&mut self, chunk: u32, ooz: Option<&Path>) -> Result<Vec<u8>> {
        let ci = chunk as usize;
        if ci >= self.toc.chunk_records.len() {
            return Err(UeError::ChunkOutOfRange(chunk));
        }
        let (_, length) = self.toc.chunk_records[ci];
        let (first_block, block_count) = self.block_map[ci];
        let mut out: Vec<u8> = Vec::with_capacity(length as usize);
        for bi in first_block..first_block + block_count {
            let block = self.toc.blocks[bi].clone();
            let mut raw = vec![0u8; block.compressed_size as usize];
            self.ucas.seek(SeekFrom::Start(block.offset))?;
            self.ucas.read_exact(&mut raw)?;
            let decoded = decode_block(&raw, &block, &self.toc.methods, ooz)?;
            if decoded.len() != block.uncompressed_size as usize {
                return Err(UeError::DecoderFailed {
                    expected: block.uncompressed_size as usize,
                    got: decoded.len(),
                });
            }
            out.extend_from_slice(&decoded);
        }
        if out.len() as u64 != length {
            return Err(UeError::MalformedIndex(format!(
                "chunk {chunk} extracted {} bytes against a {length}-byte record",
                out.len()
            )));
        }
        let meta = &self.toc.metas[ci];
        let verified = if matches!(self.toc.version, 2 | 3) {
            let mut h = crate::sha1::Sha1::new();
            h.update(&out);
            h.finalize() == meta.hash
        } else {
            crate::blake3::blake3_20(&out) == meta.hash
        };
        if !verified {
            return Err(UeError::HashMismatch { chunk });
        }
        Ok(out)
    }
}

fn decode_block(
    raw: &[u8],
    block: &Block,
    methods: &[String],
    ooz: Option<&Path>,
) -> Result<Vec<u8>> {
    if block.method_index == 0 {
        if block.compressed_size != block.uncompressed_size {
            return Err(UeError::MalformedIndex(
                "stored block with differing compressed/uncompressed sizes".to_string(),
            ));
        }
        return Ok(raw.to_vec());
    }
    let name = methods
        .get((block.method_index - 1) as usize)
        .ok_or(UeError::MethodOutOfRange(block.method_index))?;
    match name.as_str() {
        "None" => Ok(raw.to_vec()),
        "Zlib" => crate::inflate::decompress_zlib(raw, block.uncompressed_size as usize),
        "Gzip" => crate::inflate::decompress_gzip(raw, block.uncompressed_size as usize),
        "Oodle" => decode_oodle(raw, block.uncompressed_size as usize, ooz),
        other => Err(UeError::UnsupportedCompression(other.to_string())),
    }
}

/// Oodle through the estate's external ooz decoder, fathom's
/// framing: a scratch file holding [u32 LE uncompressed size]
/// then the block bytes; stdout is the payload and is accepted
/// only at exactly the declared size with a zero exit code.
pub(crate) fn decode_oodle(raw: &[u8], expected: usize, ooz: Option<&Path>) -> Result<Vec<u8>> {
    let ooz = ooz.ok_or(UeError::DecoderUnavailable)?;
    let n = OOZ_COUNTER.fetch_add(1, Ordering::Relaxed);
    let frame_path =
        std::env::temp_dir().join(format!("ue-player-oodle-{}-{n}.frame", std::process::id()));
    let mut frame = Vec::with_capacity(4 + raw.len());
    frame.extend_from_slice(&(expected as u32).to_le_bytes());
    frame.extend_from_slice(raw);
    std::fs::write(&frame_path, &frame)?;
    let output = std::process::Command::new(ooz)
        .arg("-c")
        .arg(&frame_path)
        .output();
    let _ = std::fs::remove_file(&frame_path);
    let output = output?;
    if !output.status.success() || output.stdout.len() != expected {
        return Err(UeError::DecoderFailed {
            expected,
            got: output.stdout.len(),
        });
    }
    Ok(output.stdout)
}

/// Find a title's game containers: every .utoc under the
/// directory except `global.utoc` and CrashReportClient paths,
/// largest first (the game container is the primary).
pub fn find_containers(title_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(title_dir.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 12 {
            continue;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                stack.push((path, depth + 1));
            } else if name.ends_with(".utoc") && name != "global.utoc" {
                if path.to_string_lossy().contains("CrashReportClient") {
                    continue;
                }
                found.push(path);
            }
        }
    }
    if found.is_empty() {
        return Err(UeError::NoContainer(title_dir.display().to_string()));
    }
    found.sort_by_key(|p| {
        let len = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        std::cmp::Reverse(len)
    });
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal synthetic TOC (v5, uncompressed, one
    /// stored chunk holding `payload`, one directory-index file).
    fn synthetic_toc(payload: &[u8], index_override: Option<Vec<u8>>, flags: u32) -> Vec<u8> {
        // Directory index: mount "../../../", 1 dir (root),
        // 1 file "Game/Content/Map.umap" via dir chain:
        // dirs: root(""), child "Game", child "Content".
        let mut strings: Vec<String> = vec![
            "".into(),
            "Game".into(),
            "Content".into(),
            "Map.umap".into(),
        ];
        let _ = &mut strings;
        let mut index: Vec<u8> = Vec::new();
        let fstr = |index: &mut Vec<u8>, s: &str| {
            index.extend_from_slice(&((s.len() + 1) as i32).to_le_bytes());
            index.extend_from_slice(s.as_bytes());
            index.push(0);
        };
        fstr(&mut index, "../../../");
        index.extend_from_slice(&3u32.to_le_bytes()); // dir count
        // dir 0 root: name 0, first_child 1, next MAX, first_file MAX
        index.extend_from_slice(&0u32.to_le_bytes());
        index.extend_from_slice(&1u32.to_le_bytes());
        index.extend_from_slice(&u32::MAX.to_le_bytes());
        index.extend_from_slice(&u32::MAX.to_le_bytes());
        // dir 1 "Game": name 1, first_child 2, next MAX, first_file MAX
        index.extend_from_slice(&1u32.to_le_bytes());
        index.extend_from_slice(&2u32.to_le_bytes());
        index.extend_from_slice(&u32::MAX.to_le_bytes());
        index.extend_from_slice(&u32::MAX.to_le_bytes());
        // dir 2 "Content": name 2, first_child MAX, next MAX, first_file 0
        index.extend_from_slice(&2u32.to_le_bytes());
        index.extend_from_slice(&u32::MAX.to_le_bytes());
        index.extend_from_slice(&u32::MAX.to_le_bytes());
        index.extend_from_slice(&0u32.to_le_bytes());
        index.extend_from_slice(&1u32.to_le_bytes()); // file count
        // file 0: name 3, next MAX, chunk 0
        index.extend_from_slice(&3u32.to_le_bytes());
        index.extend_from_slice(&u32::MAX.to_le_bytes());
        index.extend_from_slice(&0u32.to_le_bytes());
        index.extend_from_slice(&4u32.to_le_bytes()); // string count
        for s in &strings {
            fstr(&mut index, s);
        }
        let index = index_override.unwrap_or(index);

        let mut toc: Vec<u8> = Vec::new();
        toc.extend_from_slice(MAGIC);
        let put = |toc: &mut Vec<u8>, v: u32| toc.extend_from_slice(&v.to_le_bytes());
        put(&mut toc, 5); // version
        put(&mut toc, 144); // header size
        put(&mut toc, 1); // chunk count
        put(&mut toc, 1); // block count
        put(&mut toc, 12); // chunk id size
        put(&mut toc, 1); // method count
        put(&mut toc, 32); // method name length
        put(&mut toc, 0); // hash buckets (unused)
        put(&mut toc, index.len() as u32); // directory index size
        put(&mut toc, 1); // partition count
        toc.extend_from_slice(&[0u8; 24]); // 56..80
        put(&mut toc, flags); // flags @80
        put(&mut toc, 0); // hash lookup count @84
        toc.extend_from_slice(&[0u8; 144 - 88]);
        assert_eq!(toc.len(), 144);
        // chunk id: hash 0, type 1 at +11
        let mut id = [0u8; 12];
        id[11] = 1;
        toc.extend_from_slice(&id);
        // chunk record: offset 0, length = payload len (BE u40s)
        let be40 = |v: u64| -> [u8; 5] {
            let b = v.to_be_bytes();
            [b[3], b[4], b[5], b[6], b[7]]
        };
        toc.extend_from_slice(&be40(0));
        toc.extend_from_slice(&be40(payload.len() as u64));
        // hash lookup: none. block entry: offset 0, sizes = payload
        let mut block = [0u8; 12];
        block[5..8].copy_from_slice(&(payload.len() as u32).to_le_bytes()[..3]);
        block[8..11].copy_from_slice(&(payload.len() as u32).to_le_bytes()[..3]);
        toc.extend_from_slice(&block);
        // method name "None" padded to 32
        let mut name = [0u8; 32];
        name[..4].copy_from_slice(b"None");
        toc.extend_from_slice(&name);
        // directory index
        toc.extend_from_slice(&index);
        // meta: BLAKE3[:20] of payload + padding to 33
        let mut meta = [0u8; 33];
        meta[..20].copy_from_slice(&crate::blake3::blake3_20(payload));
        toc.extend_from_slice(&meta);
        toc
    }

    #[test]
    fn synthetic_container_parses() {
        let toc = synthetic_toc(b"hello unreal", None, FLAG_INDEXED);
        let parsed = Toc::parse(&toc).expect("parse");
        assert_eq!(parsed.version, 5);
        assert_eq!(parsed.chunk_ids[0].chunk_type, 1);
        assert_eq!(parsed.index.files.len(), 1);
        assert_eq!(parsed.index.files[0].0, "Game/Content/Map.umap");
        assert_eq!(parsed.index.files[0].1, 0);
        let map = parsed.block_map().expect("block map");
        assert_eq!(map, vec![(0, 1)]);
    }

    #[test]
    fn bad_magic_and_versions_refused() {
        let mut toc = synthetic_toc(b"x", None, 0);
        toc[0] = b'X';
        assert!(matches!(Toc::parse(&toc), Err(UeError::BadMagic)));
        let mut toc = synthetic_toc(b"x", None, 0);
        toc[16..20].copy_from_slice(&7u32.to_le_bytes());
        assert!(matches!(
            Toc::parse(&toc),
            Err(UeError::UnsupportedTocVersion(7))
        ));
        let toc = synthetic_toc(b"x", None, 0);
        assert!(matches!(
            Toc::parse(&toc[..100]),
            Err(UeError::Truncated { .. })
        ));
    }

    #[test]
    fn encrypted_index_refused_by_name() {
        let garbage = vec![0xABu8; 64];
        let toc = synthetic_toc(b"x", Some(garbage), FLAG_ENCRYPTED | FLAG_INDEXED);
        assert!(matches!(Toc::parse(&toc), Err(UeError::ContainerEncrypted)));
        // Same garbage without the flag is a plain parse error,
        // never the encrypted refusal.
        let toc = synthetic_toc(b"x", Some(vec![0xABu8; 64]), FLAG_INDEXED);
        let err = Toc::parse(&toc).expect_err("garbage index must fail");
        assert!(!matches!(err, UeError::ContainerEncrypted));
    }

    #[test]
    fn oversize_counts_refused() {
        let mut toc = synthetic_toc(b"x", None, 0);
        toc[24..28].copy_from_slice(&((MAX_CHUNKS + 1) as u32).to_le_bytes());
        assert!(matches!(
            Toc::parse(&toc),
            Err(UeError::CountOverCap { .. })
        ));
    }
}
