//! Version notice (census row 1): the offline estate analogue
//! of the original's version-check mechanism, adapted from the
//! estate's extraction record (cure programme Lane E, ruling in
//! work-e.md §1).
//!
//! What the original does, per the decompile of record: a
//! singleton fetches one fixed `version.json` document; on
//! success it applies the payload and persists it to
//! `version_cache.json`; on any failure it falls back to that
//! cache, succeeding from cache when the cache holds a latest
//! version and failing only when it does not. The applied state
//! drives a title-screen update banner: visible only while the
//! build is outdated, at the title menu, not dismissed, with
//! dismissal persisted in the same cache file.
//!
//! Estate disposition (X5 doctrine, the same basis on which the
//! survey/Discord reporting surfaces were rejected): **no
//! network fetch is reproduced**. The version document and the
//! cache arrive as host-supplied text and the cache leaves as
//! text for the host to persist — the [`crate::formats0551`]
//! pattern. The two endpoint hand-offs the payload carries
//! (replay-share, error-report) are **named-exempt external
//! -service surfaces**: their values are parsed and carried as
//! data (the cache seeds the report endpoint before any fetch,
//! exactly as the original does), but nothing in the estate
//! build sends anything to them. The banner's localised label
//! table is presentation text and is not carried here; this
//! module implements the mechanism — message-key selection,
//! patch band class, the visibility predicate — and the
//! payload's own localised notes with their JA fallback.

use std::fmt;

/// The fetch lifecycle, mirroring the original's three states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchState {
    /// No fetch has resolved yet.
    Pending,
    /// A document was applied, directly or from cache.
    Success,
    /// The fetch failed and no usable cache exists.
    Failed,
}

/// The language axis the notes fallback and label selection
/// resolve over (the original's JA/EN/ZH set).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// Japanese (index 0; the fallback of record).
    Japanese,
    /// English (index 1).
    English,
    /// Chinese (index 2).
    Chinese,
}

/// The patch band class of a version document: the banner's
/// colour band, resolved from `patch_type`. Any value other
/// than `minor`/`major` — including `fix` and anything
/// unrecognised — is the default Fix band, exactly as the
/// original's colour switch falls through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchBand {
    /// `fix` and every unrecognised value.
    Fix,
    /// `minor`.
    Minor,
    /// `major`.
    Major,
}

impl PatchBand {
    /// The band for a document's `patch_type` string.
    #[must_use]
    pub fn of(patch_type: &str) -> PatchBand {
        match patch_type {
            "minor" => PatchBand::Minor,
            "major" => PatchBand::Major,
            _ => PatchBand::Fix,
        }
    }

    /// The band's patch-type name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            PatchBand::Fix => "fix",
            PatchBand::Minor => "minor",
            PatchBand::Major => "major",
        }
    }
}

/// A named parse failure of a version document or cache text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionError(pub String);

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VersionError {}

fn verr(message: impl Into<String>) -> VersionError {
    VersionError(message.into())
}

/// The parsed `version.json` payload. `release_date` is part
/// of the wire shape; the original neither applies it to any
/// property nor stores it in the cache, and neither does this
/// analogue — it is carried so the parse is complete.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionDoc {
    /// `version` — the latest published version string.
    pub version: String,
    /// `release_date` — carried, never applied (see above).
    pub release_date: String,
    /// `patch_type` — `fix` / `minor` / `major` band input.
    pub patch_type: String,
    /// `download_url` — opened by the banner's download action.
    pub download_url: String,
    /// `required` — the banner's required presentation.
    pub required: bool,
    /// `notes_ja` — release notes, Japanese.
    pub notes_ja: String,
    /// `notes_en` — release notes, English.
    pub notes_en: String,
    /// `notes_zh` — release notes, Chinese.
    pub notes_zh: String,
    /// `replay_share_endpoint` — named-exempt surface (data only).
    pub replay_share_endpoint: String,
    /// `report_endpoint` — named-exempt surface (data only).
    pub report_endpoint: String,
}

impl VersionDoc {
    /// Parse a host-supplied version document. Missing fields
    /// take their defaults and unknown fields are skipped, as
    /// the original's JSON reader does; malformed text and
    /// wrongly-typed known fields are refused by name (the
    /// original treats both as a failed fetch and falls back).
    pub fn parse(text: &str) -> Result<VersionDoc, VersionError> {
        let mut doc = VersionDoc::default();
        parse_flat_object(text, "version document", |key, cur| {
            match key {
                "version" => doc.version = cur.string()?,
                "release_date" => doc.release_date = cur.string()?,
                "patch_type" => doc.patch_type = cur.string()?,
                "download_url" => doc.download_url = cur.string()?,
                "required" => doc.required = cur.boolean()?,
                "notes_ja" => doc.notes_ja = cur.string()?,
                "notes_en" => doc.notes_en = cur.string()?,
                "notes_zh" => doc.notes_zh = cur.string()?,
                "replay_share_endpoint" => doc.replay_share_endpoint = cur.string()?,
                "report_endpoint" => doc.report_endpoint = cur.string()?,
                _ => cur.skip_value()?,
            }
            Ok(())
        })?;
        Ok(doc)
    }
}

