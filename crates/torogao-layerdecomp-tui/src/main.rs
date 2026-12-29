//! `torogao-layerdecomp-tui` — the hand surface over the
//! torogao-layerdecomp core, in the tree's sibling-crate
//! idiom (torogao-tui precedent). Keyboard-first; no mouse
//! painting (raster masks are imported data, per the design).
//!
//! Usage: torogao-layerdecomp-tui --spec <path> [--package <dir>]
//!
//! Keys:
//!   Tab        switch focus (layers / vertices)
//!   Up/Down    select layer, or select vertex in vertex focus
//!   J / K      move the selected layer later / earlier in
//!              draw order (layers focus)
//!   c          cycle the selected layer's completion policy
//!              (the core validator, not the TUI, enforces the
//!              identity rules; a refused flip is reverted and
//!              the refusal is shown)
//!   h j k l    nudge the selected vertex (vertex focus);
//!              hold Shift for 10 px
//!   a / x      add a vertex after the selected one / delete it
//!   g          compile the spec to <stem>.layerset beside it
//!   v          verify the loaded package
//!   w          write the spec back to disk
//!   r          reload the spec from disk
//!   q          quit (twice when there are unsaved edits)

use std::io::{self, Stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use crossterm::ExecutableCommand;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap};
use torogao_layerdecomp::package::{Manifest, verify_package};
use torogao_layerdecomp::spec::{CompletionPolicy, DecompSpec, Shape};
use torogao_layerdecomp::{Result as LdResult, write_file};

#[derive(PartialEq, Eq, Clone, Copy)]
enum Focus {
    Layers,
    Vertices,
}

struct App {
    spec_path: PathBuf,
    spec: DecompSpec,
    package_dir: Option<PathBuf>,
    manifest: Option<Manifest>,
    layer_sel: usize,
    vertex_sel: usize,
    focus: Focus,
    status: String,
    dirty: bool,
    confirm_quit: bool,
}

impl App {
    fn load(spec_path: &Path, package_dir: Option<PathBuf>) -> LdResult<App> {
        let spec = DecompSpec::load(spec_path)?;
        spec.validate()?;
        let manifest = match &package_dir {
            Some(dir) => Some(Manifest::load(dir)?),
            None => None,
        };
        Ok(App {
            spec_path: spec_path.to_path_buf(),
            spec,
            package_dir,
            manifest,
            layer_sel: 0,
            vertex_sel: 0,
            focus: Focus::Layers,
            status: "ready".to_string(),
            dirty: false,
            confirm_quit: false,
        })
    }

    fn selected_polygon(&mut self) -> Option<&mut Vec<[f64; 2]>> {
        let layer = self.spec.layers.get_mut(self.layer_sel)?;
        layer.footprint.iter_mut().find_map(|shape| match shape {
            Shape::Polygon { points, .. } => Some(points),
            _ => None,
        })
    }

    fn polygon_len(&self) -> usize {
        let Some(layer) = self.spec.layers.get(self.layer_sel) else {
            return 0;
        };
        layer
            .footprint
            .iter()
            .find_map(|shape| match shape {
                Shape::Polygon { points, .. } => Some(points.len()),
                _ => None,
            })
            .unwrap_or(0)
    }

    fn cycle_completion(&mut self) {
        // Mutate inside a scope so the layer borrow is gone
        // before validate() borrows the whole spec.
        let (next, previous, id) = {
            let Some(layer) = self.spec.layers.get_mut(self.layer_sel) else {
                return;
            };
            let next = match layer.completion {
                CompletionPolicy::None => CompletionPolicy::Extend,
                CompletionPolicy::Extend => CompletionPolicy::Routed,
                CompletionPolicy::Routed => CompletionPolicy::None,
            };
            let previous = layer.completion;
            layer.completion = next;
            (next, previous, layer.id.clone())
        };
        match self.spec.validate() {
            Ok(()) => {
                self.dirty = true;
                self.status = format!("layer '{id}' completion -> {next:?}");
            }
            Err(e) => {
                if let Some(layer) = self.spec.layers.get_mut(self.layer_sel) {
                    layer.completion = previous;
                }
                self.status = format!("flip refused: {e}");
            }
        }
    }

    fn move_layer(&mut self, delta: i32) {
        let len = self.spec.layers.len();
        if len == 0 {
            return;
        }
        let from = self.layer_sel;
        let to = (i64::from(from as i32) + i64::from(delta)).clamp(0, len as i64 - 1) as usize;
        if to != from {
            self.spec.layers.swap(from, to);
            self.layer_sel = to;
            self.dirty = true;
            self.status = "draw order changed".to_string();
        }
    }

