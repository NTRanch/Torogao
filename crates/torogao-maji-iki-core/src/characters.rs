//! Character runtime differentiation (S4) — the Q10 binding
//! model.
//!
//! # The Q10 binding model (NEW DESIGN — read as such)
//!
//! DESIGN.md §2.2 / Q10 establish the premise: the source has
//! **no per-character data in its pose system** — one shared
//! part-rig pose system serves every character, and characters
//! are differentiated at runtime. The binding model below is
//! therefore **new clean-room design by this build, not
//! recovered behaviour**, and it is deliberately narrow: it
//! binds only what the shipped data actually differentiates,
//! and invents no gameplay stats the source does not carry.
//!
//! What binds, where, and why:
//!
//! 1. **Identity binds from the Prof table** (S3 loader): the
//!    nine profiled characters are the nine `キャラID` prefixes
//!    (indices 0..=8, 30 Prof rows each). The profile's NAME /
//!    CLASS rows are the character's display identity. This is
//!    data, not design: the census counts nine profiled girls
//!    and the Prof table is their record of record.
//! 2. **Face and costume bind from Prof presentation rows**:
//!    each character's `FACE` row carries a default face/mouth
//!    cell pair (`顔00口00` form) and `FACE_X` an alternate
//!    pair; `BODY` / `BODY_X` carry a default and an alternate
//!    costume (leading number = costume id, rest = label);
//!    `CUM` / `CUM_X` likewise. The runtime binds these as the
//!    character's *presentation parameter set*: default state
//!    uses the plain rows; while a reaction layer is active
//!    (sex-room) or the character is in her alternate state
//!    (classroom/menu X state), the X rows govern. The
//!    plain/X pairing is the data's own shape; the rule
//!    "reaction active ⇒ X face" is this build's design
//!    decision, stated here as new design.
//! 3. **The timed still family binds by character name** under
//!    the source's own selection rule (Q7): ミサキ→EroSurv_1,
//!    ユキノ→EroSurv_2, リコ→EroSurv_3, ヒカリ→EroSurv_4,
//!    コハル→EroSurv_5, any other name → EroSurv_1. This rule
//!    IS recovered behaviour (Q7), not new design; it is the
//!    one place the source differentiates characters by name.
//! 4. **The voice/SoundData key binds as the character's short
//!    name** (the `キャラID` suffix): the SoundData table is
//!    keyed by (category, character, level, number), and the
//!    character component is the name the Prof table carries.
//! 5. **Pose documents bind by day, shared by all characters**:
//!    the four frozen poses are day variants of one sex-room
//!    pose set (base / day-2 / day-4 / day-6 by their frozen
//!    names); every character plays the same documents. No
//!    per-character sheet, clip, or scale factor exists in
//!    this model, because none exists in the data — inventing
//!    one would be fabrication, not adaptation.
//! 6. **Nothing else binds.** No per-character speed, gauge,
//!    or reaction-sensitivity parameter is created: the
//!    source's gauge/tank blocks are pose-level data (R5),
//!    carried by the sex-room session, not by characters.

use crate::data::{Lang, Tables};
use crate::stills::{StillFamily, timed_family_for_character_name};

/// The number of profiled characters (census: nine).
pub const CHARACTER_COUNT: usize = 9;

/// Prof rows per character (census: 30 each, 270 total).
pub const PROF_ROWS_PER_CHARACTER: usize = 30;

/// A face presentation: face cell + mouth cell, parsed from
/// the Prof `顔00口00` form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceSpec {
    pub face: u32,
    pub mouth: u32,
}

/// Parse a Prof face string of the form `顔<nn>口<nn>`.
/// Returns `None` on any other shape — the parser refuses
/// rather than guessing at presentation data.
#[must_use]
pub fn parse_face_spec(text: &str) -> Option<FaceSpec> {
    let rest = text.strip_prefix('顔')?;
    let (face, rest) = take_digits(rest)?;
    let rest = rest.strip_prefix('口')?;
    let (mouth, rest) = take_digits(rest)?;
    if !rest.is_empty() {
        return None;
    }
    Some(FaceSpec {
        face: face.parse().ok()?,
        mouth: mouth.parse().ok()?,
    })
}

