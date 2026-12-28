//! The frozen `torogao-vn/1` script document: the seam between
//! the importer and the core. Canonical JSON (written through
//! torogao-format's canonical writer, like the runtime's save
//! envelope), content-hashed; saves bind to the hash (D-467).
//!
//! The program is FLAT: one statement vector, labels resolved to
//! indices at import. Structured source constructs (if-chains,
//! menus) compile to jumps at import, so the interpreter is a
//! small pc machine and a statement index is a complete,
//! hashable position.

use crate::expr::Expr;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The format name and version. A future format is a
/// deliberate, gated act, like every entry in torogao-format's
/// versioned-format registry.
pub const SCRIPT_FORMAT: &str = "torogao-vn/1";

/// One statement in the flat program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stmt {
    /// A label entry point (no-op at run time; keeps the current
    /// label name and the transcript readable).
    Label {
        /// The label's name.
        name: String,
    },
    /// A line of dialogue or narration. `speaker` is a character
    /// id; `None` is narration. `extend` appends to the previous
    /// line instead of opening a new one (Ren'Py `extend`).
    Say {
        /// Character id, or None for narration.
        speaker: Option<String>,
        /// The raw text, with `[expr]` interpolation evaluated
        /// at run time.
        text: String,
        /// True for Ren'Py `extend`.
        extend: bool,
    },
    /// Replace the stage background (and clear sprites, as
    /// Ren'Py `scene` does).
    Scene {
        /// The image name.
        image: String,
        /// The transition name, if any (data for shells).
        transition: Option<String>,
    },
    /// Show an image on the stage.
    Show {
        /// The image name (its first word is the hide tag).
        image: String,
        /// The position anchor name, if any (data for shells).
        at: Option<String>,
        /// The transition name, if any.
        transition: Option<String>,
    },
    /// Hide the shown image with this tag.
    Hide {
        /// The image tag.
        tag: String,
        /// The transition name, if any.
        transition: Option<String>,
    },
    /// Show a named screen (overlay state only in v1; screens
    /// are the front-end gap G-T12's surface).
    ShowScreen {
        /// The screen name.
        name: String,
    },
    /// Hide a named screen.
    HideScreen {
        /// The screen name.
        name: String,
    },
    /// A standalone `with` transition marker (presentation data).
    With {
        /// The transition name.
        transition: String,
    },
    /// Start a file on an audio channel.
    Play {
        /// The channel (`music`, `sound`, `voice`, or a title's
        /// own channel name).
        channel: String,
        /// The file path as written in the source.
        file: String,
    },
    /// Queue a file on an audio channel.
    Queue {
        /// The channel.
        channel: String,
        /// The file path.
        file: String,
    },
    /// Stop an audio channel.
    Stop {
        /// The channel.
        channel: String,
    },
    /// A voice file for the current line.
    Voice {
        /// The file path.
        file: String,
    },
    /// A pause (interaction point when it carries a duration
    /// the player must wait through; the headless core treats
    /// every pause as an interaction point).
    Pause {
        /// Duration in milliseconds; None for a bare `pause`
        /// (wait for a click).
        milli: Option<i64>,
    },
    /// The dialogue window mode (`show`, `hide`, `auto`).
    Window {
        /// The mode name.
        mode: String,
    },
    /// `$ name = expr` (also `persistent.<name>` and
    /// aug-assignments, desugared at import).
    SetVar {
        /// The store path (`name` or `persistent.name`).
        name: String,
        /// The value expression.
        expr: Expr,
    },
    /// `$ name[index] = expr`.
    IndexSet {
        /// The variable name holding the container.
        name: String,
        /// The index expression.
        index: Expr,
        /// The value expression.
        expr: Expr,
    },
    /// `$ name.append(expr)` / `$ name.remove(expr)`.
    ListOp {
        /// The variable name holding the list.
        name: String,
        /// True for append, false for remove.
        append: bool,
        /// The element expression.
        expr: Expr,
    },
    /// A call to the estate host-function table (see
    /// [`crate::import`]'s documentation of the table). Anything
    /// outside the table refused at import.
    HostCall {
        /// The host function name.
        name: String,
        /// Argument expressions.
        args: Vec<Expr>,
    },
    /// `$ var = renpy.input(prompt, default=...)`: an
    /// interaction point that stores entered text.
    Input {
        /// The variable the text lands in.
        var: String,
        /// The prompt text (may be empty).
        prompt: String,
        /// The default value expression, evaluated at the
        /// input point (what pressing enter yields).
        default: Expr,
    },
    /// A choice point. Choice bodies are compiled inline after
    /// the menu (each ends with a jump to `after`); `body` is
    /// the flat index of the body's first statement.
    Menu {
        /// The choices whose conditions hold, in source order.
        choices: Vec<MenuChoice>,
        /// The flat index of the first statement after the
        /// whole menu construct. Bodies are laid out between
        /// the menu and this index, so the continuation is
        /// NOT the next statement: a menu with no available
        /// choice is skipped to here.
        after: usize,
    },
    /// Jump to a flat index if the expression is falsy.
    JumpIfFalse {
        /// The condition.
        expr: Expr,
        /// The target index.
        target: usize,
    },
    /// Unconditional jump to a flat index.
    Jump {
        /// The target index.
        target: usize,
    },
    /// Call: push the return index, jump.
    Call {
        /// The target index.
        target: usize,
    },
    /// Return from a call; at call depth 0, the game ends.
    Return,
}

