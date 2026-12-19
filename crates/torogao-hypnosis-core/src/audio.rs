//! Audio bank and sound wiring (S6).
//!
//! The bank as data: the committed manifest at
//! `crates/torogao-hypnosis/data/audio/audio_bank.json` (generated
//! from the S6 prep manifest, itself hash-verified against the
//! extraction seat's 252 AudioClip exports) carries the
//! banked-clip table — name → SHA-256, duration, channels — the
//! `ConfSXSoundListID` sound lists, the `ConfTimeline` scene
//! wiring, the `TLNvFangDongIdle` timeline sound-bed (Q5: an
//! audio-only timeline cue list, not a clip), and the source dead
//! references by name. The WAV bytes themselves live in the estate
//! audio bank on bulk2, one regular copy per unique hash, named
//! `<sha256>.wav`; this module resolves names to those hashes and
//! refuses every unknown ID by name.
//!
//! Duplicate-hash groups (7 groups, 14 exports) bank one physical
//! copy; every name in a group resolves to the shared hash — names
//! are never deduplicated away.

use std::collections::BTreeMap;
use std::fmt;

/// The committed bank manifest (JSON, not the WAVs).
const BANK_JSON: &str = include_str!("../../torogao-hypnosis/data/audio/audio_bank.json");

/// One banked clip: a name resolving to banked content by hash.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub name: String,
    pub sha256: String,
    pub duration_sec: f64,
    pub channels: u64,
    pub sample_rate: u64,
    pub size_bytes: u64,
}

/// One export of record: a (clip name, export filename, hash)
/// accounting row. 252 rows account for 245 unique hashes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportRow {
    pub clip_name: String,
    pub export_filename: String,
    pub sha256: String,
}

/// One cue in a timeline sound-bed.
#[derive(Debug, Clone, PartialEq)]
pub struct BedCue {
    pub clip: String,
    pub start_sec: f64,
    pub duration_sec: f64,
}

/// A timeline sound-bed: a named cue list (Q5's resolution of
/// `TLNvFangDongIdle`), not a clip.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundBed {
    pub name: String,
    pub cues: Vec<BedCue>,
}

/// The sound wiring one `ConfTimeline` scene carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineSceneSound {
    pub scene_id: String,
    pub sx_sound_list_id: String,
    pub sound_sight_id: String,
    pub sound_papa: String,
    pub sound_ej: String,
    pub default_timeline_sound: Option<String>,
}

/// A referenced name with no banked clip and no object anywhere in
/// the extraction census: a source dead reference, with its
/// referencing rows cited as `Table:entry.field` strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadReference {
    pub name: String,
    pub referenced_by: Vec<String>,
}

/// Resolution failures. Every variant names the refused ID —
/// unknown IDs are refused by name, never silently defaulted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    UnknownClip(String),
    UnknownSoundList(String),
    UnknownScene(String),
    UnknownSoundBed(String),
    /// A defined sound list whose member is a source dead
    /// reference; names the list and the dead member.
    DeadListMember {
        list: String,
        clip: String,
    },
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResolveError::UnknownClip(n) => write!(f, "unknown clip name: {n}"),
            ResolveError::UnknownSoundList(n) => write!(f, "unknown sound-list ID: {n}"),
            ResolveError::UnknownScene(n) => write!(f, "unknown timeline scene ID: {n}"),
            ResolveError::UnknownSoundBed(n) => write!(f, "unknown sound-bed name: {n}"),
            ResolveError::DeadListMember { list, clip } => {
                write!(
                    f,
                    "sound list {list} member {clip} is a source dead reference"
                )
            }
        }
    }
}

impl std::error::Error for ResolveError {}

/// The parsed audio bank.
#[derive(Debug)]
pub struct AudioBank {
    clips: BTreeMap<String, Clip>,
    exports: Vec<ExportRow>,
    sound_lists: BTreeMap<String, Vec<String>>,
    scenes: BTreeMap<String, TimelineSceneSound>,
    beds: BTreeMap<String, SoundBed>,
    dead: BTreeMap<String, DeadReference>,
    duplicate_groups: Vec<(String, Vec<String>)>,
}

fn req_str<'a>(v: &'a serde_json::Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(|x| x.as_str())
        .ok_or_else(|| format!("bank manifest: missing string field {key}"))
}

fn req_u64(v: &serde_json::Value, key: &str) -> Result<u64, String> {
    v.get(key)
        .and_then(|x| x.as_u64())
        .ok_or_else(|| format!("bank manifest: missing integer field {key}"))
}

