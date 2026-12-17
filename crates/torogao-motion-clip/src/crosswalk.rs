//! Crosswalk conformance census (corpus-adaptation plan
//! item 4): mechanizes the mechanism -> Torogao crosswalk's
//! standing warning. Every `mat.*` channel reference, every
//! Torogao format-category reference, and every named
//! sub-receiver reference in the crosswalk's mapping table —
//! and in authored beats censused against it — is checked
//! against a registry of *landed* receivers. A reference with
//! no landed receiver is a named drop: it carries its
//! mechanism ID, so unlanded-consumer material is visible in
//! numbers before a tranche is built on it, instead of being
//! discovered at render time.
//!
//! The crosswalk document is consumed as data: its section 2
//! mapping table is parsed, never re-typed here. The four
//! SFW-reclassified mechanisms (`mech-wakener-system`,
//! `mech-colour-coded-attribution`, `mech-replay-block`,
//! `mech-resonance-trigger`) are checked as mechanism IDs
//! only — no worked example crosses anywhere (Bloch:
//! origin ntranch, content nsfw; this module lives in-lane).
//!
//! A drop is *unnamed* only when an authored beat carries no
//! mechanism ID; crosswalk rows are named by construction.
//! A clean census reports zero unnamed drops. Named drops are
//! visibility, not failure: they are the standing gaps the
//! census exists to keep in numbers (the facescript census
//! discipline, standing over the whole crosswalk). The
//! material channels' receivers landed as Stage 5
//! ([`crate::matrecv`]), so a `mat.*` reference to a reserved
//! channel is landed in [`current_registry`]; a `mat.*` id
//! outside the contract table is still caught by name.
//!
//! Deterministic (D-1397): all collections are B-tree ordered
//! and the report renders in sorted order, so twin runs are
//! byte-identical.

use std::collections::BTreeSet;
use std::fmt;

use crate::facetrack::{FaceChannelClass, MATERIAL_CHANNELS, classify_face_channel};

/// The Torogao format categories the crosswalk maps onto
/// (crosswalk section 1), plus `TG-NARR`, the by-design
/// no-consumer category.
pub const KNOWN_CATEGORIES: [&str; 8] = [
    "TG-FACECURVES",
    "TG-FACESTATE",
    "TG-CLIPFACE",
    "TG-CLIPBODY",
    "TG-HYPNO",
    "TG-SCENE",
    "TG-NARR",
    "TG-DEVICE",
];

/// Named sub-receiver references extracted from a row's
/// justification: `(needle, reference id)`. These are the
/// crosswalk section 5 gaps that have no `mat.*` name and no
/// category of their own — a body-side material channel, the
/// motion-clip/2 shader slot, and a diegetic device system.
/// Needles are matched case-insensitively; several needles
/// may name the same reference (deduplicated per row).
const SUB_RECEIVER_PATTERNS: [(&str, &str); 6] = [
    ("body-side material channel", "body.material-channel"),
    ("body-seal receiver", "body.material-channel"),
    ("no body receiver", "body.material-channel"),
    ("shader module", "clip2.shader-module"),
    ("app-device system", "scene.diegetic-device"),
    ("diegetic phone-app", "scene.diegetic-device"),
];

/// What a censused reference points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RefKind {
    /// A `mat.*` material channel.
    MaterialChannel,
    /// A `TG-*` format category.
    Category,
    /// A named sub-receiver with no category of its own
    /// (crosswalk section 5 gaps).
    SubReceiver,
}

impl fmt::Display for RefKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RefKind::MaterialChannel => write!(f, "material-channel"),
            RefKind::Category => write!(f, "category"),
            RefKind::SubReceiver => write!(f, "sub-receiver"),
        }
    }
}

/// One reference extracted from a crosswalk row or a beat.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Reference {
    /// The reference id: a `mat.*` channel, a `TG-*`
    /// category, or a sub-receiver id.
    pub id: String,
    /// What the reference points at.
    pub kind: RefKind,
}

/// One parsed row of the crosswalk mapping table.
#[derive(Debug, Clone, PartialEq)]
pub struct CrosswalkRow {
    /// The catalogue mechanism ID (`mech-<slug>`).
    pub mechanism: String,
    /// The mapping kind cell (`direct` / `partial` /
    /// `narrative-only` / `none`).
    pub mapping_kind: String,
    /// Every reference the row makes, deduplicated and
    /// sorted.
    pub references: Vec<Reference>,
}

/// Why a crosswalk document could not be censused.
#[derive(Debug, Clone, PartialEq)]
pub enum CrosswalkError {
    /// The document carried no mapping-table rows.
    EmptyTable,
}

impl fmt::Display for CrosswalkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CrosswalkError::EmptyTable => {
                write!(f, "crosswalk document has no mapping-table rows")
            }
        }
    }
}

