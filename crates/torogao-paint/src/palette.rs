//! Per-character palettes (SPEC SS4.4): a palette is data,
//! a RON list of (name, RGB) swatches. Loading one returns
//! its SHA-256 alongside, because a document records which
//! palette record it was painted against (SS3.5).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{PaintError, PaintResult};
use crate::hash::sha256_bytes;

/// Swatches in one palette: bounded, like everything else.
pub const SWATCHES_MAX: usize = 1024;
/// Ceiling on a palette file's byte length.
pub const PALETTE_FILE_BYTES_MAX: usize = 1024 * 1024;

/// One palette entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Swatch {
    /// The swatch's name in the character record.
    pub name: String,
    /// The swatch colour.
    pub rgb: [u8; 3],
    /// The shared style this swatch references, when it is
    /// a shared style (OpenToonz adaptation SS2.9): the id
    /// of a style in a `lumen-style-table/1` table. `rgb`
    /// then holds the last resolved value — the record a
    /// document was painted against — and
    /// [`Palette::resolve_shared`] re-resolves it through
    /// the current table. Absent (and omitted from the RON
    /// record) for document-local swatches, so existing
    /// palette records are byte-identical.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<String>,
}

/// A loaded palette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    /// The palette's name (a character, a scene, a study).
    pub name: String,
    /// The swatches, in record order.
    pub swatches: Vec<Swatch>,
}

impl Palette {
    /// Load a palette from a RON file, returning the
    /// palette and the file's SHA-256 (hex record form is
    /// the caller's `hash::to_hex`).
    pub fn load(path: &Path) -> PaintResult<(Palette, [u8; 32])> {
        let bytes = crate::format::read_bounded(path, PALETTE_FILE_BYTES_MAX)?;
        let sha = sha256_bytes(&bytes);
        let text = String::from_utf8(bytes)
            .map_err(|_| PaintError::format("palette file is not UTF-8"))?;
        let palette: Palette = ron::from_str(&text)
            .map_err(|err| PaintError::format(format!("palette parse failed: {err}")))?;
        palette.validate()?;
        Ok((palette, sha))
    }

    /// Serialize to RON text (the on-disk record form).
    pub fn to_ron(&self) -> PaintResult<String> {
        self.validate()?;
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::new())
            .map_err(|err| PaintError::format(format!("palette serialize failed: {err}")))
    }

    /// The built-in working palette: paper, ink, and a
    /// small spread, so the editor's panel is never empty
    /// before a character record is loaded. Named as what
    /// it is — working defaults, not a character record.
    pub fn working_defaults() -> Palette {
        let named: [(&str, [u8; 3]); 10] = [
            ("ink", [24, 22, 28]),
            ("paper", [244, 240, 232]),
            ("shadow", [88, 80, 96]),
            ("mid", [152, 144, 156]),
            ("skin light", [246, 205, 178]),
            ("skin shade", [196, 132, 108]),
            ("accent red", [178, 44, 52]),
            ("accent blue", [52, 84, 168]),
            ("accent gold", [206, 158, 58]),
            ("accent green", [74, 138, 92]),
        ];
        Palette {
            name: "working defaults".to_string(),
            swatches: named
                .iter()
                .map(|(name, rgb)| Swatch {
                    name: (*name).to_string(),
                    rgb: *rgb,
                    shared: None,
                })
                .collect(),
        }
    }

    /// The shared style ids this palette references, in
    /// swatch order (one entry per shared swatch).
    pub fn shared_ids(&self) -> Vec<&str> {
        self.swatches
            .iter()
            .filter_map(|swatch| swatch.shared.as_deref())
            .collect()
    }

    /// The freeze check for shared references: every
    /// shared swatch's id must resolve in `table` to a
    /// colour style. An unknown id — or a texture style
    /// backing an RGB swatch — is a refusal naming the id,
    /// so a palette is never frozen against a table that
    /// cannot govern it.
    pub fn freeze_check(&self, table: &crate::shared_style::SharedStyleTable) -> PaintResult<()> {
        for swatch in &self.swatches {
            if let Some(id) = &swatch.shared {
                match table.resolve(id, 0)? {
                    crate::shared_style::ResolvedShared::Color(_) => {}
                    crate::shared_style::ResolvedShared::Texture(texture) => {
                        return Err(PaintError::invalid(format!(
                            "swatch {:?} references texture style {id:?} (texture {texture:?}); a swatch needs a colour style",
                            swatch.name
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    /// Resolve every shared swatch through `table` at
    /// `frame`, returning the resolved palette: shared
    /// swatches take the table's current value (quantised
    /// by [`crate::shared_style::color_to_swatch_rgb`]),
    /// local swatches pass through untouched. This is the
    /// palette a document is painted and re-opened
    /// against; recorded ops are not rewritten.
    pub fn resolve_shared(
        &self,
        table: &crate::shared_style::SharedStyleTable,
        frame: i64,
    ) -> PaintResult<Palette> {
        self.freeze_check(table)?;
        let mut resolved = self.clone();
        for swatch in &mut resolved.swatches {
            if let Some(id) = &swatch.shared {
                match table.resolve(id, frame)? {
                    crate::shared_style::ResolvedShared::Color(color) => {
                        swatch.rgb = crate::shared_style::color_to_swatch_rgb(color);
                    }
                    crate::shared_style::ResolvedShared::Texture(_) => {
                        unreachable!("freeze_check refused texture styles above")
                    }
                }
            }
        }
        Ok(resolved)
    }

    fn validate(&self) -> PaintResult<()> {
        if self.swatches.len() > SWATCHES_MAX {
            return Err(PaintError::limit(
                "palette swatches",
                self.swatches.len() as u64,
                SWATCHES_MAX as u64,
            ));
        }
        if self.name.is_empty() {
            return Err(PaintError::format("palette name is empty"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_ron_round_trip() {
        let palette = Palette::working_defaults();
        let text = palette.to_ron().expect("serialize");
        let back: Palette = ron::from_str(&text).expect("parse");
        assert_eq!(back, palette);
    }

    #[test]
    fn adversarial_palette_refusals() {
        let unknown_field = "(name: \"x\", swatches: [], bogus: 1)";
        assert!(ron::from_str::<Palette>(unknown_field).is_err());
        let too_many = Palette {
            name: "x".to_string(),
            swatches: (0..SWATCHES_MAX + 1)
                .map(|i| Swatch {
                    name: format!("s{i}"),
                    rgb: [0, 0, 0],
                    shared: None,
                })
                .collect(),
        };
        assert!(too_many.validate().is_err());
    }
}

#[cfg(test)]
mod adversarial_tests {
    use super::*;

    #[test]
    fn adversarial_palette_empty_name_refuses() {
        let palette = Palette {
            name: String::new(),
            swatches: Vec::new(),
        };
        assert!(palette.to_ron().is_err());
    }
}
