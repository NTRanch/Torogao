//! Voice-turn mechanism (VTuber grill item 5 SS C, torogao
//! leg): Silero-VAD segmentation over a stream of speech
//! probabilities, plus the reduced ConversationSession
//! turn-taking / barge-in machine. Pure mechanism: the
//! speech-probability source sits behind the caller (the
//! host wires its own Silero/Whisper leg; no ONNX model is
//! bundled here). Homed in torogao-vmc, the live VTuber
//! surface; torogao-voice is a command grammar, not live
//! audio, so it is not this mechanism's home.
//!
//! Dual-role contract: the watcher (fast, probability-only,
//! [`VadWatcher`]) and the transcriber (large model,
//! committed segments only) are separate roles — the turn
//! machine only ever finalises a user turn on a watcher
//! `VadSpeechEnded`, i.e. a segment the watcher closed.

/// Window: 512 samples @ 16 kHz (32 ms).
pub const WINDOW_SAMPLES: usize = 512;
/// Context carried per window, samples.
pub const CONTEXT_SAMPLES: usize = 64;
/// Sample rate the constants are stated at.
pub const SAMPLE_RATE: usize = 16_000;
/// Speech threshold.
pub const THRESHOLD: f32 = 0.5;
/// Negative (hysteresis) threshold: threshold - 0.15.
pub const NEG_THRESHOLD: f32 = 0.35;
/// Minimum speech, ms.
pub const MIN_SPEECH_MS: usize = 150;
/// Minimum silence, ms.
pub const MIN_SILENCE_MS: usize = 150;

const MIN_SPEECH_SAMPLES: usize = SAMPLE_RATE * MIN_SPEECH_MS / 1000; // 2400
const MIN_SILENCE_SAMPLES: usize = SAMPLE_RATE * MIN_SILENCE_MS / 1000; // 2400

/// One closed VAD segment, in windows and in samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VadSegment {
    pub start_window: usize,
    pub len_windows: usize,
    /// True when the stream ended inside speech.
    pub incomplete: bool,
}

impl VadSegment {
    pub fn start_sample(&self) -> usize {
        self.start_window * WINDOW_SAMPLES
    }
    pub fn len_samples(&self) -> usize {
        self.len_windows * WINDOW_SAMPLES
    }
}

/// SileroVadDetector semantics over probabilities, verbatim
/// from the source: hysteresis band (0.35, 0.5] changes
/// nothing (it does not clear a running silence), a silence
/// run longer than min silence closes the segment at the
/// current window, and end-of-stream inside speech emits a
/// trailing segment flagged incomplete if long enough.
/// Source quirk, kept: the length checked against min
/// speech at a silence close is measured to the *closing*
/// window, so it includes the silence tail — a short blip
/// closed by enough silence yields a segment, while the
/// same blip at end of stream drops. The no-barge-in
/// guarantee does not rest on this: it rests on
/// [`VadWatcher`] firing `SpeechStarted` only when a run
/// reaches min speech while still in speech.
/// Non-finite probabilities read as 0.
#[derive(Debug, Default)]
pub struct VadSegmenter {
    window: usize,
    speech_start: Option<usize>,
    silence_start: Option<usize>,
}

