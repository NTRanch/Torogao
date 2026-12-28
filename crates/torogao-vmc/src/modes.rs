//! modes: the VTuber mode layer (VTuber grill item 10, torogao leg,
//! clean-room). Three modes over one prioritised speak queue —
//! comment, game commentary, and slides — plus the emotion-tag
//! crosswalk between the aituber dialect and item 5's
//! `[EMOTION:…]` closed set.
//!
//! Clean-room line: aituber-kit ships a CUSTOM licence (dual
//! Non-Commercial / paid Commercial) that bars commercial use of
//! its code. This module is a mechanism-only take: the mode
//! shapes, contracts and tag crosswalk are re-derived from that
//! repo's documented behaviour (README and user-facing settings
//! documentation). No aituber-kit code, assets, or sample content
//! is reproduced here.
//!
//! Contracts (shared design of record, ITEM10-DESIGN.md):
//! - [`SpeakQueue`] — bounded; pop is highest priority first,
//!   FIFO inside a priority; overflow drops the oldest
//!   lowest-priority item and counts the drop. Never a panic,
//!   never unbounded growth.
//! - [`CommentMode`] — input is [`ChatEvent`] values only; NO
//!   platform connector lives here (YouTube/OneComme-class
//!   connectors are named follow-ons). A [`Responder`] turns a
//!   chat event into reply text; the host wires its local LLM
//!   route (rose of record). Mode time is explicit
//!   (`tick(now_ms)`, no wall clock): after `quiet_after_ms`
//!   with an empty queue an [`IdleSource`] supplies a
//!   continuation utterance at Low (an AI-generated source is a
//!   host wiring — the named seam).
//! - [`CommentaryMode`] — input is the opaque [`Frame`] handle;
//!   pixel capture belongs to the host. A [`VisionCommentator`]
//!   turns a frame into commentary text (host wires an
//!   estate-local vision model). Every `interval_ms` of mode
//!   time the latest frame is described at Normal. A vision
//!   failure is a named, counted event; the mode continues.
//! - [`SlideMode`] — a [`Deck`] loaded whole, malformed decks
//!   refused by name at load; traversal strictly in order via
//!   `advance()`; after the last slide the mode is Finished and
//!   emits a completion event.
//!
//! Seam: item 9's turn pipeline has not landed in this tree, so
//! the modes enqueue into a caller-owned [`SpeakQueue`] and the
//! host drains it (`pop`) into its own TTS/turn surface. Nothing
//! here blocks on that pipeline.

#![forbid(unsafe_code)]

// ---------------------------------------------------------------------
// Priorities and the speak queue
// ---------------------------------------------------------------------

/// Speak priority: chat replies preempt commentary, which
/// preempts idle continuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Low,
    Normal,
    High,
}

/// One line waiting to be spoken: clean text (emotion tags
/// already extracted), the governing emotion if any, and its
/// queue priority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Utterance {
    pub text: String,
    pub emotion: Option<AituberTag>,
    pub priority: Priority,
}

/// The bounded prioritised speak queue shared by all modes.
#[derive(Debug)]
pub struct SpeakQueue {
    capacity: usize,
    items: Vec<Utterance>,
    dropped: u64,
}

impl SpeakQueue {
    /// A queue holding at most `capacity` utterances. A capacity
    /// of 0 is clamped to 1 (a queue that can hold nothing would
    /// silently eat every line; the clamp is the named cure).
    pub fn new(capacity: usize) -> SpeakQueue {
        SpeakQueue {
            capacity: capacity.max(1),
            items: Vec::new(),
            dropped: 0,
        }
    }

    /// Enqueue. On overflow the oldest lowest-priority item is
    /// dropped and counted; if the incoming utterance is itself
    /// strictly below every queued priority, the incoming one is
    /// the drop. Never panics.
    pub fn push(&mut self, u: Utterance) {
        if self.items.len() >= self.capacity {
            let min_priority = self
                .items
                .iter()
                .map(|i| i.priority)
                .min()
                .unwrap_or(Priority::High);
            if u.priority < min_priority {
                self.dropped += 1;
                return;
            }
            if let Some(pos) = self.items.iter().position(|i| i.priority == min_priority) {
                self.items.remove(pos);
                self.dropped += 1;
            }
        }
        self.items.push(u);
    }

    /// Dequeue the highest-priority utterance, FIFO inside a
    /// priority. `None` when empty.
    pub fn pop(&mut self) -> Option<Utterance> {
        let max_priority = self.items.iter().map(|i| i.priority).max()?;
        let pos = self
            .items
            .iter()
            .position(|i| i.priority == max_priority)
            .expect("max priority came from an item in the queue");
        Some(self.items.remove(pos))
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Total overflow drops since construction.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

// ---------------------------------------------------------------------
// Emotion tags and the crosswalk
// ---------------------------------------------------------------------

/// The aituber dialect's closed inline-tag set. Each tag selects
/// a model expression and a motion group of the matching name;
/// after a conversation completes, the `neutral` expression
/// shows (documented behaviour).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AituberTag {
    Neutral,
    Happy,
    Sad,
    Angry,
    Relaxed,
    Surprised,
}

impl AituberTag {
    pub const ALL: [AituberTag; 6] = [
        AituberTag::Neutral,
        AituberTag::Happy,
        AituberTag::Sad,
        AituberTag::Angry,
        AituberTag::Relaxed,
        AituberTag::Surprised,
    ];

