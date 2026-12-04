//! The gauge session: one panel, the facestate it holds,
//! and the command stack every mutation flows through.
//!
//! State per channel, in panel order:
//!
//! - **target** — the IN value: what the key was last set
//!   to (clamped to the channel's range at set time).
//! - **current** — the OUT value: what the facestate
//!   actually carries. On each [`GaugeSession::tick`] it
//!   approaches the target by the key's smoothing factor;
//!   at smoothing 0 the tick is a snap. The evaluated
//!   facestate is the current values, in the face solve's
//!   output shape.
//! - **smoothing** — the per-tick approach complement, in
//!   `[0, 1)`: current += (target - current) * (1 - s).
//!
//! Mutations exist only as [`Command`]s (the editor
//! command-stack standard): each carries its before- and
//! after-values as plain data, executes deterministically,
//! and undoes exactly. A fresh command executed after
//! undos truncates the redo tail. Ticks are time, not
//! edits: they never appear on the stack, and a restored
//! stack's currents start settled at its targets.

use serde::{Deserialize, Serialize};

use crate::error::{GaugeError, GaugeResult};
use crate::panel::{PATTERN_CHANNELS, PATTERN_SUM_TOLERANCE, Panel, validate_smoothing};
use crate::preset::Preset;

/// Settle bound: the most ticks [`GaugeSession::settle`]
/// will run before refusing. Bounded work, named bound.
pub const SETTLE_TICKS_MAX: u32 = 1_000_000;

/// Distance at which a tick snaps current to target
/// exactly, so settled states are bit-stable.
pub const SNAP_EPSILON: f32 = 1e-6;

/// One edit, as data. The variants are the gauge's whole
/// command vocabulary; a mutation that cannot be expressed
/// here is a defect in the vocabulary, never a reason to
/// bypass the stack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum Command {
    /// Set one key's target value.
    SetKey {
        /// The channel name.
        key: String,
        /// Target before the edit.
        before: f32,
        /// Target after the edit (clamped at set time).
        after: f32,
    },
    /// Set one key's smoothing.
    SetSmoothing {
        /// The channel name.
        key: String,
        /// Smoothing before the edit.
        before: f32,
        /// Smoothing after the edit.
        after: f32,
    },
    /// Apply a preset: one composite command covering
    /// exactly the keys the preset names — one stack entry,
    /// one undo step.
    ApplyPreset {
        /// The preset's name.
        preset: String,
        /// `(key, target before)` for the named keys, in
        /// panel order.
        before: Vec<(String, f32)>,
        /// `(key, target after)` for the named keys, in
        /// panel order.
        after: Vec<(String, f32)>,
    },
    /// Return every key's target to its neutral.
    ResetAll {
        /// `(key, target before)` for every key whose
        /// target was not already neutral, in panel order.
        before: Vec<(String, f32)>,
    },
}

impl Command {
    /// The command's stable name (stack viewer, session
    /// logs, briefs).
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Command::SetKey { .. } => "set-key",
            Command::SetSmoothing { .. } => "set-smoothing",
            Command::ApplyPreset { .. } => "apply-preset",
            Command::ResetAll { .. } => "reset-all",
        }
    }
}

/// One row of the stack view: where the undo cursor sits
/// relative to this entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StackEntry {
    /// Position on the stack, from 0.
    pub index: usize,
    /// The command's stable name.
    pub name: &'static str,
    /// True when the command is at or below the cursor
    /// (currently in effect).
    pub applied: bool,
}

/// A gauge session over one panel.
#[derive(Debug, Clone)]
pub struct GaugeSession {
    panel: Panel,
    target: Vec<f32>,
    current: Vec<f32>,
    smoothing: Vec<f32>,
    stack: Vec<Command>,
    cursor: usize,
}

impl GaugeSession {
    /// A fresh session: every key at its neutral, current
    /// settled, smoothing at the panel's defaults, empty
    /// stack.
    #[must_use]
    pub fn new(panel: Panel) -> GaugeSession {
        let target: Vec<f32> = panel.channels.iter().map(|c| c.neutral).collect();
        let current = target.clone();
        let smoothing: Vec<f32> = panel.channels.iter().map(|c| c.default_smoothing).collect();
        GaugeSession {
            panel,
            target,
            current,
            smoothing,
            stack: Vec::new(),
            cursor: 0,
        }
    }

    /// The session's panel.
    #[must_use]
    pub fn panel(&self) -> &Panel {
        &self.panel
    }

