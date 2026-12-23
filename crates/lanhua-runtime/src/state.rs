//! Game state and the native save format.
//!
//! State is deliberately boring: sparse maps keyed by full
//! variable address, so any bank the corpus uses works without a
//! size table, iteration order is canonical (BTreeMap), and the
//! serialised form is deterministic byte-for-byte. Bank 11 (the
//! per-event self variables) is *not* here — it lives on the
//! interpreter's frames, one map per running event instance.
//!
//! The native save format (`LHSV` v1, DESIGN.md §4) is a single
//! checksummed payload:
//!
//! ```text
//! offset 0   magic "LHSV"            4 bytes
//!            format version (u32)    4 bytes
//!            payload length (u64)    8 bytes
//!            payload                 payload length bytes
//!            SHA-256 of payload      32 bytes
//! ```
//!
//! The payload is: int banks, string banks, the runtime database
//! copies (encoded with the data layer's bundle codec), the map
//! position, and the picture table. Saving, loading, and saving
//! again yields identical bytes — the round-trip gate.

use std::collections::BTreeMap;

use lanhua_data::codec::{BundleCodec, Reader, Writer};
use lanhua_data::model::Database;
use sha2::{Digest, Sha256};

use crate::error::{RuntimeError, RuntimeResult};

/// The save format version this build writes and reads.
pub const SAVE_VERSION: u32 = 1;

const SAVE_MAGIC: &[u8; 4] = b"LHSV";

/// One picture-table entry: the last picture operation recorded
/// for a picture number. The presentation leg consumes this; the
/// runtime keeps it because game logic reads picture numbers back
/// through the databases and branches on them.
#[derive(Debug, Clone, PartialEq)]
pub struct PictureState {
    /// The command that produced this entry (150 or 290).
    pub last_code: i64,
    pub args: Vec<i64>,
    pub strings: Vec<String>,
}

/// The whole mutable game state.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// Int variable banks, keyed by full address
    /// (bank * 100000 + index). Bank 11 is excluded (per-frame).
    pub ints: BTreeMap<i64, i64>,
    /// String variable banks, keyed by full address (banks 16/30/99
    /// and any other address a `122` targets).
    pub strings: BTreeMap<i64, String>,
    /// Runtime copies of the four databases, in `DB_ORDER`.
    /// `CDataBase` is the game's mutable mirror; the copies are
    /// kept for all four so a proven write can land wherever the
    /// corpus addresses it.
    pub databases: Vec<Database>,
    /// Current map id, once a transfer (140) has run.
    pub current_map: Option<i64>,
    pub player_x: i64,
    pub player_y: i64,
    pub facing: i64,
    /// Picture table, keyed by picture number.
    pub pictures: BTreeMap<i64, PictureState>,
}

impl State {
    /// Fresh state over the bundle's databases: banks zeroed
    /// (sparse — an absent key reads as 0), no map, no pictures.
    pub fn new(databases: Vec<Database>) -> State {
        State {
            ints: BTreeMap::new(),
            strings: BTreeMap::new(),
            databases,
            current_map: None,
            player_x: 0,
            player_y: 0,
            facing: 0,
            pictures: BTreeMap::new(),
        }
    }

    /// Read an int bank cell (0 when never written).
    pub fn get_int(&self, addr: i64) -> i64 {
        self.ints.get(&addr).copied().unwrap_or(0)
    }

    /// Write an int bank cell.
    pub fn set_int(&mut self, addr: i64, value: i64) {
        self.ints.insert(addr, value);
    }

    /// Read a string bank cell ("" when never written).
    pub fn get_string(&self, addr: i64) -> String {
        self.strings.get(&addr).cloned().unwrap_or_default()
    }

    /// Write a string bank cell.
    pub fn set_string(&mut self, addr: i64, value: String) {
        self.strings.insert(addr, value);
    }

