//! Probe / CLI surface for GLB embedded-animation sampling
//! (consumer-coverage tranche 3): load a GLB, sample one of
//! its embedded animations at a time in seconds, and print
//! the posed joint matrices' translations plus every driven
//! node's sampled rotation — the hand surface for the
//! `glb_anim` library API.
//!
//! Usage:
//!   glb-anim-probe FILE.glb ANIMATION TIME_SECONDS
//!
//! ANIMATION is an animation name or a decimal index.
//! Output is deterministic: the same file, animation and
//! time print byte-identical lines on every run.

use std::process::ExitCode;

use torogao_render3d::glb_anim::{
    animated_joint_matrices, load_glb_animations, setup_joint_matrices,
};
use torogao_render3d::model::load_model;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: glb-anim-probe FILE.glb ANIMATION TIME_SECONDS");
        return ExitCode::from(2);
    }
    let bytes = match std::fs::read(&args[1]) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("read {}: {error}", args[1]);
            return ExitCode::FAILURE;
        }
    };
    let time: f64 = match args[3].parse() {
        Ok(time) => time,
        Err(_) => {
            eprintln!("time {:?} is not a number", args[3]);
            return ExitCode::from(2);
        }
    };
    let model = match load_model(&bytes) {
        Ok(model) => model,
        Err(error) => {
            eprintln!("load model: {error}");
            return ExitCode::FAILURE;
        }
    };
    let animations = match load_glb_animations(&bytes) {
        Ok(animations) => animations,
        Err(error) => {
            eprintln!("load animations: {error}");
            return ExitCode::FAILURE;
        }
    };
    let animation = match args[2].parse::<usize>() {
        Ok(index) => animations.get(index),
        Err(_) => animations.iter().find(|a| a.name == args[2]),
    };
    let Some(animation) = animation else {
        eprintln!(
            "animation {:?} not found ({} animations present)",
            args[2],
            animations.len()
        );
        return ExitCode::FAILURE;
    };
    let setup = setup_joint_matrices(&model).expect("setup matrices");
    let posed = match animated_joint_matrices(&model, animation, time) {
        Ok(matrices) => matrices,
        Err(error) => {
            eprintln!("sample: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "animation {:?} duration {:.6}s sampled at {:.6}s",
        animation.name, animation.duration, time
    );
    for sample in animation.sample(time) {
        if let Some(q) = sample.rotation {
            println!(
                "node {} rotation [{:.8}, {:.8}, {:.8}, {:.8}]",
                sample.node, q[0], q[1], q[2], q[3]
            );
        }
        if let Some(w) = &sample.weights {
            let parts: Vec<String> = w.iter().map(|v| format!("{v:.8}")).collect();
            println!("node {} weights [{}]", sample.node, parts.join(", "));
        }
    }
    for (joint, (rest, now)) in setup.iter().zip(posed.iter()).enumerate() {
        let a = rest.translation();
        let b = now.translation();
        println!(
            "joint {joint} translation rest [{:.8}, {:.8}, {:.8}] posed [{:.8}, {:.8}, {:.8}]",
            a.x, a.y, a.z, b.x, b.y, b.z
        );
    }
    ExitCode::SUCCESS
}