/// The `version_cache.json` record: the last applied document
/// plus the player's dismissal, persisted by the host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionCache {
    /// `last_dismissed_version` — the latest version whose
    /// banner the player dismissed.
    pub last_dismissed_version: String,
    /// `latest_version` — the cached latest version.
    pub latest_version: String,
    /// `download_url`.
    pub download_url: String,
    /// `patch_type`.
    pub patch_type: String,
    /// `required`.
    pub required: bool,
    /// `cache_time` — UTC stamp of the successful fetch,
    /// `yyyy-MM-ddTHH:mm:ssZ`, supplied by the host (this
    /// module owns no clock).
    pub cache_time: String,
    /// `notes_ja`.
    pub notes_ja: String,
    /// `notes_en`.
    pub notes_en: String,
    /// `notes_zh`.
    pub notes_zh: String,
    /// `replay_share_endpoint` — named-exempt surface (data only).
    pub replay_share_endpoint: String,
    /// `report_endpoint` — named-exempt surface (data only).
    pub report_endpoint: String,
}

impl VersionCache {
    /// Parse host-supplied cache text, with the same reader
    /// contract as [`VersionDoc::parse`].
    pub fn parse(text: &str) -> Result<VersionCache, VersionError> {
        let mut cache = VersionCache::default();
        parse_flat_object(text, "version cache", |key, cur| {
            match key {
                "last_dismissed_version" => {
                    cache.last_dismissed_version = cur.string()?;
                }
                "latest_version" => cache.latest_version = cur.string()?,
                "download_url" => cache.download_url = cur.string()?,
                "patch_type" => cache.patch_type = cur.string()?,
                "required" => cache.required = cur.boolean()?,
                "cache_time" => cache.cache_time = cur.string()?,
                "notes_ja" => cache.notes_ja = cur.string()?,
                "notes_en" => cache.notes_en = cur.string()?,
                "notes_zh" => cache.notes_zh = cur.string()?,
                "replay_share_endpoint" => cache.replay_share_endpoint = cur.string()?,
                "report_endpoint" => cache.report_endpoint = cur.string()?,
                _ => cur.skip_value()?,
            }
            Ok(())
        })?;
        Ok(cache)
    }

    /// Serialise the cache for the host to persist, in the
    /// original's field order, pretty-printed.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\n");
        let mut first = true;
        let mut field = |out: &mut String, name: &str, raw: String| {
            if !first {
                out.push_str(",\n");
            }
            first = false;
            out.push_str("    \"");
            out.push_str(name);
            out.push_str("\": ");
            out.push_str(&raw);
        };
        field(
            &mut out,
            "last_dismissed_version",
            json_string(&self.last_dismissed_version),
        );
        field(
            &mut out,
            "latest_version",
            json_string(&self.latest_version),
        );
        field(&mut out, "download_url", json_string(&self.download_url));
        field(&mut out, "patch_type", json_string(&self.patch_type));
        field(&mut out, "required", self.required.to_string());
        field(&mut out, "cache_time", json_string(&self.cache_time));
        field(&mut out, "notes_ja", json_string(&self.notes_ja));
        field(&mut out, "notes_en", json_string(&self.notes_en));
        field(&mut out, "notes_zh", json_string(&self.notes_zh));
        field(
            &mut out,
            "replay_share_endpoint",
            json_string(&self.replay_share_endpoint),
        );
        field(
            &mut out,
            "report_endpoint",
            json_string(&self.report_endpoint),
        );
        out.push_str("\n}\n");
        out
    }
}

/// What one fetch resolution did, reported by
/// [`VersionManager::apply_fetch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchOutcome {
    /// The fetched document parsed and was applied; the cache
    /// was updated and its new text is returned for the host
    /// to persist.
    Applied,
    /// The fetch failed (or its body did not parse) and the
    /// cached document was applied instead.
    FellBackToCache,
    /// The fetch failed and no usable cache exists.
    Failed,
}

