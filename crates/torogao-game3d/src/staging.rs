//! A running staging (spec §5): bound to the actor whose
//! profile state, anim state, or input started it. Steps
//! fire when the local tick reaches their `at`, in document
//! order for equal `at`. A staging runs at most once per
//! binding; starting one on an actor replaces any it is
//! running.

use crate::spec::StagingDoc;

#[derive(Debug, Clone)]
pub struct RunningStaging {
    pub doc_id: String,
    pub owner: usize,
    pub local_tick: u32,
    /// The camera track installed by a `camera` step, if
    /// one has fired: the step's keys, addressed in staging
    /// local ticks.
    pub camera_keys: Option<Vec<crate::spec::CamKey>>,
    /// Hitboxes this staging turned on: (entity index,
    /// damage), so a hit's damage travels with the
    /// activation.
    pub hitboxes: Vec<(usize, i64)>,
    /// Pairs (hitbox entity, hurtbox entity) that already
    /// fired during this activation — a hit lands once per
    /// activation, not per tick of overlap.
    pub fired_pairs: Vec<(usize, usize)>,
}

impl RunningStaging {
    pub fn new(doc: &StagingDoc, owner: usize) -> RunningStaging {
        RunningStaging {
            doc_id: doc.id.clone(),
            owner,
            local_tick: 0,
            camera_keys: None,
            hitboxes: Vec::new(),
            fired_pairs: Vec::new(),
        }
    }
}
