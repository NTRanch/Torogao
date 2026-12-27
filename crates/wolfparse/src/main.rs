//! wolfparse CLI.
//!
//! Modes:
//! - `verify --data <game/Data dir> --out <dir>`: parse the whole corpus
//!   (Game.wolf, BasicData databases + projects, all MapData maps), write one JSON
//!   file per source file under `<dir>`, print a per-file report and a
//!   totals summary; exit 1 if any file fails.
//! - `expect-fail <file>...`: every named file must FAIL to parse (clean
//!   error, no panic); used for the Pro-protected backup originals.
//! - `parse <file> [--project <file>]`: parse one file, JSON to stdout.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::Serialize;
use wolfparse::common_event::parse_common_events;
use wolfparse::database::parse_database;
use wolfparse::game_dat::parse_game_dat;
use wolfparse::game_wolf::parse_game_wolf;
use wolfparse::map::parse_map;
use wolfparse::map_tree::{parse_map_tree, parse_map_tree_open_status};
use wolfparse::project::{parse_project, Project, ProjectLayout};
use wolfparse::reader::StringStats;
use wolfparse::tileset::parse_tileset_data;
use wolfparse::{ParseError, TextEncoding};

#[derive(Serialize)]
struct Envelope<T: Serialize> {
    format: &'static str,
    source_file: String,
    source_len: usize,
    stats: StringStats,
    data: T,
}

struct Ctx {
    projects: Vec<(String, Project)>,
}

impl Ctx {
    fn project_for(&self, dat_name: &str) -> Option<&Project> {
        let want = dat_name.replace(".dat", ".project");
        self.projects.iter().find(|(n, _)| *n == want).map(|(_, p)| p)
    }
}

/// Parse one file by name. Returns (format tag, JSON value, stats).
fn parse_named(
    name: &str,
    bytes: &[u8],
    ctx: &Ctx,
) -> Result<(String, serde_json::Value, StringStats), ParseError> {
    let enc = if name.starts_with("SysDataBaseBasic") {
        TextEncoding::ShiftJis
    } else {
        TextEncoding::Utf8
    };
    macro_rules! wrap {
        ($tag:literal, $res:expr) => {{
            let (data, stats) = $res?;
            let env = Envelope { format: $tag, source_file: name.to_string(), source_len: bytes.len(), stats, data };
            (env.format.to_string(), serde_json::to_value(&env).expect("serialize"), env.stats)
        }};
    }
    Ok(if name.ends_with(".project") {
        wrap!("project", parse_project(bytes, enc))
    } else if name.ends_with(".mps") {
        wrap!("map", parse_map(bytes))
    } else if name == "CommonEvent.dat" {
        wrap!("common_events", parse_common_events(bytes))
    } else if name == "Game.dat" {
        wrap!("game_dat", parse_game_dat(bytes))
    } else if name == "Game.wolf" {
        wrap!("game_wolf", parse_game_wolf(bytes).map(|g| (g, StringStats::default())))
    } else if name == "MapTree.dat" {
        wrap!("map_tree", parse_map_tree(bytes))
    } else if name == "MapTreeOpenStatus.dat" {
        wrap!("map_tree_open_status", parse_map_tree_open_status(bytes))
    } else if name == "TileSetData.dat" {
        wrap!("tileset_data", parse_tileset_data(bytes))
    } else if name.ends_with(".dat") {
        let empty = Project { layout: ProjectLayout::Pro, types: Vec::new() };
        let project = ctx.project_for(name).unwrap_or(&empty);
        wrap!("database", parse_database(bytes, project))
    } else {
        return Err(ParseError::BadMagic { at: 0, what: "unrecognized file name" });
    })
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| {
        eprintln!("cannot read {}: {e}", path.display());
        std::process::exit(2);
    })
}