/// The version-check state machine: the original's
/// `VersionManager` semantics over host-supplied text.
#[derive(Clone, Debug)]
pub struct VersionManager {
    current_version: String,
    state: FetchState,
    latest_version: String,
    download_url: String,
    patch_type: String,
    required: bool,
    notes_ja: String,
    notes_en: String,
    notes_zh: String,
    replay_share_endpoint: String,
    report_endpoint: String,
    cache: VersionCache,
}

impl VersionManager {
    /// A manager for `current_version` with the cache loaded
    /// from host-supplied text (the cache file's contents, or
    /// `None` when no file exists). A cache text that does not
    /// parse is swallowed into an empty cache, exactly as the
    /// original's load does. The report endpoint is seeded
    /// from the cache before any fetch resolves.
    #[must_use]
    pub fn new(current_version: &str, cache_text: Option<&str>) -> VersionManager {
        let cache = cache_text
            .and_then(|text| VersionCache::parse(text).ok())
            .unwrap_or_default();
        let report_endpoint = cache.report_endpoint.clone();
        VersionManager {
            current_version: current_version.to_string(),
            state: FetchState::Pending,
            latest_version: String::new(),
            download_url: String::new(),
            patch_type: String::new(),
            required: false,
            notes_ja: String::new(),
            notes_en: String::new(),
            notes_zh: String::new(),
            replay_share_endpoint: String::new(),
            report_endpoint,
            cache,
        }
    }

    /// The fetch lifecycle state.
    #[must_use]
    pub fn state(&self) -> FetchState {
        self.state
    }

    /// The applied latest version (empty until success).
    #[must_use]
    pub fn latest_version(&self) -> &str {
        &self.latest_version
    }

    /// The applied download URL.
    #[must_use]
    pub fn download_url(&self) -> &str {
        &self.download_url
    }

    /// The applied patch type.
    #[must_use]
    pub fn patch_type(&self) -> &str {
        &self.patch_type
    }

    /// The applied required flag (the banner's red panel).
    #[must_use]
    pub fn is_required(&self) -> bool {
        self.required
    }

    /// The replay-share endpoint value (named-exempt surface:
    /// carried as data, never sent to).
    #[must_use]
    pub fn replay_share_endpoint(&self) -> &str {
        &self.replay_share_endpoint
    }

    /// The report endpoint value (named-exempt surface:
    /// carried as data, never sent to; seeded from cache).
    #[must_use]
    pub fn report_endpoint(&self) -> &str {
        &self.report_endpoint
    }

    /// The version whose banner the player last dismissed.
    #[must_use]
    pub fn last_dismissed_version(&self) -> &str {
        &self.cache.last_dismissed_version
    }

    /// The loaded cache record.
    #[must_use]
    pub fn cache(&self) -> &VersionCache {
        &self.cache
    }

    /// Resolve one fetch. `fetched` is the response body the
    /// host obtained (`Some`) or the failure (`None`); this
    /// module performs no fetch of its own. `cache_time_utc`
    /// is the host's UTC stamp in the original's
    /// `yyyy-MM-ddTHH:mm:ssZ` form, written into the cache on
    /// success. Returns the outcome and, only on
    /// [`FetchOutcome::Applied`], the cache text the host
    /// should persist.
    pub fn apply_fetch(
        &mut self,
        fetched: Option<&str>,
        cache_time_utc: &str,
    ) -> (FetchOutcome, Option<String>) {
        if let Some(text) = fetched {
            if let Ok(doc) = VersionDoc::parse(text) {
                self.apply_doc(&doc);
                self.state = FetchState::Success;
                self.cache.latest_version = doc.version.clone();
                self.cache.download_url = doc.download_url.clone();
                self.cache.patch_type = doc.patch_type.clone();
                self.cache.required = doc.required;
                self.cache.notes_ja = doc.notes_ja.clone();
                self.cache.notes_en = doc.notes_en.clone();
                self.cache.notes_zh = doc.notes_zh.clone();
                self.cache.replay_share_endpoint = doc.replay_share_endpoint.clone();
                self.cache.report_endpoint = doc.report_endpoint.clone();
                self.cache.cache_time = cache_time_utc.to_string();
                return (FetchOutcome::Applied, Some(self.cache.to_json()));
            }
        }
        (self.fallback_to_cache(), None)
    }

    fn apply_doc(&mut self, doc: &VersionDoc) {
        self.latest_version = doc.version.clone();
        self.download_url = doc.download_url.clone();
        self.patch_type = doc.patch_type.clone();
        self.required = doc.required;
        self.notes_ja = doc.notes_ja.clone();
        self.notes_en = doc.notes_en.clone();
        self.notes_zh = doc.notes_zh.clone();
        self.replay_share_endpoint = doc.replay_share_endpoint.clone();
        self.report_endpoint = doc.report_endpoint.clone();
    }