fn take_digits(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    if end == 0 {
        return None;
    }
    Some((&text[..end], &text[end..]))
}

/// A costume presentation: the leading costume id plus its
/// label, from a Prof BODY row (`00制服` form).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostumeSpec {
    pub id: u32,
    pub label: String,
}

/// Parse a Prof costume string: leading digits are the id,
/// the remainder is the label.
#[must_use]
pub fn parse_costume_spec(text: &str) -> Option<CostumeSpec> {
    let (digits, label) = take_digits(text)?;
    Some(CostumeSpec {
        id: digits.parse().ok()?,
        label: label.to_string(),
    })
}

/// One character's bound profile: the Q10 parameter set.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterProfile {
    /// Prof character index, 0..=8.
    pub index: u32,
    /// The full `キャラID` (`0_アリナ` form).
    pub chara_id: String,
    /// The short name (the `キャラID` suffix): the still-family
    /// selection key (Q7) and the SoundData character key.
    pub short_name: String,
    /// Display name from the NAME row, per language.
    pub display_name: [String; 3],
    /// Default face (FACE row) and alternate face (FACE_X row).
    pub face: FaceSpec,
    pub face_x: FaceSpec,
    /// Default costume (BODY row) and alternate (BODY_X row).
    pub costume: CostumeSpec,
    pub costume_x: CostumeSpec,
    /// The timed still family this character plays (Q7 rule).
    pub still_family: StillFamily,
}

impl CharacterProfile {
    fn row<'a>(
        rows: &[&'a crate::data::ProfRow],
        id: &str,
    ) -> Result<&'a crate::data::ProfRow, String> {
        rows.iter()
            .find(|r| r.id == id)
            .copied()
            .ok_or_else(|| format!("Prof row `{id}` missing"))
    }

    /// Bind one character from her Prof rows.
    fn from_rows(index: u32, rows: &[&crate::data::ProfRow]) -> Result<CharacterProfile, String> {
        if rows.len() != PROF_ROWS_PER_CHARACTER {
            return Err(format!(
                "character {index} has {} Prof rows, expected {PROF_ROWS_PER_CHARACTER}",
                rows.len()
            ));
        }
        let chara_id = rows[0].chara_id.clone();
        let short_name = chara_id
            .split_once('_')
            .map(|(_, name)| name.to_string())
            .ok_or_else(|| format!("キャラID `{chara_id}` has no name suffix"))?;
        let name_row = Self::row(rows, "NAME")?;
        let display_name = [
            name_row.data[0].get(Lang::Ja).to_string(),
            name_row.data[0].get(Lang::En).to_string(),
            name_row.data[0].get(Lang::Zh).to_string(),
        ];
        let face = parse_face_spec(Self::row(rows, "FACE")?.data[0].get(Lang::Ja))
            .ok_or_else(|| format!("character {index} FACE row is not in 顔nn口nn form"))?;
        let face_x = parse_face_spec(Self::row(rows, "FACE_X")?.data[0].get(Lang::Ja))
            .ok_or_else(|| format!("character {index} FACE_X row is not in 顔nn口nn form"))?;
        let costume = parse_costume_spec(Self::row(rows, "BODY")?.data[0].get(Lang::Ja))
            .ok_or_else(|| format!("character {index} BODY row has no costume id"))?;
        let costume_x = parse_costume_spec(Self::row(rows, "BODY_X")?.data[0].get(Lang::Ja))
            .ok_or_else(|| format!("character {index} BODY_X row has no costume id"))?;
        let still_family = timed_family_for_character_name(&short_name);
        Ok(CharacterProfile {
            index,
            chara_id,
            short_name,
            display_name,
            face,
            face_x,
            costume,
            costume_x,
            still_family,
        })
    }
}

