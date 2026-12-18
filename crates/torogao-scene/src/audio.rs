//! The audio state model: Godot-model stream players and the
//! named-channel manager the estate's titles drive them
//! through.
//!
//! This is a STATE model, not playback. There is no audio
//! device, no decoding, and no output: a player is the set of
//! facts a host (or a parity harness) can judge — which
//! stream is loaded, whether it is playing, where its
//! playhead is, what its volume and pitch are, and how those
//! facts change when the host steps time explicitly. The
//! semantics are the ones the shipped titles use, taken from
//! their own audio code (the evidence trail is the lane
//! record's capability map, RECORD-F-AUDIO P1):
//!
//! - The player surface is Godot's `AudioStreamPlayer` /
//!   `AudioStreamPlayer2D`: stream, playing, stream_paused,
//!   playback position, volume_db, pitch_scale, bus,
//!   panning_strength, autoplay, play / stop / seek, and the
//!   finished signal (delivered here as an event).
//! - The Custom player (the titles' `CustomAudioStreamPlayer`)
//!   derives volume_db from BaseVolume, ClipVolumeModifier,
//!   and VolumeModifier by one fixed arithmetic (see
//!   [`VolumeModel::volume_db`]), and fades by tweening
//!   VolumeModifier.
//! - The channel manager is the titles' AudioManager: one
//!   MUSIC channel plus one channel per SFX name, retrigger
//!   semantics, finish wiring per channel, deferred pitch
//!   changes applied at the loop wrap.
//!
//! Boundaries, named rather than hidden: stream lengths are
//! host-supplied data at stream-set time (this crate does
//! not decode audio), so a finish can only fire where a
//! length is known; the settings-to-decibel conversion's
//! Curve sampling is a Curve-resource surface outside this
//! module — the manager consumes BaseVolume in decibels at
//! its boundary; node properties (process_mode and kin) are
//! host surface; positional attenuation is rendering-side
//! and not modelled (panning_strength is carried as state
//! because the manager writes it).

use crate::scene::{NodeDef, SceneDef};
use crate::value::Value;

/// The silence floor, in decibels: the Custom player's
/// MIN_VOLUME and the value a zero volume setting converts
/// to.
pub const MIN_VOLUME_DB: f64 = -80.0;

/// The bus every player sits on unless a scene or a host
/// says otherwise. The titles this model was built against
/// declare no bus layout, so "Master" is the only bus their
/// players ever name.
pub const DEFAULT_BUS: &str = "Master";

/// The name of the one music channel in [`AudioChannels`].
pub const MUSIC_CHANNEL: &str = "MUSIC";

/// Why an audio operation was refused. Refusals are typed so
/// a host can tell a contract violation (writing a Custom
/// volume field on a direct-volume player) from silence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    /// The operation belongs to the Custom volume model but
    /// the player's volume is direct (or vice versa).
    NotCustomVolume,
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AudioError::NotCustomVolume => {
                write!(f, "player volume is not the Custom volume model")
            }
        }
    }
}

impl std::error::Error for AudioError {}

/// How a player's volume_db is determined.
///
/// `Direct` is the plain Godot player: volume_db is a stored
/// value. `Custom` is the titles' CustomAudioStreamPlayer:
/// volume_db is DERIVED from the three fields by the shipped
/// arithmetic, so it is computed on demand and can never
/// disagree with its inputs (the GDScript stores it via an
/// UpdateVolumeDB call on every field set; derivation is the
/// same function of the same state).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VolumeModel {
    /// A stored volume_db (plain AudioStreamPlayer form).
    Direct {
        /// The stored volume, in decibels.
        volume_db: f64,
    },
    /// The Custom player's three-field model.
    Custom {
        /// BaseVolume: the per-channel base, in decibels
        /// (the settings conversion's output).
        base_db: f64,
        /// ClipVolumeModifier: the per-clip multiplier
        /// (authored range 0..2; the runtime does not clamp).
        clip_modifier: f64,
        /// VolumeModifier: the fade multiplier (authored
        /// range 0..1; the runtime does not clamp).
        modifier: f64,
    },
}

impl VolumeModel {
    /// A Custom model at full fade (VolumeModifier 1.0), as
    /// a freshly created player carries it.
    pub fn custom(base_db: f64, clip_modifier: f64) -> VolumeModel {
        VolumeModel::Custom {
            base_db,
            clip_modifier,
            modifier: 1.0,
        }
    }

    /// The player's effective volume, in decibels. For the
    /// Custom model this is the shipped UpdateVolumeDB
    /// arithmetic, verbatim: with `d = MIN_VOLUME - base`,
    /// `volume_db = base + d*(1 - modifier) + d*(1 - clip)`.
    /// At both modifiers = 1 it is exactly base; at modifier
    /// 0 and clip 1 it is exactly MIN_VOLUME_DB.
    pub fn volume_db(&self) -> f64 {
        match *self {
            VolumeModel::Direct { volume_db } => volume_db,
            VolumeModel::Custom {
                base_db,
                clip_modifier,
                modifier,
            } => {
                let d = MIN_VOLUME_DB - base_db;
                base_db + d * (1.0 - modifier) + d * (1.0 - clip_modifier)
            }
        }
    }

    /// True when this is the Custom three-field model.
    pub fn is_custom(&self) -> bool {
        matches!(self, VolumeModel::Custom { .. })
    }
}

/// A fade in flight: VolumeModifier travelling linearly from
/// `from` to `to` over `duration_s` seconds of stepped time.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    from: f64,
    to: f64,
    duration_s: f64,
    elapsed_s: f64,
}

/// An event one player produced, drained by
/// [`StreamPlayer::take_events`] after
/// [`StreamPlayer::advance`] (or after a fade start that
/// finished an in-flight fade).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerEvent {
    /// Playback reached the end of a stream of known length.
    Finished,
    /// A fade reached its target value exactly.
    FadeFinished,
}

/// One stream player: the state of a Godot
/// AudioStreamPlayer, with the Custom volume model available
/// where the player's class carries it.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamPlayer {
    stream: Option<String>,
    stream_len_s: Option<f64>,
    playing: bool,
    paused: bool,
    position_s: f64,
    pitch_scale: f64,
    bus: String,
    panning_strength: f64,
    autoplay: bool,
    volume: VolumeModel,
    fade: Option<Fade>,
    events: Vec<PlayerEvent>,
}