    /// The tag's wire name inside `[...]`.
    pub fn name(self) -> &'static str {
        match self {
            AituberTag::Neutral => "neutral",
            AituberTag::Happy => "happy",
            AituberTag::Sad => "sad",
            AituberTag::Angry => "angry",
            AituberTag::Relaxed => "relaxed",
            AituberTag::Surprised => "surprised",
        }
    }

    fn from_name(name: &str) -> Option<AituberTag> {
        AituberTag::ALL.iter().find(|t| t.name() == name).copied()
    }
}

/// Item 5's closed `[EMOTION:…]` set: the 17 emoji tags of
/// ITEM5-SPEC.json's emotion_map, each carrying its
/// (expression, motion_group), plus the protocol neutral state
/// (expression `neutral`, motion group `Talking`), which has no
/// emoji.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmotionTag {
    NeutralState,
    Happy,
    ExcitedStar,
    Cool,
    Smug,
    Determined,
    Embarrassed,
    Shocked,
    Thinking,
    Suspicious,
    Frustrated,
    Sad,
    Awkward,
    Dismissive,
    Adoring,
    Laughing,
    Passionate,
    Sparkle,
}

impl EmotionTag {
    /// The 17 emoji-carrying tags (the neutral state has none).
    pub const EMOJI_SET: [EmotionTag; 17] = [
        EmotionTag::Happy,
        EmotionTag::ExcitedStar,
        EmotionTag::Cool,
        EmotionTag::Smug,
        EmotionTag::Determined,
        EmotionTag::Embarrassed,
        EmotionTag::Shocked,
        EmotionTag::Thinking,
        EmotionTag::Suspicious,
        EmotionTag::Frustrated,
        EmotionTag::Sad,
        EmotionTag::Awkward,
        EmotionTag::Dismissive,
        EmotionTag::Adoring,
        EmotionTag::Laughing,
        EmotionTag::Passionate,
        EmotionTag::Sparkle,
    ];

    /// The emoji wire value, or `None` for the neutral state.
    pub fn emoji(self) -> Option<&'static str> {
        Some(match self {
            EmotionTag::NeutralState => return None,
            EmotionTag::Happy => "😊",
            EmotionTag::ExcitedStar => "🤩",
            EmotionTag::Cool => "😎",
            EmotionTag::Smug => "😏",
            EmotionTag::Determined => "💪",
            EmotionTag::Embarrassed => "😳",
            EmotionTag::Shocked => "😲",
            EmotionTag::Thinking => "🤔",
            EmotionTag::Suspicious => "👀",
            EmotionTag::Frustrated => "😤",
            EmotionTag::Sad => "😢",
            EmotionTag::Awkward => "😅",
            EmotionTag::Dismissive => "🙄",
            EmotionTag::Adoring => "💕",
            EmotionTag::Laughing => "😂",
            EmotionTag::Passionate => "🔥",
            EmotionTag::Sparkle => "✨",
        })
    }

    /// Item 5's mapped expression id for this tag.
    pub fn expression(self) -> &'static str {
        match self {
            EmotionTag::NeutralState => "neutral",
            EmotionTag::Happy => "happy",
            EmotionTag::ExcitedStar => "excited_star",
            EmotionTag::Cool => "cool",
            EmotionTag::Smug => "smug",
            EmotionTag::Determined => "determined",
            EmotionTag::Embarrassed => "embarrassed",
            EmotionTag::Shocked => "shocked",
            EmotionTag::Thinking => "thinking",
            EmotionTag::Suspicious => "suspicious",
            EmotionTag::Frustrated => "frustrated",
            EmotionTag::Sad => "sad",
            EmotionTag::Awkward => "awkward",
            EmotionTag::Dismissive => "dismissive",
            EmotionTag::Adoring => "adoring",
            EmotionTag::Laughing => "laughing",
            EmotionTag::Passionate => "passionate",
            EmotionTag::Sparkle => "sparkle",
        }
    }

    /// Item 5's mapped motion group for this tag.
    pub fn motion_group(self) -> &'static str {
        match self {
            EmotionTag::NeutralState => "Talking",
            EmotionTag::Happy => "Happy",
            EmotionTag::ExcitedStar => "Excited",
            EmotionTag::Cool => "Confident",
            EmotionTag::Smug => "Confident",
            EmotionTag::Determined => "Confident",
            EmotionTag::Embarrassed => "Nervous",
            EmotionTag::Shocked => "Surprised",
            EmotionTag::Thinking => "Thinking",
            EmotionTag::Suspicious => "Thinking",
            EmotionTag::Frustrated => "Angry",
            EmotionTag::Sad => "Sad",
            EmotionTag::Awkward => "Nervous",
            EmotionTag::Dismissive => "Annoyed",
            EmotionTag::Adoring => "Happy",
            EmotionTag::Laughing => "Happy",
            EmotionTag::Passionate => "Excited",
            EmotionTag::Sparkle => "Happy",
        }
    }

    fn from_emoji(value: &str) -> Option<EmotionTag> {
        EmotionTag::EMOJI_SET
            .iter()
            .find(|t| t.emoji() == Some(value))
            .copied()
    }
}

/// Named crosswalk / parse refusals. Every refusal is a value,
/// never a panic and never a silent pass-through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrosswalkError {
    /// An item-5 EMOTION tag with no aituber counterpart.
    NoCounterpart(EmotionTag),
    /// A tag-shaped token in neither dialect's closed set.
    UnknownTag(String),
}

