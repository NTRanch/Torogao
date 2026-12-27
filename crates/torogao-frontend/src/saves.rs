//! The save/load picker's slot store: a directory of slot
//! files, each holding one runtime save envelope verbatim.
//! Slot metadata (tick, core id) is read back from the envelope
//! itself — the picker never invents bookkeeping the envelope
//! does not carry.

use std::path::{Path, PathBuf};

use torogao_runtime::save::SaveEnvelope;

/// One picker's view of one slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotInfo {
    /// Slot number, 1-based.
    pub slot: usize,
    /// The envelope's tick, when the slot is occupied.
    pub tick: Option<u64>,
    /// The envelope's core id, when the slot is occupied.
    pub core_id: Option<String>,
}

impl SlotInfo {
    /// Whether the slot holds a save.
    #[must_use]
    pub fn occupied(&self) -> bool {
        self.tick.is_some()
    }

    /// The picker row label.
    #[must_use]
    pub fn label(&self) -> String {
        match (&self.tick, &self.core_id) {
            (Some(tick), Some(core)) => format!("Slot {} — tick {tick} · {core}", self.slot),
            _ => format!("Slot {} — empty", self.slot),
        }
    }
}

/// A fixed set of save slots in one directory.
#[derive(Clone, Debug)]
pub struct SaveSlots {
    dir: PathBuf,
    count: usize,
}

impl SaveSlots {
    /// Opens the slot store at `dir` with `count` slots.
    #[must_use]
    pub fn new(dir: PathBuf, count: usize) -> Self {
        Self { dir, count }
    }

    /// The standard slot count.
    pub const DEFAULT_COUNT: usize = 6;

    /// The slot store under a front-end home.
    #[must_use]
    pub fn in_home(home: &Path) -> Self {
        Self::new(home.join("saves"), Self::DEFAULT_COUNT)
    }

    fn slot_path(&self, slot: usize) -> PathBuf {
        self.dir.join(format!("slot-{slot}.save"))
    }

    /// Lists every slot, occupied or not, in slot order. A slot
    /// file that does not parse as an envelope reads as empty —
    /// the picker stays usable over a damaged slot.
    #[must_use]
    pub fn list(&self) -> Vec<SlotInfo> {
        (1..=self.count)
            .map(|slot| {
                let parsed = std::fs::read_to_string(self.slot_path(slot))
                    .ok()
                    .and_then(|text| SaveEnvelope::from_text(&text).ok());
                match parsed {
                    Some(env) => SlotInfo {
                        slot,
                        tick: Some(env.tick),
                        core_id: Some(env.core_id),
                    },
                    None => SlotInfo {
                        slot,
                        tick: None,
                        core_id: None,
                    },
                }
            })
            .collect()
    }

    /// Whether any slot is occupied.
    #[must_use]
    pub fn any_occupied(&self) -> bool {
        self.list().iter().any(SlotInfo::occupied)
    }

    /// Writes an envelope text into a slot.
    ///
    /// # Errors
    ///
    /// Returns the io error when the slot is out of range or
    /// the file cannot be written.
    pub fn write(&self, slot: usize, text: &str) -> std::io::Result<()> {
        if slot == 0 || slot > self.count {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("slot {slot} is out of range 1..={}", self.count),
            ));
        }
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(self.slot_path(slot), text)
    }

    /// Reads a slot's envelope text.
    ///
    /// # Errors
    ///
    /// Returns the io error when the slot is empty or out of
    /// range.
    pub fn read(&self, slot: usize) -> std::io::Result<String> {
        if slot == 0 || slot > self.count {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("slot {slot} is out of range 1..={}", self.count),
            ));
        }
        std::fs::read_to_string(self.slot_path(slot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_store_lists_empty_slots() {
        let dir =
            std::env::temp_dir().join(format!("torogao-frontend-saves-{}", std::process::id()));
        let slots = SaveSlots::new(dir.clone(), 3);
        let list = slots.list();
        assert_eq!(list.len(), 3);
        assert!(list.iter().all(|s| !s.occupied()));
        assert!(!slots.any_occupied());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