/// Bind all nine characters from the loaded Prof table.
/// Fails closed: a missing character, a wrong row count, or a
/// malformed presentation row is an error, never a default.
pub fn bind_characters(tables: &Tables) -> Result<Vec<CharacterProfile>, String> {
    let mut profiles = Vec::with_capacity(CHARACTER_COUNT);
    for index in 0..CHARACTER_COUNT as u32 {
        let rows: Vec<&crate::data::ProfRow> = tables
            .prof
            .iter()
            .filter(|r| r.chara_index == index)
            .collect();
        profiles.push(CharacterProfile::from_rows(index, &rows)?);
    }
    Ok(profiles)
}

/// A character at runtime: her bound profile plus the live
/// presentation state the Q10 model switches (default vs X
/// presentation, driven by reaction activity / phase state).
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterRuntime {
    profile: CharacterProfile,
    alternate: bool,
}

impl CharacterRuntime {
    pub fn new(profile: CharacterProfile) -> CharacterRuntime {
        CharacterRuntime {
            profile,
            alternate: false,
        }
    }

    pub fn profile(&self) -> &CharacterProfile {
        &self.profile
    }

    /// Whether the X (alternate) presentation rows govern.
    pub fn is_alternate(&self) -> bool {
        self.alternate
    }

    /// Switch the presentation state. The sex-room presentation
    /// drives this from reaction-layer activity; classroom and
    /// menu presentations drive it from their X-state flags.
    pub fn set_alternate(&mut self, alternate: bool) {
        self.alternate = alternate;
    }

    /// The face the character currently presents.
    pub fn current_face(&self) -> FaceSpec {
        if self.alternate {
            self.profile.face_x
        } else {
            self.profile.face
        }
    }

    /// The costume the character currently presents.
    pub fn current_costume(&self) -> &CostumeSpec {
        if self.alternate {
            &self.profile.costume_x
        } else {
            &self.profile.costume
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Tri;

    fn prof_row(index: u32, id: &str, data0: &str) -> crate::data::ProfRow {
        let mut data: [Tri; 5] = Default::default();
        data[0].ja = data0.to_string();
        crate::data::ProfRow {
            chara_id: format!("{index}_テスト"),
            chara_index: index,
            id: id.to_string(),
            data,
        }
    }

    #[test]
    fn face_and_costume_parsers_read_the_prof_forms() {
        assert_eq!(
            parse_face_spec("顔00口00"),
            Some(FaceSpec { face: 0, mouth: 0 })
        );
        assert_eq!(
            parse_face_spec("顔03口12"),
            Some(FaceSpec { face: 3, mouth: 12 })
        );
        assert_eq!(parse_face_spec("顔のみ"), None);
        assert_eq!(parse_face_spec(""), None);
        let costume = parse_costume_spec("06下着(パイ隠し)").unwrap();
        assert_eq!(costume.id, 6);
        assert_eq!(costume.label, "下着(パイ隠し)");
        assert_eq!(parse_costume_spec("制服"), None);
    }

    #[test]
    fn binding_requires_the_full_row_set() {
        let mut tables = Tables {
            adv: vec![],
            fadv: vec![],
            handbook: vec![],
            kabe_mes: vec![],
            local_text: vec![],
            skills: vec![],
            mes: vec![],
            prof: vec![],
            sadv: vec![],
        };
        // One character, incomplete: binding must refuse.
        tables.prof.push(prof_row(0, "NAME", "名前"));
        assert!(bind_characters(&tables).is_err());
    }

    #[test]
    fn runtime_switches_face_and_costume_with_the_x_state() {
        let profile = CharacterProfile {
            index: 0,
            chara_id: "0_アリナ".to_string(),
            short_name: "アリナ".to_string(),
            display_name: ["神城アリナ".into(), String::new(), String::new()],
            face: FaceSpec { face: 0, mouth: 0 },
            face_x: FaceSpec { face: 3, mouth: 3 },
            costume: CostumeSpec {
                id: 0,
                label: "制服".into(),
            },
            costume_x: CostumeSpec {
                id: 6,
                label: "下着".into(),
            },
            still_family: StillFamily::Timed(1),
        };
        let mut rt = CharacterRuntime::new(profile);
        assert_eq!(rt.current_face().face, 0);
        rt.set_alternate(true);
        assert_eq!(rt.current_face().face, 3);
        assert_eq!(rt.current_costume().id, 6);
    }
}
