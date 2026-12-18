//! torogao-scene-inspect — the human surface of torogao-scene.
//!
//! Usage:
//!   torogao-scene-inspect <scene.tscn> [--root <dir>]
//!       [--play <animation>] [--seconds <n>] [--step <dt>]
//!   torogao-scene-inspect --audio --root <dir>
//!       Census every scene under the root for audio player
//!       nodes and print the state each one declares.
//!
//! Loads a scene (with `--root`, the whole directory becomes
//! the resource registry, so instanced scenes and external
//! animation libraries resolve), prints the scene tree, its
//! signal connections, and its animation players; then steps
//! every autoplay animation (or the one named by `--play` on
//! the first player) for the given seconds and prints the
//! events playback produced. Exit codes: 0 success, 1 usage,
//! 2 load/parse failure, 3 runtime failure.

use std::path::PathBuf;
use std::process::ExitCode;

use torogao_scene::{AnimEvent, AnimPlayer, Registry, SceneTree, SignalTable, StreamPlayer};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::from(0),
        Err((code, message)) => {
            eprintln!("torogao-scene-inspect: {message}");
            ExitCode::from(code)
        }
    }
}

fn run(args: &[String]) -> Result<(), (u8, String)> {
    let mut scene_path: Option<PathBuf> = None;
    let mut root: Option<PathBuf> = None;
    let mut play: Option<String> = None;
    let mut audio = false;
    let mut seconds: f64 = 1.0;
    let mut step: f64 = 0.25;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                root = Some(PathBuf::from(
                    args.get(i)
                        .ok_or((1u8, "--root needs a directory".to_string()))?,
                ));
            }
            "--audio" => {
                audio = true;
            }
            "--play" => {
                i += 1;
                play = Some(
                    args.get(i)
                        .ok_or((1u8, "--play needs an animation name".to_string()))?
                        .clone(),
                );
            }
            "--seconds" => {
                i += 1;
                seconds = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .ok_or((1u8, "--seconds needs a number".to_string()))?;
            }
            "--step" => {
                i += 1;
                step = args
                    .get(i)
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| *v > 0.0)
                    .ok_or((1u8, "--step needs a positive number".to_string()))?;
            }
            other if other.starts_with("--") => {
                return Err((1, format!("unknown flag {other}")));
            }
            other => {
                if scene_path.is_some() {
                    return Err((1, format!("unexpected extra argument {other}")));
                }
                scene_path = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    if audio {
        let root_dir = root.ok_or((
            1u8,
            "usage: torogao-scene-inspect --audio --root <dir>".to_string(),
        ))?;
        return run_audio(&root_dir);
    }
    let scene_path = scene_path.ok_or((
        1u8,
        "usage: torogao-scene-inspect <scene.tscn> [--root <dir>] [--play <name>] [--seconds <n>] [--step <dt>]"
            .to_string(),
    ))?;

    let mut registry = Registry::new();
    if let Some(root_dir) = &root {
        registry
            .load_dir(root_dir)
            .map_err(|e| (2u8, format!("registry load failed: {e}")))?;
        for failure in registry.failures() {
            eprintln!("  load failure: {} — {}", failure.path, failure.message);
        }
    }
    let text = std::fs::read_to_string(&scene_path)
        .map_err(|e| (2u8, format!("cannot read {}: {e}", scene_path.display())))?;
    let res_key = match &root {
        Some(root_dir) => scene_path
            .strip_prefix(root_dir)
            .map(|rel| Registry::normalize(&rel.to_string_lossy().replace('\\', "/")))
            .unwrap_or_else(|_| Registry::normalize(&scene_path.to_string_lossy())),
        None => Registry::normalize(&scene_path.to_string_lossy()),
    };
    registry
        .insert_text(&res_key, &text)
        .map_err(|e| (2u8, format!("parse failed: {e}")))?;
    let scene_def = registry
        .scene(&res_key)
        .ok_or_else(|| (2u8, format!("{res_key} did not define a scene")))?
        .clone();

    let mut tree = SceneTree::new();
    let root_id = tree
        .instantiate(&scene_def, &registry)
        .map_err(|e| (3u8, format!("instantiation failed: {e}")))?;
    println!("scene: {res_key}");
    println!("nodes: {}", tree.len());
    print_tree(&tree, root_id, 0);

    let table = SignalTable::bind(&tree, root_id, &scene_def.connections)
        .map_err(|e| (3u8, format!("signal bind failed: {e}")))?;
    println!("connections: {}", table.len());
    for c in table.connections() {
        let from = tree.path_of(c.from).unwrap_or_default();
        let to = tree.path_of(c.to).unwrap_or_default();
        println!("  {from} .{} -> {to} .{}", c.signal, c.method);
    }

    // Bind every AnimationPlayer node and step playback.
    let mut players: Vec<AnimPlayer> = Vec::new();
    let mut stack = vec![root_id];
    while let Some(id) = stack.pop() {
        if let Some(node) = tree.node(id) {
            stack.extend(node.children.iter().copied());
            if node.type_name == "AnimationPlayer" {
                match AnimPlayer::bind(&tree, &registry, &scene_def, id) {
                    Ok(player) => players.push(player),
                    Err(e) => {
                        eprintln!("  player bind failed at #{}: {e}", id);
                    }
                }
            }
        }
    }
    println!("animation players: {}", players.len());
    for player in &players {
        println!(
            "  player at {}: animations [{}] autoplay {:?}",
            tree.path_of(player.node()).unwrap_or_default(),
            player.animation_names().join(", "),
            player.autoplay()
        );
    }
    let mut events_seen = 0usize;
    for player in &mut players {
        if let Some(name) = &play {
            if player.animation_names().iter().any(|n| n == name) {
                player
                    .play(name)
                    .map_err(|e| (3u8, format!("play failed: {e}")))?;
            }
        } else {
            player
                .play_autoplay()
                .map_err(|e| (3u8, format!("autoplay failed: {e}")))?;
        }
    }
    let mut elapsed = 0.0;
    while elapsed < seconds {
        let dt = step.min(seconds - elapsed);
        for player in &mut players {
            player.advance(&mut tree, dt);
            for event in player.take_events() {
                events_seen += 1;
                match event {
                    AnimEvent::MethodCall { node, method, args } => {
                        println!(
                            "  event: method {method} on {} ({} args)",
                            tree.path_of(node).unwrap_or_default(),
                            args.len()
                        );
                    }
                    AnimEvent::Finished { name } => {
                        println!("  event: finished {name}");
                    }
                    AnimEvent::PlayRequested { player, name } => {
                        println!(
                            "  event: play {name} on {}",
                            tree.path_of(player).unwrap_or_default()
                        );
                    }
                }
            }
        }
        elapsed += dt;
    }
    println!("stepped {seconds}s in {step}s steps; events: {events_seen}");
    Ok(())
}

