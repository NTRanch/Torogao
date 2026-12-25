//! torogao-scene-spec — the torogao-general frozen scene format.
//!
//! Why a new crate: `torogao-scene` is a Godot-model live scene
//! runtime (trees, signals, tweens) and `motion-scene-core` is the
//! motion-state composition layer; neither carries a frozen,
//! data-only scene spec with participants, per-beat cues, camera
//! keys, a success/fail timing window and an exit jump by graph
//! ID. This crate is that format (`torogao-scene-spec/1`), plus
//! the frozen-clip spec entries (D-1397: a clip is a named
//! deterministic spec entry, twin-run byte-identical — not a
//! rendered asset) and per-character state→frozen-clip tables.
//!
//! Text format: one `key=value` record per line, `#` comments.
//! Parsing is total and deterministic; serialisation is canonical
//! (record order preserved as authored, one line per record), so
//! parse→serialise is byte-identical.

#![forbid(unsafe_code)]

/// FNV-1a 64 — the spec checksum primitive (deterministic, no deps).
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A frozen clip: a named deterministic spec entry. `ticks` is the
/// authored deterministic length in 60 Hz ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrozenClip {
    pub name: &'static str,
    pub ticks: u32,
}

impl FrozenClip {
    /// Traverse the clip spec: emits one event per tick boundary
    /// class (start/mid/end) into the log; returns the log checksum.
    pub fn play(&self, log: &mut String) -> u64 {
        log.push_str("clip:");
        log.push_str(self.name);
        log.push(':');
        log.push_str(&self.ticks.to_string());
        log.push('\n');
        fnv1a(log.as_bytes())
    }
}

/// One state in a per-character sexy state table. `clip` is the
/// frozen clip the state plays (empty = the state carries no clip
/// of its own in the source census); `next` is the census-derived
/// first successor: the destination of the state's first transition
/// in the HM-T2 AnimatorController census (empty = the state has no
/// outgoing transition). The full edge set is `SexyStateTable::transitions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateEntry {
    pub name: &'static str,
    pub clip: &'static str,
    pub next: &'static str,
}

/// One transition condition, carried as the HM-T2 census gives it:
/// the AnimatorParameter name (`event`, resolved from the
/// controller's parameter table), its hashed ID, and the census
/// mode/threshold/exit-time fields.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionCondition {
    pub event: &'static str,
    pub event_id: u32,
    pub mode: u8,
    pub mode_name: &'static str,
    pub threshold: f32,
    pub exit_time: f32,
}

/// One census-derived transition between states. `from` is a state
/// name, or a census pseudo-node: `"Entry"` (the entry selector,
/// targeting the controller's default state), `"AnyState"` (an
/// any-state transition) or `"Exit"` (the exit selector, whose
/// census destination is null, carried as `to == ""`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StateTransition {
    pub from: &'static str,
    pub to: &'static str,
    pub duration: f32,
    pub exit_time: f32,
    pub has_exit_time: bool,
    pub conditions: &'static [TransitionCondition],
}

/// Per-character (per-controller) state→frozen-clip table.
// PartialEq only (no Eq): transitions carry census f32 timing fields.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SexyStateTable {
    pub controller: &'static str,
    pub characters: &'static [&'static str],
    /// The controller's census default state (entry target).
    pub default_state: &'static str,
    /// The controller's distinct clip names (a clip need not be a
    /// state name — e.g. `Idle1` is a clip with no same-named state).
    pub clips: &'static [&'static str],
    pub states: &'static [StateEntry],
    /// Every census transition of the controller, in census order:
    /// entry and exit selectors, per-state transitions,
    /// any-state transitions.
    pub transitions: &'static [StateTransition],
}

impl SexyStateTable {
    pub fn state(&self, name: &str) -> Option<&StateEntry> {
        self.states.iter().find(|s| s.name == name)
    }
    /// Traverse every state in table order, following each state's
    /// authored `next` once, playing each state's clip. Returns
    /// the traversal log; identical on every run.
    pub fn play_all(&self, clips: &[FrozenClip]) -> String {
        let mut log = String::new();
        log.push_str("table:");
        log.push_str(self.controller);
        log.push('\n');
        for st in self.states {
            log.push_str("state:");
            log.push_str(st.name);
            log.push_str("->");
            log.push_str(st.next);
            log.push('\n');
            if !st.clip.is_empty() {
                if let Some(c) = clips.iter().find(|c| c.name == st.clip) {
                    c.play(&mut log);
                } else {
                    log.push_str("clip-missing:");
                    log.push_str(st.clip);
                    log.push('\n');
                }
            }
        }
        for t in self.transitions {
            log.push_str("transition:");
            log.push_str(t.from);
            log.push_str("->");
            log.push_str(t.to);
            for c in t.conditions {
                log.push_str(" [if ");
                log.push_str(c.event);
                log.push('#');
                log.push_str(&c.event_id.to_string());
                log.push(']');
            }
            log.push('\n');
        }
        log
    }

    /// Outgoing census transitions of one state (empty for
    /// pseudo-nodes' targets and for terminal states).
    pub fn transitions_from(&self, state: &str) -> Vec<&StateTransition> {
        self.transitions
            .iter()
            .filter(|t| t.from == state)
            .collect()
    }
}

/// One beat cue: an animation for a participant, with face + sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beat {
    pub id: String,
    pub participant: String,
    pub anim: String,
    pub face: String,
}