impl StreamPlayer {
    /// A stopped player with no stream, at the Godot
    /// defaults: pitch 1.0, the Master bus, panning strength
    /// 1.0, no autoplay.
    pub fn new(volume: VolumeModel) -> StreamPlayer {
        StreamPlayer {
            stream: None,
            stream_len_s: None,
            playing: false,
            paused: false,
            position_s: 0.0,
            pitch_scale: 1.0,
            bus: DEFAULT_BUS.to_string(),
            panning_strength: 1.0,
            autoplay: false,
            volume,
            fade: None,
            events: Vec::new(),
        }
    }

    /// Adopt a scene node's declared state: the player a
    /// scene file describes, before any host drives it.
    /// Returns `None` when the node is not an audio player
    /// type. The stream and the script resolve through the
    /// owning definition's ext-resource table; a script whose
    /// path ends in `CustomAudioStreamPlayer.gd` makes the
    /// player Custom, with its three volume fields read from
    /// the node's properties (defaults 0.0 / 1.0 / 1.0, as
    /// the class declares them). A player whose scene
    /// declares autoplay stands playing, as it does when its
    /// scene enters the tree.
    pub fn from_node_def(def: &SceneDef, node: &NodeDef) -> Option<StreamPlayer> {
        let type_name = node.type_name.as_deref()?;
        if type_name != "AudioStreamPlayer" && type_name != "AudioStreamPlayer2D" {
            return None;
        }
        let resolve = |key: &str| -> Option<String> {
            match node.prop(key) {
                Some(Value::ExtResource(id)) => def.ext_resource(id).and_then(|r| r.path.clone()),
                _ => None,
            }
        };
        let custom =
            resolve("script").is_some_and(|path| path.ends_with("CustomAudioStreamPlayer.gd"));
        let volume = if custom {
            VolumeModel::Custom {
                base_db: number_prop(node, "BaseVolume", 0.0),
                clip_modifier: number_prop(node, "ClipVolumeModifier", 1.0),
                modifier: number_prop(node, "VolumeModifier", 1.0),
            }
        } else {
            VolumeModel::Direct {
                volume_db: number_prop(node, "volume_db", 0.0),
            }
        };
        let autoplay = matches!(node.prop("autoplay"), Some(Value::Bool(true)));
        let mut player = StreamPlayer::new(volume);
        player.stream = resolve("stream");
        player.pitch_scale = number_prop(node, "pitch_scale", 1.0);
        player.panning_strength = number_prop(node, "panning_strength", 1.0);
        if let Some(Value::Str(bus)) | Some(Value::StringName(bus)) = node.prop("bus") {
            player.bus = bus.clone();
        }
        player.autoplay = autoplay;
        player.playing = autoplay;
        Some(player)
    }

    /// The loaded stream's identity (its res:// path), if
    /// any.
    pub fn stream(&self) -> Option<&str> {
        self.stream.as_deref()
    }

    /// The stream's length in seconds, where the host
    /// supplied one. A finish can only fire when this is
    /// known.
    pub fn stream_len_s(&self) -> Option<f64> {
        self.stream_len_s
    }

    /// Whether playback is running (a paused player still
    /// reads as playing, as Godot's `playing` does).
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Whether playback is paused (stream_paused).
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// The playhead position, in seconds.
    pub fn position_s(&self) -> f64 {
        self.position_s
    }

    /// The pitch scale (1.0 = authored pitch; it also scales
    /// the playback rate).
    pub fn pitch_scale(&self) -> f64 {
        self.pitch_scale
    }

    /// Set the pitch scale directly (the immediate form of
    /// a pitch change).
    pub fn set_pitch_scale(&mut self, value: f64) {
        self.pitch_scale = value;
    }

    /// The bus the player sounds on.
    pub fn bus(&self) -> &str {
        &self.bus
    }

    /// The 2D panning strength (state only; positional
    /// attenuation is rendering-side and not modelled).
    pub fn panning_strength(&self) -> f64 {
        self.panning_strength
    }

    /// Set the panning strength (the channel manager writes
    /// 0.0 on every player it creates).
    pub fn set_panning_strength(&mut self, value: f64) {
        self.panning_strength = value;
    }

    /// Whether the scene declared this player autoplay.
    pub fn autoplay(&self) -> bool {
        self.autoplay
    }

    /// The volume model this player carries.
    pub fn volume(&self) -> VolumeModel {
        self.volume
    }

    /// The effective volume, in decibels.
    pub fn volume_db(&self) -> f64 {
        self.volume.volume_db()
    }

    /// Set the stream (identity + host-supplied length).
    /// Assigning a stream is a new playback unit: playback
    /// stops and the playhead resets, whether or not the
    /// player was playing. (The titles only ever assign a
    /// stream to a freshly created player, before play.)
    pub fn set_stream(&mut self, path: Option<String>, len_s: Option<f64>) {
        self.stream = path;
        self.stream_len_s = len_s;
        self.playing = false;
        self.paused = false;
        self.position_s = 0.0;
    }

    /// Start playback at `from_position_s`. With no stream
    /// loaded this is a no-op, as in Godot: the player does
    /// not enter the playing state.
    pub fn play(&mut self, from_position_s: f64) {
        if self.stream.is_none() {
            return;
        }
        self.playing = true;
        self.paused = false;
        self.position_s = from_position_s.max(0.0);
    }

    /// Stop playback and reset the playhead, as Godot's
    /// `stop()` does.
    pub fn stop(&mut self) {
        self.playing = false;
        self.paused = false;
        self.position_s = 0.0;
    }

    /// Pause or resume (stream_paused). The playhead does
    /// not move while paused.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Seek to a position in seconds. As in Godot, seek
    /// applies only while the player is playing; on a
    /// stopped player it changes nothing. The position
    /// clamps to [0, length] where a length is known.
    pub fn seek(&mut self, position_s: f64) {
        if !self.playing {
            return;
        }
        let mut position = position_s.max(0.0);
        if let Some(len) = self.stream_len_s {
            position = position.min(len);
        }
        self.position_s = position;
    }

    /// Set volume_db directly. Only a direct-volume player
    /// stores it; on a Custom player volume_db is derived
    /// from its three fields, so a direct write is refused
    /// by name rather than silently overwritten later.
    pub fn set_volume_db(&mut self, volume_db: f64) -> Result<(), AudioError> {
        match &mut self.volume {
            VolumeModel::Direct { volume_db: stored } => {
                *stored = volume_db;
                Ok(())
            }
            VolumeModel::Custom { .. } => Err(AudioError::NotCustomVolume),
        }
    }

