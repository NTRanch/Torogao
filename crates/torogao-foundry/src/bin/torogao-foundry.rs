//! torogao-foundry CLI: subcommands mirroring the six ported
//! tools/foundry Python tools (see the crate lib docs).

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use torogao_foundry::docstrings::*;
use torogao_foundry::foundry_build::{self, find_foundry_dir, load_json_pub, save_json};
use torogao_foundry::measure::{self, Stations};
use torogao_foundry::pyjson::*;
use torogao_foundry::{gate, physics_gate, spring, template_to_spec};

fn load(path: &str) -> Result<Value, i32> {
    load_json_pub(Path::new(path)).map_err(|e| {
        eprintln!("{}", e);
        1
    })
}

fn template_to_spec_main(argv: &[String]) -> i32 {
    if argv.len() != 3 {
        println!("{}\n", TEMPLATE_TO_SPEC_DOC);
        return 2;
    }
    let (template, delta) = match (load(&argv[0]), load(&argv[1])) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(c), _) | (_, Err(c)) => return c,
    };
    if template.get("format").and_then(|f| f.as_str()) != Some("proportion-template/1") {
        eprintln!("template_to_spec: not a proportion-template/1 spec");
        return 1;
    }
    if delta.get("format").and_then(|f| f.as_str()) != Some("foundry-delta/1") {
        eprintln!("template_to_spec: not a foundry-delta/1 delta");
        return 1;
    }
    let spec = template_to_spec::convert(&template, &delta);
    if let Err(e) = save_json(Path::new(&argv[2]), &spec, true) {
        eprintln!("{}", e);
        return 1;
    }
    println!(
        "template_to_spec: {} (z_scale {:.5}) -> {}",
        spec["character"].as_str().unwrap_or_default(),
        spec["z_scale"].as_f64().unwrap_or(0.0),
        argv[2]
    );
    0
}

fn spring_derivation_main(argv: &[String]) -> i32 {
    if argv.len() != 1 && argv.len() != 2 {
        println!("{}\n", SPRING_DERIVATION_DOC);
        return 2;
    }
    let section = match load(&argv[0]) {
        Ok(v) => v,
        Err(c) => return c,
    };
    let profiles = spring::load_profiles();
    let records = match spring::derive_physics(&section, &profiles) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ValueError: {}", e);
            return 1;
        }
    };
    let blob = format!("{}\n", dumps(&records));
    if argv.len() == 2 {
        if let Err(e) = std::fs::write(&argv[1], &blob) {
            eprintln!("{}", e);
            return 1;
        }
        println!(
            "spring_derivation: {} rigids, {} joints, {} bones, {} patches -> {}",
            records["rigids"].as_array().unwrap().len(),
            records["joints"].as_array().unwrap().len(),
            records["bones_added"].as_array().unwrap().len(),
            records["weight_patches"].as_array().unwrap().len(),
            argv[1]
        );
    } else {
        print!("{}", blob);
    }
    0
}

fn measure_main(argv: &[String]) -> i32 {
    if argv.len() != 2 && argv.len() != 3 {
        println!("{}\n", MEASURE_FACTORY_DOC);
        return 2;
    }
    let stature: f64 = match argv[1].parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!(
                "ValueError: could not convert string to float: '{}'",
                argv[1]
            );
            return 1;
        }
    };
    let stations = if argv.len() == 3 {
        match load(&argv[2]) {
            Ok(v) => Stations::from_json(&v),
            Err(c) => return c,
        }
    } else {
        Stations::default()
    };
    match measure::measure(&argv[0], stature, &stations) {
        Ok(m) => {
            let pairs: Vec<(&str, Value)> = m.iter().map(|(k, v)| (k.as_str(), fnum(*v))).collect();
            println!("{}", dumps(&obj(pairs)));
            0
        }
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn physics_gate_main(argv: &[String]) -> i32 {
    let mut out: Option<String> = None;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--out" => {
                i += 1;
                out = argv.get(i).cloned();
            }
            _ => {
                eprintln!("usage: torogao-foundry physics-gate --out OUT");
                return 2;
            }
        }
        i += 1;
    }
    match out {
        Some(o) => match physics_gate::run(Path::new(&o)) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("{}", e);
                1
            }
        },
        None => {
            eprintln!("usage: torogao-foundry physics-gate --out OUT");
            2
        }
    }
}

fn gate_main(argv: &[String]) -> i32 {
    let mut out: Option<String> = None;
    let mut blender: Option<String> = None;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--out" => {
                i += 1;
                out = argv.get(i).cloned();
            }
            "--blender" => {
                i += 1;
                blender = argv.get(i).cloned();
            }
            _ => {
                eprintln!("usage: torogao-foundry gate --out OUT [--blender PATH]");
                return 2;
            }
        }
        i += 1;
    }
    let out = match out {
        Some(o) => o,
        None => {
            eprintln!("usage: torogao-foundry gate --out OUT [--blender PATH]");
            return 2;
        }
    };
    let foundry_dir = find_foundry_dir();
    match gate::run(&PathBuf::from(out), blender.as_deref(), &foundry_dir) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() {
        eprintln!(
            "usage: torogao-foundry <template-to-spec|spring-derivation|physics-gate|measure|build|gate> ..."
        );
        return ExitCode::from(2);
    }
    let code = match argv[0].as_str() {
        "template-to-spec" => template_to_spec_main(&argv[1..]),
        "spring-derivation" => spring_derivation_main(&argv[1..]),
        "physics-gate" => physics_gate_main(&argv[1..]),
        "measure" => measure_main(&argv[1..]),
        "build" => foundry_build::main_build(&argv[1..]),
        "gate" => gate_main(&argv[1..]),
        other => {
            eprintln!("torogao-foundry: unknown subcommand {}", other);
            2
        }
    };
    ExitCode::from(code as u8)
}
