//! CLI for torogao-matslots: `bake`, `recolor`, `slots`.
//!
//! bake    <in.glb> <out.glb>
//! recolor <in.glb> <out.glb> <slot>=<r,g,b> [...]
//! slots   <in.glb>

use std::collections::BTreeMap;
use std::process::ExitCode;

fn fail(msg: String) -> ExitCode {
    eprintln!("torogao-matslots: {msg}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let verb = args.first().map(String::as_str).unwrap_or("");
    match verb {
        "bake" if args.len() == 3 => {
            let bytes = match std::fs::read(&args[1]) {
                Ok(b) => b,
                Err(e) => return fail(e.to_string()),
            };
            match torogao_matslots::bake(&bytes, &torogao_matslots::BakeOptions::default()) {
                Ok((out, table)) => {
                    if let Err(e) = std::fs::write(&args[2], &out) {
                        return fail(e.to_string());
                    }
                    println!(
                        "baked {} slot(s), mask {}x{} -> {}",
                        table.slots.len(),
                        table.mask_size[0],
                        table.mask_size[1],
                        args[2]
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e.to_string()),
            }
        }
        "recolor" if args.len() >= 4 => {
            let mut tints: BTreeMap<String, [f32; 3]> = BTreeMap::new();
            for spec in &args[3..] {
                let Some((name, rgb)) = spec.split_once('=') else {
                    return fail(format!("bad tint spec {spec:?}, want slot=r,g,b"));
                };
                let parts: Vec<f32> = rgb.split(',').filter_map(|p| p.parse().ok()).collect();
                if parts.len() != 3 {
                    return fail(format!("bad tint spec {spec:?}, want slot=r,g,b"));
                }
                tints.insert(name.to_string(), [parts[0], parts[1], parts[2]]);
            }
            let bytes = match std::fs::read(&args[1]) {
                Ok(b) => b,
                Err(e) => return fail(e.to_string()),
            };
            match torogao_matslots::recolor(&bytes, &tints) {
                Ok((out, report)) => {
                    if let Err(e) = std::fs::write(&args[2], &out) {
                        return fail(e.to_string());
                    }
                    for s in &report.slots {
                        println!("{}: {:?}, {} texel(s) changed", s.name, s.path, s.texels_changed);
                    }
                    println!("-> {}", args[2]);
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e.to_string()),
            }
        }
        "slots" if args.len() == 2 => {
            let bytes = match std::fs::read(&args[1]) {
                Ok(b) => b,
                Err(e) => return fail(e.to_string()),
            };
            match torogao_matslots::parse_glb(&bytes)
                .and_then(|g| torogao_matslots::slot_table(&g))
            {
                Ok(table) => {
                    match serde_json::to_string_pretty(&table) {
                        Ok(s) => println!("{s}"),
                        Err(e) => return fail(e.to_string()),
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e.to_string()),
            }
        }
        _ => fail("usage: torogao-matslots bake <in> <out> | recolor <in> <out> <slot=r,g,b>... | slots <in>".into()),
    }
}