/// One menu choice in a [`Stmt::Menu`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuChoice {
    /// The caption text (interpolated at run time).
    pub caption: String,
    /// The availability condition, if the source guarded the
    /// choice with `if`.
    pub condition: Option<Expr>,
    /// The flat index of the choice body's first statement.
    pub body: usize,
}

/// A character definition: id → display name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterDef {
    /// The display name (may itself carry interpolation).
    pub display: String,
    /// Whether this is an NVL-kind character (an
    /// `NVLCharacter`, a `kind="nvl"` definition, or a
    /// character the title's own phone calls pass as a
    /// message speaker). NVL lines spoken while a phone
    /// conversation is current join that conversation.
    #[serde(default)]
    pub nvl: bool,
}

/// An image definition: what a stage name resolves to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageDef {
    /// The backing file, relative to the game's root, when the
    /// name resolves to one file in the source tree. `None` =
    /// unresolved in the source copy (named, never guessed).
    pub file: Option<String>,
    /// For a `Movie(...)` definition: the movie file.
    pub movie: Option<String>,
}

/// One action target of a screen: a label the screen's
/// buttons can jump or call to (from `Jump("…")` /
/// `Call("…")` actions in the screen definition). At an
/// indefinite pause, the shown screens' targets are the
/// interaction — the point-and-click hub mechanism.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenTarget {
    /// The target label name.
    pub label: String,
    /// True for a `Call` action, false for `Jump`.
    pub call: bool,
}

/// The script document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    /// The format name; must equal [`SCRIPT_FORMAT`].
    pub format: String,
    /// The title's name (the source tree's directory name).
    pub title: String,
    /// Character id → definition.
    pub characters: BTreeMap<String, CharacterDef>,
    /// Image name → definition.
    pub images: BTreeMap<String, ImageDef>,
    /// `define NAME = <expr>` assignments (non-Character),
    /// evaluated at genesis in import order.
    pub defines: Vec<(String, Expr)>,
    /// `default NAME = <expr>` assignments, evaluated at
    /// genesis after the defines, in import order.
    pub defaults: Vec<(String, Expr)>,
    /// The flat program.
    pub program: Vec<Stmt>,
    /// Label name → flat index of its first statement (the
    /// index of its [`Stmt::Label`] marker).
    pub labels: BTreeMap<String, usize>,
    /// Screen name → its action targets, in definition
    /// order. Screens without `Jump`/`Call` actions are
    /// absent (pure overlay state).
    #[serde(default)]
    pub screens: BTreeMap<String, Vec<ScreenTarget>>,
    /// SHA-256 of the canonical text with this field emptied;
    /// binds saves and playthrough records to this exact script.
    pub content_hash: String,
}

impl Script {
    /// The canonical text form (the hash field is carried, not
    /// recomputed).
    #[must_use]
    pub fn to_text(&self) -> String {
        let value = serde_json::to_value(self).unwrap_or(serde_json::Value::Null);
        torogao_format::jsonfmt::to_d_json(&value)
    }

    /// Computes the content hash over the canonical text with
    /// the hash field emptied.
    #[must_use]
    pub fn compute_hash(&self) -> String {
        let mut bare = self.clone();
        bare.content_hash = String::new();
        torogao_runtime::Hash::sha256(bare.to_text().as_bytes()).0
    }

    /// Parses a script document and verifies its format stamp
    /// and content hash.
    ///
    /// # Errors
    ///
    /// Returns a named refusal when the text does not parse,
    /// names a different format, or fails its content hash.
    pub fn from_text(text: &str) -> Result<Self, String> {
        let script: Script =
            serde_json::from_str(text).map_err(|e| format!("script does not parse: {e}"))?;
        if script.format != SCRIPT_FORMAT {
            return Err(format!(
                "script format is '{}', this build reads '{SCRIPT_FORMAT}'",
                script.format
            ));
        }
        let computed = script.compute_hash();
        if computed != script.content_hash {
            return Err(format!(
                "script content hash mismatch: document claims {}, computed {computed}",
                script.content_hash
            ));
        }
        if !script.labels.contains_key("start") {
            return Err("script has no 'start' label".to_string());
        }
        Ok(script)
    }
}
