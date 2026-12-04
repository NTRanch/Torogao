//! The ratatui TUI surface: the same session, the same
//! commands, on the estate's TUI stack.
//!
//! The TUI cannot show the character in the terminal —
//! honestly named: what it shows live is the parameter
//! state (the full card list with IN/OUT readouts and
//! ASCII range graphs, the non-neutral facestate, and the
//! command stack), and `R` renders a still through the
//! engine's own render path on demand, printing its path
//! and SHA-256. The still is the same render the GUI
//! shows; there is no second evaluator anywhere.
//!
//! Key grammar: `↑`/`↓` (or `j`/`k`) select a key; `←`/`→`
//! adjust its target by range/100 (Shift: range/1000) —
//! one `set-key` command per press, exactly like the
//! code surface; `[` / `]` adjust smoothing by 0.05;
//! `p` names and saves a preset; `l` lists and applies
//! presets; `u` undo, `r` redo, `x` reset-all; `t` tick,
//! `T` settle; `R` render a still; `q` quits.
//!
//! Adjustments quantize to 4 decimal places: a key-driven
//! value is an exact decimal, never an accumulation of
//! binary steps — that is what makes a key-driven session
//! byte-comparable to a script-driven one (the parity
//! gate's ground rule).
//!
//! [`TuiApp::keys_for_op`] is the translation of record
//! between the op vocabulary and this key grammar: the
//! scripted mode and the parity gate both drive the TUI
//! through it, so "the TUI can do everything the code
//! surface can" is a tested claim, not a hope.

#![forbid(unsafe_code)]

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};

use crate::host::{CardData, GaugeHost};
use crate::op::Op;

/// Smoothing keyboard step.
const SMOOTHING_STEP: f32 = 0.05;
/// Bar width in the key list.
const BAR_WIDTH: usize = 20;

#[derive(Debug, Clone, PartialEq)]
enum Mode {
    Normal,
    PresetName,
    PresetList,
}

/// The TUI application state.
pub struct TuiApp {
    host: GaugeHost,
    selected: usize,
    mode: Mode,
    name_buf: String,
    preset_sel: usize,
    status: String,
    still_path: PathBuf,
    quit: bool,
}

impl TuiApp {
    /// A fresh app over a loaded host; stills render to
    /// `still_path`.
    #[must_use]
    pub fn new(host: GaugeHost, still_path: PathBuf) -> TuiApp {
        TuiApp {
            host,
            selected: 0,
            mode: Mode::Normal,
            name_buf: String::new(),
            preset_sel: 0,
            status: "ready — ←/→ adjust, R renders a still, q quits".to_string(),
            still_path,
            quit: false,
        }
    }

    /// The host (gates read the session through here).
    #[must_use]
    pub fn host(&self) -> &GaugeHost {
        &self.host
    }

    /// The host, mutably (the terminal loop ticks it).
    pub fn host_mut(&mut self) -> &mut GaugeHost {
        &mut self.host
    }

    /// Whether the user asked to quit.
    #[must_use]
    pub fn quit(&self) -> bool {
        self.quit
    }

    /// The status line.
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    fn cards(&self) -> Vec<CardData> {
        self.host.cards()
    }

    fn selected_card(&self) -> Option<CardData> {
        self.cards().get(self.selected).cloned()
    }

    fn run_op(&mut self, op: &Op) {
        self.status = match self.host.apply_op(op) {
            Ok(line) => line,
            Err(e) => format!("refused: {e}"),
        };
    }