    fn fallback_to_cache(&mut self) -> FetchOutcome {
        if !self.cache.latest_version.is_empty() {
            self.latest_version = self.cache.latest_version.clone();
            self.download_url = self.cache.download_url.clone();
            self.patch_type = self.cache.patch_type.clone();
            self.required = self.cache.required;
            self.notes_ja = self.cache.notes_ja.clone();
            self.notes_en = self.cache.notes_en.clone();
            self.notes_zh = self.cache.notes_zh.clone();
            self.replay_share_endpoint = self.cache.replay_share_endpoint.clone();
            self.report_endpoint = self.cache.report_endpoint.clone();
            self.state = FetchState::Success;
            FetchOutcome::FellBackToCache
        } else {
            self.state = FetchState::Failed;
            FetchOutcome::Failed
        }
    }

    /// True only in the Success state when the current
    /// version parses below the latest (the original's
    /// `IsOutdated`).
    #[must_use]
    pub fn is_outdated(&self) -> bool {
        if self.state != FetchState::Success {
            return false;
        }
        parse_version_to_int(&self.current_version) < parse_version_to_int(&self.latest_version)
    }

    /// The applied release notes for `language`: English and
    /// Chinese fall back to the Japanese notes when their own
    /// are empty; Japanese is the default.
    #[must_use]
    pub fn localized_notes(&self, language: Language) -> &str {
        match language {
            Language::English => {
                if self.notes_en.is_empty() {
                    &self.notes_ja
                } else {
                    &self.notes_en
                }
            }
            Language::Chinese => {
                if self.notes_zh.is_empty() {
                    &self.notes_ja
                } else {
                    &self.notes_zh
                }
            }
            Language::Japanese => &self.notes_ja,
        }
    }

    /// The patch band class of the applied document.
    #[must_use]
    pub fn patch_band(&self) -> PatchBand {
        PatchBand::of(&self.patch_type)
    }

    /// Record the player's dismissal of the current latest
    /// version and return the cache text the host should
    /// persist (the original's dismissal setter saves the
    /// cache file).
    pub fn dismiss(&mut self) -> String {
        self.cache.last_dismissed_version = self.latest_version.clone();
        self.cache.to_json()
    }
}

/// The original's version arithmetic: trailing `f`
/// characters trimmed, the string split on `.`, and
/// `major * 1000 + minor` — components past the minor are
/// ignored and any component that does not parse counts 0
/// (the `int.TryParse` contract, whitespace tolerated).
#[must_use]
pub fn parse_version_to_int(version: &str) -> i64 {
    if version.is_empty() {
        return 0;
    }
    let trimmed = version.trim_end_matches('f');
    let mut parts = trimmed.split('.');
    let major = parts.next().map_or(0, parse_component);
    let minor = parts.next().map_or(0, parse_component);
    major * 1000 + minor
}

fn parse_component(text: &str) -> i64 {
    text.trim().parse::<i64>().unwrap_or(0)
}

/// The event-log line name the original appends when AutoPlay
/// auto-dismisses the banner.
pub const AUTO_DISMISS_LOG_LINE: &str = "UPDATE_NOTICE_AUTO_DISMISSED";

/// The update banner's session state and visibility rule:
/// the original's `UpdateNoticeUI` mechanism.
#[derive(Clone, Debug, Default)]
pub struct UpdateNotice {
    session_dismissed: bool,
}

impl UpdateNotice {
    /// A fresh banner state (nothing dismissed this session).
    #[must_use]
    pub fn new() -> UpdateNotice {
        UpdateNotice {
            session_dismissed: false,
        }
    }

    /// Whether the banner was dismissed this session (by the
    /// player or by AutoPlay).
    #[must_use]
    pub fn session_dismissed(&self) -> bool {
        self.session_dismissed
    }

