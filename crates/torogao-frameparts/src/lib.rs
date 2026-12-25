//! torogao-frameparts — frame-part sprite mod system.
//!
//! Landed from the SiNiSistar 2 full-RE lane (2026-12-20). The source
//! title's mod contract, measured from its holding: player skins ship as
//! per-part PNG sets under `Mod/Player/<skin>/Animation/{Normal,Broken,
//! Broken2,Weapon}/`, swapped through a part-replacement dictionary
//! (its DPSpriteLoader). 5 shipped sets / 3,287 frame PNGs in the holding.
//! This crate is the estate's clean-room form of that contract:
//!
//! * [`Skin::load`] scans a skin tree into a part-replacement dictionary
//!   keyed by (state, part), hashing every part file (SHA-256 implemented
//!   locally is out of scope — identity is path + byte length + a simple
//!   FNV-1a fingerprint used only for change detection in-seat).
//! * [`dress_state`] selects the state folder from HP fraction and the
//!   attack flag — Weapon while attacking, Broken2 below 1/3 HP, Broken
//!   below 2/3, else Normal — the state-folder grammar of the source.
//! * [`Skin::census`] reports, per state, which required parts are
//!   missing: a mod that ships a partial state is censused, not crashed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The four dress states of the contract, in folder-name form.
pub const STATES: [&str; 4] = ["Normal", "Broken", "Broken2", "Weapon"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartRef {
    pub path: PathBuf,
    pub bytes: u64,
    pub fingerprint: u64,
}

#[derive(Debug, Default)]
pub struct Skin {
    pub name: String,
    /// (state, part) -> part file
    pub parts: BTreeMap<(String, String), PartRef>,
}

fn fnv1a(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl Skin {
    /// Load `root/Mod/Player/<skin>/Animation/<State>/<part>.png`.
    /// Unknown states and non-PNG files are ignored; a missing skin
    /// directory is an error (the caller asked for that skin by name).
    pub fn load(mod_root: &Path, skin: &str) -> std::io::Result<Skin> {
        let base = mod_root
            .join("Mod")
            .join("Player")
            .join(skin)
            .join("Animation");
        if !base.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("skin animation tree not found: {}", base.display()),
            ));
        }
        let mut out = Skin {
            name: skin.to_string(),
            parts: BTreeMap::new(),
        };
        for state in STATES {
            let dir = base.join(state);
            if !dir.is_dir() {
                continue;
            }
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("png") {
                    continue;
                }
                let part = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                let data = std::fs::read(&path)?;
                out.parts.insert(
                    (state.to_string(), part),
                    PartRef {
                        path,
                        bytes: data.len() as u64,
                        fingerprint: fnv1a(&data),
                    },
                );
            }
        }
        Ok(out)
    }

    /// The part that should be drawn for (state, part), falling back to
    /// the same part in Normal when a state folder omits it — the
    /// replacement-dictionary behaviour: an unswapped part keeps its
    /// base appearance.
    pub fn resolve(&self, state: &str, part: &str) -> Option<&PartRef> {
        self.parts
            .get(&(state.to_string(), part.to_string()))
            .or_else(|| self.parts.get(&("Normal".to_string(), part.to_string())))
    }

    /// Per-state missing-part census against the required part list.
    pub fn census(&self, required: &[&str]) -> BTreeMap<String, Vec<String>> {
        let mut out = BTreeMap::new();
        for state in STATES {
            let missing: Vec<String> = required
                .iter()
                .filter(|p| !self.parts.contains_key(&(state.to_string(), p.to_string())))
                .map(|p| p.to_string())
                .collect();
            out.insert(state.to_string(), missing);
        }
        out
    }
}

/// Dress-state selection: Weapon while attacking, else by HP fraction.
pub fn dress_state(hp: i32, max_hp: i32, attacking: bool) -> &'static str {
    if attacking {
        return "Weapon";
    }
    if max_hp <= 0 {
        return "Normal";
    }
    let frac = hp as f64 / max_hp as f64;
    if frac < 1.0 / 3.0 {
        "Broken2"
    } else if frac < 2.0 / 3.0 {
        "Broken"
    } else {
        "Normal"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture() -> PathBuf {
        // Unique directory per call: the tests in this binary run on
        // parallel threads, and a shared path let one test's fixture
        // reset delete the tree under another test's fixture build or
        // `Skin::load` scan.
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("frameparts-test-{}-{}", std::process::id(), n));
        let _ = fs::remove_dir_all(&dir);
        for state in STATES {
            let d = dir
                .join("Mod")
                .join("Player")
                .join("Sample")
                .join("Animation")
                .join(state);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("body.png"), format!("body-{state}")).unwrap();
            fs::write(d.join("head.png"), format!("head-{state}")).unwrap();
        }
        // Weapon state omits the wand in this fixture on purpose.
        let w = dir
            .join("Mod")
            .join("Player")
            .join("Sample")
            .join("Animation")
            .join("Normal");
        fs::write(w.join("wand.png"), "wand-normal").unwrap();
        dir
    }

    #[test]
    fn loads_part_dictionary() {
        let root = fixture();
        let skin = Skin::load(&root, "Sample").unwrap();
        assert_eq!(skin.parts.len(), 9); // 4 states x body/head + 1 wand
        assert!(skin.resolve("Broken2", "body").is_some());
    }

    #[test]
    fn missing_part_falls_back_to_normal() {
        let root = fixture();
        let skin = Skin::load(&root, "Sample").unwrap();
        let wand = skin.resolve("Weapon", "wand").unwrap();
        assert!(wand.path.to_string_lossy().contains("Normal"));
    }

    #[test]
    fn census_names_missing_parts() {
        let root = fixture();
        let skin = Skin::load(&root, "Sample").unwrap();
        let c = skin.census(&["body", "head", "wand"]);
        assert_eq!(c["Weapon"], vec!["wand".to_string()]);
        assert!(c["Normal"].is_empty());
    }

    #[test]
    fn dress_state_thresholds() {
        assert_eq!(dress_state(100, 100, false), "Normal");
        assert_eq!(dress_state(50, 100, false), "Broken");
        assert_eq!(dress_state(20, 100, false), "Broken2");
        assert_eq!(dress_state(20, 100, true), "Weapon");
        assert_eq!(dress_state(0, 0, false), "Normal");
    }

    #[test]
    fn missing_skin_is_an_error() {
        let root = fixture();
        assert!(Skin::load(&root, "NoSuchSkin").is_err());
    }
}