    fn index(&self, key: &str) -> GaugeResult<usize> {
        self.panel
            .channels
            .iter()
            .position(|c| c.name == key)
            .ok_or_else(|| {
                GaugeError::new(
                    "GAUGE-UNKNOWN-KEY",
                    format!("key {key:?} is not in the panel"),
                )
            })
    }

    /// One key's target (IN) value.
    ///
    /// # Errors
    /// `GAUGE-UNKNOWN-KEY` when the panel does not carry
    /// the key.
    pub fn target(&self, key: &str) -> GaugeResult<f32> {
        Ok(self.target[self.index(key)?])
    }

    /// One key's current (OUT) value.
    ///
    /// # Errors
    /// `GAUGE-UNKNOWN-KEY` when the panel does not carry
    /// the key.
    pub fn current(&self, key: &str) -> GaugeResult<f32> {
        Ok(self.current[self.index(key)?])
    }

    /// One key's smoothing.
    ///
    /// # Errors
    /// `GAUGE-UNKNOWN-KEY` when the panel does not carry
    /// the key.
    pub fn smoothing_of(&self, key: &str) -> GaugeResult<f32> {
        Ok(self.smoothing[self.index(key)?])
    }

    /// The evaluated facestate: `(channel, current value)`
    /// pairs in panel order — the face solve's output
    /// shape.
    #[must_use]
    pub fn facestate(&self) -> Vec<(String, f32)> {
        self.panel
            .channels
            .iter()
            .zip(&self.current)
            .map(|(c, v)| (c.name.clone(), *v))
            .collect()
    }

    /// The target facestate: `(channel, target value)`
    /// pairs in panel order.
    #[must_use]
    pub fn target_state(&self) -> Vec<(String, f32)> {
        self.panel
            .channels
            .iter()
            .zip(&self.target)
            .map(|(c, v)| (c.name.clone(), *v))
            .collect()
    }

    /// Canonical bytes of the current facestate (panel
    /// order, JSON). Identical states serialize
    /// byte-identically; this is the parity gate's compare
    /// surface.
    ///
    /// # Errors
    /// Infallible in practice; serde's error is mapped for
    /// signature uniformity.
    pub fn facestate_bytes(&self) -> GaugeResult<Vec<u8>> {
        #[derive(Serialize)]
        struct FacestateDoc {
            values: Vec<(String, f32)>,
        }
        serde_json::to_vec(&FacestateDoc {
            values: self.facestate(),
        })
        .map_err(|e| GaugeError::new("GAUGE-STACK-FORMAT", format!("facestate write: {e}")))
    }

    // -- commands -------------------------------------------------

    /// Push an executed command, truncating the redo tail.
    fn push(&mut self, command: Command) {
        self.stack.truncate(self.cursor);
        self.stack.push(command);
        self.cursor += 1;
    }

    /// Apply a `(key, value)` target map without recording
    /// (the stack machinery's inner step).
    fn apply_targets(&mut self, values: &[(String, f32)]) {
        for (key, value) in values {
            if let Ok(i) = self.index(key) {
                self.target[i] = *value;
            }
        }
    }

    /// Check the iris pattern-sum rule against a prospective
    /// target map (named keys take the map's values, the
    /// rest keep their current targets).
    fn check_pattern_sum(&self, prospective: &[(String, f32)]) -> GaugeResult<()> {
        let mut sum = 0.0f32;
        for id in PATTERN_CHANNELS {
            let value = prospective
                .iter()
                .find(|(k, _)| k == id)
                .map_or_else(|| self.target(id).unwrap_or(0.0), |(_, v)| *v);
            sum += value;
        }
        if sum > 1.0 + PATTERN_SUM_TOLERANCE {
            return Err(GaugeError::new(
                "GAUGE-PATTERN-SUM",
                format!(
                    "iris pattern weights would sum to {sum}, over 1 + {PATTERN_SUM_TOLERANCE}"
                ),
            ));
        }
        Ok(())
    }