fn print_tree(tree: &SceneTree, id: usize, depth: usize) {
    let Some(node) = tree.node(id) else { return };
    let indent = "  ".repeat(depth + 1);
    let inst = if node.instance_root {
        " [instance]"
    } else {
        ""
    };
    println!("{indent}{} : {}{inst}", node.name, node.type_name);
    for child in node.children.clone() {
        print_tree(tree, child, depth + 1);
    }
}

/// The audio census: walk a root for `.tscn` files, parse
/// each into the registry, and adopt every audio player node
/// it declares. Parse failures are reported and skipped, so
/// the census covers the population that parses — the same
/// population the runtime itself can load.
fn run_audio(root_dir: &std::path::Path) -> Result<(), (u8, String)> {
    let mut files = Vec::new();
    collect_scenes(root_dir, &mut files);
    files.sort();
    let mut registry = Registry::new();
    let mut players_total = 0usize;
    let mut scenes_with_audio = 0usize;
    for file in &files {
        let Ok(text) = std::fs::read_to_string(file) else {
            eprintln!("  unreadable: {}", file.display());
            continue;
        };
        let rel = file.strip_prefix(root_dir).unwrap_or(file);
        let key = Registry::normalize(&rel.to_string_lossy().replace('\\', "/"));
        if let Err(e) = registry.insert_text(&key, &text) {
            eprintln!("  parse failure: {key} — {e}");
            continue;
        }
        let Some(def) = registry.scene(&key) else {
            continue;
        };
        let mut scene_players = 0usize;
        for node in &def.nodes {
            if let Some(player) = StreamPlayer::from_node_def(def, node) {
                scene_players += 1;
                println!(
                    "{key} :: {} : {} custom={} stream={:?} autoplay={} volume_db={}",
                    node.name,
                    node.type_name.as_deref().unwrap_or(""),
                    player.volume().is_custom(),
                    player.stream(),
                    player.autoplay(),
                    player.volume_db()
                );
            }
        }
        if scene_players > 0 {
            scenes_with_audio += 1;
        }
        players_total += scene_players;
    }
    println!(
        "audio players: {players_total} across {scenes_with_audio} scenes ({} scene files)",
        files.len()
    );
    Ok(())
}

fn collect_scenes(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    const MAX_FILES: usize = 10_000;
    if out.len() >= MAX_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_scenes(&path, out);
        } else if path.extension().is_some_and(|e| e == "tscn") {
            out.push(path);
        }
        if out.len() >= MAX_FILES {
            return;
        }
    }
}