    fn nudge_vertex(&mut self, dx: f64, dy: f64) {
        let idx = self.vertex_sel;
        // Mutate inside a scope; assign self fields only after
        // the polygon borrow ends.
        let moved = {
            let Some(points) = self.selected_polygon() else {
                return;
            };
            if idx >= points.len() {
                return;
            }
            points[idx][0] += dx;
            points[idx][1] += dy;
            (points[idx][0], points[idx][1])
        };
        self.dirty = true;
        self.status = format!("vertex {idx} -> ({:.0}, {:.0})", moved.0, moved.1);
    }

    fn add_vertex(&mut self) {
        let idx = self.vertex_sel;
        {
            let Some(points) = self.selected_polygon() else {
                return;
            };
            if points.len() < 2 {
                return;
            }
            let a = points[idx % points.len()];
            let b = points[(idx + 1) % points.len()];
            points.insert(idx + 1, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
        }
        self.vertex_sel = idx + 1;
        self.dirty = true;
        self.status = format!("vertex added at {}", idx + 1);
    }

    fn delete_vertex(&mut self) {
        let idx = self.vertex_sel;
        enum Outcome {
            TooFew,
            Deleted(usize),
            NoVertex,
        }
        let outcome = {
            let Some(points) = self.selected_polygon() else {
                return;
            };
            if points.len() <= 3 {
                Outcome::TooFew
            } else if idx < points.len() {
                points.remove(idx);
                Outcome::Deleted(points.len())
            } else {
                Outcome::NoVertex
            }
        };
        match outcome {
            Outcome::TooFew => {
                self.status = "refused: a polygon keeps at least 3 vertices".to_string();
            }
            Outcome::Deleted(len) => {
                self.vertex_sel = self.vertex_sel.min(len - 1);
                self.dirty = true;
                self.status = format!("vertex {idx} deleted");
            }
            Outcome::NoVertex => {}
        }
    }

    fn compile(&mut self) {
        let stem = self
            .spec_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "spec".to_string());
        let out = self
            .spec_path
            .parent()
            .map_or(Path::new("."), |p| p)
            .join(format!("{stem}.layerset"));
        // Compile reads the spec from disk; write first so the
        // compile sees the TUI's edits.
        if self.dirty {
            if let Err(e) = self.write_back() {
                self.status = format!("write before compile failed: {e}");
                return;
            }
        }
        match torogao_layerdecomp::package::compile_package(&self.spec_path, &out) {
            Ok(report) => {
                self.package_dir = Some(out.clone());
                self.manifest = Manifest::load(&out).ok();
                self.status = format!(
                    "compile PASS -> {} (report: {})",
                    out.display(),
                    report["pass"]
                );
            }
            Err(e) => {
                self.status = format!("compile refused: {e}");
            }
        }
    }

    fn verify(&mut self) {
        let Some(dir) = self.package_dir.clone() else {
            self.status = "no package loaded; compile first (g) or pass --package".to_string();
            return;
        };
        let spec_dir = self
            .spec_path
            .parent()
            .map_or(Path::new("."), |p| p)
            .to_path_buf();
        let source = spec_dir.join(&self.spec.source.path);
        match verify_package(&dir, &source) {
            Ok(report) => {
                self.status = if report["pass"].as_bool() == Some(true) {
                    format!("verify PASS ({})", dir.display())
                } else {
                    format!("verify FAIL: {}", report["gates"])
                };
            }
            Err(e) => {
                self.status = format!("verify refused: {e}");
            }
        }
    }

    fn write_back(&mut self) -> LdResult<()> {
        let out = self.spec.to_bytes();
        // Recompute the hash field by re-parsing what we wrote
        // is unnecessary: the spec's hash is computed at parse
        // time from the file bytes by every reader.
        write_file(&self.spec_path, &out)?;
        self.dirty = false;
        self.status = format!("spec written to {}", self.spec_path.display());
        Ok(())
    }

    fn reload(&mut self) {
        match App::load(&self.spec_path, self.package_dir.clone()) {
            Ok(fresh) => {
                *self = fresh;
                self.status = "spec reloaded".to_string();
            }
            Err(e) => {
                self.status = format!("reload refused: {e}");
            }
        }
    }

