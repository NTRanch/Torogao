//! The `events` lane of a `torogao-motion-clip/2` document
//! (Pure Onyx audit lane B5, 2026-12-04; proposed there,
//! ADOPTED 2026-12-07 by Owner commission of the Character
//! Capability Build-Out programme, tranche T2 / GAP-02 —
//! see the adopted amendment in FORMATS.md).
//!
//! A clip's channels carry continuous curves and its exposure
//! section carries discrete holds; the event lane carries
//! discrete *acts*: timed, named events on the clip timeline
//! that a runtime performs when the playhead reaches them.
//!
//! Event names are FREE (widened 2026-12-07, Owner ruling,
//! decision walk item 13): any name satisfying the stated
//! discipline — identifier-shaped, 1 to
//! [`EVENT_NAME_BYTES_MAX`] bytes — is legal. The widening
//! follows the corpus evidence: the staged-scene roster that
//! motivated this lane (character-standards study, MOTION
//! S-M3: 4,654 events over 1,561 clips) names its acts freely
//! — `PlaySFX`, `PlayActorFX`, `PlaySound`, `PlayFXOnBone`,
//! `CombatCollisionDetection`, `ShootGun`, `SetCrossfadeMode`,
//! and more — so a closed vocabulary would refuse exactly the
//! material the lane exists to carry. A name the format does
//! not know is DATA, never an error: it is carried, resolved
//! by the evaluator like any other, and surfaced to census
//! tooling by [`free_event_names`]. Names are opaque to the
//! player; behaviour never branches on a name's meaning.
//!
//! Eight names form the WELL-KNOWN subset ([`EVENT_NAMES`]),
//! the Pure Onyx fixture set, measured from that title's
//! animation-event roster (PACK-pure-onyx.md section 8.2) and
//! carried as mechanism only — no data from the reference
//! title enters here:
//!
//! - `hit_detect_on` / `hit_detect_off` — the hit window opens
//!   and closes (the clip timeline is the telegraph: hit
//!   detection is literally not on during anticipation);
//! - `hitbox_preset_swap` — swap to the named hitbox preset
//!   (the preset name rides as the event's `payload`; presets
//!   themselves are data elsewhere, e.g. a collider-set record);
//! - `interrupt_check` — the point where an interrupt may
//!   cancel the remainder of the clip;
//! - `projectile_fire` — fire a projectile (an optional
//!   projectile name rides as `payload`);
//! - `invincibility_on` / `invincibility_off` — the
//!   invincibility window;
//! - `flash` — the telegraph flash.
//!
//! Payload law follows the same split: the well-known names
//! keep the law stated above (required for
//! `hitbox_preset_swap`, optional for `projectile_fire`,
//! refused for the rest); a free name MAY carry a payload —
//! the act's argument, e.g. the sound a `PlaySFX` names —
//! and never must.
//!
//! The lane is ADDITIVE and optional: a document without an
//! `events` field has no events and validates, freezes, and
//! evaluates exactly as before this lane existed. The freeze
//! hash covers the lane like every other section (the
//! canonical form is the document without its freeze block),
//! so an event-lane document twin-freezes byte-identically
//! under the standing freeze discipline.
//!
//! The stated duplicate rule: two events with the SAME name
//! at the SAME frame are a refusal
//! (`TG-CLIP-EVENT-DUPLICATE`) — one act cannot fire twice
//! at one instant under one name. Distinct names at the same
//! frame are legal and fire in document order. Events are
//! authored in non-decreasing frame order; an event earlier
//! than its predecessor refuses (`TG-CLIP-EVENT-ORDER`).

use serde_json::Value;

use crate::error::{FormatResult, TorogaoError};

/// Most events one clip's event lane may carry.
pub const EVENTS_MAX: usize = 4096;
/// Longest legal event payload, in bytes — the clip format's
/// general name bound.
pub const EVENT_PAYLOAD_BYTES_MAX: usize = 128;
/// Longest legal event name, in bytes — the clip format's
/// general name bound, the same bound the payload carries.
pub const EVENT_NAME_BYTES_MAX: usize = 128;

/// The well-known event subset, in the order the fixture
/// set names it: the Pure Onyx combat-fixture names whose
/// payload law the format itself states. Every other legal
/// name is a free name — carried as data, never refused for
/// being unknown (widened 2026-12-07; see the module docs).
pub const EVENT_NAMES: [&str; 8] = [
    "hit_detect_on",
    "hit_detect_off",
    "hitbox_preset_swap",
    "interrupt_check",
    "projectile_fire",
    "invincibility_on",
    "invincibility_off",
    "flash",
];

