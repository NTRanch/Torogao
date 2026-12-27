//! Front-end settings: the standard three items every hosted
//! title shares (text speed, master volume, fullscreen),
//! persisted as JSON beside the save slots. Settings are host
//! state by design — they never enter the session, the save
//! envelope, or the Tier-1 hash chain.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How fast dialogue text is presented. A shell consumes this;
/// the front-end only stores and cycles it.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSpeed {
    /// One character reveal pass at reading pace.
    #[default]
    Normal,
    /// Faster reveal.
    Fast,
    /// The whole line at once.
    Instant,
}

impl TextSpeed {
    /// The next speed in the cycle.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            TextSpeed::Normal => TextSpeed::Fast,
            TextSpeed::Fast => TextSpeed::Instant,
            TextSpeed::Instant => TextSpeed::Normal,
        }
    }

    /// The menu label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            TextSpeed::Normal => "Normal",
            TextSpeed::Fast => "Fast",
            TextSpeed::Instant => "Instant",
        }
    }
}

impl fmt::Display for TextSpeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// The front-end's persisted settings.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Settings {
    /// Dialogue text speed.
    pub text_speed: TextSpeed,
    /// Master volume, 0..=100.
    pub master_volume: u8,
    /// Whether the shell should present fullscreen.
    pub fullscreen: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            text_speed: TextSpeed::Normal,
            master_volume: 80,
            fullscreen: false,
        }
    }
}

impl Settings {
    /// The file settings live in under a front-end home.
    #[must_use]
    pub fn path_in(home: &Path) -> PathBuf {
        home.join("settings.json")
    }

    /// Loads settings from `path`; a missing or unreadable file
    /// yields the defaults (a shell must always boot).
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Persists settings to `path` (creating parent dirs).
    ///
    /// # Errors
    ///
    /// Returns the io error when the file cannot be written.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, text)
    }

    /// Steps the master volume by `delta` (clamped to 0..=100).
    pub fn step_volume(&mut self, delta: i16) {
        let next = i16::from(self.master_volume) + delta;
        self.master_volume = next.clamp(0, 100) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_clamps_and_speed_cycles() {
        let mut s = Settings::default();
        s.step_volume(50);
        assert_eq!(s.master_volume, 100);
        s.step_volume(-250);
        assert_eq!(s.master_volume, 0);
        assert_eq!(s.text_speed.next().next().next(), TextSpeed::Normal);
    }

    #[test]
    fn round_trips_through_disk() {
        let dir =
            std::env::temp_dir().join(format!("torogao-frontend-settings-{}", std::process::id()));
        let path = Settings::path_in(&dir);
        let s = Settings {
            master_volume: 30,
            text_speed: TextSpeed::Fast,
            ..Settings::default()
        };
        s.save(&path).expect("save");
        assert_eq!(Settings::load(&path), s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