    fn on_key(&mut self, key: KeyEvent) -> bool {
        // Returns true when the app should exit.
        let was_confirm = self.confirm_quit;
        self.confirm_quit = false;
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let step = if shift { 10.0 } else { 1.0 };
        match (self.focus, key.code) {
            (_, KeyCode::Char('q')) => {
                if self.dirty && !was_confirm {
                    self.confirm_quit = true;
                    self.status = "unsaved edits - press q again to quit".to_string();
                    return false;
                }
                return true;
            }
            (_, KeyCode::Tab) => {
                self.focus = match self.focus {
                    Focus::Layers => Focus::Vertices,
                    Focus::Vertices => Focus::Layers,
                };
                self.vertex_sel = 0;
            }
            (Focus::Layers, KeyCode::Up) => {
                self.layer_sel = self.layer_sel.saturating_sub(1);
            }
            (Focus::Layers, KeyCode::Down) => {
                if self.layer_sel + 1 < self.spec.layers.len() {
                    self.layer_sel += 1;
                }
            }
            (Focus::Layers, KeyCode::Char('K')) => self.move_layer(-1),
            (Focus::Layers, KeyCode::Char('J')) => self.move_layer(1),
            (Focus::Layers, KeyCode::Char('c')) => self.cycle_completion(),
            (Focus::Vertices, KeyCode::Up) => {
                self.vertex_sel = self.vertex_sel.saturating_sub(1);
            }
            (Focus::Vertices, KeyCode::Down) => {
                if self.vertex_sel + 1 < self.polygon_len() {
                    self.vertex_sel += 1;
                }
            }
            (Focus::Vertices, KeyCode::Char('h')) => self.nudge_vertex(-step, 0.0),
            (Focus::Vertices, KeyCode::Char('l')) => self.nudge_vertex(step, 0.0),
            (Focus::Vertices, KeyCode::Char('k')) => self.nudge_vertex(0.0, -step),
            (Focus::Vertices, KeyCode::Char('j')) => self.nudge_vertex(0.0, step),
            (Focus::Vertices, KeyCode::Char('a')) => self.add_vertex(),
            (Focus::Vertices, KeyCode::Char('x')) => self.delete_vertex(),
            (_, KeyCode::Char('g')) => self.compile(),
            (_, KeyCode::Char('v')) => self.verify(),
            (_, KeyCode::Char('w')) => {
                if let Err(e) = self.write_back() {
                    self.status = format!("write refused: {e}");
                }
            }
            (_, KeyCode::Char('r')) => self.reload(),
            _ => {}
        }
        false
    }
}

