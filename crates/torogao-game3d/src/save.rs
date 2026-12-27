//! Savestates (spec §7): the state document is built from
//! the world, hashed over its canonical form with the
//! `hash` field omitted, and a load restores exactly the
//! listed state — dynamic state not in the document does
//! not exist. Save → load → continue must reproduce the
//! uninterrupted run's hash chain from the load tick on;
//! the slice gate proves it.

use crate::error::{Game3dError, Result};
use crate::spec::{EntitySave, Savestate};
use crate::world::World;

pub fn build(world: &World) -> Savestate {
    let mut entities = std::collections::BTreeMap::new();
    for (i, e) in world.scene_entities().iter().enumerate() {
        let ent = world.ent(i);
        entities.insert(
            e.id.clone(),
            EntitySave {
                transform: ent.transform,
                anim_state: ent.anim.as_ref().map(|m| m.state().to_string()),
                anim_tick: ent.anim.as_ref().map(|m| m.tick()).unwrap_or(0),
                alive: ent.alive,
                active: ent.active,
                profile_state: ent.profile.as_ref().map(|p| p.state.clone()),
                hp: ent.profile.as_ref().map(|p| p.hp),
            },
        );
    }
    Savestate {
        scene: world.scene_id().to_string(),
        tick: world.tick_count(),
        entities,
        flags: world.flags().clone(),
        camera_mode: world.camera_mode_name(),
        hitstop_ticks: world.hitstop_left(),
    }
}

impl<'a> World<'a> {
    pub fn save(&self) -> Savestate {
        build(self)
    }

    /// Restore a verified savestate. The document's own
    /// hash was checked at parse; here the scene and
    /// entity ids must match the loaded scene, whole or
    /// refused (§7).
    pub fn apply_save(&mut self, save: &Savestate) -> Result<()> {
        if save.scene != self.scene_id() {
            return Err(Game3dError::SaveRefused {
                msg: format!(
                    "scene mismatch: save is for `{}`, world runs `{}`",
                    save.scene,
                    self.scene_id()
                ),
            });
        }
        for id in save.entities.keys() {
            if self.entity_index(id).is_none() {
                return Err(Game3dError::SaveRefused {
                    msg: format!("entity `{id}` is not in the loaded scene"),
                });
            }
        }
        self.restore(save);
        Ok(())
    }
}
