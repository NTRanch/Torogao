//! The Phase 2 falsifier leg (DESIGN §6 Phase 2):
//! interactive-rate measurement of the editor command
//! stack on a factory-scale document. The measurement
//! is the deliverable either way: if the stack cannot
//! sustain interactive rates, this module's numbers are
//! the falsifier finding, not a defect to paper over.
//!
//! Interactive rate, named in advance: an editor
//! command must complete within one 60 Hz frame
//! (16_667 µs) on average for the stack to be driven
//! interactively; the report carries the measured mean
//! and the achieved commands/second, and the verdict
//! against that named bar.

use std::time::Instant;

use crate::core::{Command, EditorStack};
use crate::doc::{Bone, DOC_FORMAT, EditorDoc, GizmoMove, Vertex, WeightsPaint};

/// The interactive bar: mean command latency at or
/// below one 60 Hz frame, in microseconds.
pub const INTERACTIVE_FRAME_US: f64 = 16_667.0;

/// Factory-scale document dimensions.
pub const FACTORY_BONES: usize = 256;
pub const FACTORY_VERTICES: usize = 16_384;

/// Build the factory-scale document in code.
pub fn factory_doc() -> EditorDoc {
    let mut bones = Vec::with_capacity(FACTORY_BONES);
    for i in 0..FACTORY_BONES {
        bones.push(Bone {
            name: format!("bone{i}"),
            parent: if i == 0 {
                None
            } else {
                Some(format!("bone{}", i - 1))
            },
            len_milli: 100,
        });
    }
    let regions = ["shoulder", "arm", "hand", "torso"];
    let mut vertices = Vec::with_capacity(FACTORY_VERTICES);
    for i in 0..FACTORY_VERTICES {
        let region = regions[i % regions.len()].to_string();
        let mut weights = std::collections::BTreeMap::new();
        weights.insert(format!("bone{}", i % FACTORY_BONES), 500);
        vertices.push(Vertex {
            name: format!("v{i}"),
            region,
            pos_milli: [(i % 97) as i64, (i % 89) as i64, (i % 83) as i64],
            weights,
        });
    }
    EditorDoc {
        format: DOC_FORMAT.to_string(),
        name: "factory-bench".to_string(),
        bones,
        vertices,
        correctives: Vec::new(),
        ik: Vec::new(),
        blend: None,
    }
}

/// The throughput report: measured values only.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchReport {
    pub commands: usize,
    pub vertices: usize,
    pub bones: usize,
    pub elapsed_us: u128,
    pub mean_command_us: f64,
    pub commands_per_sec: f64,
    pub interactive_bar_us: f64,
    pub interactive_pass: bool,
}

/// Run `commands` alternating paint/move commands over
/// the factory document and measure the stack's rate.
/// Every command executes through the stack's real path
/// (delta history record, incremental digest refresh,
/// op-log append) — no shortcut.
pub fn run_bench(commands: usize) -> Result<BenchReport, String> {
    let mut stack = EditorStack::new();
    stack
        .execute(&Command::DocNew(factory_doc()))
        .map_err(|r| r.to_string())?;
    let start = Instant::now();
    for i in 0..commands {
        let cmd = if i % 2 == 0 {
            Command::WeightsPaint(WeightsPaint {
                bone: "bone7".to_string(),
                region: "shoulder".to_string(),
                weight_milli: 600,
            })
        } else {
            Command::GizmoMove(GizmoMove {
                region: "hand".to_string(),
                delta_milli: [1, 0, 0],
            })
        };
        stack.execute(&cmd).map_err(|r| r.to_string())?;
    }
    let elapsed = start.elapsed();
    let elapsed_us = elapsed.as_micros();
    let mean = elapsed_us as f64 / commands as f64;
    Ok(BenchReport {
        commands,
        vertices: FACTORY_VERTICES,
        bones: FACTORY_BONES,
        elapsed_us,
        mean_command_us: mean,
        commands_per_sec: if elapsed_us > 0 {
            commands as f64 * 1_000_000.0 / elapsed_us as f64
        } else {
            0.0
        },
        interactive_bar_us: INTERACTIVE_FRAME_US,
        interactive_pass: mean <= INTERACTIVE_FRAME_US,
    })
}
