//! torogao-scene — a Godot-model scene runtime for torogao.
//!
//! Torogao's puppet engine evaluates rigs; it had no general
//! scene runtime. This crate is that runtime, built fleet-
//! general from the Godot scene model the estate's clean-room
//! programme keeps meeting: text-scene parsing, a `res://`
//! resource registry, live scene trees with instancing, signal
//! tables, Godot-model animation playback, audio state,
//! tweens, and container layout. Everything is a deterministic
//! data core — no rendering, no audio device, no wall clock:
//! hosts advance time
//! explicitly and drain event queues, so a run is reproducible
//! bit for bit.
//!
//! The human surface is the `torogao-scene-inspect` command
//! (load a scene, print its tree, step its animations). The
//! code surface is this crate's API. Content labels (Bloch
//! lane law): the crate is mechanism only — no game's assets,
//! text, or code appear in it.

#![forbid(unsafe_code)]

pub mod anim;
pub mod audio;
pub mod layout;
pub mod registry;
pub mod scene;
pub mod signals;
pub mod text;
pub mod tree;
pub mod tween;
pub mod value;

pub use anim::{AnimEvent, AnimPlayer};
pub use audio::{
    AudioChannels, AudioError, AudioEvent, MIN_VOLUME_DB, MUSIC_CHANNEL, PlayRequest,
    PlayerEvent, StreamPlayer, VolumeModel,
};
pub use layout::{LayoutMap, Rect, layout, minimum_size};
pub use registry::{Registry, RegistryEntry};
pub use scene::{
    AnimationDef, ConnectionDef, FileDef, NodeDef, ResourceDef, SceneDef, TrackDef, TrackKind,
    TrackKeys,
};
pub use signals::{Connection, Delivery, SignalTable};
pub use text::{ParseError, RawFile, parse};
pub use tree::{LiveNode, NodeId, SceneError, SceneTree};
pub use tween::{Ease, Transition, Tween, TweenEvent, ease};
pub use value::{Colour, Value, Vec2};

#[cfg(test)]
mod tests {
    /// The skeleton's one verifiable fact: the workspace member
    /// builds under its contracted name.
    #[test]
    fn workspace_member_builds_under_its_contracted_name() {
        assert_eq!(env!("CARGO_PKG_NAME"), "torogao-scene");
    }
}