    /// The canonical payload bytes (the save body). Two states
    /// with equal payloads are the same state.
    pub fn payload_bytes(&self) -> RuntimeResult<Vec<u8>> {
        let mut w = Writer::new();
        w.count("save ints", self.ints.len());
        for (addr, value) in &self.ints {
            w.i64(*addr);
            w.i64(*value);
        }
        w.count("save strings", self.strings.len());
        for (addr, value) in &self.strings {
            w.i64(*addr);
            w.string(value);
        }
        self.databases.encode(&mut w);
        match self.current_map {
            Some(m) => {
                w.u8(1);
                w.i64(m);
            }
            None => w.u8(0),
        }
        w.i64(self.player_x);
        w.i64(self.player_y);
        w.i64(self.facing);
        w.count("save pictures", self.pictures.len());
        for (num, pic) in &self.pictures {
            w.i64(*num);
            w.i64(pic.last_code);
            pic.args.encode(&mut w);
            pic.strings.encode(&mut w);
        }
        Ok(w.finish()?)
    }

    /// The state's canonical hash: SHA-256 of the payload bytes.
    /// The determinism gate compares this across two walks.
    pub fn state_hash(&self) -> RuntimeResult<String> {
        let payload = self.payload_bytes()?;
        Ok(hex(&Sha256::digest(&payload)))
    }

    /// Serialise the full save file bytes.
    pub fn save_bytes(&self) -> RuntimeResult<Vec<u8>> {
        let payload = self.payload_bytes()?;
        let mut file = Vec::with_capacity(16 + payload.len() + 32);
        file.extend_from_slice(SAVE_MAGIC);
        file.extend_from_slice(&SAVE_VERSION.to_le_bytes());
        file.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        file.extend_from_slice(&payload);
        file.extend_from_slice(&Sha256::digest(&payload));
        Ok(file)
    }

    /// Parse and verify a save file.
    pub fn from_save_bytes(bytes: &[u8]) -> RuntimeResult<State> {
        if bytes.len() < 16 + 32 || &bytes[0..4] != SAVE_MAGIC {
            return Err(RuntimeError::BadSaveMagic);
        }
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if version != SAVE_VERSION {
            return Err(RuntimeError::SaveMalformed {
                message: format!("unsupported save version {version}"),
            });
        }
        let len = u64::from_le_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]);
        let len = usize::try_from(len).map_err(|_| RuntimeError::SaveMalformed {
            message: "save payload length overflows usize".to_string(),
        })?;
        if bytes.len() != 16 + len + 32 {
            return Err(RuntimeError::SaveMalformed {
                message: format!(
                    "save length {} does not match header payload length {len}",
                    bytes.len()
                ),
            });
        }
        let payload = &bytes[16..16 + len];
        let want = &bytes[16 + len..];
        if Sha256::digest(payload).as_slice() != want {
            return Err(RuntimeError::SaveChecksumMismatch);
        }
        let mut r = Reader::new(payload, "save payload");
        let n_ints = r.count()?;
        let mut ints = BTreeMap::new();
        for _ in 0..n_ints {
            let addr = r.i64()?;
            let value = r.i64()?;
            ints.insert(addr, value);
        }
        let n_strings = r.count()?;
        let mut strings = BTreeMap::new();
        for _ in 0..n_strings {
            let addr = r.i64()?;
            let value = r.string()?;
            strings.insert(addr, value);
        }
        let databases = Vec::<Database>::decode(&mut r)?;
        let current_map = match r.u8()? {
            0 => None,
            1 => Some(r.i64()?),
            v => {
                return Err(RuntimeError::SaveMalformed {
                    message: format!("save: bad current-map tag {v}"),
                });
            }
        };
        let player_x = r.i64()?;
        let player_y = r.i64()?;
        let facing = r.i64()?;
        let n_pics = r.count()?;
        let mut pictures = BTreeMap::new();
        for _ in 0..n_pics {
            let num = r.i64()?;
            let last_code = r.i64()?;
            let args = Vec::<i64>::decode(&mut r)?;
            let pic_strings = Vec::<String>::decode(&mut r)?;
            pictures.insert(
                num,
                PictureState {
                    last_code,
                    args,
                    strings: pic_strings,
                },
            );
        }
        r.finish()?;
        Ok(State {
            ints,
            strings,
            databases,
            current_map,
            player_x,
            player_y,
            facing,
            pictures,
        })
    }
}

/// Lowercase hex for a 32-byte digest.
pub fn hex(digest: &[u8]) -> String {
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}