    /// Set BaseVolume (Custom players only; the settings
    /// boundary and the manager's full-volume update write
    /// through here).
    pub fn set_base_db(&mut self, base_db: f64) -> Result<(), AudioError> {
        match &mut self.volume {
            VolumeModel::Custom {
                base_db: stored, ..
            } => {
                *stored = base_db;
                Ok(())
            }
            VolumeModel::Direct { .. } => Err(AudioError::NotCustomVolume),
        }
    }

    /// Set ClipVolumeModifier (Custom players only).
    pub fn set_clip_modifier(&mut self, value: f64) -> Result<(), AudioError> {
        match &mut self.volume {
            VolumeModel::Custom { clip_modifier, .. } => {
                *clip_modifier = value;
                Ok(())
            }
            VolumeModel::Direct { .. } => Err(AudioError::NotCustomVolume),
        }
    }

    /// Set VolumeModifier directly (Custom players only) —
    /// the write an external tween of "VolumeModifier"
    /// performs. A fade in flight keeps its own from/to and
    /// overwrites this on its next step: while a fade runs,
    /// it owns the field.
    pub fn set_volume_modifier(&mut self, value: f64) -> Result<(), AudioError> {
        match &mut self.volume {
            VolumeModel::Custom { modifier, .. } => {
                *modifier = value;
                Ok(())
            }
            VolumeModel::Direct { .. } => Err(AudioError::NotCustomVolume),
        }
    }

    /// The current VolumeModifier (Custom players only).
    pub fn volume_modifier(&self) -> Result<f64, AudioError> {
        match self.volume {
            VolumeModel::Custom { modifier, .. } => Ok(modifier),
            VolumeModel::Direct { .. } => Err(AudioError::NotCustomVolume),
        }
    }

    /// Whether a fade is in flight.
    pub fn fade_in_flight(&self) -> bool {
        self.fade.is_some()
    }

    /// Fade in over `duration_s` seconds, enacting the
    /// shipped FadeIn: an in-flight fade is finished first
    /// (its modifier jumps to its target), VolumeModifier
    /// snaps to 0.0, then travels linearly to 1.0. A
    /// zero-duration fade lands on its target immediately.
    pub fn start_fade_in(&mut self, duration_s: f64) -> Result<(), AudioError> {
        self.start_fade(0.0, 1.0, duration_s)
    }

    /// Fade out over `duration_s` seconds, enacting the
    /// shipped FadeOut: an in-flight fade is finished first,
    /// VolumeModifier snaps to 1.0 (up to full, even
    /// mid-fade-in), then travels linearly to 0.0. The
    /// player is NOT stopped at the end: it keeps playing,
    /// silent (see [`VolumeModel::volume_db`]).
    pub fn start_fade_out(&mut self, duration_s: f64) -> Result<(), AudioError> {
        self.start_fade(1.0, 0.0, duration_s)
    }

    fn start_fade(&mut self, from: f64, to: f64, duration_s: f64) -> Result<(), AudioError> {
        if !self.volume.is_custom() {
            return Err(AudioError::NotCustomVolume);
        }
        // The per-owner tween service finishes the owner's
        // in-flight tween when a new one is created: the
        // modifier jumps to the old fade's target, and that
        // completion is reported like any other.
        if let Some(fade) = self.fade.take() {
            self.set_modifier_unchecked(fade.to);
            self.events.push(PlayerEvent::FadeFinished);
        }
        self.set_modifier_unchecked(from);
        if duration_s <= 0.0 {
            self.set_modifier_unchecked(to);
            self.events.push(PlayerEvent::FadeFinished);
        } else {
            self.fade = Some(Fade {
                from,
                to,
                duration_s,
                elapsed_s: 0.0,
            });
        }
        Ok(())
    }

    fn set_modifier_unchecked(&mut self, value: f64) {
        if let VolumeModel::Custom { modifier, .. } = &mut self.volume {
            *modifier = value;
        }
    }

    /// Advance the player by `dt_s` seconds of host time.
    /// The fade advances whether or not the player is
    /// playing (a tree-processed tween does not consult the
    /// player's state); the playhead advances only while
    /// playing and unpaused, at dt × pitch_scale. A finish
    /// fires when the playhead reaches a known stream
    /// length: the player stops with its playhead at the
    /// length. A negative or non-finite dt is a host error
    /// and is treated as zero — time travel is not modelled.
    /// Events queue for [`StreamPlayer::take_events`].
    pub fn advance(&mut self, dt_s: f64) {
        let dt = if dt_s.is_finite() { dt_s.max(0.0) } else { 0.0 };
        if let Some(fade) = &mut self.fade {
            fade.elapsed_s += dt;
            let ratio = (fade.elapsed_s / fade.duration_s).clamp(0.0, 1.0);
            let value = fade.from + (fade.to - fade.from) * ratio;
            let done = ratio >= 1.0;
            let target = fade.to;
            self.set_modifier_unchecked(if done { target } else { value });
            if done {
                self.fade = None;
                self.events.push(PlayerEvent::FadeFinished);
            }
        }
        if self.playing && !self.paused {
            self.position_s += dt * self.pitch_scale;
            if let Some(len) = self.stream_len_s {
                if self.position_s >= len {
                    self.position_s = len;
                    self.playing = false;
                    self.events.push(PlayerEvent::Finished);
                }
            }
        }
    }

    /// Drain the events queued since the last call.
    pub fn take_events(&mut self) -> Vec<PlayerEvent> {
        std::mem::take(&mut self.events)
    }
}

/// The parameters of one play call, grouped because the
/// shipped call carries them together (a clip's looping
/// flag, pitch, and volume facts are one decision, made by
/// one caller, at one call site).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayRequest {
    /// Whether the channel loops (its finish applies
    /// pending changes and restarts) instead of removing
    /// itself at the finish.
    pub looping: bool,
    /// The pitch scale the player starts at.
    pub pitch_scale: f64,
    /// The per-clip volume multiplier (ClipVolumeModifier).
    pub clip_modifier: f64,
    /// The governing volume setting, already converted to
    /// decibels (BaseVolume).
    pub base_db: f64,
    /// The loaded stream's length in seconds, where the
    /// host knows it; a finish can only fire when it does.
    pub stream_len_s: Option<f64>,
}