fn req_f64(v: &serde_json::Value, key: &str) -> Result<f64, String> {
    v.get(key)
        .and_then(|x| x.as_f64())
        .ok_or_else(|| format!("bank manifest: missing number field {key}"))
}

fn req_arr<'a>(v: &'a serde_json::Value, key: &str) -> Result<&'a [serde_json::Value], String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| a.as_slice())
        .ok_or_else(|| format!("bank manifest: missing array field {key}"))
}

impl AudioBank {
    /// Parse the committed bank manifest.
    pub fn load_embedded() -> Result<AudioBank, String> {
        let root: serde_json::Value =
            serde_json::from_str(BANK_JSON).map_err(|e| format!("bank manifest parse: {e}"))?;

        let mut clips = BTreeMap::new();
        for c in req_arr(&root, "clips")? {
            let clip = Clip {
                name: req_str(c, "name")?.to_owned(),
                sha256: req_str(c, "sha256")?.to_owned(),
                duration_sec: req_f64(c, "duration_sec")?,
                channels: req_u64(c, "channels")?,
                sample_rate: req_u64(c, "sample_rate")?,
                size_bytes: req_u64(c, "size_bytes")?,
            };
            clips.insert(clip.name.clone(), clip);
        }

        let mut exports = Vec::new();
        for e in req_arr(&root, "exports")? {
            exports.push(ExportRow {
                clip_name: req_str(e, "clip_name")?.to_owned(),
                export_filename: req_str(e, "export_filename")?.to_owned(),
                sha256: req_str(e, "sha256")?.to_owned(),
            });
        }

        let mut sound_lists = BTreeMap::new();
        let lists_obj = root
            .get("sound_lists")
            .and_then(|x| x.as_object())
            .ok_or("bank manifest: missing sound_lists object")?;
        for (id, members) in lists_obj {
            let mut names = Vec::new();
            for m in members
                .as_array()
                .ok_or("bank manifest: sound list is not an array")?
            {
                names.push(
                    m.as_str()
                        .ok_or("bank manifest: sound list member is not a string")?
                        .to_owned(),
                );
            }
            sound_lists.insert(id.clone(), names);
        }

        let mut scenes = BTreeMap::new();
        for s in req_arr(&root, "timeline_scenes")? {
            let scene = TimelineSceneSound {
                scene_id: req_str(s, "scene_id")?.to_owned(),
                sx_sound_list_id: req_str(s, "SxSoundListID")?.to_owned(),
                sound_sight_id: req_str(s, "SoundSightID")?.to_owned(),
                sound_papa: req_str(s, "SoundPapa")?.to_owned(),
                sound_ej: req_str(s, "SoundEJ")?.to_owned(),
                default_timeline_sound: s
                    .get("DefaultTimeLineSound")
                    .and_then(|x| x.as_str())
                    .map(|x| x.to_owned()),
            };
            scenes.insert(scene.scene_id.clone(), scene);
        }

        let mut beds = BTreeMap::new();
        let beds_obj = root
            .get("sound_beds")
            .and_then(|x| x.as_object())
            .ok_or("bank manifest: missing sound_beds object")?;
        for (name, bed) in beds_obj {
            let mut cues = Vec::new();
            for c in req_arr(bed, "cues")? {
                cues.push(BedCue {
                    clip: req_str(c, "clip")?.to_owned(),
                    start_sec: req_f64(c, "start_sec")?,
                    duration_sec: req_f64(c, "duration_sec")?,
                });
            }
            beds.insert(
                name.clone(),
                SoundBed {
                    name: name.clone(),
                    cues,
                },
            );
        }

        let mut dead = BTreeMap::new();
        for d in req_arr(&root, "dead_references")? {
            let name = req_str(d, "name")?.to_owned();
            let mut cited = Vec::new();
            for r in req_arr(d, "referenced_by")? {
                let table = req_str(r, "table")?;
                let field = req_str(r, "field")?;
                match r.get("entry_id").and_then(|x| x.as_str()) {
                    Some(entry) => cited.push(format!("{table}:{entry}.{field}")),
                    None => {
                        let rows = req_u64(r, "rows")?;
                        cited.push(format!("{table}.{field} ({rows} rows)"));
                    }
                }
            }
            dead.insert(
                name.clone(),
                DeadReference {
                    name,
                    referenced_by: cited,
                },
            );
        }

        let mut duplicate_groups = Vec::new();
        for g in req_arr(&root, "duplicate_sha256_groups")? {
            let mut names = Vec::new();
            for n in req_arr(g, "names")? {
                names.push(
                    n.as_str()
                        .ok_or("bank manifest: duplicate group name is not a string")?
                        .to_owned(),
                );
            }
            duplicate_groups.push((req_str(g, "sha256")?.to_owned(), names));
        }

        Ok(AudioBank {
            clips,
            exports,
            sound_lists,
            scenes,
            beds,
            dead,
            duplicate_groups,
        })
    }

