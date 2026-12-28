//! B3M leg3 specimen comparator (estate side): drives a
//! model's physics3 simulation with a recorded input
//! sequence and captures the resulting parameter values, as
//! f32 bit patterns, after every step, in moc parameter
//! order — the mirror of the Cubism SDK harness
//! (physmain.cpp in the specimen home).
//!
//! Usage: torogao-live2d-physpec <model-dir> <inputs.txt>
//!          <out.txt>
//! inputs.txt: first line "steps N", then "<step> <Id>
//! <value>" assignment lines, applied (in file order)
//! before that step's simulation step. Physics outputs are
//! merged back into the parameter state after each step,
//! the way a runtime's outputs persist in the model.

use std::collections::BTreeMap;
use std::process::ExitCode;

use torogao_live2d::{Model, PhysicsSim};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: torogao-live2d-physpec <model-dir> <inputs.txt> <out.txt>");
        return ExitCode::from(2);
    }
    match run(&args[1], &args[2], &args[3]) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("physpec: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(model_dir: &str, inputs_path: &str, out_path: &str) -> Result<(), String> {
    let model = Model::load_dir(std::path::Path::new(model_dir)).map_err(|e| e.to_string())?;
    let rig = model
        .physics_rig()
        .ok_or("model carries no physics3 document")?
        .map_err(|e| e.to_string())?;

    let text = std::fs::read_to_string(inputs_path).map_err(|e| e.to_string())?;
    let mut lines = text.lines();
    let header = lines.next().ok_or("inputs: empty")?;
    let steps: usize = header
        .strip_prefix("steps ")
        .and_then(|n| n.parse().ok())
        .ok_or("inputs: bad header")?;
    let mut assignments: BTreeMap<usize, Vec<(String, f32)>> = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let step: usize = parts
            .next()
            .and_then(|p| p.parse().ok())
            .ok_or("inputs: bad step")?;
        let id = parts.next().ok_or("inputs: bad id")?.to_string();
        let value: f32 = parts
            .next()
            .and_then(|p| p.parse().ok())
            .ok_or("inputs: bad value")?;
        assignments.entry(step).or_default().push((id, value));
    }

    // Parameter state: moc defaults, in moc order.
    let mut values: BTreeMap<String, f32> = model
        .moc3
        .parameters
        .iter()
        .map(|p| (p.id.clone(), p.default))
        .collect();

    let mut sim = PhysicsSim::new(rig, &model.moc3.parameters);
    let mut out = String::new();
    out.push_str(&format!("params={}\n", model.moc3.parameters.len()));
    for (i, p) in model.moc3.parameters.iter().enumerate() {
        out.push_str(&format!(
            "param {} {} min {:08x} max {:08x} default {:08x}\n",
            i,
            p.id,
            p.min.to_bits(),
            p.max.to_bits(),
            p.default.to_bits()
        ));
    }
    for step in 0..steps {
        if let Some(list) = assignments.get(&step) {
            for (id, value) in list {
                values.insert(id.clone(), *value);
            }
        }
        let driven = sim.step(&values);
        for (id, value) in &driven {
            values.insert(id.clone(), *value);
        }
        out.push_str(&format!("step {step}"));
        for p in &model.moc3.parameters {
            let v = values.get(&p.id).copied().unwrap_or(p.default);
            out.push_str(&format!(" {:08x}", v.to_bits()));
        }
        out.push('\n');
    }
    std::fs::write(out_path, out).map_err(|e| e.to_string())
}