impl std::error::Error for CrosswalkError {}

/// Which receivers have landed. A reference lands only if
/// its id is in the matching set; everything else is a named
/// drop. The registry is data, supplied by the caller, so a
/// future Stage 5 landing updates the registry — not this
/// code.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReceiverRegistry {
    /// `mat.*` channel ids with a landed receiver.
    pub material_receivers: BTreeSet<String>,
    /// `TG-*` category ids with a landed receiver.
    pub category_receivers: BTreeSet<String>,
    /// Sub-receiver ids that have landed.
    pub sub_receivers: BTreeSet<String>,
}

/// The registry of record for the current tree (evidence:
/// the torogao tree at the landing of this module).
///
/// Landed categories: `TG-FACECURVES` (torogao-format
/// facecurves/1 validator and frozen goldens), `TG-FACESTATE`
/// (torogao-meshfit `facestate` port), `TG-CLIPFACE`
/// (facetrack / facesolve / facescript, landed at `a528f540`),
/// `TG-CLIPBODY` (this crate, motion-clip/1), `TG-HYPNO`
/// (torogao-author hypnosis/session, torogao-session/2).
///
/// Landed since: every `mat.*` receiver in the contract
/// table (Stage 5, [`crate::matrecv`]: the receiver
/// mechanism receives the whole [`MATERIAL_CHANNELS`] table
/// and the face-script compiler emits a channel — into
/// the compile's companion motion-clip/2 document
/// ([`crate::matclip2`], Owner format ruling 2026-12-04;
/// a /1 document's id grammar admits no dotted names) —
/// whenever the target base declares its receiver; the
/// registry records the mechanism's landing — a base
/// declaring a smaller set is censused against its own
/// set by the compiler, not by this registry).
///
/// Landed 2026-12-16: `TG-SCENE` — the estate-scene-spec
/// receiver in torogao-engine (`scene_spec`: the /1 loader
/// landed on main as `f3acde7b`, and the /2 revision plus
/// the per-type Control/AnimationPlayer lowering followed
/// in the vanguard follow-ons rung; `f3acde7b` is an
/// ancestor of the main tip this registry was amended
/// against, `db9d1c35`, verified by merge-base at
/// amendment time).
///
/// Not landed: all three sub-receivers (crosswalk section
/// 5, gaps 2–4). `TG-NARR` is never a receiver question:
/// it is the by-design no-consumer category and is counted
/// separately.
pub fn current_registry() -> ReceiverRegistry {
    ReceiverRegistry {
        material_receivers: crate::matrecv::full_receiver_set()
            .channel_ids()
            .into_iter()
            .collect(),
        category_receivers: [
            "TG-FACECURVES",
            "TG-FACESTATE",
            "TG-CLIPFACE",
            "TG-CLIPBODY",
            "TG-HYPNO",
            "TG-SCENE",
        ]
        .iter()
        .map(|id| id.to_string())
        .collect(),
        sub_receivers: BTreeSet::new(),
    }
}

/// Extract every `mat.<name>` token from `text`. A bare
/// `mat.*` wildcard mention yields no token: the name must
/// be non-empty `[a-z0-9_]+` segments joined by `.`.
fn material_tokens(text: &str) -> BTreeSet<String> {
    let bytes = text.as_bytes();
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if &bytes[i..i + 4] == b"mat." {
            let mut j = i + 4;
            let mut name = String::from("mat.");
            while j < bytes.len()
                && (bytes[j].is_ascii_lowercase()
                    || bytes[j].is_ascii_digit()
                    || bytes[j] == b'_'
                    || bytes[j] == b'.')
            {
                name.push(bytes[j] as char);
                j += 1;
            }
            // A trailing '.' is punctuation, not a segment.
            let name = name.trim_end_matches('.');
            if name.len() > 4 {
                out.insert(name.to_string());
            }
            i = j.max(i + 4);
        } else {
            i += 1;
        }
    }
    out
}

/// Extract the `TG-*` category tokens from a category cell
/// (cells join joint categories with `+`; `—` means none).
fn category_tokens(cell: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for token in cell.split(|c: char| c == '+' || c.is_whitespace()) {
        let token = token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
        if KNOWN_CATEGORIES.contains(&token) {
            out.insert(token.to_string());
        }
    }
    out
}

