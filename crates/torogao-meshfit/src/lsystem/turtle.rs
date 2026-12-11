// The turtle interpreter: a cleaned L-system string becomes
// a polyline (vertices + edges) — the surface the artefact's
// LSystem Renderer group emits. (The artefact's separate
// wrap group additionally welds that output with a Merge by
// Distance; welding is a downstream mesh operation, not the
// renderer's, and is not reproduced here — the parity
// battery in `tests.rs` compares against the welded surface
// with the weld's own tolerance.)
//!
//! Turtle state and symbol semantics, derived from the
//! artefact's LSystem Renderer group (its named frames:
//! Turn Angle (+,-), Pitch Angle (&,^), Roll Angle (\,/),
//! Length, LIFO Stack Update, Random Angle (~)) and verified
//! against the artefact's own evaluated output (the parity
//! battery in `tests.rs`):
//!
//! - The turtle starts at the origin with heading +Z. Its
//!   orientation is an Euler XYZ angle triple in degrees,
//!   accumulated per symbol; the heading is the triple applied
//!   to +Z in Blender's Euler XYZ order
//!   (R = Rz * Ry * Rx), matching the artefact's angle
//!   attribute and Rotate Vector wiring.
//! - `F` draws: emit a segment from the current position
//!   along the heading by the current step length, and move.
//! - `+` / `-`: angle.y += / -= angle_add.y (turn).
//! - `&` / `^`: angle.x -= / += angle_add.x (pitch).
//! - `/` / `\`: angle.z -= / += angle_add.z (roll).
//! - `[` pushes (position, angle, step length); `]` pops.
//! - `"` multiplies the step length by step_size_scale;
//!   `_` divides it (the artefact's Length frame, whose
//!   factor input is the Step Size Scale interface value).
//! - `~` adds a random angle vector: per axis, a draw in
//!   `[0, max_rand_angle_deg[axis])` from the seeded stream
//!   (see `rng.rs` for the contract and its named divergence
//!   from the artefact's Blender Random Value node).
//! - Any other character is a no-op (the artefact's renderer
//!   matches only the symbols above; unmatched characters
//!   produce points but no motion or drawing).
//!
//! Estate contracts where the artefact's node graph has no
//! defined behaviour: `]` with an empty stack is a typed
//! error (the graph would read an empty stack attribute);
//! unclosed `[` at end of string is tolerated, the pushed
//! state simply never being restored. Work is bounded: at
//! most [`MAX_SEGMENTS`] drawn segments and a stack at most
//! [`MAX_STACK_DEPTH`] deep, both refused with typed errors.

use super::LSystemError;
use super::rng::SeededRng;

/// Maximum segments one interpretation may emit.
pub const MAX_SEGMENTS: usize = 4_000_000;
/// Maximum bracket nesting depth.
pub const MAX_STACK_DEPTH: usize = 10_000;

/// Turtle parameters — the artefact's LSystem Main interface
/// values that reach the renderer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurtleParams {
    /// Base step length of one `F` (Main: Line Length).
    pub line_length: f32,
    /// Factor for the `"` / `_` step-length operators
    /// (Main: Step Size Scale).
    pub step_size_scale: f32,
    /// The Angle Add vector, in degrees, one component per
    /// rotation class (x = pitch, y = turn, z = roll).
    pub angle_add_deg: [f32; 3],
    /// Seed for the `~` operator's stream (Main: Seed).
    pub seed: u64,
    /// Per-axis cap, in degrees, for the `~` operator's
    /// random angle (the renderer's Max Rand Angle input;
    /// the artefact's node default is 180 per axis).
    pub max_rand_angle_deg: [f32; 3],
    /// Main's Scale Length by Iter switch: when set, the
    /// starting step length is multiplied by
    /// `scale_factor^iterations` before interpretation (the
    /// Main group's switch between the plain line length and
    /// the Scale Factor chain). Off in every censused preset.
    pub scale_length_by_iter: bool,
    /// Main's Scale Factor, used only when
    /// `scale_length_by_iter` is set.
    pub scale_factor: f32,
    /// The iteration count the string was expanded with,
    /// used only by the Scale Length by Iter chain.
    pub iterations: u32,
}

impl TurtleParams {
    /// The artefact's interface defaults (LSystem Main:
    /// Line Length 1, Step Size Scale 1, Angle Add zero,
    /// Seed 24, Scale Length by Iter off, Scale Factor 1),
    /// with the renderer's Max Rand Angle node default of
    /// 180 degrees per axis.
    pub fn artefact_default() -> Self {
        Self {
            line_length: 1.0,
            step_size_scale: 1.0,
            angle_add_deg: [0.0, 0.0, 0.0],
            seed: 24,
            max_rand_angle_deg: [180.0, 180.0, 180.0],
            scale_length_by_iter: false,
            scale_factor: 1.0,
            iterations: 0,
        }
    }
}

/// A drawn polyline: shared vertices and the edges between
/// them, in draw order. Consecutive segments share a vertex;
/// a `]` pop (or any position restore) starts a new vertex,
/// so edges never span a discontinuity.
#[derive(Debug, Clone, PartialEq)]
pub struct Polyline {
    /// Vertex positions, in emission order.
    pub vertices: Vec<[f32; 3]>,
    /// Edges as vertex-index pairs, in draw order.
    pub edges: Vec<[u32; 2]>,
}