/// aituber → EMOTION. Total: all six aituber tags pair.
/// Pairs of record (ITEM10-DESIGN.md): neutral ↔ the protocol
/// neutral state; happy ↔ 😊 (exact); sad ↔ 😢 (exact);
/// angry ↔ 😤 (group match); surprised ↔ 😲 (group match);
/// relaxed ↔ 😎 — the one affinity pair with no group match in
/// the closed set (`cool` is the only low-arousal composed
/// expression item 5 carries).
pub fn aituber_to_emotion(tag: AituberTag) -> EmotionTag {
    match tag {
        AituberTag::Neutral => EmotionTag::NeutralState,
        AituberTag::Happy => EmotionTag::Happy,
        AituberTag::Sad => EmotionTag::Sad,
        AituberTag::Angry => EmotionTag::Frustrated,
        AituberTag::Surprised => EmotionTag::Shocked,
        AituberTag::Relaxed => EmotionTag::Cool,
    }
}

/// EMOTION → aituber. The five paired emoji plus the neutral
/// state map back; the other twelve EMOTION tags are refused by
/// name as [`CrosswalkError::NoCounterpart`].
pub fn emotion_to_aituber(tag: EmotionTag) -> Result<AituberTag, CrosswalkError> {
    Ok(match tag {
        EmotionTag::NeutralState => AituberTag::Neutral,
        EmotionTag::Happy => AituberTag::Happy,
        EmotionTag::Sad => AituberTag::Sad,
        EmotionTag::Frustrated => AituberTag::Angry,
        EmotionTag::Shocked => AituberTag::Surprised,
        EmotionTag::Cool => AituberTag::Relaxed,
        other => return Err(CrosswalkError::NoCounterpart(other)),
    })
}

// ---------------------------------------------------------------------
// Text-level parsing (both dialects)
// ---------------------------------------------------------------------

/// A tag occurrence: the tag and its character offset in the
/// cleaned text (item 5's extraction semantics).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marker<T> {
    pub tag: T,
    pub offset: usize,
}

/// Text with every tag extracted: the clean text plus the
/// markers at clean-text character offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedText<T> {
    pub clean: String,
    pub markers: Vec<Marker<T>>,
}

/// A bracketed token is tag-shaped when its inner text is
/// non-empty, carries no whitespace, and consists only of ASCII
/// letters, digits, `:` or non-ASCII characters (emoji). A
/// tag-shaped token outside the dialect's closed set is a named
/// refusal; bracketed text of any other shape is ordinary text
/// and passes through untouched.
fn tag_shaped(inner: &str) -> bool {
    !inner.is_empty()
        && inner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ':' || !c.is_ascii())
}

/// Parse aituber-dialect text: `[happy]`-style inline tags are
/// extracted to markers; unknown tag-shaped tokens are refused
/// as [`CrosswalkError::UnknownTag`]; an unterminated `[` is
/// ordinary text.
pub fn parse_aituber(text: &str) -> Result<ParsedText<AituberTag>, CrosswalkError> {
    let mut clean = String::new();
    let mut clean_len = 0usize; // character count of `clean`
    let mut markers = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let (before, from_open) = rest.split_at(open);
        clean.push_str(before);
        clean_len += before.chars().count();
        let Some(close) = from_open.find(']') else {
            clean.push_str(from_open);
            rest = "";
            break;
        };
        let inner = &from_open[1..close];
        if tag_shaped(inner) {
            match AituberTag::from_name(inner) {
                Some(tag) => markers.push(Marker {
                    tag,
                    offset: clean_len,
                }),
                None => return Err(CrosswalkError::UnknownTag(inner.to_string())),
            }
        } else {
            let token = &from_open[..=close];
            clean.push_str(token);
            clean_len += token.chars().count();
        }
        rest = &from_open[close + 1..];
    }
    clean.push_str(rest);
    Ok(ParsedText { clean, markers })
}

/// Parse EMOTION-dialect text: `[EMOTION:<emoji>]` tags are
/// extracted to markers. An empty tag value is skipped (cleaned,
/// not recorded — item 5's rule); an unknown value is refused as
/// [`CrosswalkError::UnknownTag`]. Bracketed text that is not an
/// `[EMOTION:…]` token is ordinary text in this dialect.
pub fn parse_emotion(text: &str) -> Result<ParsedText<EmotionTag>, CrosswalkError> {
    const PREFIX: &str = "[EMOTION:";
    let mut clean = String::new();
    let mut clean_len = 0usize;
    let mut markers = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find(PREFIX) {
        let (before, from_open) = rest.split_at(open);
        clean.push_str(before);
        clean_len += before.chars().count();
        let Some(close) = from_open.find(']') else {
            clean.push_str(from_open);
            rest = "";
            break;
        };
        let inner = &from_open[PREFIX.len()..close];
        if !inner.is_empty() {
            match EmotionTag::from_emoji(inner) {
                Some(tag) => markers.push(Marker {
                    tag,
                    offset: clean_len,
                }),
                None => return Err(CrosswalkError::UnknownTag(inner.to_string())),
            }
        }
        rest = &from_open[close + 1..];
    }
    clean.push_str(rest);
    Ok(ParsedText { clean, markers })
}

/// Translate parsed aituber text to the EMOTION dialect. The
/// clean text is unchanged, so every marker offset is
/// preserved.
pub fn translate_aituber_to_emotion(parsed: &ParsedText<AituberTag>) -> ParsedText<EmotionTag> {
    ParsedText {
        clean: parsed.clean.clone(),
        markers: parsed
            .markers
            .iter()
            .map(|m| Marker {
                tag: aituber_to_emotion(m.tag),
                offset: m.offset,
            })
            .collect(),
    }
}

