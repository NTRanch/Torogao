//! Part-assembled characters (S3, census A3 + DESIGN section 2).
//!
//! A character is assembled from named part IDs. Part IDs are
//! **asset-name keys, not table foreign keys**: a part resolves
//! when its name appears in the wardrobe key sets of record
//! (`s3-character-data.json`, `wardrobe_id_sets`); a non-empty part
//! name that resolves nowhere is recorded as a dangling reference
//! (48 in the seat census: Body 20, Hair 14, ClothUp 7, Glass 3,
//! Shoes 2, BodySkin 1, Ear 1 — Glass has no wardrobe table at all
//! and is UNVERIFIABLE in the seat's terms). Assembly never fails
//! on a dangling key: the slot is carried by name with its
//! resolution state, exactly as the source carries it.
//!
//! Presentation is a deterministic descriptor string (sorted
//! slots, declared offsets/rotations, face and controller names)
//! plus its FNV-1a hash; twin assemblies are byte-identical.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// The 12 part fields of a ConfNPC row, in row order.
pub const PART_FIELDS: [&str; 12] = [
    "Body",
    "BodySkin",
    "ClothUp",
    "ClothKuZi",
    "Hair",
    "NeiYi",
    "DefaultNY",
    "Shoes",
    "Ear",
    "Glass",
    "Hat",
    "Dick",
];

/// Which wardrobe key set a part field resolves against, if any.
fn key_set_for(field: &str) -> Option<&'static str> {
    match field {
        "Body" | "BodySkin" => Some("Body_values"),
        "ClothUp" | "ClothKuZi" => Some("Cloth"),
        "Hair" => Some("Hair"),
        "NeiYi" | "DefaultNY" => Some("NeiYi_values"),
        "Shoes" => Some("Shoes"),
        "Ear" => Some("Ear"),
        _ => None, // Glass / Hat / Dick: no wardrobe table in the set
    }
}

/// The wardrobe key sets of record, from the S3 character data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wardrobe {
    sets: BTreeMap<String, BTreeSet<String>>,
}

impl Wardrobe {
    /// Build from the `wardrobe_id_sets` object of the S3 data.
    pub fn from_s3_data(s3: &Value) -> Result<Self, String> {
        let obj = s3
            .get("wardrobe_id_sets")
            .and_then(Value::as_object)
            .ok_or("s3 data: wardrobe_id_sets missing")?;
        let mut sets = BTreeMap::new();
        for (name, ids) in obj {
            let set: BTreeSet<String> = ids
                .as_array()
                .ok_or("s3 data: wardrobe set not an array")?
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            sets.insert(name.clone(), set);
        }
        Ok(Self { sets })
    }

    /// Face set names (ConfFace IDs) live in their own set.
    pub fn face_ids(&self) -> Option<&BTreeSet<String>> {
        self.sets.get("Face")
    }

    fn resolves(&self, field: &str, part_id: &str) -> SlotResolution {
        match key_set_for(field) {
            Some(set_name) => match self.sets.get(set_name) {
                Some(set) if set.contains(part_id) => SlotResolution::Resolved,
                _ => SlotResolution::Dangling,
            },
            None => SlotResolution::Unverifiable,
        }
    }
}

/// Resolution state of one part slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotResolution {
    /// Empty slot (the source's `"None"` sentinel).
    Empty,
    /// Part name found in its wardrobe key set.
    Resolved,
    /// Part name found in no key set (asset-name key with no
    /// wardrobe entry — recorded, never dropped).
    Dangling,
    /// No wardrobe table exists for this field at all.
    Unverifiable,
}

/// One assembled part slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartSlot {
    pub field: String,
    pub part_id: String,
    pub offset: String,
    pub resolution: SlotResolution,
}

/// A ConfNPC row (or the DESIGN section 2 Mary row), kept as its
/// parsed JSON object so every censused field survives assembly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterRow {
    raw: Value,
}

impl CharacterRow {
    pub fn from_value(raw: Value) -> Self {
        Self { raw }
    }

    pub fn id(&self) -> &str {
        self.raw.get("ID").and_then(Value::as_str).unwrap_or("")
    }

    pub fn get_str(&self, field: &str) -> &str {
        self.raw
            .get(field)
            .and_then(Value::as_str)
            .unwrap_or("None")
    }

    pub fn get_i64(&self, field: &str) -> i64 {
        self.raw.get(field).and_then(Value::as_i64).unwrap_or(0)
    }