/// How a channel's player is wired to its own finish — the
/// three shapes the titles' manager connects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FinishWire {
    /// Nothing is connected (the MUSIC channel): a finish
    /// just stops the player; the channel persists.
    Detached,
    /// The finish removes the channel, guarded by the
    /// stream that finished (StopSfx bound with the stream).
    RemoveOnFinish,
    /// The finish applies pending deferred changes and
    /// restarts the clip from position 0.
    LoopOnFinish,
}

struct Channel {
    player: StreamPlayer,
    wire: FinishWire,
}

/// An event the channel manager produced during
/// [`AudioChannels::step`]. Every state change a step makes
/// is named here — nothing is silent.
#[derive(Clone, Debug, PartialEq)]
pub enum AudioEvent {
    /// A channel's stream reached its end.
    Finished {
        /// The channel's name.
        channel: String,
        /// The stream that finished (its res:// path).
        stream: Option<String>,
    },
    /// A looping channel applied its pending changes and
    /// restarted from position 0.
    Looped {
        /// The channel's name.
        channel: String,
    },
    /// A channel was removed by its own finish wiring.
    Removed {
        /// The channel's name.
        channel: String,
    },
    /// A channel's fade reached its target exactly.
    FadeFinished {
        /// The channel's name.
        channel: String,
    },
}

/// The named-channel audio manager: one MUSIC channel plus
/// one channel per SFX name, in insertion order (the
/// Dictionary order of the shipped manager). Channels are
/// created and destroyed by the play/stop calls; there is
/// no channel the manager holds that a call did not create.
#[derive(Default)]
pub struct AudioChannels {
    channels: Vec<(String, Channel)>,
    /// Deferred pitch changes by channel name — the shipped
    /// audioChanges map, restricted to the one key its only
    /// writer ever writes ("pitch_scale").
    pending_pitch: Vec<(String, f64)>,
}

impl AudioChannels {
    /// An empty manager: no channels, no pending changes.
    pub fn new() -> AudioChannels {
        AudioChannels::default()
    }

