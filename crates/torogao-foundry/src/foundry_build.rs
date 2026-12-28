//! Port of `tools/foundry/foundry_build.py`: the hand-runnable
//! foundry driver. Template mode converts (template_to_spec), spec
//! mode builds directly, `--derive-physics` runs the spring
//! derivation over a spec's physics section instead of building.
//! The build itself still runs the D-654 builder under Blender —
//! `build_character.py` is Blender-host Python and stays; this
//! driver invokes it exactly as the Python driver did.

use crate::pyjson::*;
use crate::spring;
use crate::template_to_spec;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Locate the tools/foundry directory (the Python module's HERE):
/// $FOUNDRY_DIR, else the first ancestor of the CWD or of the
/// executable that contains tools/foundry/build_character.py, else
/// a CWD-relative tools/foundry.
pub fn find_foundry_dir() -> PathBuf {
    if let Ok(d) = std::env::var("FOUNDRY_DIR") {
        return PathBuf::from(d);
    }
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    for start in &starts {
        let mut p: Option<&Path> = Some(start.as_path());
        while let Some(dir) = p {
            let cand = dir.join("tools/foundry");
            if cand.join("build_character.py").exists() {
                return cand;
            }
            if dir.join("build_character.py").exists() && dir.join("spring_profiles.json").exists()
            {
                return dir.to_path_buf();
            }
            p = dir.parent();
        }
    }
    PathBuf::from("tools/foundry")
}

pub fn find_blender() -> String {
    if let Ok(b) = std::env::var("FOUNDRY_BLENDER") {
        return b;
    }
    if Path::new("/opt/Blender/bin/blender").exists() {
        return "/opt/Blender/bin/blender".into();
    }
    if let Ok(paths) = std::env::var("PATH") {
        for dir in paths.split(':') {
            let cand = Path::new(dir).join("blender");
            if cand.exists() {
                return cand.to_string_lossy().into_owned();
            }
        }
    }
    "blender".into()
}

pub fn load_json_pub(path: &Path) -> Result<Value, String> {
    load_json(path)
}

fn load_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {}", path.display(), e))
}

pub fn save_json(path: &Path, v: &Value, trailing_newline: bool) -> Result<(), String> {
    let mut s = dumps(v);
    if trailing_newline {
        s.push('\n');
    }
    std::fs::write(path, s).map_err(|e| e.to_string())
}

/// Run the factory builder for one spec; return the build record.
/// Err carries the Python SystemExit message.
pub fn build(
    spec_path: &Path,
    outdir: &Path,
    blender: Option<&str>,
    foundry_dir: &Path,
) -> Result<Value, String> {
    std::fs::create_dir_all(outdir).map_err(|e| e.to_string())?;
    let spec_name = spec_path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let dest = outdir.join(&spec_name);
    let abs = |p: &Path| -> PathBuf {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
    };
    if abs(spec_path) != abs(&dest) {
        std::fs::copy(spec_path, &dest).map_err(|e| e.to_string())?;
    }
    let builder = foundry_dir.join("build_character.py");
    let cmd: Vec<String> = vec![
        blender.map(|s| s.to_string()).unwrap_or_else(find_blender),
        "-b".into(),
        "-Y".into(),
        "--factory-startup".into(),
        "--offline-mode".into(),
        "-noaudio".into(),
        "--python-exit-code".into(),
        "1".into(),
        "--python".into(),
        builder.to_string_lossy().into_owned(),
        "--".into(),
        outdir.to_string_lossy().into_owned(),
        spec_name.clone(),
    ];
    println!("foundry_build: {}", cmd.join(" "));
    let out = Command::new(&cmd[0])
        .args(&cmd[1..])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let tail = |bytes: &[u8]| -> String {
            let s = String::from_utf8_lossy(bytes);
            let n = s.chars().count();
            if n > 4000 {
                s.chars().skip(n - 4000).collect()
            } else {
                s.into_owned()
            }
        };
        eprint!("{}", tail(&out.stdout));
        eprint!("{}", tail(&out.stderr));
        return Err(format!(
            "foundry_build: builder failed rc={}",
            out.status.code().unwrap_or(-1)
        ));
    }
    let rec_path = outdir.join("build_record.json");
    if !rec_path.exists() {
        return Err("foundry_build: no build_record.json produced".into());
    }
    let rec = load_json(&rec_path)?;
    println!(
        "foundry_build: bones={} body_verts={} glb={}",
        py_str(&rec["bones"]),
        py_str(&rec["body"]["verts"]),
        py_str(&rec["outputs"]["glb"])
    );
    Ok(rec)
}