    /// Set one key's target value (the `set-key` command).
    /// The value clamps to the channel's range — the live
    /// gesture's behaviour, per the face contract's
    /// composition clamp. Returns the executed command.
    ///
    /// # Errors
    /// `GAUGE-UNKNOWN-KEY` for a key outside the panel,
    /// `GAUGE-NON-FINITE` for a NaN or infinite value,
    /// `GAUGE-PATTERN-SUM` when the set would push the iris
    /// pattern weights over their bound.
    pub fn set_key(&mut self, key: &str, value: f32) -> GaugeResult<Command> {
        let i = self.index(key)?;
        if !value.is_finite() {
            return Err(GaugeError::new(
                "GAUGE-NON-FINITE",
                format!("value for {key:?} is {value}, not finite"),
            ));
        }
        let ch = &self.panel.channels[i];
        let after = value.clamp(ch.min, ch.max);
        if PATTERN_CHANNELS.contains(&key) {
            self.check_pattern_sum(&[(key.to_string(), after)])?;
        }
        let command = Command::SetKey {
            key: key.to_string(),
            before: self.target[i],
            after,
        };
        self.target[i] = after;
        self.push(command.clone());
        Ok(command)
    }

    /// Set one key's smoothing (the `set-smoothing`
    /// command). Returns the executed command.
    ///
    /// # Errors
    /// `GAUGE-UNKNOWN-KEY` for a key outside the panel,
    /// `GAUGE-SMOOTHING-RANGE` for a value outside
    /// `[0, 1)`.
    pub fn set_smoothing(&mut self, key: &str, value: f32) -> GaugeResult<Command> {
        let i = self.index(key)?;
        validate_smoothing(key, value)?;
        let command = Command::SetSmoothing {
            key: key.to_string(),
            before: self.smoothing[i],
            after: value,
        };
        self.smoothing[i] = value;
        self.push(command.clone());
        Ok(command)
    }

    /// Apply a preset as one composite command covering
    /// exactly the keys it names. Returns the executed
    /// command.
    ///
    /// # Errors
    /// The preset's own validation failures (unknown key,
    /// out-of-range value, character mismatch), and
    /// `GAUGE-PATTERN-SUM` when the resulting targets would
    /// break the pattern bound.
    pub fn apply_preset(&mut self, preset: &Preset) -> GaugeResult<Command> {
        preset.validate(&self.panel)?;
        // Panel order, regardless of document order.
        let mut after: Vec<(String, f32)> = Vec::new();
        for ch in &self.panel.channels {
            if let Some((_, v)) = preset.values.iter().find(|(k, _)| k == &ch.name) {
                after.push((ch.name.clone(), *v));
            }
        }
        self.check_pattern_sum(&after)?;
        let before: Vec<(String, f32)> = after
            .iter()
            .map(|(k, _)| (k.clone(), self.target(k).unwrap_or(0.0)))
            .collect();
        let command = Command::ApplyPreset {
            preset: preset.name.clone(),
            before,
            after: after.clone(),
        };
        self.apply_targets(&after);
        self.push(command.clone());
        Ok(command)
    }

    /// Return every target to its neutral (the `reset-all`
    /// command). Keys already at neutral are not recorded
    /// in the payload.
    ///
    /// # Errors
    /// Infallible today; the result keeps the command
    /// surface uniform.
    pub fn reset_all(&mut self) -> GaugeResult<Command> {
        let before: Vec<(String, f32)> = self
            .panel
            .channels
            .iter()
            .zip(&self.target)
            .filter(|(c, t)| **t != c.neutral)
            .map(|(c, t)| (c.name.clone(), *t))
            .collect();
        let command = Command::ResetAll { before };
        for (i, ch) in self.panel.channels.iter().enumerate() {
            self.target[i] = ch.neutral;
        }
        self.push(command.clone());
        Ok(command)
    }

    /// Capture the current targets as a preset: every key
    /// whose target differs from its neutral, in panel
    /// order. (An untouched session captures an empty —
    /// neutral — preset.)
    #[must_use]
    pub fn capture_preset(&self, name: &str) -> Preset {
        let values: Vec<(String, f32)> = self
            .panel
            .channels
            .iter()
            .zip(&self.target)
            .filter(|(c, t)| **t != c.neutral)
            .map(|(c, t)| (c.name.clone(), *t))
            .collect();
        Preset {
            name: name.to_string(),
            character: self.panel.character.clone(),
            values,
        }
    }

    // -- undo / redo ----------------------------------------------

