//! Torogao adapter battery: half validation, half adversarial.

use sprite_motion_core::frozen::freeze_clip;
use sprite_motion_core::pose;
use sprite_motion_core::registration::{ContentLabel, hash_hex};
use torogao_sprite_motion::{TorogaoCharacter, check_label_for_torogao};

#[test]
fn attach_and_register_nsfw() {
    let clips = pose::examples();
    let frozen = freeze_clip(&clips[0]).expect("freeze");
    let mut character = TorogaoCharacter::new();
    let hash = character.attach_clip(&frozen).expect("attach");
    let reg = character
        .registration("keeper", &hash_hex(b"rig"), vec![], "test freeze chain")
        .expect("registration builds");
    assert_eq!(reg.content_label, ContentLabel::Nsfw);
    assert_eq!(reg.frozen_clip_hashes, vec![hash]);
}

#[test]
fn sfw_label_is_refused_at_the_torogao_boundary() {
    assert!(check_label_for_torogao(ContentLabel::Sfw).is_err());
    assert!(check_label_for_torogao(ContentLabel::Nsfw).is_ok());
}

#[test]
fn registration_with_no_assets_is_refused() {
    let character = TorogaoCharacter::new();
    assert!(
        character
            .registration("keeper", &hash_hex(b"rig"), vec![], "nothing attached")
            .is_err()
    );
}

#[test]
fn malformed_rig_hash_is_refused() {
    let clips = pose::examples();
    let frozen = freeze_clip(&clips[0]).expect("freeze");
    let mut character = TorogaoCharacter::new();
    character.attach_clip(&frozen).expect("attach");
    assert!(
        character
            .registration("keeper", "not-a-hash", vec![], "bad hash")
            .is_err()
    );
}
