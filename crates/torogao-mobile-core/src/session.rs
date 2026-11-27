//! The session: the one object both shells drive.
//!
//! A session owns the data directory's settings, gallery, and
//! generation queue, and keeps them consistent: every settings
//! change is persisted and pushed into the queue's context, so
//! the age gate, the active seat, and the recipe the shells show
//! are exactly what generation runs under. Shells hold no
//! behaviour of their own beyond rendering this state.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::client::{GenError, SeatClient, SeatStatus, now_unix};
use crate::edit::{EditMode, MaskSpec, sha256_hex};
use crate::gallery::{Gallery, GalleryEntry};
use crate::queue::{EditSpec, GenQueue, Job, JobContext, JobRequest};
use crate::record::{ArtAdmission, CharacterRecord, RecordStore, iso8601};
use crate::settings::{SeatConfig, Settings};
use crate::style::RecipeSettings;

/// An opened app session over one data directory.
pub struct Session {
    dir: PathBuf,
    settings: Mutex<Settings>,
    gallery: Gallery,
    queue: GenQueue,
    records: RecordStore,
}

/// Build the queue context for a settings + records snapshot.
/// The record list rides with the context so the worker
/// resolves characters record-first (ARCHITECTURE §3).
fn context_for(settings: &Settings, records: &[CharacterRecord]) -> JobContext {
    JobContext {
        seat_url: settings
            .active_seat()
            .map(|s| s.base_url.clone())
            .unwrap_or_default(),
        seat_token: settings.active_seat().and_then(|s| s.token.clone()),
        recipe: settings.recipe,
        attested: settings.is_attested(),
        records: records.to_vec(),
    }
}

impl Session {
    /// Open the session rooted at `dir` (settings + gallery live
    /// there). On first run the settings name
    /// `default_seat_url` / `default_seat_name` as the only seat.
    pub fn open(
        dir: &Path,
        default_seat_url: &str,
        default_seat_name: &str,
    ) -> Result<Self, GenError> {
        let settings = Settings::load(dir, default_seat_url, default_seat_name)?;
        let gallery = Gallery::open(&dir.join("gallery"))?;
        let records = RecordStore::open(&dir.join("records"))?;
        records.ensure_builtins(now_unix())?;
        let context = context_for(&settings, &records.list()?);
        let queue = GenQueue::start(Gallery::open(&dir.join("gallery"))?, context);
        Ok(Self {
            dir: dir.to_path_buf(),
            settings: Mutex::new(settings),
            gallery,
            queue,
            records,
        })
    }