    /// Exports of record (252 rows).
    pub fn exports(&self) -> &[ExportRow] {
        &self.exports
    }

    /// Unique banked hashes across all exports (245).
    pub fn unique_hash_count(&self) -> usize {
        let mut hashes: Vec<&str> = self.exports.iter().map(|e| e.sha256.as_str()).collect();
        hashes.sort_unstable();
        hashes.dedup();
        hashes.len()
    }

    /// Unique banked clip names (249).
    pub fn clip_count(&self) -> usize {
        self.clips.len()
    }

    /// Resolve a clip name to its banked clip. Unknown names —
    /// including source dead references — are refused by name.
    pub fn clip(&self, name: &str) -> Result<&Clip, ResolveError> {
        self.clips
            .get(name)
            .ok_or_else(|| ResolveError::UnknownClip(name.to_owned()))
    }

    /// The raw member names of a defined sound list, in source
    /// order. Unknown list IDs are refused by name.
    pub fn sound_list(&self, id: &str) -> Result<&[String], ResolveError> {
        self.sound_lists
            .get(id)
            .map(|v| v.as_slice())
            .ok_or_else(|| ResolveError::UnknownSoundList(id.to_owned()))
    }

    /// Resolve every member of a sound list to a banked clip. A
    /// list carrying a source dead reference fails, naming the
    /// list and the dead member.
    pub fn resolve_sound_list(&self, id: &str) -> Result<Vec<&Clip>, ResolveError> {
        let members = self.sound_list(id)?;
        let mut out = Vec::with_capacity(members.len());
        for m in members {
            match self.clip(m) {
                Ok(c) => out.push(c),
                Err(_) => {
                    return Err(ResolveError::DeadListMember {
                        list: id.to_owned(),
                        clip: m.clone(),
                    });
                }
            }
        }
        Ok(out)
    }

    /// The dead-reference members of a defined sound list, in
    /// source order (empty when the list fully resolves).
    pub fn dead_members(&self, id: &str) -> Result<Vec<&DeadReference>, ResolveError> {
        let members = self.sound_list(id)?;
        let mut out = Vec::new();
        for m in members {
            if let Some(d) = self.dead.get(m) {
                out.push(d);
            }
        }
        Ok(out)
    }

    /// All defined sound-list IDs.
    pub fn sound_list_ids(&self) -> impl Iterator<Item = &str> {
        self.sound_lists.keys().map(|k| k.as_str())
    }

    /// The sound wiring of one Timeline scene. Unknown scene IDs
    /// are refused by name.
    pub fn timeline_scene(&self, id: &str) -> Result<&TimelineSceneSound, ResolveError> {
        self.scenes
            .get(id)
            .ok_or_else(|| ResolveError::UnknownScene(id.to_owned()))
    }

    /// All Timeline scenes of record (17).
    pub fn timeline_scenes(&self) -> impl Iterator<Item = &TimelineSceneSound> {
        self.scenes.values()
    }

    /// A named timeline sound-bed. Unknown names are refused by
    /// name.
    pub fn sound_bed(&self, name: &str) -> Result<&SoundBed, ResolveError> {
        self.beds
            .get(name)
            .ok_or_else(|| ResolveError::UnknownSoundBed(name.to_owned()))
    }

    /// The default sound-bed of a Timeline scene, when the scene
    /// sets `DefaultTimeLineSound`. The bed's cues all resolve to
    /// banked clips.
    pub fn scene_sound_bed(&self, scene_id: &str) -> Result<Option<&SoundBed>, ResolveError> {
        let scene = self.timeline_scene(scene_id)?;
        match &scene.default_timeline_sound {
            None => Ok(None),
            Some(name) => Ok(Some(self.sound_bed(name)?)),
        }
    }

    /// A source dead reference by name, when the name is one.
    pub fn dead_reference(&self, name: &str) -> Option<&DeadReference> {
        self.dead.get(name)
    }

    /// All source dead references of record (11 names).
    pub fn dead_references(&self) -> impl Iterator<Item = &DeadReference> {
        self.dead.values()
    }

    /// Duplicate-hash groups: (shared hash, names resolving to
    /// it). One physical bank copy per group.
    pub fn duplicate_groups(&self) -> &[(String, Vec<String>)] {
        &self.duplicate_groups
    }
}