/// Whether `name` is one of the well-known subset
/// ([`EVENT_NAMES`]) whose payload law the format states.
#[must_use]
pub fn is_well_known_event_name(name: &str) -> bool {
    EVENT_NAMES.contains(&name)
}

/// Gate one event name against the stated discipline: a name
/// is an identifier-shaped string of 1 to
/// [`EVENT_NAME_BYTES_MAX`] bytes — the first byte an ASCII
/// letter or `_`, the rest ASCII letters, digits, or `_`.
/// That is the shape of every name in the measured corpus
/// roster and of the well-known subset alike. Anything else
/// refuses (`TG-CLIP-EVENT-NAME`): the lane carries free
/// names, not free text, so a malformed name can never
/// silently become a no-op at runtime.
fn validate_event_name(name: &str) -> FormatResult<()> {
    if name.is_empty() {
        return refuse(
            "TG-CLIP-EVENT-NAME",
            format!(
                "an event name is empty; a name is 1 to {EVENT_NAME_BYTES_MAX} bytes \
                 of identifier characters"
            ),
        );
    }
    if name.len() > EVENT_NAME_BYTES_MAX {
        return refuse(
            "TG-CLIP-EVENT-NAME",
            format!(
                "event name {name:?} is {} bytes, over the {EVENT_NAME_BYTES_MAX}-byte limit",
                name.len()
            ),
        );
    }
    let mut bytes = name.bytes();
    let first = bytes.next().unwrap_or(0);
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return refuse(
            "TG-CLIP-EVENT-NAME",
            format!(
                "event name {name:?} does not start with an ASCII letter or '_'; \
                 names are identifier-shaped"
            ),
        );
    }
    if let Some(bad) = bytes.find(|byte| !(byte.is_ascii_alphanumeric() || *byte == b'_')) {
        return refuse(
            "TG-CLIP-EVENT-NAME",
            format!(
                "event name {name:?} contains the byte 0x{bad:02x}; names are ASCII \
                 letters, digits, and '_' only"
            ),
        );
    }
    Ok(())
}

/// Whether an event of this name MUST carry a payload.
/// Only a well-known name carries a requirement; a free
/// name's payload is its own data.
fn payload_required(name: &str) -> bool {
    name == "hitbox_preset_swap"
}

/// Whether an event of this name MAY carry a payload. The
/// well-known subset keeps its stated law; a free name may
/// always carry one (the act's argument, carried as data).
fn payload_allowed(name: &str) -> bool {
    if is_well_known_event_name(name) {
        matches!(name, "hitbox_preset_swap" | "projectile_fire")
    } else {
        true
    }
}

/// One timed, named event on the clip timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipEvent {
    /// Integer frame the event fires on, inside the clip range.
    pub frame: i64,
    /// The event's name: a well-known name from
    /// [`EVENT_NAMES`] or any free name satisfying the
    /// stated discipline (see [`validate_event_name`]).
    pub name: String,
    /// The payload, where the event's name admits one: the
    /// hitbox preset name for `hitbox_preset_swap`, an
    /// optional projectile name for `projectile_fire`.
    pub payload: Option<String>,
}

/// Shorthand for a refusal in the event vocabulary.
fn refuse<T>(code: &'static str, message: String) -> FormatResult<T> {
    Err(TorogaoError::new(code, message))
}