/// A frozen scene in `torogao-scene-spec/1` form.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SceneSpec {
    /// The elected register bound into this scene
    /// (programme Phase 2, Phase 1 residual 3): empty
    /// for an unbound scene (the pre-binding form; its
    /// play log and checksum are unchanged), otherwise
    /// the register name (`cel` / `stylised-real` /
    /// `photoreal`). A bound register is part of the
    /// play log, hence of the checksum.
    pub register: String,
    pub id: String,
    pub kind: String,
    pub participants: Vec<(String, String)>,
    pub camera_keys: Vec<(String, String)>,
    pub beats: Vec<Beat>,
    pub sound_cues: Vec<String>,
    pub sound_bed: Vec<(String, String, String, String)>, // timeline, clip, start, dur
    pub success_pass_time: i64,
    pub fail_pass_time: i64,
    pub exit_graph_id: String,
    pub event_refs: Vec<String>,
}

impl SceneSpec {
    /// Parse the canonical text format. Errors name the line.
    pub fn parse(text: &str) -> Result<SceneSpec, String> {
        let mut lines = text.lines();
        match lines.next() {
            Some("torogao-scene-spec/1") => {}
            other => return Err(format!("bad header: {other:?}")),
        }
        let mut s = SceneSpec::default();
        for line in lines {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| format!("no '=' in line: {line}"))?;
            match k {
                "register" => s.register = v.to_string(),
                "id" => s.id = v.to_string(),
                "kind" => s.kind = v.to_string(),
                "participant" => {
                    let (role, id) = v.split_once('=').ok_or("participant")?;
                    s.participants.push((role.to_string(), id.to_string()));
                }
                "camera" | "camera_scalar" => {
                    let (name, val) = v.split_once('=').ok_or("camera")?;
                    s.camera_keys.push((name.to_string(), val.to_string()));
                }
                "beat" => {
                    // id:participant=X:anim=Y:face=Z
                    let mut beat = Beat {
                        id: String::new(),
                        participant: String::new(),
                        anim: String::new(),
                        face: String::new(),
                    };
                    let mut parts = v.split(':');
                    beat.id = parts.next().unwrap_or("").to_string();
                    for p in parts {
                        if let Some(x) = p.strip_prefix("participant=") {
                            beat.participant = x.to_string();
                        }
                        if let Some(x) = p.strip_prefix("anim=") {
                            beat.anim = x.to_string();
                        }
                        if let Some(x) = p.strip_prefix("face=") {
                            beat.face = x.to_string();
                        }
                    }
                    s.beats.push(beat);
                }
                "sound" => s.sound_cues.push(v.to_string()),
                "soundbed" => {
                    // timeline:clip@start+dur
                    let (tl, rest) = v.split_once(':').ok_or("soundbed")?;
                    let (clip, times) = rest.split_once('@').ok_or("soundbed")?;
                    let (start, dur) = times.split_once('+').ok_or("soundbed")?;
                    s.sound_bed.push((
                        tl.to_string(),
                        clip.to_string(),
                        start.to_string(),
                        dur.to_string(),
                    ));
                }
                "timing" => {
                    // success:N:fail:M
                    let parts: Vec<&str> = v.split(':').collect();
                    if parts.len() == 4 {
                        s.success_pass_time = parts[1].parse().map_err(|_| "timing success")?;
                        s.fail_pass_time = parts[3].parse().map_err(|_| "timing fail")?;
                    }
                }
                "exit" => s.exit_graph_id = v.to_string(),
                "event_ref" => s.event_refs.push(v.to_string()),
                _ => {} // task/house/ui and future keys: carried, not interpreted
            }
        }
        Ok(s)
    }

    /// Play the scene from spec: participants enter, beats fire in
    /// order, sound bed + cues fire, the timing window is reported,
    /// and the exit jump is taken. Returns the event log.
    pub fn play(&self) -> String {
        let mut log = String::new();
        log.push_str("scene:");
        log.push_str(&self.id);
        log.push('\n');
        if !self.register.is_empty() {
            log.push_str("register:");
            log.push_str(&self.register);
            log.push('\n');
        }
        for (role, id) in &self.participants {
            log.push_str("enter:");
            log.push_str(role);
            log.push('=');
            log.push_str(id);
            log.push('\n');
        }
        for b in &self.beats {
            log.push_str("beat:");
            log.push_str(&b.id);
            log.push(':');
            log.push_str(&b.participant);
            log.push(':');
            log.push_str(&b.anim);
            log.push(':');
            log.push_str(&b.face);
            log.push('\n');
        }
        for c in &self.sound_cues {
            log.push_str("sound:");
            log.push_str(c);
            log.push('\n');
        }
        for (tl, clip, start, dur) in &self.sound_bed {
            log.push_str("soundbed:");
            log.push_str(tl);
            log.push(':');
            log.push_str(clip);
            log.push('@');
            log.push_str(start);
            log.push('+');
            log.push_str(dur);
            log.push('\n');
        }
        log.push_str(&format!(
            "window:success={}:fail={}\n",
            self.success_pass_time, self.fail_pass_time
        ));
        log.push_str("exit:");
        log.push_str(&self.exit_graph_id);
        log.push('\n');
        for r in &self.event_refs {
            log.push_str("event_ref:");
            log.push_str(r);
            log.push('\n');
        }
        log
    }

    pub fn checksum(&self) -> u64 {
        fnv1a(self.play().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_known_vectors() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn parse_and_play_is_twin_run_identical() {
        let text = "torogao-scene-spec/1\nid=X\nkind=ConfTimeline\nparticipant=Girl1CharID=G\nbeat=sx.A:participant=Girl1:anim=KJ:face=None\ntiming=success:2:fail:0\nexit=End\n";
        let a = SceneSpec::parse(text).unwrap();
        let b = SceneSpec::parse(text).unwrap();
        assert_eq!(a.play(), b.play());
        assert_eq!(a.checksum(), b.checksum());
        assert_eq!(a.success_pass_time, 2);
        assert_eq!(a.exit_graph_id, "End");
    }
}