/// Translate parsed EMOTION text to the aituber dialect.
/// Refused by name at the first marker with no counterpart;
/// offsets are preserved for every marker that translates.
pub fn translate_emotion_to_aituber(
    parsed: &ParsedText<EmotionTag>,
) -> Result<ParsedText<AituberTag>, CrosswalkError> {
    let mut markers = Vec::with_capacity(parsed.markers.len());
    for m in &parsed.markers {
        markers.push(Marker {
            tag: emotion_to_aituber(m.tag)?,
            offset: m.offset,
        });
    }
    Ok(ParsedText {
        clean: parsed.clean.clone(),
        markers,
    })
}

/// Build an utterance from raw (possibly tagged) text: parse
/// the aituber dialect, take the first marker as the governing
/// emotion. A parse refusal propagates by name.
fn utterance_from(raw: &str, priority: Priority) -> Result<Utterance, CrosswalkError> {
    let parsed = parse_aituber(raw)?;
    Ok(Utterance {
        text: parsed.clean,
        emotion: parsed.markers.first().map(|m| m.tag),
        priority,
    })
}

// ---------------------------------------------------------------------
// Mode events
// ---------------------------------------------------------------------

/// Named events the modes emit for the host to observe. Every
/// contained failure surfaces here, counted where the design
/// requires a count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeEvent {
    /// A generated line (reply, idle, commentary, narration)
    /// carried an unknown tag and was refused, not spoken.
    LineRefused { error: CrosswalkError },
    /// A vision call failed mid-commentary; `count` is the
    /// running failure total. The mode continues.
    VisionFailed { frame_id: u64, count: u64 },
    /// A slide deck was narrated to its end.
    DeckCompleted,
}

// ---------------------------------------------------------------------
// Comment mode
// ---------------------------------------------------------------------

/// One chat event, the mode's only input. The platform that
/// produced it is the host's business; no connector lives here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEvent {
    pub author: String,
    pub text: String,
    pub at_ms: u64,
}

/// Turns a chat event into reply text (which may carry aituber
/// emotion tags). The host wires its local LLM route.
pub trait Responder {
    fn respond(&mut self, event: &ChatEvent) -> String;
}

/// Supplies a continuation line when chat goes quiet. `None`
/// means no line this tick.
pub trait IdleSource {
    fn next_line(&mut self) -> Option<String>;
}

/// Comment-mode conversation state, with named transitions:
/// Quiet → Active on a chat event; Active → Quiet once the
/// quiet period has elapsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentState {
    Quiet,
    Active,
}

/// Comment mode: chat events in, High-priority replies out;
/// quiet continuation at Low.
pub struct CommentMode<R: Responder, I: IdleSource> {
    responder: R,
    idle: I,
    quiet_after_ms: u64,
    last_chat_ms: Option<u64>,
    state: CommentState,
    events: Vec<ModeEvent>,
}

impl<R: Responder, I: IdleSource> CommentMode<R, I> {
    pub fn new(responder: R, idle: I, quiet_after_ms: u64) -> CommentMode<R, I> {
        CommentMode {
            responder,
            idle,
            quiet_after_ms,
            last_chat_ms: None,
            state: CommentState::Quiet,
            events: Vec::new(),
        }
    }

    pub fn state(&self) -> CommentState {
        self.state
    }

    /// A chat event arrived: the responder's reply is enqueued
    /// at High with its parsed emotion tag. A reply carrying an
    /// unknown tag is refused by name (event), never spoken.
    pub fn on_chat(&mut self, event: &ChatEvent, queue: &mut SpeakQueue) {
        self.state = CommentState::Active;
        self.last_chat_ms = Some(event.at_ms);
        let reply = self.responder.respond(event);
        match utterance_from(&reply, Priority::High) {
            Ok(u) => queue.push(u),
            Err(error) => self.events.push(ModeEvent::LineRefused { error }),
        }
    }

    /// Advance mode time. If no chat event has arrived for
    /// `quiet_after_ms` and the queue is empty, the idle source
    /// supplies one continuation utterance at Low and the state
    /// becomes Quiet.
    pub fn tick(&mut self, now_ms: u64, queue: &mut SpeakQueue) {
        let Some(last) = self.last_chat_ms else {
            return;
        };
        if now_ms.saturating_sub(last) < self.quiet_after_ms || !queue.is_empty() {
            return;
        }
        self.state = CommentState::Quiet;
        if let Some(line) = self.idle.next_line() {
            match utterance_from(&line, Priority::Low) {
                Ok(u) => queue.push(u),
                Err(error) => self.events.push(ModeEvent::LineRefused { error }),
            }
        }
    }

    /// Drain the events emitted since the last call.
    pub fn take_events(&mut self) -> Vec<ModeEvent> {
        std::mem::take(&mut self.events)
    }
}

// ---------------------------------------------------------------------
// Game-commentary mode
// ---------------------------------------------------------------------

/// An opaque captured-frame handle. Pixels belong to the host's
/// capture surface; the mode sees identity and geometry only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub content_hash: u64,
}

/// A named vision failure. The mode counts it and continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisionFailure {
    pub message: String,
}

/// Turns a frame into commentary text (which may carry aituber
/// emotion tags). The host wires an estate-local vision model.
pub trait VisionCommentator {
    fn describe(&mut self, frame: &Frame) -> Result<String, VisionFailure>;
}

/// Game-commentary mode: the latest frame is described every
/// `interval_ms` of mode time, at Normal priority.
pub struct CommentaryMode<V: VisionCommentator> {
    commentator: V,
    interval_ms: u64,
    latest: Option<Frame>,
    last_describe_ms: Option<u64>,
    failures: u64,
    events: Vec<ModeEvent>,
}