fn derive_physics_mode(
    spec_path: &Path,
    outdir: &Path,
    vertices: Option<&Path>,
) -> Result<(), String> {
    let spec = load_json(spec_path)?;
    let mut phys = match spec.as_object().and_then(|m| m.get("physics")) {
        Some(p) if spring::py_truthy(p) => p.clone(),
        _ => {
            return Err(format!(
                "foundry_build: spec {} carries no physics section",
                spec_path.display()
            ));
        }
    };
    if let Some(vp) = vertices {
        let verts = load_json(vp)?;
        let mut m = phys.as_object().unwrap().clone();
        m.insert("vertices".into(), verts);
        phys = Value::Object(m);
    }
    let profiles = spring::load_profiles();
    let records = spring::derive_physics(&phys, &profiles)?;
    std::fs::create_dir_all(outdir).map_err(|e| e.to_string())?;
    let out_path = outdir.join("physics_records.json");
    save_json(&out_path, &records, true)?;
    println!(
        "foundry_build: derived {} rigids, {} joints, {} bones, {} patches -> {}",
        records["rigids"].as_array().unwrap().len(),
        records["joints"].as_array().unwrap().len(),
        records["bones_added"].as_array().unwrap().len(),
        records["weight_patches"].as_array().unwrap().len(),
        out_path.display()
    );
    Ok(())
}

const USAGE: &str = "usage: torogao-foundry build [-h] [--template TEMPLATE] [--delta DELTA] [--spec SPEC] --out OUT [--blender BLENDER] [--derive-physics] [--vertices VERTICES]";

/// The foundry_build CLI (argparse in the original; exit 2 on
/// usage errors, SystemExit strings on stderr with exit 1).
pub fn main_build(argv: &[String]) -> i32 {
    let mut template: Option<String> = None;
    let mut delta: Option<String> = None;
    let mut spec: Option<String> = None;
    let mut out: Option<String> = None;
    let mut blender: Option<String> = None;
    let mut vertices: Option<String> = None;
    let mut derive = false;
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        let take = |i: &mut usize| -> Option<String> {
            *i += 1;
            argv.get(*i).cloned()
        };
        match a.as_str() {
            "--template" => template = take(&mut i),
            "--delta" => delta = take(&mut i),
            "--spec" => spec = take(&mut i),
            "--out" => out = take(&mut i),
            "--blender" => blender = take(&mut i),
            "--vertices" => vertices = take(&mut i),
            "--derive-physics" => derive = true,
            _ => {
                eprintln!("{}", USAGE);
                eprintln!("torogao-foundry build: error: unrecognized argument {}", a);
                return 2;
            }
        }
        i += 1;
    }
    let out = match out {
        Some(o) => o,
        None => {
            eprintln!("{}", USAGE);
            eprintln!("torogao-foundry build: error: the following arguments are required: --out");
            return 2;
        }
    };
    let outdir = PathBuf::from(&out);
    let foundry_dir = find_foundry_dir();
    let mut spec_path: Option<PathBuf> = spec.map(PathBuf::from);
    if let Some(t) = &template {
        if delta.is_none() {
            eprintln!("{}", USAGE);
            eprintln!("torogao-foundry build: error: --template requires --delta");
            return 2;
        }
        let delta_path = PathBuf::from(delta.unwrap());
        let (tj, dj) = match (load_json(Path::new(t)), load_json(&delta_path)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                eprintln!("{}", e);
                return 1;
            }
        };
        if let Err(e) = std::fs::create_dir_all(&outdir) {
            eprintln!("{}", e);
            return 1;
        }
        let char = dj["character"].as_str().unwrap().to_lowercase();
        let sp = outdir.join(format!("{}_spec.json", char));
        let spec_v = template_to_spec::convert(&tj, &dj);
        if let Err(e) = save_json(&sp, &spec_v, true) {
            eprintln!("{}", e);
            return 1;
        }
        println!("foundry_build: derived spec -> {}", sp.display());
        spec_path = Some(sp);
    }
    let spec_path = match spec_path {
        Some(p) => p,
        None => {
            eprintln!("{}", USAGE);
            eprintln!("torogao-foundry build: error: give --spec or --template/--delta");
            return 2;
        }
    };
    let result = if derive {
        derive_physics_mode(&spec_path, &outdir, vertices.as_deref().map(Path::new))
    } else {
        build(&spec_path, &outdir, blender.as_deref(), &foundry_dir).map(|_| ())
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}
