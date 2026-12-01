//! Level-record interop: the prop home of the landed
//! `level-record/1` resolver (level-record DESIGN section 4,
//! section 8(a) — registry homes are pluggable; this module
//! is the home for registry name [`PROP_REGISTRY`]).
//!
//! For every `prop` / `weapon` placement, loading a level
//! must: resolve the id in the interim catalogue, compare the
//! record's freeze to the placement's `expect_freeze`, and —
//! for a gripped prop — bind its grips against its wielder's
//! puppet. Any failure refuses the whole load, by name
//! (the founding rule). Refusal names on this surface are the
//! landed design's: `LR-RESOLVE-ABSENT`,
//! `LR-RESOLVE-MISMATCH`, `LR-RESOLVE-HOME` (reconciliation
//! R-2: G-P0 section 6.2's `PRP-FREEZE` label is not used at
//! the level surface).
//!
//! Wielder binding (reconciliation R-5): the landed
//! level-record schema carries no per-placement wielder
//! field, so grip binding is driven by the prop record's own
//! `identity.wielder` declaration, against a puppet set the
//! loader's caller supplies keyed by that declaration. A
//! gripped prop whose wielder puppet is not supplied refuses
//! the load — never an unbound staging.
//!
//! Placements of other kinds, and prop placements naming
//! another registry, refuse `LR-RESOLVE-HOME` in this loader:
//! their homes are other programmes' surfaces, and an
//! unreadable home never degrades to a skipped resolution.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::canon::freeze_hex;
use crate::catalogue::Catalogue;
use crate::refusal::{R, Refusal};
use crate::resolve::resolve_grips;
use crate::scene::{PlacedProp, place_prop};
use crate::validate::{as_arr, as_obj, req};

/// The registry home name this loader serves: the interim
/// prop catalogue (G-P0 DESIGN section 6.3), named by this
/// programme under the landed design's class-registry rule.
pub const PROP_REGISTRY: &str = "torogao-prop";

const PLACEMENTS_MAX: usize = 256;

/// Loads a level record's prop placements into scene
/// citizens, or refuses the whole load by name.
///
/// `puppets` maps a wielder declaration (a record's
/// `identity.wielder` string) to that wielder's
/// `torogao-template/1` puppet document. `body`, when
/// supplied, provides wielder measurements for grip span
/// checks.
pub fn load_level_props(
    level: &Value,
    catalogue: &Catalogue,
    puppets: &BTreeMap<String, Value>,
    body: Option<&Value>,
) -> R<Vec<PlacedProp>> {
    let level = as_obj(level, "level-record")
        .map_err(|_| Refusal::new("LR-SHAPE", "level record is not an object"))?;
    let placements = level
        .get("placements")
        .ok_or_else(|| Refusal::new("LR-SHAPE", "level record carries no placements"))?;
    let placements = as_arr(placements, "level.placements")
        .map_err(|_| Refusal::new("LR-SHAPE", "level placements is not an array"))?;
    if placements.len() > PLACEMENTS_MAX {
        return Err(Refusal::new(
            "LR-SHAPE",
            format!(
                "level record: {} placements, over the {PLACEMENTS_MAX} bound",
                placements.len()
            ),
        ));
    }
    let mut citizens: Vec<PlacedProp> = Vec::new();
    for placement in placements {
        citizens.push(load_one_placement(placement, catalogue, puppets, body)?);
    }
    Ok(citizens)
}

fn load_one_placement(
    placement: &Value,
    catalogue: &Catalogue,
    puppets: &BTreeMap<String, Value>,
    body: Option<&Value>,
) -> R<PlacedProp> {
    let placement = as_obj(placement, "placement")
        .map_err(|_| Refusal::new("LR-SHAPE", "placement is not an object"))?;
    let placement_id = placement
        .get("placement_id")
        .and_then(Value::as_str)
        .ok_or_else(|| Refusal::new("LR-SHAPE", "placement carries no placement_id"))?;
    let kind = placement.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind != "prop" && kind != "weapon" {
        return Err(Refusal::new(
            "LR-RESOLVE-HOME",
            format!(
                "placement `{placement_id}`: kind `{kind}` is not served by the \
                 prop loader; its home is another programme's surface and this \
                 load refuses rather than skipping its resolution"
            ),
        ));
    }
    let registry = placement
        .get("registry")
        .and_then(Value::as_str)
        .unwrap_or("");
    if registry != PROP_REGISTRY {
        return Err(Refusal::new(
            "LR-RESOLVE-HOME",
            format!(
                "placement `{placement_id}`: registry `{registry}` is not a home \
                 this loader can read (the prop home is `{PROP_REGISTRY}`)"
            ),
        ));
    }
    let id = placement.get("id").and_then(Value::as_str).unwrap_or("");
    let expect_freeze = placement
        .get("expect_freeze")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            Refusal::new(
                "LR-SHAPE",
                format!("placement `{placement_id}`: a prop placement carries expect_freeze"),
            )
        })?;
    let entry = catalogue.find(id).ok_or_else(|| {
        Refusal::new(
            "LR-RESOLVE-ABSENT",
            format!(
                "placement `{placement_id}`: no entry under id `{id}` in \
                 registry `{registry}`"
            ),
        )
    })?;
    let stated = entry.get("freeze").and_then(Value::as_str).unwrap_or("");
    if stated != expect_freeze {
        return Err(Refusal::new(
            "LR-RESOLVE-MISMATCH",
            format!(
                "placement `{placement_id}`: id `{id}` expected freeze \
                 {expect_freeze}, registry holds {stated}"
            ),
        ));
    }
    let record = catalogue.read_record(entry)?;
    let actual = freeze_hex(&record);
    if actual != expect_freeze {
        return Err(Refusal::new(
            "LR-RESOLVE-MISMATCH",
            format!(
                "placement `{placement_id}`: id `{id}` expected freeze \
                 {expect_freeze}, the record itself re-freezes to {actual}"
            ),
        ));
    }
    // Grip binding, driven by the record's own wielder
    // declaration (reconciliation R-5).
    let record_map = as_obj(&record, "record")?;
    let grips = as_arr(
        req(record_map, "grips", "record").map_err(|e| {
            Refusal::new(
                &e.code,
                format!("placement `{placement_id}`: {}", e.message),
            )
        })?,
        "grips",
    )?;
    if grips.is_empty() {
        return place_prop(&record, placement_id, None, &[]);
    }
    let wielder = record_map
        .get("identity")
        .and_then(|i| i.get("wielder"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            Refusal::new(
                "PRP-GRIP-ANCHOR",
                format!(
                    "placement `{placement_id}`: the record declares grips but \
                     no wielder; there is no puppet to bind against"
                ),
            )
        })?;
    let puppet = puppets.get(wielder).ok_or_else(|| {
        Refusal::new(
            "PRP-GRIP-ANCHOR",
            format!(
                "placement `{placement_id}`: wielder `{wielder}`'s puppet was \
                 not supplied to the loader; the load refuses rather than \
                 staging an unbound gripped prop"
            ),
        )
    })?;
    let binding = resolve_grips(&record, puppet, body).map_err(|e| {
        Refusal::new(
            &e.code,
            format!("placement `{placement_id}`: {}", e.message),
        )
    })?;
    place_prop(&record, placement_id, Some(&binding), &[])
}