fn draw(terminal: &mut Terminal<CrosstermBackend<Stdout>>, app: &App) {
    let _ = terminal.draw(|frame| {
        let area = frame.area();
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(8),
                Constraint::Length(3),
            ])
            .split(area);
        let header = Paragraph::new(format!(
            "torogao-layerdecomp-tui  spec: {}{}",
            app.spec_path.display(),
            if app.dirty { "  [modified]" } else { "" }
        ))
        .block(Block::default().borders(Borders::ALL).title("decomposition"));
        frame.render_widget(header, rows[0]);

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
            .split(rows[1]);

        let counts: std::collections::BTreeMap<&str, (u64, u64, u64)> = app
            .manifest
            .as_ref()
            .map(|m| {
                m.layers
                    .iter()
                    .map(|l| {
                        (
                            l.id.as_str(),
                            (l.provenance.source, l.provenance.extension, l.provenance.route),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let items: Vec<ListItem> = app
            .spec
            .layers
            .iter()
            .enumerate()
            .map(|(i, layer)| {
                let prov = counts
                    .get(layer.id.as_str())
                    .map(|(s, e, r)| format!("  src {s} ext {e} rte {r}"))
                    .unwrap_or_default();
                ListItem::new(format!(
                    "{i:>2} {:<18} {:?} / {:?}{}",
                    layer.id, layer.class, layer.completion, prov
                ))
            })
            .collect();
        let list_title = if app.focus == Focus::Layers {
            "layers (draw order) *"
        } else {
            "layers (draw order)"
        };
        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title(list_title))
            .highlight_style(Style::default().fg(Color::Black).bg(Color::Cyan))
            .highlight_symbol("> ");
        let mut state = ListState::default();
        state.select(Some(app.layer_sel));
        frame.render_stateful_widget(list, cols[0], &mut state);

        let mut lines: Vec<Line> = Vec::new();
        if let Some(layer) = app.spec.layers.get(app.layer_sel) {
            lines.push(Line::from(vec![
                Span::styled("layer ", Style::default().add_modifier(Modifier::BOLD)),
                Span::raw(format!(
                    "{}  group {}  class {:?}  completion {:?}  margin {}  cell {}",
                    layer.id, layer.group, layer.class, layer.completion, layer.margin_px,
                    layer.mesh.cell_px
                )),
            ]));
            if let Some(state) = app
                .manifest
                .as_ref()
                .and_then(|m| m.layers.iter().find(|l| l.id == layer.id))
            {
                lines.push(Line::from(format!(
                    "package: state {}  incomplete {} px  crop {:?}",
                    state.completion.state, state.completion.incomplete_px, state.crop
                )));
            }
            lines.push(Line::from(""));
            let poly = layer.footprint.iter().find_map(|s| match s {
                Shape::Polygon { points, .. } => Some(points),
                _ => None,
            });
            match poly {
                Some(points) => {
                    lines.push(Line::from(Span::styled(
                        if app.focus == Focus::Vertices {
                            "footprint polygon vertices * (h/j/k/l nudge, a add, x delete)"
                        } else {
                            "footprint polygon vertices"
                        },
                        Style::default().add_modifier(Modifier::BOLD),
                    )));
                    for (i, p) in points.iter().enumerate() {
                        let marker = if i == app.vertex_sel && app.focus == Focus::Vertices {
                            ">"
                        } else {
                            " "
                        };
                        lines.push(Line::from(format!("{marker} {i:>2}  ({:.0}, {:.0})", p[0], p[1])));
                    }
                }
                None => {
                    lines.push(Line::from(
                        "first footprint shape is not a polygon; vertex editing unavailable",
                    ));
                }
            }
            if let Some(dir) = &app.package_dir {
                lines.push(Line::from(""));
                lines.push(Line::from(format!(
                    "composite: {}",
                    dir.join("composite.png").display()
                )));
            }
        }
        let detail = Paragraph::new(lines)
            .block(Block::default().borders(Borders::ALL).title("detail"))
            .wrap(Wrap { trim: false });
        frame.render_widget(detail, cols[1]);

        let footer = Paragraph::new(format!(
            "Tab focus | Up/Down select | J/K reorder | c completion | g compile | v verify | w write | r reload | q quit\n{}",
            app.status
        ))
        .block(Block::default().borders(Borders::ALL).title("status"));
        frame.render_widget(footer, rows[2]);
    });
}

fn parse_args() -> std::result::Result<(PathBuf, Option<PathBuf>), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut spec: Option<String> = None;
    let mut package: Option<String> = None;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--spec" => {
                spec = argv.get(i + 1).cloned();
                i += 2;
            }
            "--package" => {
                package = argv.get(i + 1).cloned();
                i += 2;
            }
            other => return Err(format!("CLI_UNKNOWN_FLAG: unknown argument '{other}'")),
        }
    }
    match spec {
        Some(spec) => Ok((PathBuf::from(spec), package.map(PathBuf::from))),
        None => Err("CLI_MISSING_FLAG: --spec <path> is required".to_string()),
    }
}

fn main() -> ExitCode {
    let (spec_path, package_dir) = match parse_args() {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("torogao-layerdecomp-tui: {e}");
            return ExitCode::from(2);
        }
    };
    let mut app = match App::load(&spec_path, package_dir) {
        Ok(app) => app,
        Err(e) => {
            eprintln!("torogao-layerdecomp-tui: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut stdout = io::stdout();
    if enable_raw_mode().is_err() {
        eprintln!("torogao-layerdecomp-tui: cannot enter raw mode (needs a terminal)");
        return ExitCode::FAILURE;
    }
    let _ = stdout.execute(EnterAlternateScreen);
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = match Terminal::new(backend) {
        Ok(t) => t,
        Err(e) => {
            let _ = disable_raw_mode();
            eprintln!("torogao-layerdecomp-tui: cannot create terminal: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut exit = ExitCode::SUCCESS;
    loop {
        draw(&mut terminal, &app);
        match event::poll(Duration::from_millis(250)) {
            Ok(true) => {
                if let Ok(Event::Key(key)) = event::read() {
                    if app.on_key(key) {
                        break;
                    }
                }
            }
            Ok(false) => {}
            Err(e) => {
                eprintln!("torogao-layerdecomp-tui: event error: {e}");
                exit = ExitCode::FAILURE;
                break;
            }
        }
    }
    let _ = disable_raw_mode();
    let _ = terminal.backend_mut().execute(LeaveAlternateScreen);
    exit
}