    /// Handle one key event. Only `Press` acts (releases
    /// and repeats are ignored, so a held key cannot
    /// smuggle extra commands past the one-press-one-
    /// command rule the parity gate relies on).
    pub fn on_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        match self.mode.clone() {
            Mode::Normal => self.on_key_normal(key),
            Mode::PresetName => self.on_key_name(key),
            Mode::PresetList => self.on_key_list(key),
        }
    }

    fn on_key_normal(&mut self, key: KeyEvent) {
        let count = self.cards().len();
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Down | KeyCode::Char('j') => {
                if count > 0 {
                    self.selected = (self.selected + 1).min(count - 1);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
            }
            KeyCode::Left | KeyCode::Right => {
                let fine = key.modifiers.contains(KeyModifiers::SHIFT);
                let dir = if key.code == KeyCode::Right {
                    1.0
                } else {
                    -1.0
                };
                if let Some(card) = self.selected_card() {
                    let step = (card.max - card.min) / if fine { 1000.0 } else { 100.0 };
                    let value = quantize4(card.target + dir * step);
                    self.run_op(&Op::Set {
                        key: card.name.clone(),
                        value,
                    });
                }
            }
            KeyCode::Char('[') | KeyCode::Char(']') => {
                if let Some(card) = self.selected_card() {
                    let dir = if key.code == KeyCode::Char(']') {
                        1.0
                    } else {
                        -1.0
                    };
                    let value = quantize4((card.smoothing + dir * SMOOTHING_STEP).clamp(0.0, 0.95));
                    self.run_op(&Op::SetSmoothing {
                        key: card.name.clone(),
                        value,
                    });
                }
            }
            KeyCode::Char('p') => {
                self.name_buf.clear();
                self.mode = Mode::PresetName;
                self.status = "preset name (Enter saves, Esc cancels):".to_string();
            }
            KeyCode::Char('l') => match self.host.preset_names() {
                Ok(names) if !names.is_empty() => {
                    self.preset_sel = 0;
                    self.mode = Mode::PresetList;
                    self.status = "↑/↓ choose, Enter applies, Esc cancels".to_string();
                }
                Ok(_) => self.status = "no presets saved yet".to_string(),
                Err(e) => self.status = format!("refused: {e}"),
            },
            KeyCode::Char('u') => self.run_op(&Op::Undo),
            KeyCode::Char('r') => self.run_op(&Op::Redo),
            KeyCode::Char('x') => self.run_op(&Op::ResetAll),
            KeyCode::Char('t') => {
                self.host.tick(1);
                self.status = "tick".to_string();
            }
            KeyCode::Char('T') => self.run_op(&Op::Settle),
            KeyCode::Char('R') => {
                let path = self.still_path.clone();
                self.status = match self.host.render_still(&path) {
                    Ok((sha, bytes)) => {
                        format!("still {} ({bytes} bytes) sha256 {sha}", path.display())
                    }
                    Err(e) => format!("still failed (environmental?): {e}"),
                };
            }
            _ => {}
        }
    }

    fn on_key_name(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.status = "preset save cancelled".to_string();
            }
            KeyCode::Enter => {
                let name = std::mem::take(&mut self.name_buf);
                self.mode = Mode::Normal;
                if name.is_empty() {
                    self.status = "preset name was empty — nothing saved".to_string();
                } else {
                    self.run_op(&Op::SavePreset { name });
                }
            }
            KeyCode::Backspace => {
                self.name_buf.pop();
            }
            KeyCode::Char(c) => self.name_buf.push(c),
            _ => {}
        }
    }

    fn on_key_list(&mut self, key: KeyEvent) {
        let names = self.host.preset_names().unwrap_or_default();
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.status = "preset apply cancelled".to_string();
            }
            KeyCode::Down => {
                if !names.is_empty() {
                    self.preset_sel = (self.preset_sel + 1).min(names.len() - 1);
                }
            }
            KeyCode::Up => {
                self.preset_sel = self.preset_sel.saturating_sub(1);
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                if let Some(name) = names.get(self.preset_sel) {
                    let name = name.clone();
                    self.run_op(&Op::ApplyPreset { name });
                }
            }
            _ => {}
        }
    }

    /// Translate one op into the key sequence that performs
    /// it from the app's current state — the translation of
    /// record (see the module docs). Values must sit on
    /// the key grammar's grids: a `set` value reachable by
    /// range/100 steps from the current target, a smoothing
    /// value on the 0.05 grid.
    ///
    /// # Errors
    /// A human-readable refusal for an unknown key, an
    /// unknown preset, or an off-grid value.
    pub fn keys_for_op(&self, op: &Op) -> Result<Vec<KeyEvent>, String> {
        let press = |code: KeyCode| KeyEvent::new(code, KeyModifiers::NONE);
        let cards = self.cards();
        let select = |idx: usize| -> Vec<KeyEvent> {
            let mut keys = Vec::new();
            if idx >= self.selected {
                for _ in 0..(idx - self.selected) {
                    keys.push(press(KeyCode::Down));
                }
            } else {
                for _ in 0..(self.selected - idx) {
                    keys.push(press(KeyCode::Up));
                }
            }
            keys
        };
        let index_of = |name: &str| -> Result<usize, String> {
            cards
                .iter()
                .position(|c| c.name == name)
                .ok_or_else(|| format!("unknown key {name}"))
        };
        match op {
            Op::Set { key, value } => {
                let idx = index_of(key)?;
                let card = &cards[idx];
                let step = (card.max - card.min) / 100.0;
                if step <= 0.0 {
                    return Err(format!("key {key} has a degenerate range"));
                }
                let delta = value - card.target;
                let count = (delta / step).round();
                if (count * step - delta).abs() > 1e-3 {
                    return Err(format!(
                        "value {value} for {key} is off the TUI step grid (step {step})"
                    ));
                }
                let mut keys = select(idx);
                let code = if count >= 0.0 {
                    KeyCode::Right
                } else {
                    KeyCode::Left
                };
                for _ in 0..count.abs() as u32 {
                    keys.push(press(code));
                }
                Ok(keys)
            }
            Op::SetSmoothing { key, value } => {
                let idx = index_of(key)?;
                let card = &cards[idx];
                let delta = value - card.smoothing;
                let count = (delta / SMOOTHING_STEP).round();
                if (count * SMOOTHING_STEP - delta).abs() > 1e-3 {
                    return Err(format!(
                        "smoothing {value} for {key} is off the TUI step grid (step {SMOOTHING_STEP})"
                    ));
                }
                let mut keys = select(idx);
                let code = if count >= 0.0 { ']' } else { '[' };
                for _ in 0..count.abs() as u32 {
                    keys.push(press(KeyCode::Char(code)));
                }
                Ok(keys)
            }
            Op::Tick { n } => Ok((0..*n).map(|_| press(KeyCode::Char('t'))).collect()),
            Op::Settle => Ok(vec![press(KeyCode::Char('T'))]),
            Op::Undo => Ok(vec![press(KeyCode::Char('u'))]),
            Op::Redo => Ok(vec![press(KeyCode::Char('r'))]),
            Op::ResetAll => Ok(vec![press(KeyCode::Char('x'))]),
            Op::SavePreset { name } => {
                let mut keys = vec![press(KeyCode::Char('p'))];
                for c in name.chars() {
                    keys.push(press(KeyCode::Char(c)));
                }
                keys.push(press(KeyCode::Enter));
                Ok(keys)
            }
            Op::ApplyPreset { name } => {
                let names = self
                    .host
                    .preset_names()
                    .map_err(|e| format!("preset list: {e}"))?;
                let idx = names
                    .iter()
                    .position(|n| n == name)
                    .ok_or_else(|| format!("unknown preset {name}"))?;
                let mut keys = vec![press(KeyCode::Char('l'))];
                for _ in 0..idx {
                    keys.push(press(KeyCode::Down));
                }
                keys.push(press(KeyCode::Enter));
                Ok(keys)
            }
        }
    }

    /// Draw the whole TUI: key list with range graphs,
    /// the selected key's detail + the live facestate
    /// readout + stack tail, and the status line.
    pub fn draw(&self, frame: &mut Frame) {
        let area = frame.area();
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(4), Constraint::Length(2)])
            .split(area);
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(rows[0]);

        let cards = self.cards();
        let items: Vec<ListItem> = cards
            .iter()
            .map(|card| {
                let bar = range_bar(card.min, card.max, card.target, card.current, BAR_WIDTH);
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{:<30}", card.name),
                        Style::default().fg(Color::White),
                    ),
                    Span::raw(format!(" IN {:5.2} OUT {:5.2} ", card.target, card.current)),
                    Span::styled(bar, Style::default().fg(Color::DarkGray)),
                ]))
            })
            .collect();
        let mut state = ListState::default();
        if !cards.is_empty() {
            state.select(Some(self.selected.min(cards.len() - 1)));
        }
        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title(format!(
                "Fac_ panel — {} ",
                self.host.session().panel().character
            )))
            .highlight_style(Style::default().add_modifier(Modifier::REVERSED));
        frame.render_stateful_widget(list, cols[0], &mut state);

        let mut detail: Vec<Line> = Vec::new();
        if let Some(card) = self.selected_card() {
            detail.push(Line::from(Span::styled(
                card.name.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            )));
            detail.push(Line::from(format!(
                "range [{:.2}, {:.2}]  neutral {:.2}",
                card.min, card.max, card.neutral
            )));
            detail.push(Line::from(format!(
                "IN (target) {:.3}   OUT (current) {:.3}",
                card.target, card.current
            )));
            detail.push(Line::from(format!("smoothing {:.2}", card.smoothing)));
            detail.push(Line::from(""));
        }
        detail.push(Line::from(Span::styled(
            "facestate (non-neutral targets):",
            Style::default().add_modifier(Modifier::BOLD),
        )));
        let session = self.host.session();
        let mut any = false;
        for (name, value) in session.facestate() {
            let neutral = session
                .panel()
                .channels
                .iter()
                .find(|c| c.name == name)
                .map(|c| c.neutral)
                .unwrap_or(0.0);
            if (value - neutral).abs() > 1e-6 {
                any = true;
                detail.push(Line::from(format!("  {name} = {value:.3}")));
            }
        }
        if !any {
            detail.push(Line::from("  (all neutral)"));
        }
        detail.push(Line::from(""));
        detail.push(Line::from(Span::styled(
            "command stack:",
            Style::default().add_modifier(Modifier::BOLD),
        )));
        for line in self.host.stack_text().lines() {
            detail.push(Line::from(format!("  {line}")));
        }
        let right = Paragraph::new(detail)
            .block(Block::default().borders(Borders::ALL).title(" state "))
            .wrap(Wrap { trim: false });
        frame.render_widget(right, cols[1]);

        let mode_line = match &self.mode {
            Mode::Normal => self.status.clone(),
            Mode::PresetName => format!("preset name: {}", self.name_buf),
            Mode::PresetList => {
                let names = self.host.preset_names().unwrap_or_default();
                format!(
                    "presets: {}",
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, n)| if i == self.preset_sel {
                            format!("[{n}]")
                        } else {
                            n.clone()
                        })
                        .collect::<Vec<_>>()
                        .join("  ")
                )
            }
        };
        let footer = Paragraph::new(vec![
            Line::from(mode_line),
            Line::from(
                "↑↓ select · ←→ value (Shift fine) · [] smoothing · p save · l apply · u/r undo/redo · x reset · t/T tick/settle · R still · q quit",
            ),
        ]);
        frame.render_widget(footer, rows[1]);
    }
}

/// Quantize to 4 decimal places (the module docs' rule).
fn quantize4(value: f32) -> f32 {
    (value * 10_000.0).round() / 10_000.0
}

/// An ASCII range graph: `-` track, `T` at the target,
/// `C` at the current, `X` where they coincide.
fn range_bar(min: f32, max: f32, target: f32, current: f32, width: usize) -> String {
    let mut cells = vec!['-'; width];
    let pos = |v: f32| -> usize {
        if max <= min || width == 0 {
            return 0;
        }
        let frac = ((v - min) / (max - min)).clamp(0.0, 1.0);
        ((frac * (width - 1) as f32).round() as usize).min(width - 1)
    };
    let t = pos(target);
    let c = pos(current);
    if t == c {
        cells[t] = 'X';
    } else {
        cells[t] = 'T';
        cells[c] = 'C';
    }
    cells.into_iter().collect()
}