    /// The data directory this session owns.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// A snapshot of the current settings.
    pub fn settings(&self) -> Settings {
        self.settings
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| Settings::first_run("", ""))
    }

    /// Whether the 18+ attestation stands.
    pub fn is_attested(&self) -> bool {
        self.settings().is_attested()
    }

    /// Record the 18+ attestation now and persist it.
    pub fn attest(&self) -> Result<(), GenError> {
        self.mutate(|s| s.attest(now_unix()))
    }

    /// Add or replace a saved seat (by name) and persist.
    pub fn upsert_seat(&self, seat: SeatConfig) -> Result<usize, GenError> {
        let mut index = 0;
        self.mutate(|s| {
            index = s.upsert_seat(seat);
        })?;
        Ok(index)
    }

    /// Make the seat at `index` active and persist. Refused
    /// (error) for an out-of-range index.
    pub fn set_active_seat(&self, index: usize) -> Result<(), GenError> {
        let ok = self.mutate(|s| s.set_active_seat(index))?;
        if ok {
            Ok(())
        } else {
            Err(GenError::BadRequest(format!("no seat at index {index}")))
        }
    }

    /// Replace the recipe settings and persist. Out-of-bounds
    /// values are refused with the bounds named.
    pub fn set_recipe(&self, recipe: RecipeSettings) -> Result<(), GenError> {
        recipe.validate().map_err(GenError::BadRequest)?;
        self.mutate(|s| {
            s.recipe = recipe;
            true
        })?;
        Ok(())
    }

    /// Ask the active seat's facade for its state.
    pub fn seat_status(&self) -> SeatStatus {
        match self.settings().active_seat() {
            Some(seat) => SeatClient::with_token(&seat.base_url, seat.token.clone()).health(),
            None => SeatStatus::Unreachable("no seat is configured".to_string()),
        }
    }

    /// Ask the active seat's facade to wake its engine.
    pub fn wake_seat(&self) -> SeatStatus {
        match self.settings().active_seat() {
            Some(seat) => SeatClient::with_token(&seat.base_url, seat.token.clone()).wake(),
            None => SeatStatus::Unreachable("no seat is configured".to_string()),
        }
    }

    /// Queue one generation. The age gate and the content
    /// screen are enforced by the queue.
    pub fn enqueue(
        &self,
        character_id: &str,
        prompt: &str,
        seed: Option<u64>,
    ) -> Result<u64, GenError> {
        self.queue.enqueue(JobRequest {
            character_id: character_id.to_string(),
            prompt: prompt.to_string(),
            seed,
            edit: None,
        })
    }

    /// Queue one edit of a filed gallery still through the
    /// primo-local edit route. The age gate and the content
    /// screen (over the instruction) are enforced by the
    /// queue, at enqueue and again at run time.
    pub fn enqueue_edit(
        &self,
        source: &GalleryEntry,
        instruction: &str,
        mode: EditMode,
        seed: Option<u64>,
        mask: MaskSpec,
    ) -> Result<u64, GenError> {
        self.queue.enqueue(JobRequest {
            character_id: source.character_id.clone(),
            prompt: String::new(),
            seed,
            edit: Some(EditSpec {
                source_file: source.file.clone(),
                instruction: instruction.to_string(),
                mode,
                mask,
            }),
        })
    }

    /// The device's character records, sorted by id — the
    /// picker's source (records replace the cast table,
    /// ARCHITECTURE §3).
    pub fn records(&self) -> Result<Vec<CharacterRecord>, GenError> {
        self.records.list()
    }

    /// One character record by id.
    pub fn record(&self, id: &str) -> Result<Option<CharacterRecord>, GenError> {
        self.records.load(id)
    }

    /// Create a new character record from the app: blank,
    /// Step 0 unlocked (art may originate; derivation waits
    /// for the Owner's lock). The new record joins the
    /// queue's context immediately.
    pub fn create_character(
        &self,
        id: &str,
        name: &str,
        identity: &str,
        signature: &str,
    ) -> Result<CharacterRecord, GenError> {
        let record = self
            .records
            .create_blank(id, name, identity, signature, now_unix())?;
        self.refresh_context()?;
        Ok(record)
    }

    /// Admit a gallery entry — the Owner's act. Flips the
    /// entry's class in the gallery and writes the admission
    /// into the character record's art section (marked
    /// not-yet-synced: primo's authority copy learns of it
    /// on the next sync, ARCHITECTURE §7). Returns the
    /// updated entry.
    pub fn admit(&self, entry: &GalleryEntry) -> Result<GalleryEntry, GenError> {
        let updated = self.gallery.admit(entry)?;
        if let Some(mut record) = self.records.load(&entry.character_id)? {
            let bytes = self.gallery.read_bytes(&updated)?;
            record.art.admitted.push(ArtAdmission {
                sha256: sha256_hex(&bytes),
                admitted_by: "Owner".to_string(),
                at: iso8601(now_unix()),
                synced: false,
            });
            record.revision += 1;
            record.updated_at = iso8601(now_unix());
            self.records.save(&record)?;
            self.refresh_context()?;
        }
        Ok(updated)
    }

    /// Push the current settings + records snapshot into the
    /// queue's context (after a record change).
    fn refresh_context(&self) -> Result<(), GenError> {
        let settings = self.settings();
        let records = self.records.list()?;
        self.queue.set_context(context_for(&settings, &records));
        Ok(())
    }

    /// All jobs, oldest first.
    pub fn jobs(&self) -> Vec<Job> {
        self.queue.jobs()
    }

    /// Cancel a queued or running job.
    pub fn cancel(&self, id: u64) -> bool {
        self.queue.cancel(id)
    }

    /// The gallery (view, delete, export).
    pub fn gallery(&self) -> &Gallery {
        &self.gallery
    }

    /// Apply a settings mutation, persist, and push the new
    /// queue context. The mutation returns a value the caller
    /// may need; persistence failure is an error.
    fn mutate<T>(&self, f: impl FnOnce(&mut Settings) -> T) -> Result<T, GenError> {
        let mut guard = self
            .settings
            .lock()
            .map_err(|_| GenError::Local("settings lock poisoned".to_string()))?;
        let out = f(&mut guard);
        guard.save(&self.dir)?;
        let records = self.records.list()?;
        self.queue.set_context(context_for(&guard, &records));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("tmg-session-test-{tag}-{nanos}"))
    }

    #[test]
    fn session_opens_unattested_and_the_gate_holds_until_attest() {
        let dir = scratch("gate");
        let session = Session::open(&dir, "http://127.0.0.1:9", "Dead seat").expect("open");
        assert!(!session.is_attested());
        let err = session
            .enqueue("prima", "rain", None)
            .expect_err("gate must hold");
        assert!(matches!(err, GenError::AgeGate), "got {err}");
        session.attest().expect("attest");
        assert!(session.is_attested());
        // Attested now: enqueue succeeds (the job then fails at
        // the dead seat, which is the seat's business, not the
        // gate's).
        let id = session.enqueue("prima", "rain", Some(1)).expect("enqueue");
        assert!(id >= 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn attestation_persists_across_sessions() {
        let dir = scratch("persist");
        {
            let session = Session::open(&dir, "http://127.0.0.1:9", "Dead seat").expect("open");
            session.attest().expect("attest");
        }
        let session = Session::open(&dir, "http://127.0.0.1:9", "Dead seat").expect("reopen");
        assert!(session.is_attested());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recipe_bounds_are_enforced_at_the_session_door() {
        let dir = scratch("recipe");
        let session = Session::open(&dir, "http://127.0.0.1:9", "Dead seat").expect("open");
        let bad = RecipeSettings {
            steps: 500,
            cfg: 6.0,
            width: 832,
            height: 1344,
        };
        assert!(session.set_recipe(bad).is_err());
        let good = RecipeSettings {
            steps: 32,
            cfg: 6.5,
            width: 832,
            height: 1344,
        };
        session.set_recipe(good).expect("set");
        assert_eq!(session.settings().recipe, good);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn seat_switching_is_persisted_and_range_checked() {
        let dir = scratch("seats");
        let session = Session::open(&dir, "http://127.0.0.1:9", "Dead seat").expect("open");
        let i = session
            .upsert_seat(SeatConfig {
                name: "Other".to_string(),
                base_url: "http://127.0.0.1:10".to_string(),
                token: None,
            })
            .expect("upsert");
        session.set_active_seat(i).expect("activate");
        assert_eq!(
            session.settings().active_seat().map(|s| s.name.as_str()),
            Some("Other")
        );
        assert!(session.set_active_seat(99).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn records_come_up_migrated_and_new_characters_can_enqueue() {
        let dir = scratch("records");
        let session = Session::open(&dir, "http://127.0.0.1:9", "Dead seat").expect("open");
        let records = session.records().expect("records");
        let ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["lana", "prima", "sirena"]);
        session.attest().expect("attest");
        let made = session
            .create_character("mira", "Mira", "1girl, solo, teal hair", "lab coat")
            .expect("create");
        assert_eq!(
            made.identity_lock.status,
            crate::record::Step0Status::Unlocked
        );
        // The new record is a known character at the queue
        // door immediately (record-driven cast).
        let id = session
            .enqueue("mira", "in the lab", Some(1))
            .expect("enqueue for a record character");
        assert!(id >= 1);
        assert!(
            session
                .create_character("mira", "Mira II", "1girl", "")
                .is_err(),
            "duplicate ids must refuse"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn admission_writes_the_record_and_flips_the_gallery_class() {
        let dir = scratch("admit");
        let session = Session::open(&dir, "http://127.0.0.1:9", "Dead seat").expect("open");
        let entry = session
            .gallery()
            .add(b"png-bytes", "prima", "", 3, 1_700_000_000)
            .expect("file");
        let updated = session.admit(&entry).expect("admit");
        assert_eq!(updated.class, crate::gallery::CLASS_ADMITTED);
        let record = session
            .record("prima")
            .expect("load")
            .expect("prima record");
        assert_eq!(record.art.admitted.len(), 1);
        assert_eq!(record.art.admitted[0].admitted_by, "Owner");
        assert!(!record.art.admitted[0].synced, "admission starts unsynced");
        assert!(session.admit(&updated).is_err(), "double admission refuses");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn seat_status_without_a_seat_is_unreachable_not_a_panic() {
        let status = SeatStatus::Unreachable("no seat is configured".to_string());
        assert!(status.describe().contains("No seat answered"));
    }
}