/// Gate an event list against the clip range: the count
/// bound, then event by event in document order — name
/// satisfying the stated discipline (a free name is data,
/// never a refusal), frame inside the range, payload law
/// for the name, non-decreasing frame order, and the
/// duplicate rule (same name at the same frame refuses).
pub fn census(events: &[ClipEvent], range: (i64, i64)) -> FormatResult<()> {
    let (range_start, range_end) = range;
    if events.len() > EVENTS_MAX {
        return refuse(
            "TG-CLIP-EVENT-TOO-MANY",
            format!(
                "{} events is over the {EVENTS_MAX} per-document limit",
                events.len()
            ),
        );
    }
    let mut previous_frame: Option<i64> = None;
    for (index, event) in events.iter().enumerate() {
        let here = format!("event {index} ({:?})", event.name);
        validate_event_name(&event.name).map_err(|error| {
            TorogaoError::new(error.code(), format!("{here}: {}", error.message()))
        })?;
        if event.frame < range_start || event.frame > range_end {
            return refuse(
                "TG-CLIP-EVENT-RANGE",
                format!(
                    "{here}: frame {} reaches outside the clip range \
                     {range_start}..={range_end}",
                    event.frame
                ),
            );
        }
        match &event.payload {
            Some(payload) => {
                if payload.is_empty() || payload.len() > EVENT_PAYLOAD_BYTES_MAX {
                    return refuse(
                        "TG-CLIP-EVENT-PAYLOAD",
                        format!(
                            "{here}: payload is empty or longer than \
                             {EVENT_PAYLOAD_BYTES_MAX} bytes"
                        ),
                    );
                }
                if !payload_allowed(&event.name) {
                    return refuse(
                        "TG-CLIP-EVENT-PAYLOAD",
                        format!("{here}: this event name carries no payload"),
                    );
                }
            }
            None => {
                if payload_required(&event.name) {
                    return refuse(
                        "TG-CLIP-EVENT-PAYLOAD",
                        format!("{here}: this event name requires a payload (the preset name)"),
                    );
                }
            }
        }
        if let Some(previous) = previous_frame {
            if event.frame < previous {
                return refuse(
                    "TG-CLIP-EVENT-ORDER",
                    format!(
                        "{here}: frame {} precedes the previous event's frame {previous}; \
                         events are authored in non-decreasing frame order",
                        event.frame
                    ),
                );
            }
        }
        previous_frame = Some(event.frame);
        // The duplicate rule: the same name at the same frame
        // as any earlier event refuses. (Frames are ordered,
        // so only same-frame predecessors can collide.)
        for earlier in events.iter().take(index) {
            if earlier.frame == event.frame && earlier.name == event.name {
                return refuse(
                    "TG-CLIP-EVENT-DUPLICATE",
                    format!(
                        "{here}: an event named {:?} already fires at frame {}; \
                         the same name may not fire twice at one frame",
                        event.name, event.frame
                    ),
                );
            }
        }
    }
    Ok(())
}

/// The events firing at `frame`, in document order.
#[must_use]
pub fn events_at(events: &[ClipEvent], frame: i64) -> Vec<&ClipEvent> {
    events.iter().filter(|event| event.frame == frame).collect()
}

/// The free names an event list carries — every distinct
/// name outside the well-known subset ([`EVENT_NAMES`]), in
/// first-appearance (document) order. This is the census
/// surface for unknown names: the validator treats them as
/// data, and tooling that wants to see which free names a
/// clip declares reads them here rather than re-deriving the
/// well-known split.
#[must_use]
pub fn free_event_names<'a>(events: &'a [ClipEvent]) -> Vec<&'a str> {
    let mut names: Vec<&'a str> = Vec::new();
    for event in events {
        if !is_well_known_event_name(&event.name) && !names.contains(&event.name.as_str()) {
            names.push(event.name.as_str());
        }
    }
    names
}

/// Lift the `events` lane out of a clip document and gate it
/// against the document's clip range. No lane means no
/// events, and is not a refusal.
pub fn events_from_document(doc: &Value, range: (i64, i64)) -> FormatResult<Vec<ClipEvent>> {
    let Some(section) = doc.get("events") else {
        return Ok(Vec::new());
    };
    events_from_section(section, range)
}

/// Gate one lifted `events` section value against the clip
/// range: the section is an array of event objects
/// `{frame, name, payload?}`. The evaluator stages the
/// section raw, so the census is reachable from the section
/// value alone, exactly as for the exposure section.
pub fn events_from_section(section: &Value, range: (i64, i64)) -> FormatResult<Vec<ClipEvent>> {
    let Some(raw_events) = section.as_array() else {
        return refuse(
            "TG-CLIP-EVENT-SHAPE",
            "the events section is not an array of events".to_string(),
        );
    };
    let mut events = Vec::with_capacity(raw_events.len());
    for (index, raw_event) in raw_events.iter().enumerate() {
        events.push(read_event(raw_event, index)?);
    }
    census(&events, range)?;
    Ok(events)
}