impl<V: VisionCommentator> CommentaryMode<V> {
    pub fn new(commentator: V, interval_ms: u64) -> CommentaryMode<V> {
        CommentaryMode {
            commentator,
            interval_ms,
            latest: None,
            last_describe_ms: None,
            failures: 0,
            events: Vec::new(),
        }
    }

    /// A new frame was captured; it replaces the previous one
    /// (only the latest is ever described).
    pub fn on_frame(&mut self, frame: Frame) {
        self.latest = Some(frame);
    }

    /// Total vision failures since construction.
    pub fn failures(&self) -> u64 {
        self.failures
    }

    /// Advance mode time. On cadence, describe the latest frame:
    /// success enqueues commentary at Normal; failure is a
    /// named counted event and the mode continues.
    pub fn tick(&mut self, now_ms: u64, queue: &mut SpeakQueue) {
        let Some(frame) = self.latest else {
            return;
        };
        if let Some(last) = self.last_describe_ms {
            if now_ms.saturating_sub(last) < self.interval_ms {
                return;
            }
        }
        self.last_describe_ms = Some(now_ms);
        match self.commentator.describe(&frame) {
            Ok(text) => match utterance_from(&text, Priority::Normal) {
                Ok(u) => queue.push(u),
                Err(error) => self.events.push(ModeEvent::LineRefused { error }),
            },
            Err(_) => {
                self.failures += 1;
                self.events.push(ModeEvent::VisionFailed {
                    frame_id: frame.id,
                    count: self.failures,
                });
            }
        }
    }

    /// Drain the events emitted since the last call.
    pub fn take_events(&mut self) -> Vec<ModeEvent> {
        std::mem::take(&mut self.events)
    }
}

// ---------------------------------------------------------------------
// Slide mode
// ---------------------------------------------------------------------

/// One slide of a deck. Narration is `notes` when non-empty,
/// else title + body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slide {
    pub title: String,
    pub body: String,
    pub notes: String,
}

/// Named deck-load refusals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeckError {
    /// The deck has no slides at all.
    EmptyDeck,
    /// The slide at `index` has title, body and notes all empty.
    EmptySlide { index: usize },
}

/// A deck loaded whole and validated at load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deck {
    slides: Vec<Slide>,
}

impl Deck {
    pub fn load(slides: Vec<Slide>) -> Result<Deck, DeckError> {
        if slides.is_empty() {
            return Err(DeckError::EmptyDeck);
        }
        for (index, s) in slides.iter().enumerate() {
            if s.title.is_empty() && s.body.is_empty() && s.notes.is_empty() {
                return Err(DeckError::EmptySlide { index });
            }
        }
        Ok(Deck { slides })
    }

    pub fn len(&self) -> usize {
        self.slides.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slides.is_empty()
    }
}

/// Slide mode: strictly in-order narrated traversal of a deck.
pub struct SlideMode {
    deck: Deck,
    index: usize,
    finished: bool,
    events: Vec<ModeEvent>,
}

impl SlideMode {
    pub fn new(deck: Deck) -> SlideMode {
        SlideMode {
            deck,
            index: 0,
            finished: false,
            events: Vec::new(),
        }
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// The slide currently presented, or `None` once finished.
    pub fn current(&self) -> Option<&Slide> {
        if self.finished {
            None
        } else {
            self.deck.slides.get(self.index)
        }
    }

    fn narrate(&mut self, queue: &mut SpeakQueue) {
        let Some(slide) = self.deck.slides.get(self.index) else {
            return;
        };
        let raw = if !slide.notes.is_empty() {
            slide.notes.clone()
        } else if slide.title.is_empty() {
            slide.body.clone()
        } else if slide.body.is_empty() {
            slide.title.clone()
        } else {
            format!("{}. {}", slide.title, slide.body)
        };
        match utterance_from(&raw, Priority::Normal) {
            Ok(u) => queue.push(u),
            Err(error) => self.events.push(ModeEvent::LineRefused { error }),
        }
    }

    /// Present the first slide: enqueue its narration.
    pub fn begin(&mut self, queue: &mut SpeakQueue) {
        if !self.finished {
            self.narrate(queue);
        }
    }

    /// Move to the next slide and enqueue its narration.
    /// Returns false once the deck is done: the mode is
    /// Finished and a completion event has been emitted
    /// (exactly once — further calls change nothing).
    pub fn advance(&mut self, queue: &mut SpeakQueue) -> bool {
        if self.finished {
            return false;
        }
        self.index += 1;
        if self.index >= self.deck.slides.len() {
            self.finished = true;
            self.events.push(ModeEvent::DeckCompleted);
            return false;
        }
        self.narrate(queue);
        true
    }

    /// Drain the events emitted since the last call.
    pub fn take_events(&mut self) -> Vec<ModeEvent> {
        std::mem::take(&mut self.events)
    }
}

// ---------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // -- planted doubles -------------------------------------------

    struct EchoResponder;
    impl Responder for EchoResponder {
        fn respond(&mut self, event: &ChatEvent) -> String {
            format!("[happy]Hi {}, you said: {}", event.author, event.text)
        }
    }

    struct BadTagResponder;
    impl Responder for BadTagResponder {
        fn respond(&mut self, _event: &ChatEvent) -> String {
            "[ecstatic]way too excited".to_string()
        }
    }

    struct Lines(Vec<String>);
    impl IdleSource for Lines {
        fn next_line(&mut self) -> Option<String> {
            if self.0.is_empty() {
                None
            } else {
                Some(self.0.remove(0))
            }
        }
    }

