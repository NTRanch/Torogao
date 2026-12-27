//! The front-end state machine: title menu, settings,
//! save/load picker, gallery, the in-game system menu, and
//! the run itself, over one hosted [`Session`].
//!
//! Input is the runtime [`Command`] vocabulary; output is a
//! [`FrontView`] view model. Only in-game inputs (Confirm on a
//! line, a choice selection) ever step the session — menu
//! navigation is host-side and leaves the Tier-1 hash chain
//! untouched, so the chain records play, never browsing.

use std::path::{Path, PathBuf};

use serde::Serialize;
use torogao_author::Refusal;
use torogao_author::game::expr::eval_condition;
use torogao_author::game::model::{GalleryUnlock, Game};
use torogao_author::game::state::GameState;
use torogao_author::model::Project;
use torogao_runtime::command::{Command, Key};
use torogao_runtime::host::author_game::InterpreterCore;
use torogao_runtime::session::Session;

use crate::saves::SaveSlots;
use crate::settings::Settings;

/// One selectable row in a [`FrontView`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FrontItem {
    /// Stable item id (pointer taps name it).
    pub id: String,
    /// The row's label.
    pub label: String,
    /// Whether the row can be activated.
    pub enabled: bool,
    /// Whether the row holds the selection.
    pub selected: bool,
}