    /// The channel names, in insertion order.
    pub fn names(&self) -> Vec<&str> {
        self.channels
            .iter()
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// Whether a channel exists under `name`.
    pub fn has(&self, name: &str) -> bool {
        self.channels.iter().any(|(n, _)| n.as_str() == name)
    }

    /// A channel's player, if the channel exists.
    pub fn get(&self, name: &str) -> Option<&StreamPlayer> {
        self.channels
            .iter()
            .find(|(n, _)| n.as_str() == name)
            .map(|(_, c)| &c.player)
    }

    /// A channel's player, mutably (the host's route to the
    /// calls the titles chain onto a returned player, like
    /// `.FadeIn(t)` on PlayMusic's return value).
    pub fn get_mut(&mut self, name: &str) -> Option<&mut StreamPlayer> {
        self.channels
            .iter_mut()
            .find(|(n, _)| n.as_str() == name)
            .map(|(_, c)| &mut c.player)
    }

    /// The MUSIC channel's player (GetMusic).
    pub fn music(&self) -> Option<&StreamPlayer> {
        self.get(MUSIC_CHANNEL)
    }

    /// The MUSIC channel's player, mutably.
    pub fn music_mut(&mut self) -> Option<&mut StreamPlayer> {
        self.get_mut(MUSIC_CHANNEL)
    }

    /// Play a music clip (the shipped PlayMusic): the MUSIC
    /// channel is (re)created playing
    /// `res://Assets/Audio/MUSIC/<clip>.ogg`, falling back
    /// to the `.wav` path when the .ogg does not exist.
    /// `music_base_db` is the music volume setting already
    /// converted to decibels; `stream_len_s` is the loaded
    /// stream's length where the host knows it;
    /// `stream_exists` answers existence for a res:// path
    /// (the ResourceLoader.exists of the shipped code).
    ///
    /// The same-track check is enacted literally: when a
    /// MUSIC channel already exists, the shipped condition
    /// `!path.ends_with(clip + ".ogg") ||
    /// !path.ends_with(clip + ".wav")` decides — a single
    /// path cannot end with both suffixes, so with a stream
    /// loaded the check always passes and the track restarts
    /// (this is defect D-5's behaviour, expressed, not
    /// decided; a streamless existing channel — the shipped
    /// code's null-stream corner, where the check itself
    /// would fault — is likewise restarted, the only reading
    /// under which the function returns at all). When
    /// neither file exists the created player carries no
    /// stream and does not play, as a failed load leaves it.
    /// Returns the channel's player for chained calls.
    pub fn play_music(
        &mut self,
        clip: &str,
        clip_modifier: f64,
        music_base_db: f64,
        stream_len_s: Option<f64>,
        stream_exists: &dyn Fn(&str) -> bool,
    ) -> &mut StreamPlayer {
        if let Some(existing) = self.get(MUSIC_CHANNEL) {
            let restart = match existing.stream() {
                None => true,
                Some(path) => {
                    !path.ends_with(&format!("{clip}.ogg"))
                        || !path.ends_with(&format!("{clip}.wav"))
                }
            };
            if !restart {
                return self.music_mut().expect("channel checked above");
            }
            self.stop_sfx(MUSIC_CHANNEL, None);
        }
        let ogg = format!("res://Assets/Audio/MUSIC/{clip}.ogg");
        let stream = if stream_exists(&ogg) {
            Some(ogg)
        } else {
            let wav = ogg.replace(".ogg", ".wav");
            if stream_exists(&wav) { Some(wav) } else { None }
        };
        let mut player = StreamPlayer::new(VolumeModel::custom(music_base_db, clip_modifier));
        player.set_stream(stream, stream_len_s);
        player.play(0.0);
        self.insert(
            MUSIC_CHANNEL,
            Channel {
                player,
                wire: FinishWire::Detached,
            },
        );
        self.music_mut().expect("channel just inserted")
    }

    /// Play a sound effect by clip name (the shipped
    /// PlaySfx): the stream is `res://Assets/Audio/SFX/
    /// <clip>.wav`; the channel name is `data_name`, or the
    /// clip name when `data_name` is empty, as the shipped
    /// defaulting does.
    pub fn play_sfx(
        &mut self,
        clip: &str,
        data_name: &str,
        request: PlayRequest,
    ) -> &mut StreamPlayer {
        let name = if data_name.is_empty() {
            clip
        } else {
            data_name
        };
        let path = format!("res://Assets/Audio/SFX/{clip}.wav");
        self.play_audio(&path, name, request)
    }

    /// Play an already-loaded stream on a named channel
    /// (the shipped PlayAudio): an existing channel of the
    /// name is stopped first (retrigger), then a fresh
    /// Custom player is created with panning strength 0.0,
    /// the given pitch, and the finish wiring `looping`
    /// selects. Returns the channel's player.
    pub fn play_audio(
        &mut self,
        stream_path: &str,
        data_name: &str,
        request: PlayRequest,
    ) -> &mut StreamPlayer {
        if self.has(data_name) {
            self.stop_sfx(data_name, None);
        }
        let mut player =
            StreamPlayer::new(VolumeModel::custom(request.base_db, request.clip_modifier));
        player.set_panning_strength(0.0);
        player.set_stream(Some(stream_path.to_string()), request.stream_len_s);
        player.set_pitch_scale(request.pitch_scale);
        player.play(0.0);
        let wire = if request.looping {
            FinishWire::LoopOnFinish
        } else {
            FinishWire::RemoveOnFinish
        };
        self.insert(data_name, Channel { player, wire });
        self.get_mut(data_name).expect("channel just inserted")
    }

    /// Stop a channel (the shipped StopSfx): with
    /// `expected_stream` given, the stop is refused when
    /// the channel's current stream is not that stream —
    /// the stale-finish guard. A successful stop removes
    /// the channel and its pending deferred changes.
    /// Returns whether a channel was removed; stopping an
    /// absent channel is a no-op, as in the shipped code.
    pub fn stop_sfx(&mut self, name: &str, expected_stream: Option<&str>) -> bool {
        let Some(player) = self.get(name) else {
            return false;
        };
        if let Some(expected) = expected_stream {
            if player.stream() != Some(expected) {
                return false;
            }
        }
        self.channels.retain(|(n, _)| n.as_str() != name);
        self.pending_pitch.retain(|(n, _)| n.as_str() != name);
        true
    }

    /// Stop the music (the shipped StopMusic, which is
    /// exactly StopSfx on the MUSIC channel).
    pub fn stop_music(&mut self) -> bool {
        self.stop_sfx(MUSIC_CHANNEL, None)
    }

    /// Change a channel's pitch (the shipped
    /// ChangeSfxPitch): immediately, or deferred to the
    /// channel's loop wrap. An absent channel is a no-op
    /// (the shipped code prints a debug line and returns).
    /// Returns whether the change was taken.
    pub fn change_pitch(&mut self, name: &str, value: f64, immediate: bool) -> bool {
        if !self.has(name) {
            return false;
        }
        if immediate {
            self.get_mut(name)
                .expect("channel checked above")
                .set_pitch_scale(value);
        } else if let Some(entry) = self
            .pending_pitch
            .iter_mut()
            .find(|(n, _)| n.as_str() == name)
        {
            entry.1 = value;
        } else {
            self.pending_pitch.push((name.to_string(), value));
        }
        true
    }

    /// Re-base every channel's volume from the settings
    /// (the shipped FullVolumeUpdate): the MUSIC channel
    /// takes the music value, every other channel the sfx
    /// value — both already converted to decibels. (The
    /// shipped FullAudioUpdate recompute has no counterpart
    /// here: volume_db is derived, so there is nothing to
    /// recompute.)
    pub fn full_volume_update(&mut self, music_base_db: f64, sfx_base_db: f64) {
        for (name, channel) in &mut self.channels {
            let base = if name == MUSIC_CHANNEL {
                music_base_db
            } else {
                sfx_base_db
            };
            // Manager-created players are always Custom; a
            // refusal here would mean a foreign player was
            // inserted, which no route in this type allows.
            let _ = channel.player.set_base_db(base);
        }
    }

    /// Advance every channel by `dt_s` seconds and report
    /// what happened, in channel insertion order. Finishes
    /// resolve by the channel's wiring: Detached channels
    /// persist, stopped; RemoveOnFinish channels are
    /// removed (guard re-checked against the stream that
    /// finished); LoopOnFinish channels apply their pending
    /// deferred pitch change and restart from position 0,
    /// discarding the overshoot, as play() does.
    pub fn step(&mut self, dt_s: f64) -> Vec<AudioEvent> {
        let mut events = Vec::new();
        let mut remove: Vec<String> = Vec::new();
        for (name, channel) in &mut self.channels {
            let channel_name = name.clone();
            channel.player.advance(dt_s);
            for event in channel.player.take_events() {
                match event {
                    PlayerEvent::FadeFinished => {
                        events.push(AudioEvent::FadeFinished {
                            channel: channel_name.clone(),
                        });
                    }
                    PlayerEvent::Finished => {
                        let stream = channel.player.stream().map(str::to_string);
                        events.push(AudioEvent::Finished {
                            channel: channel_name.clone(),
                            stream: stream.clone(),
                        });
                        match channel.wire {
                            FinishWire::Detached => {}
                            FinishWire::RemoveOnFinish => {
                                // The bound StopSfx guard,
                                // re-checked: the channel is
                                // removed only if its current
                                // stream is the one that
                                // finished.
                                if channel.player.stream() == stream.as_deref() {
                                    remove.push(channel_name.clone());
                                }
                            }
                            FinishWire::LoopOnFinish => {
                                let pending = self
                                    .pending_pitch
                                    .iter()
                                    .find(|(n, _)| n.as_str() == channel_name)
                                    .map(|(_, value)| *value);
                                if let Some(value) = pending {
                                    channel.player.set_pitch_scale(value);
                                    self.pending_pitch
                                        .retain(|(n, _)| n.as_str() != channel_name);
                                }
                                channel.player.play(0.0);
                                events.push(AudioEvent::Looped {
                                    channel: channel_name.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }
        for name in remove {
            self.channels.retain(|(n, _)| n != &name);
            self.pending_pitch.retain(|(n, _)| n != &name);
            events.push(AudioEvent::Removed { channel: name });
        }
        events
    }

    fn insert(&mut self, name: &str, channel: Channel) {
        debug_assert!(
            !self.has(name),
            "channel inserted over an existing name without a stop"
        );
        self.channels.push((name.to_string(), channel));
    }
}

/// A numeric node property, accepting the format's integer
/// and float spellings, or the default when absent or of
/// another kind.
fn number_prop(node: &NodeDef, key: &str, default: f64) -> f64 {
    match node.prop(key) {
        Some(Value::Float(v)) => *v,
        Some(Value::Int(v)) => *v as f64,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{ExtResourceDef, SceneDef};

    /// A play request with the fixtures' common values
    /// (clip modifier 1.0, base 0 dB).
    fn req(looping: bool, pitch_scale: f64, stream_len_s: Option<f64>) -> PlayRequest {
        PlayRequest {
            looping,
            pitch_scale,
            clip_modifier: 1.0,
            base_db: 0.0,
            stream_len_s,
        }
    }

    /// The shipped arithmetic, evaluated by hand for the
    /// fixture triples — the expectations below are numbers,
    /// not the formula restated.
    #[test]
    fn custom_volume_formula_matches_shipped_arithmetic() {
        // Defaults: base 0, both modifiers 1 -> 0 dB.
        assert_eq!(VolumeModel::custom(0.0, 1.0).volume_db(), 0.0);
        // The curve's exact points as bases, at full fade.
        assert_eq!(VolumeModel::custom(-30.0, 1.0).volume_db(), -30.0);
        assert_eq!(VolumeModel::custom(5.0, 1.0).volume_db(), 5.0);
        // Modifier 0 with clip 1 is exactly the floor, at any base.
        let mut v = VolumeModel::custom(5.0, 1.0);
        if let VolumeModel::Custom { modifier, .. } = &mut v {
            *modifier = 0.0;
        }
        assert_eq!(v.volume_db(), MIN_VOLUME_DB);
        // base 5, clip 0.5, modifier 1: 5 + (-85)(0) + (-85)(0.5).
        assert_eq!(VolumeModel::custom(5.0, 0.5).volume_db(), -37.5);
        // The runtime does not clamp the authored ranges:
        // base 0, clip 2, modifier 0.5: 0 + (-80)(0.5) + (-80)(-1).
        let mut v = VolumeModel::custom(0.0, 2.0);
        if let VolumeModel::Custom { modifier, .. } = &mut v {
            *modifier = 0.5;
        }
        assert_eq!(v.volume_db(), 40.0);
    }

    #[test]
    fn play_music_creates_the_channel_playing() {
        let mut channels = AudioChannels::new();
        let player = channels.play_music("RallyRacer", 1.0, 0.0, Some(120.0), &|_| true);
        assert_eq!(
            player.stream(),
            Some("res://Assets/Audio/MUSIC/RallyRacer.ogg")
        );
        assert!(player.is_playing());
        assert_eq!(player.volume_db(), 0.0);
        assert_eq!(channels.names(), vec![MUSIC_CHANNEL]);
    }

    #[test]
    fn play_music_falls_back_to_wav_when_ogg_is_missing() {
        let mut channels = AudioChannels::new();
        let player = channels.play_music("CouchPotato2", 1.0, -30.0, None, &|path| {
            !path.ends_with(".ogg")
        });
        assert_eq!(
            player.stream(),
            Some("res://Assets/Audio/MUSIC/CouchPotato2.wav")
        );
        assert_eq!(player.volume_db(), -30.0);
    }

    /// Defect D-5, expressed: a second PlayMusic on the
    /// track that is already playing restarts it — the
    /// player is replaced (its pitch, set on the first
    /// player, is gone) and the playhead is back at 0.
    #[test]
    fn play_music_restarts_the_same_track() {
        let mut channels = AudioChannels::new();
        channels.play_music("RallyRacer", 1.0, 0.0, Some(120.0), &|_| true);
        channels.step(10.0);
        channels
            .music_mut()
            .expect("music channel")
            .set_pitch_scale(1.7);
        let player = channels.play_music("RallyRacer", 1.0, 0.0, Some(120.0), &|_| true);
        assert_eq!(player.position_s(), 0.0);
        assert_eq!(player.pitch_scale(), 1.0);
        assert!(player.is_playing());
        assert_eq!(channels.names(), vec![MUSIC_CHANNEL]);
    }

    /// The shipped-crash corner, modelled: when neither
    /// music file exists the created player has no stream
    /// and does not play, and a later PlayMusic restarts it
    /// cleanly instead of faulting on the null stream.
    #[test]
    fn play_music_with_no_file_creates_a_streamless_channel() {
        let mut channels = AudioChannels::new();
        let player = channels.play_music("Ghost", 1.0, 0.0, None, &|_| false);
        assert_eq!(player.stream(), None);
        assert!(!player.is_playing());
        let player = channels.play_music("Ghost", 1.0, 0.0, None, &|_| false);
        assert_eq!(player.stream(), None);
        assert_eq!(channels.names(), vec![MUSIC_CHANNEL]);
    }

    #[test]
    fn play_sfx_defaults_the_channel_name_to_the_clip() {
        let mut channels = AudioChannels::new();
        channels.play_sfx("Click", "", req(false, 1.0, Some(0.25)));
        let player = channels.get("Click").expect("channel named by clip");
        assert_eq!(player.stream(), Some("res://Assets/Audio/SFX/Click.wav"));
        assert_eq!(player.panning_strength(), 0.0);
        assert!(player.is_playing());
    }

    #[test]
    fn play_sfx_retrigger_replaces_the_channel() {
        let mut channels = AudioChannels::new();
        channels.play_sfx("JetLoopSmall", "", req(false, 1.0, Some(30.0)));
        channels.step(5.0);
        let player = channels.play_sfx("JetLoopSmall", "", req(false, 1.0, Some(30.0)));
        assert_eq!(player.position_s(), 0.0);
        assert_eq!(channels.names(), vec!["JetLoopSmall"]);
    }

    #[test]
    fn non_looping_finish_removes_the_channel() {
        let mut channels = AudioChannels::new();
        channels.play_sfx("Success", "", req(false, 1.0, Some(1.0)));
        let events = channels.step(1.0);
        assert!(events.contains(&AudioEvent::Finished {
            channel: "Success".to_string(),
            stream: Some("res://Assets/Audio/SFX/Success.wav".to_string()),
        }));
        assert!(events.contains(&AudioEvent::Removed {
            channel: "Success".to_string(),
        }));
        assert!(!channels.has("Success"));
    }

    /// A deferred pitch change is invisible until the loop
    /// wrap, then applies exactly there; the wrap discards
    /// the overshoot, as play() restarts from 0.
    #[test]
    fn looping_finish_applies_the_deferred_pitch_at_the_wrap() {
        let mut channels = AudioChannels::new();
        channels.play_sfx("JetLoopSmall", "", req(true, 1.0, Some(2.0)));
        assert!(channels.change_pitch("JetLoopSmall", 1.5, false));
        let events = channels.step(1.0);
        assert!(events.is_empty());
        let player = channels.get("JetLoopSmall").expect("channel");
        assert_eq!(player.pitch_scale(), 1.0);
        assert_eq!(player.position_s(), 1.0);
        let events = channels.step(1.5);
        assert!(events.contains(&AudioEvent::Looped {
            channel: "JetLoopSmall".to_string(),
        }));
        let player = channels.get("JetLoopSmall").expect("channel");
        assert_eq!(player.pitch_scale(), 1.5);
        assert_eq!(player.position_s(), 0.0);
        assert!(player.is_playing());
    }

    #[test]
    fn music_finish_is_detached_and_the_channel_persists() {
        let mut channels = AudioChannels::new();
        channels.play_music("RallyRacer", 1.0, 0.0, Some(3.0), &|_| true);
        let events = channels.step(3.0);
        assert!(events.contains(&AudioEvent::Finished {
            channel: MUSIC_CHANNEL.to_string(),
            stream: Some("res://Assets/Audio/MUSIC/RallyRacer.ogg".to_string()),
        }));
        let player = channels.music().expect("music channel persists");
        assert!(!player.is_playing());
        assert_eq!(player.position_s(), 3.0);
    }

    #[test]
    fn stop_music_and_absent_stop_are_exact() {
        let mut channels = AudioChannels::new();
        assert!(!channels.stop_music());
        channels.play_music("RallyRacer", 1.0, 0.0, None, &|_| true);
        assert!(channels.stop_music());
        assert!(!channels.has(MUSIC_CHANNEL));
        assert!(!channels.stop_sfx("NeverExisted", None));
    }

    /// The stale-finish guard: a stop bound to a stream the
    /// channel no longer plays is refused, and the channel
    /// survives untouched.
    #[test]
    fn stop_sfx_refuses_a_stale_stream() {
        let mut channels = AudioChannels::new();
        channels.play_audio(
            "res://Assets/Audio/SFX/A.wav",
            "chan",
            req(false, 1.0, Some(5.0)),
        );
        channels.play_audio(
            "res://Assets/Audio/SFX/B.wav",
            "chan",
            req(false, 1.0, Some(5.0)),
        );
        assert!(!channels.stop_sfx("chan", Some("res://Assets/Audio/SFX/A.wav")));
        let player = channels.get("chan").expect("channel survives");
        assert_eq!(player.stream(), Some("res://Assets/Audio/SFX/B.wav"));
        assert!(player.is_playing());
        assert!(channels.stop_sfx("chan", Some("res://Assets/Audio/SFX/B.wav")));
        assert!(!channels.has("chan"));
    }

    /// A deferred pitch change on a non-looping channel
    /// never applies: the finish removes the channel and
    /// erases the pending change with it.
    #[test]
    fn deferred_pitch_dies_with_a_non_looping_channel() {
        let mut channels = AudioChannels::new();
        channels.play_sfx("Error", "", req(false, 1.0, Some(1.0)));
        assert!(channels.change_pitch("Error", 2.0, false));
        let events = channels.step(2.0);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, AudioEvent::Looped { .. }))
        );
        assert!(!channels.has("Error"));
        // The pending change is gone with the channel: a new
        // channel of the same name starts at the given pitch.
        let player = channels.play_sfx("Error", "", req(true, 1.0, Some(1.0)));
        assert_eq!(player.pitch_scale(), 1.0);
    }

    #[test]
    fn change_pitch_on_an_absent_channel_is_a_no_op() {
        let mut channels = AudioChannels::new();
        assert!(!channels.change_pitch("Nope", 2.0, true));
        assert!(!channels.change_pitch("Nope", 2.0, false));
        assert!(channels.names().is_empty());
        assert!(channels.step(1.0).is_empty());
    }

    #[test]
    fn immediate_pitch_change_applies_at_once() {
        let mut channels = AudioChannels::new();
        channels.play_sfx("BouncyBubble", "", req(false, 1.2, Some(4.0)));
        assert!(channels.change_pitch("BouncyBubble", 0.9, true));
        let player = channels.get("BouncyBubble").expect("channel");
        assert_eq!(player.pitch_scale(), 0.9);
        // Pitch scales the playback rate.
        channels.step(1.0);
        let player = channels.get("BouncyBubble").expect("channel");
        assert!((player.position_s() - 0.9).abs() < 1e-9);
    }

    /// The shipped FadeOut, enacted end to end: the modifier
    /// snaps UP to 1.0 at the call (from a mid-fade-in 0.3),
    /// travels linearly, and at completion the player is
    /// still playing — silent at exactly -80 dB.
    #[test]
    fn fade_out_enacts_the_shipped_sequence() {
        let mut channels = AudioChannels::new();
        channels.play_music("MerryGoRound", 1.0, 0.0, Some(60.0), &|_| true);
        let music = channels.music_mut().expect("music channel");
        music.start_fade_in(10.0).expect("custom volume");
        music.advance(3.0);
        let _ = music.take_events();
        assert!((music.volume_modifier().expect("custom") - 0.3).abs() < 1e-9);
        music.start_fade_out(2.0).expect("custom volume");
        // The snap: full volume the moment FadeOut is called.
        assert_eq!(music.volume_modifier().expect("custom"), 1.0);
        assert_eq!(music.volume_db(), 0.0);
        // The first step reports the killed fade-in's
        // completion (finishing a tween reports it), while
        // the fade-out itself is only halfway.
        let events = channels.step(1.0);
        assert_eq!(
            events,
            vec![AudioEvent::FadeFinished {
                channel: MUSIC_CHANNEL.to_string(),
            }]
        );
        let music = channels.music().expect("music channel");
        assert_eq!(music.volume_modifier().expect("custom"), 0.5);
        assert_eq!(music.volume_db(), -40.0);
        let events = channels.step(1.0);
        assert!(events.contains(&AudioEvent::FadeFinished {
            channel: MUSIC_CHANNEL.to_string(),
        }));
        let music = channels.music().expect("music channel");
        assert_eq!(music.volume_modifier().expect("custom"), 0.0);
        assert_eq!(music.volume_db(), MIN_VOLUME_DB);
        assert!(music.is_playing());
    }

    /// The shipped FadeIn as the menus call it, chained on
    /// PlayMusic's return: silent at the call, full at the
    /// duration's end.
    #[test]
    fn fade_in_from_zero_on_the_play_music_return() {
        let mut channels = AudioChannels::new();
        let music = channels.play_music("BackstreetGame", 1.0, -30.0, Some(90.0), &|_| true);
        music.start_fade_in(1.3).expect("custom volume");
        assert_eq!(music.volume_modifier().expect("custom"), 0.0);
        assert_eq!(music.volume_db(), MIN_VOLUME_DB);
        let events = channels.step(1.3);
        assert!(events.contains(&AudioEvent::FadeFinished {
            channel: MUSIC_CHANNEL.to_string(),
        }));
        let music = channels.music().expect("music channel");
        assert_eq!(music.volume_modifier().expect("custom"), 1.0);
        assert_eq!(music.volume_db(), -30.0);
    }

    /// Starting a fade finishes the one in flight: its
    /// completion is reported, and the new fade starts from
    /// its own snapped start value on its own duration.
    #[test]
    fn a_new_fade_finishes_the_one_in_flight() {
        let mut player = StreamPlayer::new(VolumeModel::custom(0.0, 1.0));
        player.start_fade_in(10.0).expect("custom volume");
        player.advance(1.0);
        let _ = player.take_events();
        assert!((player.volume_modifier().expect("custom") - 0.1).abs() < 1e-9);
        player.start_fade_in(4.0).expect("custom volume");
        assert!(player.take_events().contains(&PlayerEvent::FadeFinished));
        assert_eq!(player.volume_modifier().expect("custom"), 0.0);
        player.advance(2.0);
        assert_eq!(player.volume_modifier().expect("custom"), 0.5);
    }

    /// A fade is a Custom-volume act: on a direct-volume
    /// player it is refused by name and nothing changes.
    #[test]
    fn a_fade_on_a_direct_player_is_refused() {
        let mut player = StreamPlayer::new(VolumeModel::Direct { volume_db: -6.0 });
        assert_eq!(player.start_fade_out(1.0), Err(AudioError::NotCustomVolume));
        assert_eq!(player.set_base_db(0.0), Err(AudioError::NotCustomVolume));
        assert_eq!(player.volume_db(), -6.0);
        assert!(!player.fade_in_flight());
        assert!(player.take_events().is_empty());
    }

    #[test]
    fn full_volume_update_routes_music_and_sfx_separately() {
        let mut channels = AudioChannels::new();
        channels.play_music("RallyRacer", 1.0, 0.0, None, &|_| true);
        channels.play_sfx("Click", "", req(false, 1.0, None));
        channels.full_volume_update(-30.0, 5.0);
        assert_eq!(channels.music().expect("music").volume_db(), -30.0);
        assert_eq!(channels.get("Click").expect("sfx").volume_db(), 5.0);
    }

    /// Seek follows the oracle: it moves a playing player's
    /// playhead (the title seeks the music player to 14.5 s
    /// in the store) and is ignored on a stopped player.
    #[test]
    fn seek_moves_only_a_playing_player() {
        let mut player = StreamPlayer::new(VolumeModel::custom(0.0, 1.0));
        player.set_stream(
            Some("res://Assets/Audio/MUSIC/RallyRacer.ogg".to_string()),
            Some(100.0),
        );
        player.seek(14.5);
        assert_eq!(player.position_s(), 0.0);
        player.play(0.0);
        player.seek(14.5);
        assert_eq!(player.position_s(), 14.5);
        player.seek(250.0);
        assert_eq!(player.position_s(), 100.0);
    }

    fn node(name: &str, type_name: Option<&str>, props: Vec<(&str, Value)>) -> NodeDef {
        NodeDef {
            name: name.to_string(),
            type_name: type_name.map(str::to_string),
            parent: Some(".".to_string()),
            instance: None,
            groups: Vec::new(),
            props: props.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            line: 1,
        }
    }

    /// Scene adoption: the corpus's scene players declare
    /// the Custom script and nothing else — adoption yields
    /// the class defaults, stopped, streamless. Declared
    /// properties on a plain player are honoured, and a
    /// non-audio node is refused.
    #[test]
    fn scene_adoption_reads_the_declared_state() {
        let def = SceneDef {
            uid: None,
            ext_resources: vec![
                ExtResourceDef {
                    id: "3_r7lal".to_string(),
                    type_name: "Script".to_string(),
                    path: Some(
                        "res://addons/tightlycommon/CustomEntities/CustomAudioStreamPlayer.gd"
                            .to_string(),
                    ),
                    uid: None,
                },
                ExtResourceDef {
                    id: "9_theme".to_string(),
                    type_name: "AudioStreamWAV".to_string(),
                    path: Some("res://Assets/Audio/SFX/Theme.wav".to_string()),
                    uid: None,
                },
            ],
            sub_resources: Vec::new(),
            nodes: Vec::new(),
            connections: Vec::new(),
        };
        let lead = node(
            "Lead",
            Some("AudioStreamPlayer2D"),
            vec![("script", Value::ExtResource("3_r7lal".to_string()))],
        );
        let player = StreamPlayer::from_node_def(&def, &lead).expect("audio node");
        assert!(player.volume().is_custom());
        assert_eq!(player.volume_db(), 0.0);
        assert_eq!(player.stream(), None);
        assert!(!player.is_playing());
        assert!(!player.autoplay());

        let plain = node(
            "Theme",
            Some("AudioStreamPlayer"),
            vec![
                ("stream", Value::ExtResource("9_theme".to_string())),
                ("autoplay", Value::Bool(true)),
                ("volume_db", Value::Float(-12.0)),
                ("pitch_scale", Value::Float(0.5)),
            ],
        );
        let player = StreamPlayer::from_node_def(&def, &plain).expect("audio node");
        assert_eq!(player.stream(), Some("res://Assets/Audio/SFX/Theme.wav"));
        assert!(player.is_playing());
        assert_eq!(player.volume_db(), -12.0);
        assert_eq!(player.pitch_scale(), 0.5);

        let button = node("Ok", Some("Button"), Vec::new());
        assert!(StreamPlayer::from_node_def(&def, &button).is_none());
    }
}