/// Read one event object: an integer `frame`, a string
/// `name`, and an optional string `payload`.
fn read_event(raw: &Value, index: usize) -> FormatResult<ClipEvent> {
    let here = format!("event {index}");
    let Some(object) = raw.as_object() else {
        return refuse("TG-CLIP-EVENT-SHAPE", format!("{here}: not an object"));
    };
    let frame = match object.get("frame") {
        Some(value) => {
            if let Some(frame) = value.as_i64() {
                frame
            } else if let Some(unsigned) = value.as_u64() {
                match i64::try_from(unsigned) {
                    Ok(frame) => frame,
                    Err(_) => {
                        return refuse(
                            "TG-CLIP-EVENT-SHAPE",
                            format!("{here}: frame is not an integer frame"),
                        );
                    }
                }
            } else {
                // A float frame — even an integral one — is a
                // different document in this format: time is
                // integer frames.
                return refuse(
                    "TG-CLIP-EVENT-SHAPE",
                    format!("{here}: frame is not an integer frame"),
                );
            }
        }
        None => {
            return refuse("TG-CLIP-EVENT-SHAPE", format!("{here}: frame is missing"));
        }
    };
    let name = match object.get("name") {
        Some(Value::String(text)) => text.clone(),
        _ => {
            return refuse(
                "TG-CLIP-EVENT-SHAPE",
                format!("{here}: name is missing or not a string"),
            );
        }
    };
    let payload = match object.get("payload") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => {
            return refuse(
                "TG-CLIP-EVENT-SHAPE",
                format!("{here}: payload is present but not a string"),
            );
        }
    };
    Ok(ClipEvent {
        frame,
        name,
        payload,
    })
}