    struct PlantedVision {
        fail_on: Option<u64>,
        calls: u64,
    }
    impl VisionCommentator for PlantedVision {
        fn describe(&mut self, frame: &Frame) -> Result<String, VisionFailure> {
            self.calls += 1;
            if self.fail_on == Some(self.calls) {
                return Err(VisionFailure {
                    message: "planted vision failure".to_string(),
                });
            }
            Ok(format!("[relaxed]Frame {} shows a boss fight.", frame.id))
        }
    }

    fn frame(id: u64) -> Frame {
        Frame {
            id,
            width: 1920,
            height: 1080,
            content_hash: 0xABCD + id,
        }
    }

    fn slide(title: &str, body: &str, notes: &str) -> Slide {
        Slide {
            title: title.to_string(),
            body: body.to_string(),
            notes: notes.to_string(),
        }
    }

    // -- planted sessions ------------------------------------------

    #[test]
    fn comment_session_replies_in_order_at_high() {
        let mut mode = CommentMode::new(EchoResponder, Lines(vec![]), 5_000);
        let mut q = SpeakQueue::new(16);
        mode.on_chat(
            &ChatEvent {
                author: "ana".into(),
                text: "hello".into(),
                at_ms: 0,
            },
            &mut q,
        );
        mode.on_chat(
            &ChatEvent {
                author: "bo".into(),
                text: "nice stream".into(),
                at_ms: 100,
            },
            &mut q,
        );
        assert_eq!(mode.state(), CommentState::Active);
        let first = q.pop().expect("first reply");
        assert_eq!(first.text, "Hi ana, you said: hello");
        assert_eq!(first.emotion, Some(AituberTag::Happy));
        assert_eq!(first.priority, Priority::High);
        let second = q.pop().expect("second reply");
        assert_eq!(second.text, "Hi bo, you said: nice stream");
        assert!(q.is_empty());
    }

    #[test]
    fn comment_quiet_continuation_at_low_after_quiet_after() {
        let mut mode = CommentMode::new(
            EchoResponder,
            Lines(vec!["[neutral]Still here, folks.".into()]),
            5_000,
        );
        let mut q = SpeakQueue::new(16);
        mode.on_chat(
            &ChatEvent {
                author: "ana".into(),
                text: "hi".into(),
                at_ms: 1_000,
            },
            &mut q,
        );
        // Not yet quiet, and the reply is still queued: no idle line.
        mode.tick(3_000, &mut q);
        assert_eq!(q.len(), 1);
        let _ = q.pop();
        // Queue empty but quiet period not yet elapsed: nothing.
        mode.tick(5_999, &mut q);
        assert!(q.is_empty());
        assert_eq!(mode.state(), CommentState::Active);
        // Quiet period elapsed: one Low continuation, state Quiet.
        mode.tick(6_000, &mut q);
        assert_eq!(mode.state(), CommentState::Quiet);
        let idle = q.pop().expect("idle continuation");
        assert_eq!(idle.text, "Still here, folks.");
        assert_eq!(idle.emotion, Some(AituberTag::Neutral));
        assert_eq!(idle.priority, Priority::Low);
    }

    #[test]
    fn commentary_session_describes_latest_frame_on_cadence() {
        let mut mode = CommentaryMode::new(
            PlantedVision {
                fail_on: None,
                calls: 0,
            },
            2_000,
        );
        let mut q = SpeakQueue::new(16);
        mode.on_frame(frame(1));
        mode.tick(0, &mut q); // first describe is immediate
        mode.on_frame(frame(2));
        mode.tick(1_000, &mut q); // inside the interval: nothing
        assert_eq!(q.len(), 1);
        mode.tick(2_000, &mut q); // cadence: describe frame 2
        let first = q.pop().expect("first commentary");
        assert_eq!(first.text, "Frame 1 shows a boss fight.");
        assert_eq!(first.emotion, Some(AituberTag::Relaxed));
        assert_eq!(first.priority, Priority::Normal);
        let second = q.pop().expect("second commentary");
        assert_eq!(second.text, "Frame 2 shows a boss fight.");
        assert!(q.is_empty());
        assert_eq!(mode.failures(), 0);
    }

    #[test]
    fn slide_session_narrates_in_exact_order_then_completes() {
        let deck = Deck::load(vec![
            slide("Intro", "Welcome to the talk", ""),
            slide("Middle", "The details", "Say the notes, not the body"),
            slide("", "Body only closer", ""),
        ])
        .expect("valid deck");
        let mut mode = SlideMode::new(deck);
        let mut q = SpeakQueue::new(16);
        mode.begin(&mut q);
        assert!(mode.advance(&mut q));
        assert!(mode.advance(&mut q));
        assert!(!mode.advance(&mut q));
        assert!(mode.is_finished());
        assert_eq!(mode.current(), None);
        let texts: Vec<String> = std::iter::from_fn(|| q.pop()).map(|u| u.text).collect();
        assert_eq!(
            texts,
            vec![
                "Intro. Welcome to the talk",
                "Say the notes, not the body",
                "Body only closer",
            ]
        );
        assert_eq!(mode.take_events(), vec![ModeEvent::DeckCompleted]);
    }

    #[test]
    fn queue_pops_high_then_normal_then_low_fifo_within_priority() {
        let mut q = SpeakQueue::new(16);
        let mk = |text: &str, priority| Utterance {
            text: text.into(),
            emotion: None,
            priority,
        };
        q.push(mk("low", Priority::Low));
        q.push(mk("normal-1", Priority::Normal));
        q.push(mk("high", Priority::High));
        q.push(mk("normal-2", Priority::Normal));
        let order: Vec<String> = std::iter::from_fn(|| q.pop()).map(|u| u.text).collect();
        assert_eq!(order, vec!["high", "normal-1", "normal-2", "low"]);
    }