/// Parse the crosswalk mapping table (section 2) as data.
/// Rows are the table lines whose first cell is a
/// `mech-<slug>` ID; every other line is ignored.
pub fn parse_crosswalk(document: &str) -> Result<Vec<CrosswalkRow>, CrosswalkError> {
    let mut rows = Vec::new();
    for line in document.lines() {
        let line = line.trim();
        if !line.starts_with("| mech-") {
            continue;
        }
        let cells: Vec<&str> = line.split('|').collect();
        // cells[0] is empty (leading '|'); the columns are
        // id, category, kind, justification.
        if cells.len() < 5 {
            continue;
        }
        let mechanism = cells[1].trim().to_string();
        let mapping_kind = cells[3].trim().to_string();
        let mut references: BTreeSet<Reference> = BTreeSet::new();
        for category in category_tokens(cells[2]) {
            if category != "TG-NARR" {
                references.insert(Reference {
                    id: category,
                    kind: RefKind::Category,
                });
            }
        }
        for channel in material_tokens(line) {
            references.insert(Reference {
                id: channel,
                kind: RefKind::MaterialChannel,
            });
        }
        let lowered = line.to_lowercase();
        for (needle, id) in SUB_RECEIVER_PATTERNS {
            if lowered.contains(needle) {
                references.insert(Reference {
                    id: id.to_string(),
                    kind: RefKind::SubReceiver,
                });
            }
        }
        rows.push(CrosswalkRow {
            mechanism,
            mapping_kind,
            references: references.into_iter().collect(),
        });
    }
    if rows.is_empty() {
        return Err(CrosswalkError::EmptyTable);
    }
    Ok(rows)
}

/// Why a reference has no landed receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DropReason {
    /// The reference is known but nothing landed receives it.
    NoLandedReceiver,
    /// A `mat.*` id that is not in [`MATERIAL_CHANNELS`] —
    /// the channel does not exist in the contract at all.
    UnknownMaterialChannel,
    /// A `TG-*` id that is not a known category.
    UnknownCategory,
    /// A channel id the face contract rejects outright.
    UnknownChannel,
}

impl fmt::Display for DropReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DropReason::NoLandedReceiver => write!(f, "no-landed-receiver"),
            DropReason::UnknownMaterialChannel => write!(f, "unknown-material-channel"),
            DropReason::UnknownCategory => write!(f, "unknown-category"),
            DropReason::UnknownChannel => write!(f, "unknown-channel"),
        }
    }
}

/// One named (or unnamed) drop: a reference with no landed
/// receiver, keyed by its mechanism ID when the censused
/// material carries one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Drop {
    /// The mechanism ID, or `None` for an unnamed drop (an
    /// authored beat that carries no mechanism ID).
    pub mechanism: Option<String>,
    /// The dropped reference id.
    pub reference: String,
    /// What the reference points at.
    pub kind: RefKind,
    /// Why it dropped.
    pub reason: DropReason,
    /// Where the reference was censused (a source label:
    /// `crosswalk`, or a beat's source).
    pub source: String,
}

/// The census outcome. All counts are computed from the
/// censused material mechanically; `drops` is sorted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CensusReport {
    /// Mechanism rows / beats censused.
    pub units: usize,
    /// References censused in total.
    pub references: usize,
    /// References with a landed receiver.
    pub landed: usize,
    /// References that are no-consumer by design (`TG-NARR`).
    pub by_design: usize,
    /// Every drop, sorted by (mechanism, reference, source).
    pub drops: Vec<Drop>,
}

impl CensusReport {
    /// Drops carrying a mechanism ID.
    pub fn named_drops(&self) -> usize {
        self.drops.iter().filter(|d| d.mechanism.is_some()).count()
    }

    /// Drops with no mechanism ID — the gate number: a clean
    /// census reports zero.
    pub fn unnamed_drops(&self) -> usize {
        self.drops.iter().filter(|d| d.mechanism.is_none()).count()
    }

    /// Absorb another report's counts and drops.
    pub fn absorb(&mut self, other: CensusReport) {
        self.units += other.units;
        self.references += other.references;
        self.landed += other.landed;
        self.by_design += other.by_design;
        self.drops.extend(other.drops);
        self.drops.sort();
    }
}

/// Does this reference have a landed receiver?
fn has_receiver(reference: &Reference, registry: &ReceiverRegistry) -> bool {
    match reference.kind {
        RefKind::MaterialChannel => registry.material_receivers.contains(&reference.id),
        RefKind::Category => registry.category_receivers.contains(&reference.id),
        RefKind::SubReceiver => registry.sub_receivers.contains(&reference.id),
    }
}

/// Census the parsed crosswalk rows against the registry.
pub fn census_crosswalk(rows: &[CrosswalkRow], registry: &ReceiverRegistry) -> CensusReport {
    let mut report = CensusReport {
        units: rows.len(),
        ..CensusReport::default()
    };
    for row in rows {
        for reference in &row.references {
            report.references += 1;
            if has_receiver(reference, registry) {
                report.landed += 1;
                continue;
            }
            let reason = if reference.kind == RefKind::MaterialChannel
                && !MATERIAL_CHANNELS
                    .iter()
                    .any(|entry| entry.id == reference.id)
            {
                DropReason::UnknownMaterialChannel
            } else {
                DropReason::NoLandedReceiver
            };
            report.drops.push(Drop {
                mechanism: Some(row.mechanism.clone()),
                reference: reference.id.clone(),
                kind: reference.kind,
                reason,
                source: "crosswalk".to_string(),
            });
        }
    }
    report.drops.sort();
    report
}