/// One stack frame: the full restorable turtle state.
#[derive(Debug, Clone, Copy)]
struct TurtleState {
    position: [f64; 3],
    angle_deg: [f64; 3],
    step_length: f64,
}

/// The heading for an Euler XYZ angle triple in degrees:
/// `(0, 0, 1)` rotated by Rz(z) * Ry(y) * Rx(x), Blender's
/// Euler XYZ composition order.
fn heading_from_angle_deg(angle_deg: [f64; 3]) -> [f64; 3] {
    let (ax, ay, az) = (
        angle_deg[0].to_radians(),
        angle_deg[1].to_radians(),
        angle_deg[2].to_radians(),
    );
    // Rx applied to +Z.
    let v = [0.0, -ax.sin(), ax.cos()];
    // Ry applied next.
    let v = [v[2] * ay.sin(), v[1], v[2] * ay.cos()];
    // Rz applied last.
    let (sx, cx) = (az.sin(), az.cos());
    [v[0] * cx - v[1] * sx, v[0] * sx + v[1] * cx, v[2]]
}

/// Interpret a cleaned string (see `expand::clean`) as a
/// polyline under `params`.
///
/// Rejects: a `]` with an empty stack, output beyond
/// [`MAX_SEGMENTS`], or nesting beyond [`MAX_STACK_DEPTH`].
pub fn interpret(cleaned: &str, params: &TurtleParams) -> Result<Polyline, LSystemError> {
    let mut step_length = f64::from(params.line_length);
    if params.scale_length_by_iter {
        step_length *= f64::from(params.scale_factor).powi(
            i32::try_from(params.iterations).map_err(|_| LSystemError::TooManyIterations {
                requested: params.iterations,
            })?,
        );
    }
    let angle_add = [
        f64::from(params.angle_add_deg[0]),
        f64::from(params.angle_add_deg[1]),
        f64::from(params.angle_add_deg[2]),
    ];
    let max_rand = [
        f64::from(params.max_rand_angle_deg[0]),
        f64::from(params.max_rand_angle_deg[1]),
        f64::from(params.max_rand_angle_deg[2]),
    ];
    let scale = f64::from(params.step_size_scale);

    let mut state = TurtleState {
        position: [0.0, 0.0, 0.0],
        angle_deg: [0.0, 0.0, 0.0],
        step_length,
    };
    let mut stack: Vec<TurtleState> = Vec::new();
    let mut rng = SeededRng::new(params.seed);
    let mut polyline = Polyline {
        vertices: Vec::new(),
        edges: Vec::new(),
    };
    // Index of the vertex the next segment starts from, when
    // it continues the previous segment; None forces a fresh
    // start vertex (start of string, and after every pop).
    let mut pen_vertex: Option<u32> = None;

    for symbol in cleaned.chars() {
        match symbol {
            'F' => {
                if polyline.edges.len() >= MAX_SEGMENTS {
                    return Err(LSystemError::TooManySegments {
                        limit: MAX_SEGMENTS,
                    });
                }
                let heading = heading_from_angle_deg(state.angle_deg);
                let start = match pen_vertex {
                    Some(index) => index,
                    None => push_vertex(&mut polyline, state.position),
                };
                let end_position = [
                    state.position[0] + heading[0] * state.step_length,
                    state.position[1] + heading[1] * state.step_length,
                    state.position[2] + heading[2] * state.step_length,
                ];
                let end = push_vertex(&mut polyline, end_position);
                polyline.edges.push([start, end]);
                state.position = end_position;
                pen_vertex = Some(end);
            }
            '+' => state.angle_deg[1] += angle_add[1],
            '-' => state.angle_deg[1] -= angle_add[1],
            '&' => state.angle_deg[0] -= angle_add[0],
            '^' => state.angle_deg[0] += angle_add[0],
            '/' => state.angle_deg[2] -= angle_add[2],
            '\\' => state.angle_deg[2] += angle_add[2],
            '[' => {
                if stack.len() >= MAX_STACK_DEPTH {
                    return Err(LSystemError::StackTooDeep {
                        limit: MAX_STACK_DEPTH,
                    });
                }
                stack.push(state);
            }
            ']' => {
                state = stack.pop().ok_or(LSystemError::UnbalancedPop)?;
                pen_vertex = None;
            }
            '"' => state.step_length *= scale,
            '_' => state.step_length /= scale,
            '~' => {
                for axis in 0..3 {
                    state.angle_deg[axis] += rng.next_unit_f64() * max_rand[axis];
                }
            }
            _ => {}
        }
    }
    Ok(polyline)
}

/// Append a vertex and return its index. The polyline's
/// vertex count is bounded by construction: at most one
/// start vertex per segment plus one end vertex per segment,
/// and segments are capped by [`MAX_SEGMENTS`].
fn push_vertex(polyline: &mut Polyline, position: [f64; 3]) -> u32 {
    let index =
        u32::try_from(polyline.vertices.len()).expect("vertex count bounded by MAX_SEGMENTS");
    polyline
        .vertices
        .push([position[0] as f32, position[1] as f32, position[2] as f32]);
    index
}