    // -- crosswalk --------------------------------------------------

    #[test]
    fn crosswalk_aituber_round_trip_is_identity_on_all_six() {
        for tag in AituberTag::ALL {
            let back = emotion_to_aituber(aituber_to_emotion(tag)).expect("paired");
            assert_eq!(back, tag);
        }
    }

    #[test]
    fn crosswalk_emotion_round_trip_is_identity_on_paired_subset() {
        let paired = [
            EmotionTag::NeutralState,
            EmotionTag::Happy,
            EmotionTag::Sad,
            EmotionTag::Frustrated,
            EmotionTag::Shocked,
            EmotionTag::Cool,
        ];
        for tag in paired {
            let back = aituber_to_emotion(emotion_to_aituber(tag).expect("paired"));
            assert_eq!(back, tag);
        }
        // The pairs of record, spot-checked against the spec table.
        assert_eq!(EmotionTag::Cool.expression(), "cool");
        assert_eq!(EmotionTag::Cool.motion_group(), "Confident");
        assert_eq!(EmotionTag::Frustrated.motion_group(), "Angry");
        assert_eq!(EmotionTag::Shocked.motion_group(), "Surprised");
        assert_eq!(EmotionTag::NeutralState.expression(), "neutral");
        assert_eq!(EmotionTag::NeutralState.motion_group(), "Talking");
        assert_eq!(EmotionTag::NeutralState.emoji(), None);
    }

    #[test]
    fn crosswalk_text_parse_aituber_offsets_in_clean_text() {
        let parsed = parse_aituber("[neutral]Good morning![happy]Thank you!").expect("parse");
        assert_eq!(parsed.clean, "Good morning!Thank you!");
        assert_eq!(
            parsed.markers,
            vec![
                Marker {
                    tag: AituberTag::Neutral,
                    offset: 0
                },
                Marker {
                    tag: AituberTag::Happy,
                    offset: 13
                },
            ]
        );
        let moved = translate_aituber_to_emotion(&parsed);
        assert_eq!(moved.clean, parsed.clean);
        assert_eq!(moved.markers[1].tag, EmotionTag::Happy);
        assert_eq!(moved.markers[1].offset, 13);
    }

    #[test]
    fn crosswalk_text_parse_emotion_offsets_and_translation() {
        let parsed = parse_emotion("ab[EMOTION:😊]cd[EMOTION:😢]").expect("parse");
        assert_eq!(parsed.clean, "abcd");
        assert_eq!(
            parsed.markers,
            vec![
                Marker {
                    tag: EmotionTag::Happy,
                    offset: 2
                },
                Marker {
                    tag: EmotionTag::Sad,
                    offset: 4
                },
            ]
        );
        let moved = translate_emotion_to_aituber(&parsed).expect("paired subset");
        assert_eq!(moved.clean, "abcd");
        assert_eq!(moved.markers[0].tag, AituberTag::Happy);
        assert_eq!(moved.markers[0].offset, 2);
        assert_eq!(moved.markers[1].tag, AituberTag::Sad);
    }

    // -- adversarial -------------------------------------------------

    #[test]
    fn adversarial_no_counterpart_for_the_twelve_unpaired_emotion_tags() {
        let unpaired = [
            EmotionTag::ExcitedStar,
            EmotionTag::Smug,
            EmotionTag::Determined,
            EmotionTag::Embarrassed,
            EmotionTag::Thinking,
            EmotionTag::Suspicious,
            EmotionTag::Awkward,
            EmotionTag::Dismissive,
            EmotionTag::Adoring,
            EmotionTag::Laughing,
            EmotionTag::Passionate,
            EmotionTag::Sparkle,
        ];
        assert_eq!(unpaired.len(), 12);
        for tag in unpaired {
            assert_eq!(
                emotion_to_aituber(tag),
                Err(CrosswalkError::NoCounterpart(tag))
            );
        }
        // And at text level the refusal names the first offender.
        let parsed = parse_emotion("[EMOTION:🤩]wow").expect("parse");
        assert_eq!(
            translate_emotion_to_aituber(&parsed),
            Err(CrosswalkError::NoCounterpart(EmotionTag::ExcitedStar))
        );
    }

    #[test]
    fn adversarial_unknown_tag_named_in_either_dialect() {
        assert_eq!(
            parse_aituber("[ecstatic]yay"),
            Err(CrosswalkError::UnknownTag("ecstatic".to_string()))
        );
        assert_eq!(
            parse_emotion("[EMOTION:🦄]magic"),
            Err(CrosswalkError::UnknownTag("🦄".to_string()))
        );
    }

    #[test]
    fn adversarial_empty_chat_stream_ticks_clean() {
        let mut mode = CommentMode::new(EchoResponder, Lines(vec!["never used".into()]), 100);
        let mut q = SpeakQueue::new(4);
        for now in [0, 100, 10_000, u64::MAX] {
            mode.tick(now, &mut q);
        }
        assert!(q.is_empty());
        assert_eq!(mode.state(), CommentState::Quiet);
        assert!(mode.take_events().is_empty());
    }