/// The view model a shell renders after each input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FrontView {
    /// Screen name: title, settings, system, picker, gallery,
    /// gallery_detail, game, choice, ended.
    pub screen: String,
    /// The screen's heading.
    pub heading: String,
    /// Selectable rows, in presentation order.
    pub items: Vec<FrontItem>,
    /// Non-selectable text lines (dialogue, metadata).
    pub detail: Vec<String>,
    /// A transient notice (save confirmations, load failures).
    pub notice: Option<String>,
    /// The host should quit.
    pub quit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Title,
    Settings,
    SystemMenu,
    Picker(PickerMode),
    Gallery,
    GalleryDetail,
    InGame,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickerMode {
    Save,
    Load,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReturnTo {
    Title,
    SystemMenu,
}

#[derive(Clone, Debug)]
struct PendingOption {
    id: String,
    label: String,
    enabled: bool,
}

#[derive(Clone, Debug)]
struct PendingChoice {
    id: String,
    options: Vec<PendingOption>,
}

/// A running front-end over one loaded AUTH-G project.
pub struct FrontEnd {
    project: Project,
    project_sha256: String,
    title: String,
    seed: i64,
    /// A genesis core kept only to evaluate gallery unlocks
    /// when no run is live (its state is the genesis state).
    eval_core: InterpreterCore,
    session: Option<Session<InterpreterCore>>,
    settings: Settings,
    settings_path: PathBuf,
    slots: SaveSlots,
    screen: Screen,
    settings_return: ReturnTo,
    picker_return: ReturnTo,
    detail_entry: Option<String>,
    selection: usize,
    last_line: Option<String>,
    pending: Option<PendingChoice>,
    notice: Option<String>,
    quit: bool,
}

impl FrontEnd {
    /// Builds the front-end over a loaded project. `home` is
    /// the front-end home (settings + save slots live there).
    ///
    /// # Errors
    ///
    /// Returns the interpreter's refusal when the project
    /// carries no interpretable game section.
    pub fn new(
        project: Project,
        project_sha256: String,
        home: &Path,
        seed: i64,
    ) -> Result<Self, Refusal> {
        let eval_core = InterpreterCore::new(project.clone(), project_sha256.clone(), seed)?;
        let title = project.header.name.clone();
        Ok(Self {
            project,
            project_sha256,
            title,
            seed,
            eval_core,
            session: None,
            settings: Settings::load(&Settings::path_in(home)),
            settings_path: Settings::path_in(home),
            slots: SaveSlots::in_home(home),
            screen: Screen::Title,
            settings_return: ReturnTo::Title,
            picker_return: ReturnTo::Title,
            detail_entry: None,
            selection: 0,
            last_line: None,
            pending: None,
            notice: None,
            quit: false,
        })
    }

    /// The live session, when a run exists (gates and replay
    /// harnesses read its op log and hash chain here).
    #[must_use]
    pub fn session(&self) -> Option<&Session<InterpreterCore>> {
        self.session.as_ref()
    }

    /// The current settings.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    fn game(&self) -> &Game {
        self.project
            .game
            .as_ref()
            .expect("a front-end project always carries a game section")
    }

    fn content(&self, id: &str) -> String {
        self.project
            .content
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.text.clone())
            .unwrap_or_else(|| format!("<missing content {id}>"))
    }

    fn speaker_name(&self, speaker: &str) -> String {
        if let Some(character) = self.game().characters.iter().find(|c| c.id == speaker) {
            return self.content(&character.name_ref);
        }
        speaker.to_string()
    }

    /// The state gallery unlocks evaluate against: the live
    /// run's state when one exists, else genesis.
    fn eval_state(&self) -> &GameState {
        match &self.session {
            Some(session) => session.core().state(),
            None => self.eval_core.state(),
        }
    }

    fn entry_unlocked(&self, entry_id: &str) -> bool {
        let game = self.game();
        let Some(entry) = game.gallery_entries.iter().find(|e| e.id == entry_id) else {
            return false;
        };
        match &entry.unlock {
            GalleryUnlock::Condition(condition) => {
                eval_condition(game, self.eval_state(), condition).unwrap_or(false)
            }
            // No interpreter mechanism can set an effect unlock
            // (finding F2): it reports locked, honestly.
            GalleryUnlock::Effect => false,
        }
    }

    // ---- view derivation ------------------------------------

    fn raw_items(&self) -> Vec<(String, String, bool)> {
        // (id, label, enabled)
        match self.screen {
            Screen::Title => vec![
                ("new_game".into(), "New Game".into(), true),
                (
                    "continue".into(),
                    "Continue".into(),
                    self.slots.any_occupied(),
                ),
                ("gallery".into(), "Gallery".into(), true),
                ("settings".into(), "Settings".into(), true),
                ("quit".into(), "Quit".into(), true),
            ],
            Screen::Settings => vec![
                (
                    "text_speed".into(),
                    format!("Text speed: {}", self.settings.text_speed.label()),
                    true,
                ),
                (
                    "master_volume".into(),
                    format!("Master volume: {}", self.settings.master_volume),
                    true,
                ),
                (
                    "fullscreen".into(),
                    format!(
                        "Fullscreen: {}",
                        if self.settings.fullscreen {
                            "on"
                        } else {
                            "off"
                        }
                    ),
                    true,
                ),
                ("back".into(), "Back".into(), true),
            ],
            Screen::SystemMenu => vec![
                ("save".into(), "Save".into(), true),
                ("load".into(), "Load".into(), true),
                ("settings".into(), "Settings".into(), true),
                ("resume".into(), "Resume".into(), true),
                ("to_title".into(), "Return to title".into(), true),
            ],
            Screen::Picker(mode) => {
                let mut rows: Vec<(String, String, bool)> = self
                    .slots
                    .list()
                    .iter()
                    .map(|info| {
                        (
                            format!("slot_{}", info.slot),
                            info.label(),
                            mode == PickerMode::Save || info.occupied(),
                        )
                    })
                    .collect();
                rows.push(("back".into(), "Back".into(), true));
                rows
            }
            Screen::Gallery => self
                .game()
                .gallery_entries
                .iter()
                .map(|entry| {
                    let unlocked = self.entry_unlocked(&entry.id);
                    (
                        entry.id.clone(),
                        format!(
                            "{} — {}",
                            entry.id,
                            if unlocked { "Unlocked" } else { "Locked" }
                        ),
                        unlocked,
                    )
                })
                .collect(),
            Screen::GalleryDetail => vec![("back".into(), "Back".into(), true)],
            Screen::InGame => {
                if let Some(pending) = &self.pending {
                    pending
                        .options
                        .iter()
                        .map(|o| (o.id.clone(), o.label.clone(), o.enabled))
                        .collect()
                } else if self.run_line().is_none() {
                    vec![("to_title".into(), "Return to title".into(), true)]
                } else {
                    Vec::new()
                }
            }
            Screen::Ended => vec![("to_title".into(), "Return to title".into(), true)],
        }
    }

    fn run_line(&self) -> Option<String> {
        self.session
            .as_ref()
            .and_then(|s| s.core().state().line.clone())
    }

    fn run_scene(&self) -> Option<String> {
        self.session
            .as_ref()
            .and_then(|s| s.core().state().current_scene.clone())
    }

    fn line_text(&self, line_id: &str) -> Option<String> {
        let line = self.game().dialogue.iter().find(|l| l.id == line_id)?;
        Some(format!(
            "{}: {}",
            self.speaker_name(&line.speaker),
            self.content(&line.text_ref)
        ))
    }

    /// The current view model.
    #[must_use]
    pub fn view(&self) -> FrontView {
        let items: Vec<FrontItem> = self
            .raw_items()
            .into_iter()
            .enumerate()
            .map(|(i, (id, label, enabled))| FrontItem {
                id,
                label,
                enabled,
                selected: i == self.selection,
            })
            .collect();
        let (screen, heading, detail) = match self.screen {
            Screen::Title => {
                let mut detail = Vec::new();
                if let Some(session) = &self.session {
                    detail.push(format!("A run is in progress — tick {}", session.tick()));
                }
                ("title".to_string(), self.title.clone(), detail)
            }
            Screen::Settings => ("settings".to_string(), "Settings".to_string(), Vec::new()),
            Screen::SystemMenu => ("system".to_string(), "Menu".to_string(), Vec::new()),
            Screen::Picker(PickerMode::Save) => {
                ("picker".to_string(), "Save game".to_string(), Vec::new())
            }
            Screen::Picker(PickerMode::Load) => {
                ("picker".to_string(), "Load game".to_string(), Vec::new())
            }
            Screen::Gallery => {
                let total = self.game().gallery_entries.len();
                let unlocked = self
                    .game()
                    .gallery_entries
                    .iter()
                    .filter(|e| self.entry_unlocked(&e.id))
                    .count();
                (
                    "gallery".to_string(),
                    "Gallery".to_string(),
                    vec![format!("{unlocked} of {total} unlocked")],
                )
            }
            Screen::GalleryDetail => {
                let mut detail = Vec::new();
                if let Some(id) = &self.detail_entry
                    && let Some(entry) = self.game().gallery_entries.iter().find(|e| &e.id == id)
                {
                    detail.push(format!("Category: {}", entry.category));
                    detail.push(format!("Scene: {}", entry.replay_scene));
                    if let Some(text) = self.line_text(&entry.replay_line) {
                        detail.push(text);
                    }
                }
                (
                    "gallery_detail".to_string(),
                    self.detail_entry.clone().unwrap_or_default(),
                    detail,
                )
            }
            Screen::InGame => {
                let state = self.session.as_ref().map(|s| s.core().state());
                let mut detail = Vec::new();
                if let Some(state) = state {
                    detail.push(format!("Tick {} · Day {}", state.tick, state.day));
                }
                if let Some(scene) = self.run_scene()
                    && let Some(def) = self.game().scenes.iter().find(|s| s.id == scene)
                    && let Some(backdrop) = &def.backdrop
                {
                    detail.push(format!("Backdrop: {backdrop}"));
                }
                if self.pending.is_some() {
                    if let Some(last) = &self.last_line
                        && let Some(text) = self.line_text(last)
                    {
                        detail.push(text);
                    }
                    (
                        "choice".to_string(),
                        self.run_scene().unwrap_or_default(),
                        detail,
                    )
                } else if let Some(line) = self.run_line() {
                    if let Some(text) = self.line_text(&line) {
                        detail.push(text);
                    }
                    (
                        "game".to_string(),
                        self.run_scene().unwrap_or_default(),
                        detail,
                    )
                } else {
                    detail.push("(The scene rests.)".to_string());
                    (
                        "game".to_string(),
                        self.run_scene().unwrap_or_default(),
                        detail,
                    )
                }
            }
            Screen::Ended => {
                let mut detail = Vec::new();
                if let Some(session) = &self.session
                    && let Some(ending_id) = &session.core().state().ending
                    && let Some(ending) = self.game().endings.iter().find(|e| &e.id == ending_id)
                {
                    let epilogue = ending.epilogue_scene.clone();
                    for line in self.game().dialogue.iter().filter(|l| l.scene == epilogue) {
                        if let Some(text) = self.line_text(&line.id) {
                            detail.push(text);
                        }
                    }
                }
                ("ended".to_string(), "The End".to_string(), detail)
            }
        };
        FrontView {
            screen,
            heading,
            items,
            detail,
            notice: self.notice.clone(),
            quit: self.quit,
        }
    }

    // ---- run lifecycle --------------------------------------

    fn fresh_session(&self) -> Result<Session<InterpreterCore>, Refusal> {
        let core =
            InterpreterCore::new(self.project.clone(), self.project_sha256.clone(), self.seed)?;
        Ok(Session::new(core))
    }

    fn start_new_game(&mut self) {
        match self.fresh_session() {
            Ok(session) => {
                self.session = Some(session);
                self.last_line = None;
                self.pending = None;
                self.sync_run();
            }
            Err(e) => {
                self.notice = Some(format!("Cannot start: {e}"));
            }
        }
    }

    /// Re-derives the run screen after a step, load, or start:
    /// ending → Ended; line exhausted → the pending choice (if
    /// the last line's text ref names one) or the resting game
    /// screen; otherwise the game screen on the current line.
    fn sync_run(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        let state = session.core().state();
        if state.ending.is_some() {
            self.pending = None;
            self.screen = Screen::Ended;
            self.selection = 0;
            return;
        }
        if let Some(line) = &state.line {
            self.last_line = Some(line.clone());
            self.pending = None;
            self.screen = Screen::InGame;
            self.selection = 0;
            return;
        }
        self.pending = self.derive_pending();
        self.screen = Screen::InGame;
        self.selection = 0;
    }

    /// The pending choice for an exhausted line chain: the
    /// current scene's choice whose prompt content id equals
    /// the last presented line's text ref, with its options'
    /// visibility and enablement evaluated live.
    fn derive_pending(&self) -> Option<PendingChoice> {
        let session = self.session.as_ref()?;
        let state = session.core().state();
        let scene = state.current_scene.as_ref()?;
        let last = self.last_line.as_ref()?;
        let last_ref = &self
            .game()
            .dialogue
            .iter()
            .find(|l| &l.id == last)?
            .text_ref;
        let mut matches = self
            .game()
            .choices
            .iter()
            .filter(|c| &c.scene == scene && c.prompt_line.as_ref() == Some(last_ref));
        let choice = matches.next()?;
        if matches.next().is_some() {
            return None; // ambiguous prompts: no honest pending choice
        }
        let game = self.game();
        let mut options = Vec::new();
        for option in &choice.options {
            let visible = match &option.visible_if {
                Some(condition) => eval_condition(game, state, condition).unwrap_or(false),
                None => true,
            };
            if !visible {
                continue;
            }
            let enabled = match &option.enabled_if {
                Some(condition) => eval_condition(game, state, condition).unwrap_or(false),
                None => true,
            };
            options.push(PendingOption {
                id: option.id.clone(),
                label: self.content(&option.label_ref),
                enabled,
            });
        }
        if options.is_empty() {
            return None;
        }
        Some(PendingChoice {
            id: choice.id.clone(),
            options,
        })
    }

    fn step_session(&mut self, commands: &[Command]) {
        if let Some(session) = &mut self.session {
            let _ = session.step(commands);
        }
        self.sync_run();
    }

    fn do_save(&mut self, slot: usize) {
        let Some(session) = &self.session else {
            self.notice = Some("No run to save".to_string());
            return;
        };
        match session.save() {
            Ok(text) => match self.slots.write(slot, &text) {
                Ok(()) => self.notice = Some(format!("Saved to slot {slot}")),
                Err(e) => self.notice = Some(format!("Save failed: {e}")),
            },
            Err(e) => self.notice = Some(format!("Save failed: {e}")),
        }
    }

    fn do_load(&mut self, slot: usize) {
        let text = match self.slots.read(slot) {
            Ok(text) => text,
            Err(e) => {
                self.notice = Some(format!("Load failed: {e}"));
                return;
            }
        };
        if self.session.is_none() {
            match self.fresh_session() {
                Ok(session) => self.session = Some(session),
                Err(e) => {
                    self.notice = Some(format!("Load failed: {e}"));
                    return;
                }
            }
        }
        let session = self.session.as_mut().expect("session exists");
        match session.load(&text) {
            Ok(()) => {
                self.last_line = session.core().state().line.clone();
                self.notice = Some(format!("Loaded slot {slot}"));
                self.sync_run();
            }
            Err(e) => {
                self.notice = Some(format!("Load failed: {e}"));
            }
        }
    }

    fn persist_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.settings_path) {
            self.notice = Some(format!("Settings not saved: {e}"));
        }
    }

    fn go(&mut self, screen: Screen) {
        self.screen = screen;
        self.selection = 0;
    }

    fn go_return(&mut self) {
        match self.settings_return {
            ReturnTo::Title => self.go(Screen::Title),
            ReturnTo::SystemMenu => self.go(Screen::SystemMenu),
        }
    }

    fn picker_back(&mut self) {
        match self.picker_return {
            ReturnTo::Title => self.go(Screen::Title),
            ReturnTo::SystemMenu => self.go(Screen::SystemMenu),
        }
    }

    // ---- input ----------------------------------------------

    /// Applies one host command and returns the new view.
    pub fn handle(&mut self, command: &Command) -> FrontView {
        self.notice = None;
        match command {
            Command::KeyPress { key } => self.handle_key(key),
            Command::PointerTap { target } => self.handle_tap(target),
            Command::Advance if self.screen == Screen::InGame && self.pending.is_none() => {
                self.step_session(&[Command::Advance]);
            }
            _ => {}
        }
        self.view()
    }

    fn handle_key(&mut self, key: &Key) {
        match key {
            Key::Up => self.move_selection(-1),
            Key::Down => self.move_selection(1),
            Key::Left => self.adjust_setting(-1),
            Key::Right => self.adjust_setting(1),
            Key::Confirm => {
                // On a live line, Confirm is the dialogue
                // advance; everywhere else it activates the
                // selected row.
                if self.screen == Screen::InGame
                    && self.pending.is_none()
                    && self.run_line().is_some()
                {
                    self.step_session(&[Command::Advance]);
                } else {
                    self.activate_selected();
                }
            }
            Key::Menu => match self.screen {
                Screen::InGame => self.go(Screen::SystemMenu),
                Screen::SystemMenu => self.go(Screen::InGame),
                _ => {}
            },
            Key::Cancel => self.go_back(),
            Key::Named(_) => {}
        }
    }

    fn handle_tap(&mut self, target: &str) {
        if self.screen == Screen::InGame && self.pending.is_none() && target == "advance" {
            self.step_session(&[Command::Advance]);
            return;
        }
        let items = self.raw_items();
        if let Some(index) = items.iter().position(|(id, _, _)| id == target) {
            self.selection = index;
            self.activate_selected();
        }
    }

    fn move_selection(&mut self, delta: i32) {
        let count = self.raw_items().len();
        if count == 0 {
            return;
        }
        let next = i32::try_from(self.selection).unwrap_or(0) + delta;
        self.selection = next.rem_euclid(i32::try_from(count).unwrap_or(1)) as usize;
    }

    fn adjust_setting(&mut self, direction: i32) {
        if self.screen != Screen::Settings {
            return;
        }
        let items = self.raw_items();
        let Some((id, _, _)) = items.get(self.selection) else {
            return;
        };
        match id.as_str() {
            "text_speed" => {
                self.settings.text_speed = if direction >= 0 {
                    self.settings.text_speed.next()
                } else {
                    self.settings.text_speed.next().next()
                };
                self.persist_settings();
            }
            "master_volume" => {
                self.settings.step_volume((direction * 10) as i16);
                self.persist_settings();
            }
            "fullscreen" => {
                self.settings.fullscreen = !self.settings.fullscreen;
                self.persist_settings();
            }
            _ => {}
        }
    }

    fn go_back(&mut self) {
        match self.screen {
            Screen::Settings => self.go_return(),
            Screen::Picker(_) => self.picker_back(),
            Screen::Gallery => self.go(Screen::Title),
            Screen::GalleryDetail => self.go(Screen::Gallery),
            Screen::SystemMenu => self.go(Screen::InGame),
            _ => {}
        }
    }

    fn activate_selected(&mut self) {
        let items = self.raw_items();
        let Some((id, _, enabled)) = items.get(self.selection).cloned() else {
            return;
        };
        if !enabled {
            return;
        }
        match self.screen {
            Screen::Title => match id.as_str() {
                "new_game" => self.start_new_game(),
                "continue" => {
                    self.picker_return = ReturnTo::Title;
                    self.go(Screen::Picker(PickerMode::Load));
                }
                "gallery" => self.go(Screen::Gallery),
                "settings" => {
                    self.settings_return = ReturnTo::Title;
                    self.go(Screen::Settings);
                }
                "quit" => self.quit = true,
                _ => {}
            },
            Screen::Settings => match id.as_str() {
                "back" => self.go_return(),
                "text_speed" | "master_volume" | "fullscreen" => {
                    self.selection = items
                        .iter()
                        .position(|(row, _, _)| row == &id)
                        .unwrap_or(self.selection);
                    self.adjust_setting(1);
                }
                _ => {}
            },
            Screen::SystemMenu => match id.as_str() {
                "save" => {
                    self.picker_return = ReturnTo::SystemMenu;
                    self.go(Screen::Picker(PickerMode::Save));
                }
                "load" => {
                    self.picker_return = ReturnTo::SystemMenu;
                    self.go(Screen::Picker(PickerMode::Load));
                }
                "settings" => {
                    self.settings_return = ReturnTo::SystemMenu;
                    self.go(Screen::Settings);
                }
                "resume" => self.go(Screen::InGame),
                "to_title" => self.go(Screen::Title),
                _ => {}
            },
            Screen::Picker(mode) => {
                if id == "back" {
                    self.picker_back();
                } else if let Some(slot) = id
                    .strip_prefix("slot_")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    match mode {
                        PickerMode::Save => {
                            self.do_save(slot);
                            self.picker_back();
                        }
                        PickerMode::Load => self.do_load(slot),
                    }
                }
            }
            Screen::Gallery => {
                self.detail_entry = Some(id.clone());
                self.go(Screen::GalleryDetail);
            }
            Screen::GalleryDetail => {
                if id == "back" {
                    self.go(Screen::Gallery);
                }
            }
            Screen::InGame => {
                if let Some(pending) = self.pending.take() {
                    let choice_id = pending.id.clone();
                    self.step_session(&[Command::Choice {
                        id: choice_id,
                        option: Some(id.clone()),
                    }]);
                } else if id == "to_title" {
                    self.go(Screen::Title);
                }
            }
            Screen::Ended => {
                if id == "to_title" {
                    self.go(Screen::Title);
                }
            }
        }
    }
}
