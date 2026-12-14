//! torogao-gen-traj — the sampler-trajectory proof driver.
//!
//! Runs one sampler over a scalar (1x1) latent under a toy
//! denoiser and prints the trajectory as JSON: the state at
//! every denoiser call (in call order) and the final state.
//! Its purpose is step-level comparison against the
//! oracle's own Python samplers driven with the same toy
//! model and the same injected noise (the Phase 3 harness
//! of the sampler/guidance breadth lane): both sides consume
//! identical inputs, so the trajectories must agree to
//! float tolerance.
//!
//! Toy denoisers: `constant:C` returns C everywhere;
//! `affine:A,C` returns A*x + C. Stochastic samplers draw
//! from a constant noise source of value `--noise`
//! (default 0).
//!
//! Usage: torogao-gen-traj --sampler NAME --sigmas S,S,...
//!   --x0 V --model constant:C|affine:A,C [--noise V]

use std::process::ExitCode;

use candle::{Device, Tensor};
use torogao_gen::sampler::{
    SamplerKind, dpmpp_2m, dpmpp_2m_sde, dpmpp_sde, euler, euler_ancestral, unipc,
};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(sampler_name), Some(sigmas_raw), Some(x0_raw), Some(model_raw)) = (
        arg(&args, "--sampler"),
        arg(&args, "--sigmas"),
        arg(&args, "--x0"),
        arg(&args, "--model"),
    ) else {
        eprintln!(
            "usage: torogao-gen-traj --sampler NAME --sigmas S,S,... --x0 V --model constant:C|affine:A,C [--noise V]"
        );
        return ExitCode::from(2);
    };
    let sampler = match SamplerKind::parse(&sampler_name) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let sigmas: Vec<f64> = match sigmas_raw.split(',').map(|v| v.parse::<f64>()).collect() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("error: --sigmas must be comma-separated numbers");
            return ExitCode::from(2);
        }
    };
    let x0: f32 = match x0_raw.parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("error: --x0 must be a number");
            return ExitCode::from(2);
        }
    };
    let noise_value: f32 = arg(&args, "--noise")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    let (affine_a, constant_c): (f64, f64) = if let Some(rest) = model_raw.strip_prefix("affine:") {
        let parts: Vec<f64> = rest.split(',').filter_map(|v| v.parse().ok()).collect();
        if parts.len() != 2 {
            eprintln!("error: affine model is affine:A,C");
            return ExitCode::from(2);
        }
        (parts[0], parts[1])
    } else if let Some(rest) = model_raw.strip_prefix("constant:") {
        match rest.parse() {
            Ok(c) => (0.0, c),
            Err(_) => {
                eprintln!("error: constant model is constant:C");
                return ExitCode::from(2);
            }
        }
    } else {
        eprintln!("error: --model must be constant:C or affine:A,C");
        return ExitCode::from(2);
    };

    let dev = Device::Cpu;
    let states: std::cell::RefCell<Vec<f64>> = std::cell::RefCell::new(Vec::new());
    let denoise = |x_in: &Tensor, _sigma: f64| -> torogao_gen::Result<Tensor> {
        let v = x_in.flatten_all()?.to_vec1::<f32>()?[0] as f64;
        states.borrow_mut().push(v);
        Ok(Tensor::new(vec![(affine_a * v + constant_c) as f32], &dev)?.reshape((1, 1))?)
    };
    let fresh_noise = || -> torogao_gen::Result<Tensor> {
        Ok(Tensor::new(vec![noise_value], &dev)?.reshape((1, 1))?)
    };
    let x = match Tensor::new(vec![x0], &dev).and_then(|t| t.reshape((1, 1))) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let out = match sampler {
        SamplerKind::Dpmpp2m => dpmpp_2m(x, &sigmas, denoise),
        SamplerKind::Euler => euler(x, &sigmas, denoise),
        SamplerKind::EulerAncestral => euler_ancestral(x, &sigmas, denoise, fresh_noise),
        SamplerKind::DpmppSde => dpmpp_sde(x, &sigmas, denoise, fresh_noise),
        SamplerKind::Dpmpp2mSde => dpmpp_2m_sde(x, &sigmas, denoise, fresh_noise),
        SamplerKind::Unipc => unipc(x, &sigmas, denoise),
    };
    let out = match out {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let final_v = match out.flatten_all().and_then(|t| t.to_vec1::<f32>()) {
        Ok(v) => v[0] as f64,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let states = states.borrow();
    let states_json: Vec<String> = states.iter().map(|v| format!("{v:.10}")).collect();
    println!(
        "{{\"sampler\": \"{}\", \"states\": [{}], \"final\": {:.10}}}",
        sampler.name(),
        states_json.join(", "),
        final_v
    );
    ExitCode::from(0)
}