    /// One frame under AutoPlay: when AutoPlay is active and
    /// the banner has not been dismissed, it is dismissed for
    /// the session and the caller appends
    /// [`AUTO_DISMISS_LOG_LINE`] to the event log. Returns the
    /// line name on the tick that dismisses, else `None`.
    pub fn autoplay_tick(&mut self, autoplay_active: bool) -> Option<&'static str> {
        if autoplay_active && !self.session_dismissed {
            self.session_dismissed = true;
            return Some(AUTO_DISMISS_LOG_LINE);
        }
        None
    }

    /// The visibility predicate, evaluated per frame in the
    /// original: shown iff not dismissed this session, the
    /// fetch succeeded, the build is outdated, the player is
    /// at the title menu, the TV-off transition is not busy,
    /// and the latest version is not the persisted dismissal.
    #[must_use]
    pub fn visible(
        &self,
        manager: &VersionManager,
        at_title_menu: bool,
        tv_off_busy: bool,
    ) -> bool {
        !self.session_dismissed
            && manager.state() == FetchState::Success
            && manager.is_outdated()
            && at_title_menu
            && !tv_off_busy
            && manager.latest_version() != manager.last_dismissed_version()
    }

    /// The player's dismiss action: dismisses for the session
    /// and persists the dismissal through the manager,
    /// returning the cache text for the host to write.
    pub fn dismiss(&mut self, manager: &mut VersionManager) -> String {
        self.session_dismissed = true;
        manager.dismiss()
    }

    /// The banner's message key for the manager's state:
    /// `update_required` for a required update, else
    /// `update_available`. (The label strings themselves are
    /// presentation text, resolved by the surface.)
    #[must_use]
    pub fn message_key(manager: &VersionManager) -> &'static str {
        if manager.is_required() {
            "update_required"
        } else {
            "update_available"
        }
    }
}

fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A cursor over one flat JSON object: string/bool fields the
/// caller claims by key, everything else skipped structurally.
/// The house pattern (see `save0551`'s share-index cursor),
/// written for these two document shapes.
struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    what: &'static str,
}