impl VadSegmenter {
    pub fn new() -> VadSegmenter {
        VadSegmenter::default()
    }
    pub fn in_speech(&self) -> bool {
        self.speech_start.is_some()
    }
    /// Windows of speech so far (0 when not in speech).
    /// A running silence does not add speech windows: the
    /// count freezes at the silence run's start.
    pub fn speech_windows(&self) -> usize {
        match (self.speech_start, self.silence_start) {
            (Some(start), Some(silence)) => silence - start,
            (Some(start), None) => self.window - start,
            (None, _) => 0,
        }
    }
    /// True once the current speech run reaches min speech.
    pub fn speech_reached_min(&self) -> bool {
        self.speech_windows() * WINDOW_SAMPLES >= MIN_SPEECH_SAMPLES
    }
    /// Feeds one window's probability; returns a closed
    /// segment when this window closes one.
    pub fn feed_window(&mut self, prob: f32) -> Option<VadSegment> {
        let prob = if prob.is_finite() { prob } else { 0.0 };
        let i = self.window;
        self.window += 1;
        let Some(start) = self.speech_start else {
            if prob > THRESHOLD {
                self.speech_start = Some(i);
            }
            return None;
        };
        if prob > THRESHOLD {
            self.silence_start = None;
            return None;
        }
        if prob > NEG_THRESHOLD {
            // Hysteresis band: still speech, nothing changes
            // (a running silence is NOT cleared, per source).
            return None;
        }
        let Some(silence_start) = self.silence_start else {
            self.silence_start = Some(i);
            return None;
        };
        if (i - silence_start) * WINDOW_SAMPLES > MIN_SILENCE_SAMPLES {
            let len = i - start;
            self.speech_start = None;
            self.silence_start = None;
            if len * WINDOW_SAMPLES >= MIN_SPEECH_SAMPLES {
                return Some(VadSegment {
                    start_window: start,
                    len_windows: len,
                    incomplete: false,
                });
            }
        }
        None
    }
    /// End of stream: the trailing incomplete segment, if any.
    pub fn finish(&mut self) -> Option<VadSegment> {
        let start = self.speech_start.take()?;
        self.silence_start = None;
        let len = self.window - start;
        if len * WINDOW_SAMPLES >= MIN_SPEECH_SAMPLES {
            Some(VadSegment {
                start_window: start,
                len_windows: len,
                incomplete: true,
            })
        } else {
            None
        }
    }
}

/// Events the fast watcher emits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WatcherEvent {
    /// Speech reached min speech (fires once per run).
    SpeechStarted,
    /// A segment closed (carries the segment).
    SpeechEnded(VadSegment),
}

/// The fast watcher role: probabilities in, started/ended
/// events out. `SpeechStarted` fires only when a run
/// reaches min speech, so a sub-min-speech blip emits
/// nothing — that is the no-barge-in guarantee's base.
#[derive(Debug, Default)]
pub struct VadWatcher {
    seg: VadSegmenter,
    started: bool,
}

impl VadWatcher {
    pub fn new() -> VadWatcher {
        VadWatcher::default()
    }
    pub fn feed(&mut self, prob: f32) -> Vec<WatcherEvent> {
        let mut out = Vec::new();
        if let Some(segment) = self.seg.feed_window(prob) {
            self.started = false;
            out.push(WatcherEvent::SpeechEnded(segment));
            return out;
        }
        if !self.started && self.seg.speech_reached_min() {
            self.started = true;
            out.push(WatcherEvent::SpeechStarted);
        }
        out
    }
    pub fn finish(&mut self) -> Vec<WatcherEvent> {
        match self.seg.finish() {
            Some(segment) => {
                self.started = false;
                vec![WatcherEvent::SpeechEnded(segment)]
            }
            None => Vec::new(),
        }
    }
}

/// Turn states (the source's 14-state machine reduced to
/// the turn-taking core). `Interrupted` is transient: a
/// barge-in passes through it inside one `handle` call and
/// lands in `Listening`, with the passage recorded in the
/// returned effects.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum TurnState {
    #[default]
    Idle,
    Listening,
    Speaking,
    Interrupted,
}

/// Inputs to the turn machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TurnEvent {
    VadSpeechStarted,
    VadSpeechEnded,
    PlaybackStarted,
    PlaybackFinished,
    UserCancel,
}

/// Effects a transition produces, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    OpenUserTurn,
    FinalizeUserTurn,
    /// The machine passed through `Interrupted`.
    EnteredInterrupted,
    /// The active assistant turn was marked interrupted.
    MarkAssistantInterrupted,
    CancelPlayback,
    CompleteAssistantPartInterrupted,
    /// Listening refires carrying the interrupting input.
    RefireListening,
    Teardown,
    /// Teardown itself faulted; the session still landed
    /// in Idle (source behaviour: cancel never strands).
    TeardownFault(String),
}

