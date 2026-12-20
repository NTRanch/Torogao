//! torogao-sprite-motion: the NSFW host adapter between torogao and
//! torogao's own `sprite-motion-core`.
//!
//! Thin wiring only, per the adaptation design §1: torogao
//! character/scene-side registration of sprite-motion assets. All
//! motion semantics live in the core implementation — this crate
//! holds no sampler, FK, or export logic of its own.
//!
//! Separation (Owner ruling 2026-12-19): the core this adapter binds
//! is torogao's own copy in this tree (`torogao-sprite-motion-core`),
//! not a dependency into the qompassai sprite-motion workspace.
//! SFW and NSFW production stay completely separate; equivalence
//! with the lumen-side implementation is proven by the shared gate
//! vectors (the core battery plus the census cross-check), not by
//! sharing code across the org boundary.
//!
//! Lane law: NSFW-pure data (characters, clips, registrations)
//! exists only in torogao-side homes. This adapter therefore
//! registers NSFW-labelled assets and refuses an SFW-labelled
//! registration that arrives here by mistake, so a mis-routed asset
//! is stopped at the boundary instead of landing in the wrong
//! registry.
#![forbid(unsafe_code)]

use sprite_motion_core::frozen::{self, FrozenClip};
use sprite_motion_core::registration::{ContentLabel, Registration};
use sprite_motion_core::{CoreError, CoreResult};

/// A torogao character's sprite-motion registration state: the
/// frozen clips attached to the character, in attach order.
#[derive(Debug, Default)]
pub struct TorogaoCharacter {
    clips: Vec<(String, String)>, // (clip name, spec hash)
}

impl TorogaoCharacter {
    /// A character with no clips attached.
    #[must_use]
    pub fn new() -> Self {
        TorogaoCharacter { clips: Vec::new() }
    }

    /// The attached clips as `(name, spec_hash)` pairs, in attach
    /// order.
    #[must_use]
    pub fn clips(&self) -> &[(String, String)] {
        &self.clips
    }

    /// Attach a frozen clip to the character (scene integration
    /// entry point). The clip is re-validated through its canonical
    /// document form, exactly as at the lumen boundary: one shared
    /// validation, two hosts.
    pub fn attach_clip(&mut self, clip: &FrozenClip) -> CoreResult<String> {
        let reparsed = frozen::frozen_from_value(&frozen::frozen_document_value(clip))?;
        if reparsed != *clip {
            return Err(CoreError::Freeze(
                "torogao adapter: frozen clip does not survive its canonical round trip".into(),
            ));
        }
        let spec_hash = frozen::frozen_hash(clip);
        self.clips.push((clip.name.clone(), spec_hash.clone()));
        Ok(spec_hash)
    }

    /// Build the meister-spine registration for this character.
    /// NSFW only — see the crate docs.
    pub fn registration(
        &self,
        character_id: &str,
        rig_hash: &str,
        art_hashes: Vec<String>,
        provenance: &str,
    ) -> CoreResult<Registration> {
        let clips: Vec<String> = self.clips.iter().map(|(_, h)| h.clone()).collect();
        Registration::new(
            character_id,
            rig_hash,
            art_hashes,
            clips,
            ContentLabel::Nsfw,
            provenance,
        )
    }
}

/// Refuse an SFW-labelled registration at the torogao boundary.
pub fn check_label_for_torogao(label: ContentLabel) -> CoreResult<()> {
    match label {
        ContentLabel::Nsfw => Ok(()),
        ContentLabel::Sfw => Err(CoreError::Shape(
            "torogao adapter: SFW-labelled sprite assets belong in the lumen-side registry".into(),
        )),
    }
}