impl<'a> Cursor<'a> {
    fn new(text: &'a str, what: &'static str) -> Cursor<'a> {
        Cursor {
            bytes: text.as_bytes(),
            pos: 0,
            what,
        }
    }

    fn err(&self, message: impl Into<String>) -> VersionError {
        verr(format!(
            "{}: {} (byte {})",
            self.what,
            message.into(),
            self.pos
        ))
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, c: u8) -> Result<(), VersionError> {
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&c) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.err(format!("expected {:?}", char::from(c))))
        }
    }

    fn string(&mut self) -> Result<String, VersionError> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let byte = self
                .bytes
                .get(self.pos)
                .copied()
                .ok_or_else(|| self.err("unterminated string"))?;
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self
                        .bytes
                        .get(self.pos)
                        .copied()
                        .ok_or_else(|| self.err("unterminated escape"))?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => out.push(self.unicode_escape()?),
                        _ => return Err(self.err("unknown escape")),
                    }
                }
                _ => {
                    // Raw byte run up to the next quote/backslash
                    // is copied through as UTF-8 (the input is a
                    // &str, so the whole text is valid UTF-8 and
                    // a multi-byte sequence is never split: the
                    // delimiter bytes cannot occur inside one).
                    let start = self.pos - 1;
                    let mut end = self.pos;
                    while end < self.bytes.len()
                        && self.bytes[end] != b'"'
                        && self.bytes[end] != b'\\'
                    {
                        end += 1;
                    }
                    self.pos = end;
                    out.push_str(
                        std::str::from_utf8(&self.bytes[start..end])
                            .map_err(|_| self.err("invalid UTF-8 in string"))?,
                    );
                }
            }
        }
    }

    fn unicode_escape(&mut self) -> Result<char, VersionError> {
        let hi = self.hex4()?;
        if (0xD800..0xDC00).contains(&hi) {
            // A high surrogate must pair with a low one.
            if self.bytes.get(self.pos) == Some(&b'\\')
                && self.bytes.get(self.pos + 1) == Some(&b'u')
            {
                self.pos += 2;
                let lo = self.hex4()?;
                if (0xDC00..0xE000).contains(&lo) {
                    let c = 0x1_0000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                    return char::from_u32(c).ok_or_else(|| self.err("invalid surrogate pair"));
                }
            }
            return Err(self.err("lone high surrogate"));
        }
        if (0xDC00..0xE000).contains(&hi) {
            return Err(self.err("lone low surrogate"));
        }
        char::from_u32(hi).ok_or_else(|| self.err("invalid unicode escape"))
    }

    fn hex4(&mut self) -> Result<u32, VersionError> {
        let mut value: u32 = 0;
        for _ in 0..4 {
            let byte = self
                .bytes
                .get(self.pos)
                .copied()
                .ok_or_else(|| self.err("short unicode escape"))?;
            self.pos += 1;
            let digit = match byte {
                b'0'..=b'9' => u32::from(byte - b'0'),
                b'a'..=b'f' => u32::from(byte - b'a') + 10,
                b'A'..=b'F' => u32::from(byte - b'A') + 10,
                _ => return Err(self.err("bad hex digit in unicode escape")),
            };
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn boolean(&mut self) -> Result<bool, VersionError> {
        self.skip_ws();
        if self.bytes[self.pos..].starts_with(b"true") {
            self.pos += 4;
            Ok(true)
        } else if self.bytes[self.pos..].starts_with(b"false") {
            self.pos += 5;
            Ok(false)
        } else {
            Err(self.err("expected a boolean"))
        }
    }

    fn skip_value(&mut self) -> Result<(), VersionError> {
        match self.peek() {
            Some(b'"') => {
                self.string()?;
            }
            Some(b't') | Some(b'f') => {
                self.boolean()?;
            }
            Some(b'n') => {
                self.skip_ws();
                if self.bytes[self.pos..].starts_with(b"null") {
                    self.pos += 4;
                } else {
                    return Err(self.err("expected null"));
                }
            }
            Some(b'{') => {
                self.pos += 1;
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.string()?;
                    self.expect(b':')?;
                    self.skip_value()?;
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err(self.err("expected ',' or '}' in object")),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_value()?;
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err(self.err("expected ',' or ']' in array")),
                    }
                }
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => {
                self.skip_ws();
                while self.pos < self.bytes.len()
                    && matches!(
                        self.bytes[self.pos],
                        b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
                    )
                {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("unrecognised value")),
        }
        Ok(())
    }
}

/// Parse one flat JSON object, dispatching each key to
/// `claim` with the cursor positioned at its value. Trailing
/// non-whitespace after the closing brace is refused.
fn parse_flat_object(
    text: &str,
    what: &'static str,
    mut claim: impl FnMut(&str, &mut Cursor<'_>) -> Result<(), VersionError>,
) -> Result<(), VersionError> {
    let mut cur = Cursor::new(text, what);
    cur.expect(b'{')?;
    if cur.peek() == Some(b'}') {
        cur.pos += 1;
    } else {
        loop {
            let key = cur.string()?;
            cur.expect(b':')?;
            claim(&key, &mut cur)?;
            match cur.peek() {
                Some(b',') => {
                    cur.pos += 1;
                }
                Some(b'}') => {
                    cur.pos += 1;
                    break;
                }
                _ => return Err(cur.err("expected ',' or '}'")),
            }
        }
    }
    cur.skip_ws();
    if cur.pos != cur.bytes.len() {
        return Err(cur.err("trailing content after the object"));
    }
    Ok(())
}

#[cfg(test)]
mod version_gate {
    use super::*;

    const DOC: &str = r#"{
        "version": "0.560",
        "release_date": "2026-01-01",
        "patch_type": "minor",
        "download_url": "https://example.invalid/dl",
        "required": false,
        "notes_ja": "JA notes",
        "notes_en": "EN notes",
        "notes_zh": "ZH notes",
        "replay_share_endpoint": "https://example.invalid/share",
        "report_endpoint": "https://example.invalid/report"
    }"#;

    const STAMP: &str = "2026-12-25T00:00:00Z";

    fn outdated_manager() -> VersionManager {
        let mut vm = VersionManager::new("0.551", None);
        let (outcome, _) = vm.apply_fetch(Some(DOC), STAMP);
        assert_eq!(outcome, FetchOutcome::Applied);
        vm
    }

    // -- version arithmetic KATs (the decompiled formula) ----

    #[test]
    fn parse_version_arithmetic() {
        assert_eq!(parse_version_to_int(""), 0);
        assert_eq!(parse_version_to_int("0.551"), 551);
        assert_eq!(parse_version_to_int("0.470"), 470);
        assert_eq!(parse_version_to_int("1.0f"), 1000);
        assert_eq!(parse_version_to_int("0.551f"), 551);
        // TrimEnd('f') trims every trailing f.
        assert_eq!(parse_version_to_int("1.0ff"), 1000);
        assert_eq!(parse_version_to_int("f"), 0);
        assert_eq!(parse_version_to_int("2"), 2000);
        // Components past the minor are ignored.
        assert_eq!(parse_version_to_int("1.2.3"), 1002);
        // Unparseable components count 0.
        assert_eq!(parse_version_to_int("x.y"), 0);
        assert_eq!(parse_version_to_int("1.x"), 1000);
        assert_eq!(parse_version_to_int("10.25"), 10025);
    }

    // -- the fallback matrix ----------------------------------

    #[test]
    fn fetch_success_applies_and_writes_the_cache() {
        let mut vm = VersionManager::new("0.551", None);
        assert_eq!(vm.state(), FetchState::Pending);
        let (outcome, cache_text) = vm.apply_fetch(Some(DOC), STAMP);
        assert_eq!(outcome, FetchOutcome::Applied);
        assert_eq!(vm.state(), FetchState::Success);
        assert_eq!(vm.latest_version(), "0.560");
        assert_eq!(vm.download_url(), "https://example.invalid/dl");
        assert_eq!(vm.patch_type(), "minor");
        assert!(!vm.is_required());
        assert!(vm.is_outdated());
        let cache = VersionCache::parse(&cache_text.expect("cache text")).expect("cache parses");
        assert_eq!(cache.latest_version, "0.560");
        assert_eq!(cache.cache_time, STAMP);
        assert_eq!(cache.notes_en, "EN notes");
        assert_eq!(cache.report_endpoint, "https://example.invalid/report");
        assert_eq!(cache.last_dismissed_version, "");
    }

    #[test]
    fn fetch_failure_with_cache_succeeds_from_cache() {
        let mut first = VersionManager::new("0.551", None);
        let (_, cache_text) = first.apply_fetch(Some(DOC), STAMP);
        let cache_text = cache_text.expect("cache text");

        let mut vm = VersionManager::new("0.551", Some(&cache_text));
        // The report endpoint is seeded from cache before any
        // fetch resolves (the original's LoadCache behaviour).
        assert_eq!(vm.report_endpoint(), "https://example.invalid/report");
        let (outcome, written) = vm.apply_fetch(None, STAMP);
        assert_eq!(outcome, FetchOutcome::FellBackToCache);
        assert_eq!(written, None);
        assert_eq!(vm.state(), FetchState::Success);
        assert_eq!(vm.latest_version(), "0.560");
        assert!(vm.is_outdated());
    }

    #[test]
    fn fetch_failure_without_cache_fails() {
        let mut vm = VersionManager::new("0.551", None);
        let (outcome, _) = vm.apply_fetch(None, STAMP);
        assert_eq!(outcome, FetchOutcome::Failed);
        assert_eq!(vm.state(), FetchState::Failed);
        assert!(!vm.is_outdated());
    }

    #[test]
    fn unparseable_fetch_body_falls_back_like_a_failure() {
        let mut first = VersionManager::new("0.551", None);
        let (_, cache_text) = first.apply_fetch(Some(DOC), STAMP);
        let cache_text = cache_text.expect("cache text");

        let mut vm = VersionManager::new("0.551", Some(&cache_text));
        let (outcome, _) = vm.apply_fetch(Some("{not json"), STAMP);
        assert_eq!(outcome, FetchOutcome::FellBackToCache);
        assert_eq!(vm.latest_version(), "0.560");

        let mut bare = VersionManager::new("0.551", None);
        let (outcome, _) = bare.apply_fetch(Some("{not json"), STAMP);
        assert_eq!(outcome, FetchOutcome::Failed);
    }

    #[test]
    fn cache_with_empty_latest_does_not_save_a_failed_fetch() {
        let cache = VersionCache::default().to_json();
        let mut vm = VersionManager::new("0.551", Some(&cache));
        let (outcome, _) = vm.apply_fetch(None, STAMP);
        assert_eq!(outcome, FetchOutcome::Failed);
    }

    #[test]
    fn unparseable_cache_text_loads_as_empty() {
        let mut vm = VersionManager::new("0.551", Some("garbage"));
        assert_eq!(vm.report_endpoint(), "");
        let (outcome, _) = vm.apply_fetch(None, STAMP);
        assert_eq!(outcome, FetchOutcome::Failed);
    }

    #[test]
    fn equal_or_older_latest_is_not_outdated() {
        let mut vm = VersionManager::new("0.560", None);
        vm.apply_fetch(Some(DOC), STAMP);
        assert!(!vm.is_outdated());
        let mut vm = VersionManager::new("1.0f", None);
        vm.apply_fetch(Some(DOC), STAMP);
        assert!(!vm.is_outdated());
    }

    // -- notes fallback and band class ------------------------

    #[test]
    fn localized_notes_fall_back_to_japanese() {
        let mut vm = VersionManager::new("0.551", None);
        vm.apply_fetch(Some(DOC), STAMP);
        assert_eq!(vm.localized_notes(Language::Japanese), "JA notes");
        assert_eq!(vm.localized_notes(Language::English), "EN notes");
        assert_eq!(vm.localized_notes(Language::Chinese), "ZH notes");

        let sparse = DOC
            .replace("\"EN notes\"", "\"\"")
            .replace("\"ZH notes\"", "\"\"");
        let mut vm = VersionManager::new("0.551", None);
        vm.apply_fetch(Some(&sparse), STAMP);
        assert_eq!(vm.localized_notes(Language::English), "JA notes");
        assert_eq!(vm.localized_notes(Language::Chinese), "JA notes");
    }

    #[test]
    fn patch_band_classes() {
        assert_eq!(PatchBand::of("fix"), PatchBand::Fix);
        assert_eq!(PatchBand::of("minor"), PatchBand::Minor);
        assert_eq!(PatchBand::of("major"), PatchBand::Major);
        // The original's switch falls through to the fix band.
        assert_eq!(PatchBand::of("hotfix"), PatchBand::Fix);
        assert_eq!(PatchBand::of(""), PatchBand::Fix);
        let vm = outdated_manager();
        assert_eq!(vm.patch_band(), PatchBand::Minor);
        assert_eq!(UpdateNotice::message_key(&vm), "update_available");
    }

    #[test]
    fn required_document_uses_the_required_message() {
        let doc = DOC.replace("\"required\": false", "\"required\": true");
        let mut vm = VersionManager::new("0.551", None);
        vm.apply_fetch(Some(&doc), STAMP);
        assert!(vm.is_required());
        assert_eq!(UpdateNotice::message_key(&vm), "update_required");
    }

    // -- the visibility predicate -----------------------------

    #[test]
    fn visibility_predicate_matrix() {
        let vm = outdated_manager();
        let notice = UpdateNotice::new();
        assert!(notice.visible(&vm, true, false));
        // Not at the title menu.
        assert!(!notice.visible(&vm, false, false));
        // TV-off transition busy.
        assert!(!notice.visible(&vm, true, true));
        // A pending manager never shows the banner.
        let pending = VersionManager::new("0.551", None);
        assert!(!notice.visible(&pending, true, false));
        // An up-to-date build never shows it.
        let mut current = VersionManager::new("0.560", None);
        current.apply_fetch(Some(DOC), STAMP);
        assert!(!notice.visible(&current, true, false));
    }

    #[test]
    fn autoplay_auto_dismisses_once_and_hides() {
        let vm = outdated_manager();
        let mut notice = UpdateNotice::new();
        assert_eq!(notice.autoplay_tick(false), None);
        assert!(notice.visible(&vm, true, false));
        assert_eq!(notice.autoplay_tick(true), Some(AUTO_DISMISS_LOG_LINE));
        assert_eq!(AUTO_DISMISS_LOG_LINE, "UPDATE_NOTICE_AUTO_DISMISSED");
        assert!(notice.session_dismissed());
        assert!(!notice.visible(&vm, true, false));
        // The auto-dismiss fires once per session.
        assert_eq!(notice.autoplay_tick(true), None);
    }

    #[test]
    fn dismiss_persists_and_a_newer_version_reopens() {
        let mut vm = outdated_manager();
        let mut notice = UpdateNotice::new();
        let cache_text = notice.dismiss(&mut vm);
        assert!(notice.session_dismissed());
        assert_eq!(vm.last_dismissed_version(), "0.560");

        // A fresh session over the persisted cache: the same
        // latest version stays dismissed via the persisted
        // comparison, with no session dismissal involved.
        let mut vm2 = VersionManager::new("0.551", Some(&cache_text));
        let (outcome, _) = vm2.apply_fetch(None, STAMP);
        assert_eq!(outcome, FetchOutcome::FellBackToCache);
        let fresh_notice = UpdateNotice::new();
        assert!(!fresh_notice.visible(&vm2, true, false));

        // A newer document is a different latest version: the
        // banner may show again.
        let newer = DOC.replace("0.560", "0.570");
        let (outcome, _) = vm2.apply_fetch(Some(&newer), STAMP);
        assert_eq!(outcome, FetchOutcome::Applied);
        assert!(fresh_notice.visible(&vm2, true, false));
    }

    // -- document reader contract -----------------------------

    #[test]
    fn document_reader_skips_unknown_nested_fields() {
        let text = r#"{"extra": {"a": [1, 2, {"b": "c"}]}, "version": "1.0", "required": true}"#;
        let doc = VersionDoc::parse(text).expect("parses");
        assert_eq!(doc.version, "1.0");
        assert!(doc.required);
        assert_eq!(doc.patch_type, "");
    }

    #[test]
    fn document_reader_refuses_wrong_types_and_garbage() {
        assert!(VersionDoc::parse("{\"version\": 3}").is_err());
        assert!(VersionDoc::parse("{\"required\": \"yes\"}").is_err());
        assert!(VersionDoc::parse("{").is_err());
        assert!(VersionDoc::parse("{} trailing").is_err());
        assert!(VersionDoc::parse("").is_err());
    }

    #[test]
    fn cache_json_round_trips() {
        let mut vm = outdated_manager();
        let text = vm.dismiss();
        let cache = VersionCache::parse(&text).expect("cache parses");
        assert_eq!(cache.latest_version, "0.560");
        assert_eq!(cache.last_dismissed_version, "0.560");
        assert_eq!(cache.cache_time, STAMP);
        assert_eq!(cache.to_json(), text);
    }
}