    #[test]
    fn adversarial_vision_failure_mid_commentary_is_counted_and_mode_continues() {
        let mut mode = CommentaryMode::new(
            PlantedVision {
                fail_on: Some(2),
                calls: 0,
            },
            1_000,
        );
        let mut q = SpeakQueue::new(16);
        mode.on_frame(frame(7));
        mode.tick(0, &mut q); // call 1: ok
        mode.tick(1_000, &mut q); // call 2: planted failure
        mode.tick(2_000, &mut q); // call 3: ok again — mode continued
        assert_eq!(mode.failures(), 1);
        assert_eq!(
            mode.take_events(),
            vec![ModeEvent::VisionFailed {
                frame_id: 7,
                count: 1
            }]
        );
        assert_eq!(q.len(), 2);
    }

    #[test]
    fn adversarial_malformed_decks_refused_by_name() {
        assert_eq!(Deck::load(vec![]), Err(DeckError::EmptyDeck));
        assert_eq!(
            Deck::load(vec![slide("Ok", "fine", ""), slide("", "", "")]),
            Err(DeckError::EmptySlide { index: 1 })
        );
    }

    #[test]
    fn adversarial_queue_overflow_drops_oldest_lowest_and_counts() {
        let mut q = SpeakQueue::new(2);
        let mk = |text: &str, priority| Utterance {
            text: text.into(),
            emotion: None,
            priority,
        };
        q.push(mk("low-old", Priority::Low));
        q.push(mk("high", Priority::High));
        // Full: the incoming Normal evicts the oldest lowest (low-old).
        q.push(mk("normal", Priority::Normal));
        assert_eq!(q.dropped(), 1);
        // Full of High+Normal: an incoming Low is itself the drop.
        q.push(mk("low-new", Priority::Low));
        assert_eq!(q.dropped(), 2);
        let order: Vec<String> = std::iter::from_fn(|| q.pop()).map(|u| u.text).collect();
        assert_eq!(order, vec!["high", "normal"]);
    }

    #[test]
    fn adversarial_bracketed_non_tag_text_passes_through() {
        let parsed = parse_aituber("[stage left] hello [*cough*] and [two words]").expect("parse");
        assert_eq!(parsed.clean, "[stage left] hello [*cough*] and [two words]");
        assert!(parsed.markers.is_empty());
        // An unterminated bracket is ordinary text too.
        let parsed = parse_aituber("a [happy day").expect("parse");
        assert_eq!(parsed.clean, "a [happy day");
        assert!(parsed.markers.is_empty());
    }

    #[test]
    fn adversarial_reply_with_unknown_tag_is_refused_not_spoken() {
        let mut mode = CommentMode::new(BadTagResponder, Lines(vec![]), 1_000);
        let mut q = SpeakQueue::new(4);
        mode.on_chat(
            &ChatEvent {
                author: "ana".into(),
                text: "hi".into(),
                at_ms: 0,
            },
            &mut q,
        );
        assert!(q.is_empty());
        assert_eq!(
            mode.take_events(),
            vec![ModeEvent::LineRefused {
                error: CrosswalkError::UnknownTag("ecstatic".to_string())
            }]
        );
    }

    #[test]
    fn adversarial_empty_emotion_tag_is_skipped_not_recorded() {
        let parsed = parse_emotion("[EMOTION:]hello").expect("parse");
        assert_eq!(parsed.clean, "hello");
        assert!(parsed.markers.is_empty());
    }

    #[test]
    fn adversarial_advance_past_end_is_idempotent() {
        let deck = Deck::load(vec![slide("Only", "one slide", "")]).expect("deck");
        let mut mode = SlideMode::new(deck);
        let mut q = SpeakQueue::new(4);
        mode.begin(&mut q);
        assert!(!mode.advance(&mut q));
        assert!(!mode.advance(&mut q));
        assert!(!mode.advance(&mut q));
        // Exactly one narration and exactly one completion event.
        assert_eq!(q.len(), 1);
        assert_eq!(mode.take_events(), vec![ModeEvent::DeckCompleted]);
        assert!(mode.take_events().is_empty());
    }
    #[test]
    fn adversarial_commentary_without_frames_ticks_clean() {
        let mut mode = CommentaryMode::new(
            PlantedVision {
                fail_on: None,
                calls: 0,
            },
            100,
        );
        let mut q = SpeakQueue::new(4);
        for now in [0, 100, u64::MAX] {
            mode.tick(now, &mut q);
        }
        assert!(q.is_empty());
        assert_eq!(mode.failures(), 0);
        assert!(mode.take_events().is_empty());
    }

    #[test]
    fn adversarial_zero_capacity_queue_clamps_to_one() {
        let mut q = SpeakQueue::new(0);
        let mk = |text: &str| Utterance {
            text: text.into(),
            emotion: None,
            priority: Priority::Normal,
        };
        q.push(mk("first"));
        q.push(mk("second"));
        assert_eq!(q.dropped(), 1);
        assert_eq!(q.pop().expect("one survives").text, "second");
    }

    #[test]
    fn adversarial_slide_with_unknown_tag_refused_and_traversal_continues() {
        let deck = Deck::load(vec![
            slide("Bad", "", "[ecstatic]bad notes"),
            slide("Good", "clean body", ""),
        ])
        .expect("deck loads; tags are a narration-time concern");
        let mut mode = SlideMode::new(deck);
        let mut q = SpeakQueue::new(4);
        mode.begin(&mut q);
        assert!(q.is_empty());
        assert!(mode.advance(&mut q));
        let u = q.pop().expect("second slide still narrated");
        assert_eq!(u.text, "Good. clean body");
        assert_eq!(
            mode.take_events(),
            vec![ModeEvent::LineRefused {
                error: CrosswalkError::UnknownTag("ecstatic".to_string())
            }]
        );
    }
}