/// The turn-taking machine. `was_interrupted` is the mark
/// on the active/last assistant turn.
#[derive(Debug, Default)]
pub struct TurnMachine {
    state: TurnState,
    user_turn_open: bool,
    pub was_interrupted: bool,
    interruptions: usize,
}

impl TurnMachine {
    pub fn new() -> TurnMachine {
        TurnMachine::default()
    }
    pub fn state(&self) -> TurnState {
        self.state
    }
    pub fn user_turn_open(&self) -> bool {
        self.user_turn_open
    }
    pub fn interruptions(&self) -> usize {
        self.interruptions
    }
    /// Idle -> Listening.
    pub fn start_listening(&mut self) -> bool {
        if self.state == TurnState::Idle {
            self.state = TurnState::Listening;
            true
        } else {
            false
        }
    }
    pub fn handle(&mut self, event: TurnEvent) -> Vec<Effect> {
        match event {
            TurnEvent::UserCancel => self.cancel(|_| Ok(())),
            TurnEvent::PlaybackStarted => {
                if self.state == TurnState::Listening {
                    self.state = TurnState::Speaking;
                }
                Vec::new()
            }
            TurnEvent::PlaybackFinished => {
                if self.state == TurnState::Speaking {
                    self.state = TurnState::Listening;
                }
                Vec::new()
            }
            TurnEvent::VadSpeechStarted => match self.state {
                TurnState::Listening => {
                    if self.user_turn_open {
                        Vec::new()
                    } else {
                        self.user_turn_open = true;
                        vec![Effect::OpenUserTurn]
                    }
                }
                TurnState::Speaking => {
                    // Barge-in: through Interrupted, exactly once.
                    self.state = TurnState::Interrupted;
                    self.was_interrupted = true;
                    self.interruptions += 1;
                    self.state = TurnState::Listening;
                    self.user_turn_open = true;
                    vec![
                        Effect::EnteredInterrupted,
                        Effect::MarkAssistantInterrupted,
                        Effect::CancelPlayback,
                        Effect::CompleteAssistantPartInterrupted,
                        Effect::RefireListening,
                        Effect::OpenUserTurn,
                    ]
                }
                _ => Vec::new(),
            },
            TurnEvent::VadSpeechEnded => {
                if self.state == TurnState::Listening && self.user_turn_open {
                    self.user_turn_open = false;
                    vec![Effect::FinalizeUserTurn]
                } else {
                    Vec::new()
                }
            }
        }
    }
    /// UserCancel with a caller teardown hook: the session
    /// lands in Idle even if the hook faults.
    pub fn cancel<F: FnOnce(&mut TurnMachine) -> Result<(), String>>(
        &mut self,
        teardown: F,
    ) -> Vec<Effect> {
        if self.state == TurnState::Idle {
            return Vec::new();
        }
        let mut out = vec![Effect::Teardown];
        if let Err(message) = teardown(self) {
            out.push(Effect::TeardownFault(message));
        }
        self.state = TurnState::Idle;
        self.user_turn_open = false;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(seg: &mut VadSegmenter, probs: &[f32]) -> Vec<VadSegment> {
        probs.iter().filter_map(|p| seg.feed_window(*p)).collect()
    }
    fn burst(n: usize, p: f32) -> Vec<f32> {
        vec![p; n]
    }

    #[test]
    fn vad_single_segment_then_silence_close() {
        let mut s = VadSegmenter::new();
        let mut probs = burst(10, 0.9);
        probs.extend(burst(10, 0.0));
        let segs = run(&mut s, &probs);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start_window, 0);
        assert!(!segs[0].incomplete);
        // closes at first window where silence run > 2400 samples:
        // silence starts at window 10, run at window 15 is 5*512=2560>2400
        assert_eq!(segs[0].len_windows, 15);
    }
    #[test]
    fn vad_silence_gap_splits_two_segments() {
        let mut s = VadSegmenter::new();
        let mut probs = burst(8, 0.9);
        probs.extend(burst(10, 0.0));
        probs.extend(burst(8, 0.9));
        probs.extend(burst(10, 0.0));
        let segs = run(&mut s, &probs);
        assert_eq!(segs.len(), 2);
        assert!(segs[1].start_window > segs[0].start_window);
    }
    #[test]
    fn vad_hysteresis_band_holds_speech() {
        let mut s = VadSegmenter::new();
        let mut probs = burst(6, 0.9);
        probs.extend(burst(6, 0.4)); // band: still speech, nothing changes
        probs.extend(burst(6, 0.9));
        probs.extend(burst(10, 0.0));
        let segs = run(&mut s, &probs);
        assert_eq!(segs.len(), 1);
        assert!(segs[0].len_windows >= 18);
    }
    #[test]
    fn vad_trailing_incomplete_and_blip_at_eos_dropped() {
        // a sub-min-speech blip at end of stream drops (length
        // is speech only there)
        let mut s = VadSegmenter::new();
        assert!(run(&mut s, &burst(3, 0.9)).is_empty());
        assert!(s.finish().is_none());
        // trailing segment at end of stream: flagged incomplete
        let mut s2 = VadSegmenter::new();
        assert!(run(&mut s2, &burst(10, 0.9)).is_empty());
        let tail = s2.finish().unwrap();
        assert!(tail.incomplete);
        assert_eq!(tail.len_windows, 10);
        // source quirk: a blip closed by silence yields a segment
        // whose length includes the silence tail (see module docs)
        let mut s3 = VadSegmenter::new();
        let mut probs = burst(3, 0.9);
        probs.extend(burst(10, 0.0));
        let segs = run(&mut s3, &probs);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].len_windows, 8);
    }
    #[test]
    fn vad_adversarial_probs() {
        let mut s = VadSegmenter::new();
        let mut probs = vec![f32::NAN, f32::INFINITY, -1.0, 2.0];
        probs.extend(burst(8, 0.9));
        probs.extend(burst(10, 0.0));
        // NaN/inf read as 0, -1 is silence, 2.0 > threshold starts speech at window 3
        let segs = run(&mut s, &probs);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start_window, 3);
        // exact thresholds: 0.5 does not start, 0.35 does not hold by itself
        let mut s2 = VadSegmenter::new();
        assert!(run(&mut s2, &burst(20, 0.5)).is_empty());
        assert!(!s2.in_speech());
    }
    #[test]
    fn watcher_blip_never_starts_burst_emits_started_once() {
        let mut w = VadWatcher::new();
        let mut events = Vec::new();
        for p in burst(3, 0.9).into_iter().chain(burst(10, 0.0)) {
            events.extend(w.feed(p));
        }
        // the blip may close a segment (source quirk) but it
        // never reaches min speech in speech: no SpeechStarted
        assert!(!events.contains(&WatcherEvent::SpeechStarted));
        let mut w2 = VadWatcher::new();
        let mut started = 0;
        let mut ended = 0;
        for p in burst(10, 0.9).into_iter().chain(burst(10, 0.0)) {
            for e in w2.feed(p) {
                match e {
                    WatcherEvent::SpeechStarted => started += 1,
                    WatcherEvent::SpeechEnded(_) => ended += 1,
                }
            }
        }
        assert_eq!(started, 1);
        assert_eq!(ended, 1);
    }
    fn speaking_machine() -> TurnMachine {
        let mut m = TurnMachine::new();
        assert!(m.start_listening());
        m.handle(TurnEvent::PlaybackStarted);
        assert_eq!(m.state(), TurnState::Speaking);
        m
    }
    #[test]
    fn turn_listening_open_and_finalize() {
        let mut m = TurnMachine::new();
        m.start_listening();
        assert_eq!(
            m.handle(TurnEvent::VadSpeechStarted),
            vec![Effect::OpenUserTurn]
        );
        assert_eq!(m.handle(TurnEvent::VadSpeechStarted), Vec::<Effect>::new());
        assert_eq!(
            m.handle(TurnEvent::VadSpeechEnded),
            vec![Effect::FinalizeUserTurn]
        );
        // ended with no open turn: nothing (never transcribe an unopened turn)
        assert_eq!(m.handle(TurnEvent::VadSpeechEnded), Vec::<Effect>::new());
    }
    #[test]
    fn barge_in_exactly_one_interruption() {
        let mut m = speaking_machine();
        let fx = m.handle(TurnEvent::VadSpeechStarted);
        assert!(fx.contains(&Effect::MarkAssistantInterrupted));
        assert!(fx.contains(&Effect::CancelPlayback));
        assert!(fx.contains(&Effect::CompleteAssistantPartInterrupted));
        assert!(fx.contains(&Effect::RefireListening));
        assert!(m.was_interrupted);
        assert_eq!(m.interruptions(), 1);
        assert_eq!(m.state(), TurnState::Listening);
        assert!(m.user_turn_open());
        // the same speech continuing is the refired user turn, not a second barge-in
        assert_eq!(m.handle(TurnEvent::VadSpeechStarted), Vec::<Effect>::new());
        assert_eq!(m.interruptions(), 1);
        assert_eq!(
            m.handle(TurnEvent::VadSpeechEnded),
            vec![Effect::FinalizeUserTurn]
        );
    }
    #[test]
    fn no_barge_in_from_blip_end_to_end() {
        // watcher over a sub-min-speech blip during playback emits
        // nothing, so the machine never sees a start: no barge-in.
        let mut w = VadWatcher::new();
        let mut m = speaking_machine();
        for p in burst(3, 0.9).into_iter().chain(burst(10, 0.0)) {
            for e in w.feed(p) {
                match e {
                    WatcherEvent::SpeechStarted => {
                        m.handle(TurnEvent::VadSpeechStarted);
                    }
                    WatcherEvent::SpeechEnded(_) => {
                        m.handle(TurnEvent::VadSpeechEnded);
                    }
                }
            }
        }
        assert_eq!(m.interruptions(), 0);
        assert!(!m.was_interrupted);
        assert_eq!(m.state(), TurnState::Speaking);
    }
    #[test]
    fn barge_in_end_to_end_from_probabilities() {
        let mut w = VadWatcher::new();
        let mut m = speaking_machine();
        for p in burst(10, 0.9).into_iter().chain(burst(10, 0.0)) {
            for e in w.feed(p) {
                match e {
                    WatcherEvent::SpeechStarted => {
                        m.handle(TurnEvent::VadSpeechStarted);
                    }
                    WatcherEvent::SpeechEnded(_) => {
                        m.handle(TurnEvent::VadSpeechEnded);
                    }
                }
            }
        }
        assert_eq!(m.interruptions(), 1);
        assert!(m.was_interrupted);
    }
    #[test]
    fn cancel_lands_idle_even_when_teardown_faults() {
        let mut m = speaking_machine();
        let fx = m.cancel(|_| Err("boom".to_string()));
        assert_eq!(m.state(), TurnState::Idle);
        assert!(fx.contains(&Effect::TeardownFault("boom".into())));
        let mut m2 = speaking_machine();
        m2.handle(TurnEvent::UserCancel);
        assert_eq!(m2.state(), TurnState::Idle);
        // cancel from Idle is a no-op
        assert_eq!(m2.handle(TurnEvent::UserCancel), Vec::<Effect>::new());
    }
    #[test]
    fn adversarial_events_in_wrong_states_are_noops() {
        let mut m = TurnMachine::new(); // Idle
        assert_eq!(m.handle(TurnEvent::VadSpeechStarted), Vec::<Effect>::new());
        assert_eq!(m.handle(TurnEvent::VadSpeechEnded), Vec::<Effect>::new());
        assert_eq!(m.handle(TurnEvent::PlaybackFinished), Vec::<Effect>::new());
        assert_eq!(m.state(), TurnState::Idle);
        assert!(m.start_listening());
        assert!(!m.start_listening()); // already listening: refused
    }
}