/// Write an event list back out as a document's `events`
/// section value.
#[must_use]
pub fn events_to_value(events: &[ClipEvent]) -> Value {
    let raw_events: Vec<Value> = events
        .iter()
        .map(|event| {
            let mut object = serde_json::Map::new();
            object.insert("frame".to_string(), Value::from(event.frame));
            object.insert("name".to_string(), Value::String(event.name.clone()));
            if let Some(payload) = &event.payload {
                object.insert("payload".to_string(), Value::String(payload.clone()));
            }
            Value::Object(object)
        })
        .collect();
    Value::Array(raw_events)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(frame: i64, name: &str) -> ClipEvent {
        ClipEvent {
            frame,
            name: name.to_string(),
            payload: None,
        }
    }

    #[test]
    fn the_fixture_vocabulary_passes() {
        let events = vec![
            ev(2, "flash"),
            ev(4, "hit_detect_on"),
            ClipEvent {
                frame: 6,
                name: "hitbox_preset_swap".to_string(),
                payload: Some("wide".to_string()),
            },
            ev(8, "projectile_fire"),
            ev(10, "hit_detect_off"),
            ev(10, "interrupt_check"),
            ev(12, "invincibility_on"),
            ev(20, "invincibility_off"),
        ];
        census(&events, (0, 24)).expect("the fixture set passes");
        assert_eq!(events_at(&events, 10).len(), 2);
    }

    #[test]
    fn an_event_outside_the_range_refuses_by_name() {
        let error = census(&[ev(25, "flash")], (0, 24)).expect_err("past the end");
        assert_eq!(error.code(), "TG-CLIP-EVENT-RANGE");
        let error = census(&[ev(-1, "flash")], (0, 24)).expect_err("before the start");
        assert_eq!(error.code(), "TG-CLIP-EVENT-RANGE");
    }

    #[test]
    fn a_duplicate_name_at_the_same_frame_refuses() {
        let events = vec![ev(6, "flash"), ev(6, "flash")];
        let error = census(&events, (0, 24)).expect_err("same name, same frame");
        assert_eq!(error.code(), "TG-CLIP-EVENT-DUPLICATE");
        // Distinct names at the same frame are legal.
        census(&[ev(6, "flash"), ev(6, "hit_detect_on")], (0, 24))
            .expect("distinct names share a frame");
        // The same name at a different frame is legal.
        census(&[ev(6, "flash"), ev(9, "flash")], (0, 24)).expect("same name, later frame");
    }

    #[test]
    fn a_free_name_passes() {
        // Superseded law: before the 2026-12-07 widening this
        // planting refused as an unknown name. Under the
        // widened vocabulary a well-formed free name is data.
        census(&[ev(3, "explode")], (0, 24)).expect("a free name is data, not a refusal");
    }

    #[test]
    fn the_corpus_roster_names_pass() {
        // The staged-scene roster of record (MOTION S-M3):
        // every measured name satisfies the discipline.
        let roster = [
            "PlaySFX",
            "PlayActorFX",
            "PlaySound",
            "PlayFXOnBone",
            "CombatCollisionDetection",
            "ShootGun",
            "SetCrossfadeMode",
            "PlayFXWithFacingDirection",
            "PlaySoundChance",
            "ClothesIncreaseDamageState",
            "LoopedSFX",
        ];
        let events: Vec<ClipEvent> = roster
            .iter()
            .enumerate()
            .map(|(index, name)| ev(i64::try_from(index).expect("small") * 2, name))
            .collect();
        census(&events, (0, 24)).expect("the corpus roster passes");
        assert_eq!(free_event_names(&events).len(), roster.len());
    }

    #[test]
    fn malformed_names_refuse_by_name() {
        let over_long = "a".repeat(EVENT_NAME_BYTES_MAX + 1);
        for name in [
            "",
            over_long.as_str(),
            "9lives",
            "Play SFX",
            "Play-SFX",
            "café",
        ] {
            let error = census(&[ev(3, name)], (0, 24)).expect_err("a malformed name refuses");
            assert_eq!(error.code(), "TG-CLIP-EVENT-NAME", "name {name:?}");
        }
        // The boundary itself is legal: exactly the byte bound.
        let at_bound = "a".repeat(EVENT_NAME_BYTES_MAX);
        census(&[ev(3, &at_bound)], (0, 24)).expect("a name at the byte bound passes");
    }

    #[test]
    fn a_free_name_may_carry_a_payload() {
        let with_payload = ClipEvent {
            frame: 4,
            name: "PlaySFX".to_string(),
            payload: Some("stage_bell".to_string()),
        };
        census(&[with_payload], (0, 24)).expect("a free name's payload is its argument");
        // A free name never requires one.
        census(&[ev(4, "PlaySFX")], (0, 24)).expect("a free name needs no payload");
        // The duplicate rule binds free names exactly as it
        // binds well-known ones.
        let events = vec![ev(6, "PlaySFX"), ev(6, "PlaySFX")];
        let error = census(&events, (0, 24)).expect_err("same free name, same frame");
        assert_eq!(error.code(), "TG-CLIP-EVENT-DUPLICATE");
    }

    #[test]
    fn free_event_names_surfaces_only_the_free_names() {
        let events = vec![
            ev(2, "flash"),
            ev(4, "PlaySFX"),
            ev(6, "hit_detect_on"),
            ev(8, "PlaySFX"),
            ev(10, "LoopedSFX"),
        ];
        assert_eq!(free_event_names(&events), vec!["PlaySFX", "LoopedSFX"]);
        assert!(is_well_known_event_name("flash"));
        assert!(!is_well_known_event_name("PlaySFX"));
    }

    #[test]
    fn out_of_order_events_refuse() {
        let error = census(&[ev(9, "flash"), ev(4, "flash")], (0, 24)).expect_err("backwards");
        assert_eq!(error.code(), "TG-CLIP-EVENT-ORDER");
    }

    #[test]
    fn payload_law_is_enforced() {
        let missing = ClipEvent {
            frame: 4,
            name: "hitbox_preset_swap".to_string(),
            payload: None,
        };
        let error = census(&[missing], (0, 24)).expect_err("a swap needs its preset name");
        assert_eq!(error.code(), "TG-CLIP-EVENT-PAYLOAD");
        let stray = ClipEvent {
            frame: 4,
            name: "flash".to_string(),
            payload: Some("x".to_string()),
        };
        let error = census(&[stray], (0, 24)).expect_err("flash carries no payload");
        assert_eq!(error.code(), "TG-CLIP-EVENT-PAYLOAD");
    }

    #[test]
    fn a_document_round_trips_its_events() {
        let events = vec![ev(4, "hit_detect_on"), ev(10, "hit_detect_off")];
        let doc = serde_json::json!({ "events": events_to_value(&events) });
        let read = events_from_document(&doc, (0, 24)).expect("reads back");
        assert_eq!(read, events);
        let bare = events_from_document(&serde_json::json!({}), (0, 24))
            .expect("a missing lane is not a refusal");
        assert!(bare.is_empty());
    }

    #[test]
    fn a_float_frame_in_a_document_is_a_shape_refusal() {
        let doc = serde_json::json!({"events": [{"frame": 4.0, "name": "flash"}]});
        let error = events_from_document(&doc, (0, 24)).expect_err("a float frame refuses");
        assert_eq!(error.code(), "TG-CLIP-EVENT-SHAPE");
    }
}