/// One authored beat (or clip) to census: the channels and
/// categories it names, keyed by mechanism ID when the
/// authoring record carries one.
#[derive(Debug, Clone, PartialEq)]
pub struct Beat {
    /// Source label for the report (file, tranche, record).
    pub source: String,
    /// The mechanism ID the beat is authored under, if any.
    pub mechanism: Option<String>,
    /// Channel ids the beat names (face-group channels:
    /// `mat.*` material channels or morph panel keys).
    pub channels: Vec<String>,
    /// `TG-*` categories the beat names.
    pub categories: Vec<String>,
}

/// Census authored beats against the registry and the face
/// contract. A `mat.*` channel not in [`MATERIAL_CHANNELS`]
/// is an unknown-channel drop; a known one with no landed
/// receiver is a named drop. A morph
/// channel the contract accepts has a landed receiver (the
/// panel). A beat with no mechanism ID produces unnamed
/// drops — counted, never hidden.
pub fn census_beats(beats: &[Beat], registry: &ReceiverRegistry) -> CensusReport {
    let mut report = CensusReport {
        units: beats.len(),
        ..CensusReport::default()
    };
    for beat in beats {
        for channel in &beat.channels {
            report.references += 1;
            match classify_face_channel(channel) {
                Ok(FaceChannelClass::Morph) => {
                    report.landed += 1;
                }
                Ok(FaceChannelClass::Material(_)) => {
                    if registry.material_receivers.contains(channel) {
                        report.landed += 1;
                    } else {
                        report.drops.push(Drop {
                            mechanism: beat.mechanism.clone(),
                            reference: channel.clone(),
                            kind: RefKind::MaterialChannel,
                            reason: DropReason::NoLandedReceiver,
                            source: beat.source.clone(),
                        });
                    }
                }
                Err(_) => {
                    let reason = if channel.starts_with("mat.") {
                        DropReason::UnknownMaterialChannel
                    } else {
                        DropReason::UnknownChannel
                    };
                    report.drops.push(Drop {
                        mechanism: beat.mechanism.clone(),
                        reference: channel.clone(),
                        kind: RefKind::MaterialChannel,
                        reason,
                        source: beat.source.clone(),
                    });
                }
            }
        }
        for category in &beat.categories {
            report.references += 1;
            if category == "TG-NARR" {
                report.by_design += 1;
            } else if registry.category_receivers.contains(category) {
                report.landed += 1;
            } else {
                let reason = if KNOWN_CATEGORIES.contains(&category.as_str()) {
                    DropReason::NoLandedReceiver
                } else {
                    DropReason::UnknownCategory
                };
                report.drops.push(Drop {
                    mechanism: beat.mechanism.clone(),
                    reference: category.clone(),
                    kind: RefKind::Category,
                    reason,
                    source: beat.source.clone(),
                });
            }
        }
    }
    report.drops.sort();
    report
}

/// Render the report deterministically: counts first, then
/// one line per drop, sorted. The gate line is
/// `unnamed_drops` — a clean census reports zero.
pub fn render_report(report: &CensusReport) -> String {
    let mut out = String::new();
    out.push_str("crosswalk-census/1\n");
    out.push_str(&format!("units {}\n", report.units));
    out.push_str(&format!("references {}\n", report.references));
    out.push_str(&format!("landed {}\n", report.landed));
    out.push_str(&format!("by_design {}\n", report.by_design));
    out.push_str(&format!("named_drops {}\n", report.named_drops()));
    out.push_str(&format!("unnamed_drops {}\n", report.unnamed_drops()));
    for drop in &report.drops {
        out.push_str(&format!(
            "DROP mechanism={} reference={} kind={} reason={} source={}\n",
            drop.mechanism.as_deref().unwrap_or("UNNAMED"),
            drop.reference,
            drop.kind,
            drop.reason,
            drop.source,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_tokens_skip_wildcard_prose() {
        let tokens =
            material_tokens("governs `mat.*`; rides `mat.flush` and mat.iris_pattern_spiral.");
        assert_eq!(
            tokens,
            BTreeSet::from([
                "mat.flush".to_string(),
                "mat.iris_pattern_spiral".to_string()
            ])
        );
    }

    #[test]
    fn category_tokens_split_joint_cells() {
        let tokens = category_tokens("TG-HYPNO + TG-SCENE");
        assert_eq!(
            tokens,
            BTreeSet::from(["TG-HYPNO".to_string(), "TG-SCENE".to_string()])
        );
        assert!(category_tokens("—").is_empty());
    }
}