    /// True when there is a command to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    /// True when there is a command to redo.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.cursor < self.stack.len()
    }

    /// Undo the command at the cursor, restoring its
    /// before-values exactly. Returns the undone command.
    #[must_use]
    pub fn undo(&mut self) -> Option<&Command> {
        if !self.can_undo() {
            return None;
        }
        self.cursor -= 1;
        let command = &self.stack[self.cursor];
        match command {
            Command::SetKey { key, before, .. } => {
                if let Ok(i) = self.index(key) {
                    self.target[i] = *before;
                }
            }
            Command::SetSmoothing { key, before, .. } => {
                if let Ok(i) = self.index(key) {
                    self.smoothing[i] = *before;
                }
            }
            Command::ApplyPreset { before, .. } | Command::ResetAll { before } => {
                let before = before.clone();
                self.apply_targets(&before);
            }
        }
        // ResetAll needs no extra step: its before-map
        // records exactly the keys it moved (keys already at
        // neutral were untouched), so restoring the map is
        // the whole undo.
        Some(&self.stack[self.cursor])
    }

    /// Redo the command at the cursor, re-applying its
    /// after-values exactly. Returns the redone command.
    #[must_use]
    pub fn redo(&mut self) -> Option<&Command> {
        if !self.can_redo() {
            return None;
        }
        let command = &self.stack[self.cursor];
        match command {
            Command::SetKey { key, after, .. } => {
                if let Ok(i) = self.index(key) {
                    self.target[i] = *after;
                }
            }
            Command::SetSmoothing { key, after, .. } => {
                if let Ok(i) = self.index(key) {
                    self.smoothing[i] = *after;
                }
            }
            Command::ApplyPreset { after, .. } => {
                let after = after.clone();
                self.apply_targets(&after);
            }
            Command::ResetAll { .. } => {
                for (i, ch) in self.panel.channels.iter().enumerate() {
                    self.target[i] = ch.neutral;
                }
            }
        }
        self.cursor += 1;
        Some(&self.stack[self.cursor - 1])
    }

    /// The stack itself: the executed commands, in order
    /// (the stack viewer's data — the standard makes the
    /// stack an inspectable artefact, and this is the
    /// inspection surface).
    #[must_use]
    pub fn stack(&self) -> &[Command] {
        &self.stack
    }

    /// The undo cursor's position: the number of commands
    /// currently in effect.
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The stack as an artefact: every entry, in order,
    /// with the cursor's position marked per entry.
    #[must_use]
    pub fn stack_view(&self) -> Vec<StackEntry> {
        self.stack
            .iter()
            .enumerate()
            .map(|(index, command)| StackEntry {
                index,
                name: command.name(),
                applied: index < self.cursor,
            })
            .collect()
    }

    // -- stack serialization (history as an artefact) -------------

    /// Serialize the stack and cursor as JSON. The stack is
    /// data, so a session's edit history can be written out
    /// and read back.
    ///
    /// # Errors
    /// Infallible in practice; serde's error is mapped for
    /// signature uniformity.
    pub fn stack_bytes(&self) -> GaugeResult<Vec<u8>> {
        #[derive(Serialize)]
        struct StackDoc<'a> {
            cursor: usize,
            commands: &'a [Command],
        }
        serde_json::to_vec(&StackDoc {
            cursor: self.cursor,
            commands: &self.stack,
        })
        .map_err(|e| GaugeError::new("GAUGE-STACK-FORMAT", format!("stack write: {e}")))
    }

    /// Restore a session from stack bytes: the commands
    /// replay through the same apply path, each command's
    /// recorded before-values checked against the running
    /// state (a stack that does not describe this panel's
    /// history refuses). Commands past the cursor restore
    /// as the redo tail, unapplied. Currents start settled
    /// at the restored targets.
    ///
    /// # Errors
    /// `GAUGE-STACK-FORMAT` on malformed bytes or a
    /// before-value mismatch; the command path's own errors
    /// for unknown keys or out-of-range payloads.
    pub fn from_stack_bytes(panel: Panel, bytes: &[u8]) -> GaugeResult<GaugeSession> {
        #[derive(Deserialize)]
        struct StackDoc {
            cursor: usize,
            commands: Vec<Command>,
        }
        let doc: StackDoc = serde_json::from_slice(bytes)
            .map_err(|e| GaugeError::new("GAUGE-STACK-FORMAT", format!("stack JSON: {e}")))?;
        if doc.cursor > doc.commands.len() {
            return Err(GaugeError::new(
                "GAUGE-STACK-FORMAT",
                format!(
                    "stack cursor {} is past its {} commands",
                    doc.cursor,
                    doc.commands.len()
                ),
            ));
        }
        let mut session = GaugeSession::new(panel);
        for command in &doc.commands[..doc.cursor] {
            session.replay(command)?;
        }
        session.stack = doc.commands;
        session.cursor = doc.cursor;
        session.current.clone_from(&session.target);
        Ok(session)
    }

    /// Replay one stored command in the forward direction,
    /// verifying its before-values against the live state
    /// first. The scripted-edit path: automation issues the
    /// same commands a hand does, through here or through
    /// the constructing methods — one way for edits to
    /// exist.
    fn replay(&mut self, command: &Command) -> GaugeResult<()> {
        match command {
            Command::SetKey { key, before, after } => {
                let i = self.index(key)?;
                if self.target[i] != *before {
                    return Err(GaugeError::new(
                        "GAUGE-STACK-FORMAT",
                        format!(
                            "set-key {key:?} before {before} does not match state {}",
                            self.target[i]
                        ),
                    ));
                }
                let ch = &self.panel.channels[i];
                if !after.is_finite() || *after < ch.min || *after > ch.max {
                    return Err(GaugeError::new(
                        "GAUGE-VALUE-RANGE",
                        format!(
                            "set-key {key:?} after {after} is outside {}..={}",
                            ch.min, ch.max
                        ),
                    ));
                }
                self.target[i] = *after;
            }
            Command::SetSmoothing { key, before, after } => {
                let i = self.index(key)?;
                if self.smoothing[i] != *before {
                    return Err(GaugeError::new(
                        "GAUGE-STACK-FORMAT",
                        format!(
                            "set-smoothing {key:?} before {before} does not match state {}",
                            self.smoothing[i]
                        ),
                    ));
                }
                validate_smoothing(key, *after)?;
                self.smoothing[i] = *after;
            }
            Command::ApplyPreset { before, after, .. } => {
                for ((bk, bv), (ak, av)) in before.iter().zip(after.iter()) {
                    if bk != ak {
                        return Err(GaugeError::new(
                            "GAUGE-STACK-FORMAT",
                            format!("apply-preset before/after key mismatch: {bk:?} vs {ak:?}"),
                        ));
                    }
                    let i = self.index(bk)?;
                    if self.target[i] != *bv {
                        return Err(GaugeError::new(
                            "GAUGE-STACK-FORMAT",
                            format!(
                                "apply-preset {bk:?} before {bv} does not match state {}",
                                self.target[i]
                            ),
                        ));
                    }
                    let ch = &self.panel.channels[i];
                    if !av.is_finite() || *av < ch.min || *av > ch.max {
                        return Err(GaugeError::new(
                            "GAUGE-VALUE-RANGE",
                            format!(
                                "apply-preset {bk:?} after {av} is outside {}..={}",
                                ch.min, ch.max
                            ),
                        ));
                    }
                }
                self.apply_targets(after);
            }
            Command::ResetAll { before } => {
                for (key, value) in before {
                    let i = self.index(key)?;
                    if self.target[i] != *value {
                        return Err(GaugeError::new(
                            "GAUGE-STACK-FORMAT",
                            format!(
                                "reset-all {key:?} before {value} does not match state {}",
                                self.target[i]
                            ),
                        ));
                    }
                }
                for (i, ch) in self.panel.channels.iter().enumerate() {
                    self.target[i] = ch.neutral;
                }
            }
        }
        self.stack.push(command.clone());
        self.cursor += 1;
        Ok(())
    }

    // -- time ------------------------------------------------------

    /// Advance every unsettled key one tick toward its
    /// target, by its smoothing factor. Returns true when
    /// any value moved.
    pub fn tick(&mut self) -> bool {
        let mut moved = false;
        for i in 0..self.current.len() {
            let target = self.target[i];
            let current = self.current[i];
            if current == target {
                continue;
            }
            let next = current + (target - current) * (1.0 - self.smoothing[i]);
            let next = if (target - next).abs() <= SNAP_EPSILON {
                target
            } else {
                next
            };
            if next != current {
                self.current[i] = next;
                moved = true;
            }
        }
        moved
    }

    /// True when every current equals its target.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.current == self.target
    }

    /// Tick until settled, bounded by [`SETTLE_TICKS_MAX`].
    /// Returns the ticks used.
    ///
    /// # Errors
    /// `GAUGE-SETTLE-BOUND` when the bound is reached
    /// unsettled (a smoothing within float reach of 1 can
    /// make convergence arbitrarily slow; the refusal names
    /// it instead of looping forever).
    pub fn settle(&mut self) -> GaugeResult<u32> {
        let mut ticks = 0u32;
        while !self.settled() {
            if ticks >= SETTLE_TICKS_MAX {
                return Err(GaugeError::new(
                    "GAUGE-SETTLE-BOUND",
                    format!("session did not settle within {SETTLE_TICKS_MAX} ticks"),
                ));
            }
            self.tick();
            ticks += 1;
        }
        Ok(ticks)
    }
}