fn mode_verify(data_dir: &Path, out_dir: &Path) -> ExitCode {
    let basic = data_dir.join("BasicData");
    let mapdir = data_dir.join("MapData");
    std::fs::create_dir_all(out_dir).expect("create out dir");

    let mut ctx = Ctx { projects: Vec::new() };
    let mut failures: Vec<String> = Vec::new();
    let mut totals = StringStats::default();
    let mut parsed = 0usize;

    let handle = |path: &Path, ctx: &Ctx, failures: &mut Vec<String>, totals: &mut StringStats, parsed: &mut usize| {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = read(path);
        match parse_named(&name, &bytes, ctx) {
            Ok((format, json, stats)) => {
                let out = out_dir.join(format!("{name}.json"));
                let f = std::fs::File::create(&out).expect("create json");
                serde_json::to_writer(f, &json).expect("write json");
                println!(
                    "OK   {name:<28} {format:<20} len={:<8} strings={:<7} chars={:<8} cjk={}",
                    bytes.len(), stats.strings, stats.string_chars, stats.cjk_chars
                );
                totals.add(&stats);
                *parsed += 1;
                Some((name, stats))
            }
            Err(e) => {
                println!("FAIL {name:<28} {e}");
                failures.push(format!("{name}: {e}"));
                None
            }
        }
    };

    // Projects first: databases decode against them.
    for proj_name in ["DataBase.project", "SysDatabase.project", "CDataBase.project", "SysDataBaseBasic.project"] {
        let path = basic.join(proj_name);
        let bytes = read(&path);
        let enc = if proj_name.starts_with("SysDataBaseBasic") { TextEncoding::ShiftJis } else { TextEncoding::Utf8 };
        match parse_project(&bytes, enc) {
            Ok((project, stats)) => {
                println!(
                    "OK   {proj_name:<28} {:<20} len={:<8} strings={:<7} chars={:<8} cjk={}",
                    "project", bytes.len(), stats.strings, stats.string_chars, stats.cjk_chars
                );
                totals.add(&stats);
                parsed += 1;
                let out = out_dir.join(format!("{proj_name}.json"));
                let env = Envelope { format: "project", source_file: proj_name.to_string(), source_len: bytes.len(), stats, data: &project };
                let f = std::fs::File::create(&out).expect("create json");
                serde_json::to_writer(f, &env).expect("write json");
                ctx.projects.push((proj_name.to_string(), project));
            }
            Err(e) => {
                println!("FAIL {proj_name:<28} {e}");
                failures.push(format!("{proj_name}: {e}"));
            }
        }
    }

    // Game.wolf sits in the Data root, not BasicData.
    handle(&data_dir.join("Game.wolf"), &ctx, &mut failures, &mut totals, &mut parsed);

    for dat_name in [
        "DataBase.dat",
        "SysDatabase.dat",
        "CDataBase.dat",
        "SysDataBaseBasic.dat",
        "CommonEvent.dat",
        "Game.dat",
        "MapTree.dat",
        "MapTreeOpenStatus.dat",
        "TileSetData.dat",
    ] {
        handle(&basic.join(dat_name), &ctx, &mut failures, &mut totals, &mut parsed);
    }

    let mut maps: Vec<PathBuf> = std::fs::read_dir(&mapdir)
        .expect("read MapData")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map_or(false, |x| x == "mps"))
        .collect();
    maps.sort();
    for m in &maps {
        handle(m, &ctx, &mut failures, &mut totals, &mut parsed);
    }

    println!("\n=== totals: {parsed} files parsed, {} failed ===", failures.len());
    println!(
        "strings={} string_chars={} cjk_chars={}",
        totals.strings, totals.string_chars, totals.cjk_chars
    );
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        for f in &failures {
            eprintln!("failure: {f}");
        }
        ExitCode::FAILURE
    }
}

fn mode_expect_fail(files: &[PathBuf]) -> ExitCode {
    let ctx = Ctx { projects: Vec::new() };
    let mut bad = 0;
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = read(path);
        match parse_named(&name, &bytes, &ctx) {
            Ok((format, _, _)) => {
                println!("UNEXPECTED-PARSE {name} parsed as {format}");
                bad += 1;
            }
            Err(e) => println!("clean-fail      {name}: {e}"),
        }
    }
    if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn mode_parse(path: &Path, project_path: Option<&Path>) -> ExitCode {
    let mut ctx = Ctx { projects: Vec::new() };
    if let Some(pp) = project_path {
        let bytes = read(pp);
        let enc = if pp.file_name().unwrap().to_string_lossy().starts_with("SysDataBaseBasic") {
            TextEncoding::ShiftJis
        } else {
            TextEncoding::Utf8
        };
        match parse_project(&bytes, enc) {
            Ok((p, _)) => ctx.projects.push((pp.file_name().unwrap().to_string_lossy().into_owned(), p)),
            Err(e) => {
                eprintln!("project parse failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let bytes = read(path);
    match parse_named(&name, &bytes, &ctx) {
        Ok((_, json, _)) => {
            println!("{}", serde_json::to_string(&json).expect("serialize"));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("parse failed: {e}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("verify") => {
            let mut data: Option<PathBuf> = None;
            let mut out: Option<PathBuf> = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--data" => {
                        data = args.get(i + 1).map(PathBuf::from);
                        i += 2;
                    }
                    "--out" => {
                        out = args.get(i + 1).map(PathBuf::from);
                        i += 2;
                    }
                    _ => {
                        eprintln!("unknown arg {}", args[i]);
                        return ExitCode::from(2);
                    }
                }
            }
            match (data, out) {
                (Some(d), Some(o)) => mode_verify(&d, &o),
                _ => {
                    eprintln!("usage: wolfparse verify --data <dir> --out <dir>");
                    ExitCode::from(2)
                }
            }
        }
        Some("expect-fail") => {
            let files: Vec<PathBuf> = args[2..].iter().map(PathBuf::from).collect();
            if files.is_empty() {
                eprintln!("usage: wolfparse expect-fail <file>...");
                return ExitCode::from(2);
            }
            mode_expect_fail(&files)
        }
        Some("parse") => {
            let path = args.get(2).map(PathBuf::from);
            let mut project: Option<PathBuf> = None;
            let mut i = 3;
            while i < args.len() {
                if args[i] == "--project" {
                    project = args.get(i + 1).map(PathBuf::from);
                    i += 2;
                } else {
                    eprintln!("unknown arg {}", args[i]);
                    return ExitCode::from(2);
                }
            }
            match path {
                Some(p) => mode_parse(&p, project.as_deref()),
                None => {
                    eprintln!("usage: wolfparse parse <file> [--project <file>]");
                    ExitCode::from(2)
                }
            }
        }
        _ => {
            eprintln!("usage: wolfparse <verify|expect-fail|parse> ...");
            ExitCode::from(2)
        }
    }
}