    pub fn get_bool(&self, field: &str) -> bool {
        self.raw
            .get(field)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// The offset/rotation field paired with a part field.
    fn offset_for(&self, field: &str) -> String {
        let name = match field {
            "Hair" => "HairOffset",
            "Hat" => "HatOffSet",
            "Ear" => "EarOffset",
            "Glass" => "GlassesOffset",
            "Dick" => "DickOffSet",
            _ => return "0:0:0".to_string(),
        };
        self.get_str(name).to_string()
    }
}

/// The DESIGN section 2 Mary row. Mary has no ConfNPC row; this row
/// is built from the seat's `mary_proposed_row` — censused values
/// where the graphs carry them, template defaults (the ID=None
/// template row) for the meters, authored placeholders named as
/// such in the S3 stage record (DESIGN Q4: Owner review).
pub fn mary_character_row() -> CharacterRow {
    let raw = serde_json::json!({
        "ID": "TeacherMary",
        "AllID": "TeacherMary",
        "CharDes": "None",
        "IsMan": false,
        "MaxCMDu": 80,
        "MaxHGDu": 10,
        "ChatNode": "ChatTecherMary",
        "ChatCMStartNode": "None",
        "ChatCMEndNode": "None",
        "ChatCMSuccess": "None",
        "IniCMSKill": "None",
        "ControllerSexy": "TeacherSEX",
        "ControllerBattle": "None",
        "ControllerCharShow": "None",
        "Body": "None",
        "BodySkin": "None",
        "ClothUp": "ClothMary",
        "ClothKuZi": "None",
        "Hair": "None",
        "NeiYi": "None",
        "DefaultNY": "None",
        "Shoes": "None",
        "Ear": "None",
        "Glass": "None",
        "Hat": "None",
        "Dick": "None",
        "HairColor": "#00ECFF",
        "BreastScale": 1,
        "IsBreatBoneMove": true,
        "IsCreatIK": false,
        "IdleBQ": "FaceReset",
        "MenuShowFace": "FaceReset"
    });
    CharacterRow::from_value(raw)
}

/// A fully assembled character: every part slot with its
/// resolution state, plus the presentation surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    pub id: String,
    pub slots: Vec<PartSlot>,
    pub face: String,
    pub controller_sexy: String,
    pub controller_battle: String,
    pub controller_show: String,
    pub chat_node: String,
    pub breast_scale: f64,
    pub breast_bone_move: bool,
    pub creat_ik: bool,
    pub hair_color: String,
}

impl Assembly {
    /// Slots carrying a non-empty part name that resolves nowhere
    /// (Dangling or Unverifiable) — the recorded dangling set.
    pub fn dangling(&self) -> Vec<&PartSlot> {
        self.slots
            .iter()
            .filter(|s| {
                matches!(
                    s.resolution,
                    SlotResolution::Dangling | SlotResolution::Unverifiable
                )
            })
            .collect()
    }

    /// The deterministic presentation descriptor: the assembled
    /// character as it presents (parts by name, offsets, face,
    /// controllers). Byte-identical across twin assemblies.
    pub fn present(&self) -> String {
        let mut out = format!(
            "char:{} face:{} sexy:{} battle:{} show:{} chat:{} breast:{} bone:{} ik:{} hair:{}",
            self.id,
            self.face,
            self.controller_sexy,
            self.controller_battle,
            self.controller_show,
            self.chat_node,
            self.breast_scale,
            self.breast_bone_move,
            self.creat_ik,
            self.hair_color
        );
        for slot in &self.slots {
            out.push_str(&format!(
                " | {}={}@{:?}({:?})",
                slot.field, slot.part_id, slot.offset, slot.resolution
            ));
        }
        out
    }

    /// FNV-1a 64 over the presentation descriptor.
    pub fn present_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in self.present().as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
}

/// Assemble one character row against the wardrobe key sets.
pub fn assemble(row: &CharacterRow, wardrobe: &Wardrobe) -> Assembly {
    let slots = PART_FIELDS
        .iter()
        .map(|field| {
            let part_id = row.get_str(field).to_string();
            let resolution = if part_id == "None" || part_id.is_empty() {
                SlotResolution::Empty
            } else {
                wardrobe.resolves(field, &part_id)
            };
            PartSlot {
                field: (*field).to_string(),
                part_id,
                offset: row.offset_for(field),
                resolution,
            }
        })
        .collect();
    Assembly {
        id: row.id().to_string(),
        slots,
        face: row.get_str("IdleBQ").to_string(),
        controller_sexy: row.get_str("ControllerSexy").to_string(),
        controller_battle: row.get_str("ControllerBattle").to_string(),
        controller_show: row.get_str("ControllerCharShow").to_string(),
        chat_node: row.get_str("ChatNode").to_string(),
        breast_scale: row
            .raw
            .get("BreastScale")
            .and_then(Value::as_f64)
            .unwrap_or(1.0),
        breast_bone_move: row.get_bool("IsBreatBoneMove"),
        creat_ik: row.get_bool("IsCreatIK"),
        hair_color: row.get_str("HairColor").to_string(),
    }
}

/// Parse the ConfNPC table (a JSON array of row objects).
pub fn parse_npc_rows(conf_npc_json: &str) -> Result<Vec<CharacterRow>, String> {
    let v: Value = serde_json::from_str(conf_npc_json).map_err(|e| e.to_string())?;
    let arr = v.as_array().ok_or("ConfNPC: not an array")?;
    Ok(arr.iter().cloned().map(CharacterRow::from_value).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mary_row_carries_the_censused_values() {
        let mary = mary_character_row();
        assert_eq!(mary.id(), "TeacherMary");
        assert_eq!(mary.get_i64("MaxCMDu"), 80);
        assert_eq!(mary.get_i64("MaxHGDu"), 10);
        assert_eq!(mary.get_str("ControllerSexy"), "TeacherSEX");
        assert_eq!(mary.get_str("ChatNode"), "ChatTecherMary");
        assert_eq!(mary.get_str("ClothUp"), "ClothMary");
    }
}
