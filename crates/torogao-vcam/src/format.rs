//! The `torogao-vcam` text format, version 1: a line-oriented,
//! hand-authorable scene format with canonical serialization.
//!
//! Grammar (one statement per line; `#` starts a comment; blank
//! lines are ignored):
//!
//! ```text
//! torogao-vcam 1
//! targets <count>
//! host-layers <u32>
//! bounds <minx> <miny> <minz> <maxx> <maxy> <maxz>     (optional)
//! shot <name>
//!   priority <i32>
//!   layers <u32>
//!   position <x> <y> <z>
//!   rotation <x> <y> <z> <w>
//!   fov <degrees>
//!   up <x> <y> <z>
//!   tween <duration-seconds> <transition> <ease>
//!   follow none
//!   follow glued <target> [damping <x> <y> <z>]
//!   follow simple <target> <ox> <oy> <oz> [damping ...]
//!   follow group <t1,t2,...> <ox> <oy> <oz> distance <d> [damping ...]
//!   follow group <t1,t2,...> <ox> <oy> <oz> auto <min> <max> <divisor> [damping ...]
//!   follow path <target> <ox> <oy> <oz> points <x,y,z;x,y,z;...> [damping ...]
//!   follow framed <target> <ox> <oy> <oz> distance <d> aspect <a>
//!        deadzone <wl> <wr> <ht> <hb> <df> <db> [center-on-active <bool>] [damping ...]
//!   lookat none
//!   lookat mimic|simple <target> <ox> <oy> <oz> [damping-seconds <s>]
//!   lookat group <t1,t2,...> <ox> <oy> <oz> [damping-seconds <s>]
//!   lock <x|-> <y|-> <z|-> <vx> <vy> <vz>
//!   noise <seed> <amplitude> <frequency> <rot:on|off> <pos:on|off>
//!        <rmx> <rmy> <rmz> <pmx> <pmy> <pmz>
//! end
//! ```
//!
//! Canonical form: floats print as the shortest string that parses
//! back to the identical f64, with negative zero normalized to `0`;
//! shots print in declaration order with fields in the order above.
//! Serializing a parsed scene reproduces the input byte-for-byte
//! when the input was canonical, and parse ∘ serialize is always
//! the identity on values.

use crate::easing::{Ease, Transition};
use crate::math::{Quat, Vec3};
use crate::spec::{
    AxisLock, CameraBounds, FORMAT_VERSION, FollowSpec, GroupDistance, LookAtSpec, NoiseSpec,
    SceneSpec, ShotSpec, SpecError,
};

/// Why a scene text was refused. Parse errors carry a 1-based line
/// number and a message naming the offending token or field.
#[derive(Debug, Clone, PartialEq)]
pub enum FormatError {
    Parse { line: usize, message: String },
    Spec(SpecError),
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FormatError::Parse { line, message } => {
                write!(f, "parse error at line {line}: {message}")
            }
            FormatError::Spec(e) => write!(f, "spec error: {e}"),
        }
    }
}

impl std::error::Error for FormatError {}

impl From<SpecError> for FormatError {
    fn from(e: SpecError) -> FormatError {
        FormatError::Spec(e)
    }
}

/// Canonical float formatting: shortest round-trip decimal, with
/// -0.0 normalized to `0`. Non-finite values never reach the
/// serializer (validation runs first), but the guard keeps the
/// invariant local: they serialize as `0` rather than as a token
/// the parser would reject.
pub fn fmt_f64(value: f64) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0".to_string();
    }
    format!("{value}")
}

fn fmt_vec3(v: Vec3) -> String {
    format!("{} {} {}", fmt_f64(v.x), fmt_f64(v.y), fmt_f64(v.z))
}

fn fmt_quat(q: Quat) -> String {
    format!(
        "{} {} {} {}",
        fmt_f64(q.x),
        fmt_f64(q.y),
        fmt_f64(q.z),
        fmt_f64(q.w)
    )
}

fn fmt_damping(damping: Option<Vec3>) -> String {
    match damping {
        Some(d) => format!(" damping {}", fmt_vec3(d)),
        None => String::new(),
    }
}

fn fmt_targets(targets: &[u32]) -> String {
    targets
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Serialize a scene to its canonical text form.
pub fn serialize(scene: &SceneSpec) -> String {
    let mut out = String::new();
    out.push_str(&format!("torogao-vcam {FORMAT_VERSION}\n"));
    out.push_str(&format!("targets {}\n", scene.target_count));
    out.push_str(&format!("host-layers {}\n", scene.host_layers));
    if let Some(bounds) = &scene.bounds {
        out.push_str(&format!(
            "bounds {} {}\n",
            fmt_vec3(bounds.min),
            fmt_vec3(bounds.max)
        ));
    }
    for shot in &scene.shots {
        out.push_str(&format!("shot {}\n", shot.name));
        out.push_str(&format!("priority {}\n", shot.priority));
        out.push_str(&format!("layers {}\n", shot.host_layers));
        out.push_str(&format!("position {}\n", fmt_vec3(shot.authored_position)));
        out.push_str(&format!("rotation {}\n", fmt_quat(shot.authored_rotation)));
        out.push_str(&format!("fov {}\n", fmt_f64(shot.fov_degrees)));
        out.push_str(&format!("up {}\n", fmt_vec3(shot.up)));
        out.push_str(&format!(
            "tween {} {} {}\n",
            fmt_f64(shot.tween.duration_seconds),
            shot.tween.transition.name(),
            shot.tween.ease.name()
        ));
        out.push_str(&serialize_follow(&shot.follow));
        out.push_str(&serialize_look_at(&shot.look_at));
        if let Some(lock) = &shot.axis_lock {
            out.push_str(&format!(
                "lock {} {} {} {}\n",
                if lock.lock_x { "x" } else { "-" },
                if lock.lock_y { "y" } else { "-" },
                if lock.lock_z { "z" } else { "-" },
                fmt_vec3(lock.values)
            ));
        }
        if let Some(noise) = &shot.noise {
            out.push_str(&format!(
                "noise {} {} {} {} {} {} {}\n",
                noise.seed,
                fmt_f64(noise.amplitude),
                fmt_f64(noise.frequency),
                if noise.rotational {
                    "rot:on"
                } else {
                    "rot:off"
                },
                if noise.positional {
                    "pos:on"
                } else {
                    "pos:off"
                },
                fmt_vec3(noise.rotational_multiplier),
                fmt_vec3(noise.positional_multiplier)
            ));
        }
        out.push_str("end\n");
    }
    out
}

fn serialize_follow(follow: &FollowSpec) -> String {
    match follow {
        FollowSpec::None => "follow none\n".to_string(),
        FollowSpec::Glued { target, damping } => {
            format!("follow glued {target}{}\n", fmt_damping(*damping))
        }
        FollowSpec::Simple {
            target,
            offset,
            damping,
        } => format!(
            "follow simple {target} {}{}\n",
            fmt_vec3(*offset),
            fmt_damping(*damping)
        ),
        FollowSpec::Group {
            targets,
            offset,
            distance,
            damping,
        } => {
            let distance_text = match distance {
                GroupDistance::Fixed(d) => format!("distance {}", fmt_f64(*d)),
                GroupDistance::Auto { min, max, divisor } => format!(
                    "auto {} {} {}",
                    fmt_f64(*min),
                    fmt_f64(*max),
                    fmt_f64(*divisor)
                ),
            };
            format!(
                "follow group {} {} {}{}\n",
                fmt_targets(targets),
                fmt_vec3(*offset),
                distance_text,
                fmt_damping(*damping)
            )
        }
        FollowSpec::Path {
            target,
            offset,
            points,
            damping,
        } => {
            let points_text = points
                .iter()
                .map(|p| format!("{},{},{}", fmt_f64(p.x), fmt_f64(p.y), fmt_f64(p.z)))
                .collect::<Vec<_>>()
                .join(";");
            format!(
                "follow path {target} {} points {points_text}{}\n",
                fmt_vec3(*offset),
                fmt_damping(*damping)
            )
        }
        FollowSpec::Framed {
            target,
            offset,
            distance,
            dead_zone_width,
            dead_zone_height,
            dead_zone_depth,
            aspect,
            center_on_active,
            damping,
        } => format!(
            "follow framed {target} {} distance {} aspect {} deadzone {} {} {} {} {} {} center-on-active {}{}\n",
            fmt_vec3(*offset),
            fmt_f64(*distance),
            fmt_f64(*aspect),
            fmt_f64(dead_zone_width.0),
            fmt_f64(dead_zone_width.1),
            fmt_f64(dead_zone_height.0),
            fmt_f64(dead_zone_height.1),
            fmt_f64(dead_zone_depth.0),
            fmt_f64(dead_zone_depth.1),
            center_on_active,
            fmt_damping(*damping)
        ),
    }
}

fn serialize_look_at(look_at: &LookAtSpec) -> String {
    fn damping_suffix(seconds: Option<f64>) -> String {
        match seconds {
            Some(s) => format!(" damping-seconds {}", fmt_f64(s)),
            None => String::new(),
        }
    }
    match look_at {
        LookAtSpec::None => "lookat none\n".to_string(),
        LookAtSpec::Mimic {
            target,
            offset,
            damping_seconds,
        } => format!(
            "lookat mimic {target} {}{}\n",
            fmt_vec3(*offset),
            damping_suffix(*damping_seconds)
        ),
        LookAtSpec::Simple {
            target,
            offset,
            damping_seconds,
        } => format!(
            "lookat simple {target} {}{}\n",
            fmt_vec3(*offset),
            damping_suffix(*damping_seconds)
        ),
        LookAtSpec::Group {
            targets,
            offset,
            damping_seconds,
        } => format!(
            "lookat group {} {}{}\n",
            fmt_targets(targets),
            fmt_vec3(*offset),
            damping_suffix(*damping_seconds)
        ),
    }
}

struct LineReader<'a> {
    tokens: Vec<&'a str>,
    pos: usize,
    line: usize,
}

impl<'a> LineReader<'a> {
    fn new(text: &'a str, line: usize) -> LineReader<'a> {
        LineReader {
            tokens: text.split_whitespace().collect(),
            pos: 0,
            line,
        }
    }

    fn err(&self, message: impl Into<String>) -> FormatError {
        FormatError::Parse {
            line: self.line,
            message: message.into(),
        }
    }

    fn next(&mut self) -> Result<&'a str, FormatError> {
        let token = self.tokens.get(self.pos).copied();
        match token {
            Some(t) => {
                self.pos += 1;
                Ok(t)
            }
            None => Err(self.err("unexpected end of line")),
        }
    }

    fn peek(&self) -> Option<&'a str> {
        self.tokens.get(self.pos).copied()
    }

    fn expect(&mut self, keyword: &str) -> Result<(), FormatError> {
        let token = self.next()?;
        if token == keyword {
            Ok(())
        } else {
            Err(self.err(format!("expected `{keyword}`, found `{token}`")))
        }
    }

    fn expect_end(&self) -> Result<(), FormatError> {
        if self.pos == self.tokens.len() {
            Ok(())
        } else {
            Err(self.err(format!(
                "unexpected extra token `{}`",
                self.tokens[self.pos]
            )))
        }
    }

    fn f64(&mut self) -> Result<f64, FormatError> {
        let token = self.next()?;
        parse_f64(token).ok_or_else(|| self.err(format!("invalid float `{token}`")))
    }

    fn vec3(&mut self) -> Result<Vec3, FormatError> {
        Ok(Vec3::new(self.f64()?, self.f64()?, self.f64()?))
    }

    fn u32(&mut self) -> Result<u32, FormatError> {
        let token = self.next()?;
        token
            .parse::<u32>()
            .map_err(|_| self.err(format!("invalid u32 `{token}`")))
    }

    fn i32(&mut self) -> Result<i32, FormatError> {
        let token = self.next()?;
        token
            .parse::<i32>()
            .map_err(|_| self.err(format!("invalid i32 `{token}`")))
    }

    fn i64(&mut self) -> Result<i64, FormatError> {
        let token = self.next()?;
        token
            .parse::<i64>()
            .map_err(|_| self.err(format!("invalid i64 `{token}`")))
    }

    fn usize(&mut self) -> Result<usize, FormatError> {
        let token = self.next()?;
        token
            .parse::<usize>()
            .map_err(|_| self.err(format!("invalid count `{token}`")))
    }

    fn bool(&mut self) -> Result<bool, FormatError> {
        let token = self.next()?;
        match token {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(self.err(format!("invalid bool `{token}`"))),
        }
    }

    fn target_list(&mut self) -> Result<Vec<u32>, FormatError> {
        let token = self.next()?;
        if token.is_empty() {
            return Err(self.err("empty target list"));
        }
        token
            .split(',')
            .map(|part| {
                part.parse::<u32>()
                    .map_err(|_| self.err(format!("invalid target id `{part}`")))
            })
            .collect()
    }

    fn optional_damping(&mut self) -> Result<Option<Vec3>, FormatError> {
        if self.peek() == Some("damping") {
            self.next()?;
            Ok(Some(self.vec3()?))
        } else {
            Ok(None)
        }
    }

    fn optional_damping_seconds(&mut self) -> Result<Option<f64>, FormatError> {
        if self.peek() == Some("damping-seconds") {
            self.next()?;
            Ok(Some(self.f64()?))
        } else {
            Ok(None)
        }
    }
}

/// Parse a float token, rejecting the non-finite spellings Rust's
/// parser would otherwise accept (`inf`, `NaN`, ...): the format
/// carries finite values only, and naming the rejection keeps a
/// poisoned file from smuggling NaN into the evaluator.
fn parse_f64(token: &str) -> Option<f64> {
    let value: f64 = token.parse().ok()?;
    if value.is_finite() { Some(value) } else { None }
}

/// Parse a scene from its text form. The returned scene is fully
/// validated; any refusal is a named error.
pub fn parse(text: &str) -> Result<SceneSpec, FormatError> {
    let mut target_count: Option<usize> = None;
    let mut host_layers: u32 = 1;
    let mut bounds: Option<CameraBounds> = None;
    let mut shots: Vec<ShotSpec> = Vec::new();
    let mut current: Option<ShotSpec> = None;
    let mut saw_header = false;

    for (line_index, raw_line) in text.lines().enumerate() {
        let line_no = line_index + 1;
        let without_comment = match raw_line.find('#') {
            Some(idx) => &raw_line[..idx],
            None => raw_line,
        };
        let trimmed = without_comment.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut reader = LineReader::new(trimmed, line_no);
        let keyword = reader.next()?;
        if !saw_header {
            if keyword != "torogao-vcam" {
                return Err(reader.err("first statement must be the `torogao-vcam` header"));
            }
            let version = reader.usize()?;
            if version != FORMAT_VERSION as usize {
                return Err(reader.err(format!(
                    "unsupported format version {version} (this crate reads {FORMAT_VERSION})"
                )));
            }
            reader.expect_end()?;
            saw_header = true;
            continue;
        }
        match keyword {
            "targets" => {
                if current.is_some() || !shots.is_empty() {
                    return Err(reader.err("`targets` must precede all shots"));
                }
                target_count = Some(reader.usize()?);
                reader.expect_end()?;
            }
            "host-layers" => {
                host_layers = reader.u32()?;
                reader.expect_end()?;
            }
            "bounds" => {
                let min = reader.vec3()?;
                let max = reader.vec3()?;
                reader.expect_end()?;
                bounds = Some(CameraBounds { min, max });
            }
            "shot" => {
                if let Some(done) = current.take() {
                    shots.push(done);
                }
                let name = reader.next()?.to_string();
                reader.expect_end()?;
                current = Some(ShotSpec::new(&name));
            }
            "end" => {
                reader.expect_end()?;
                let shot = current
                    .take()
                    .ok_or_else(|| reader.err("`end` without an open shot"))?;
                shots.push(shot);
            }
            _ => {
                let shot = current
                    .as_mut()
                    .ok_or_else(|| reader.err(format!("statement `{keyword}` outside a shot")))?;
                parse_shot_field(&mut reader, keyword, shot)?;
            }
        }
    }
    if !saw_header {
        return Err(FormatError::Parse {
            line: 1,
            message: "missing `torogao-vcam` header".to_string(),
        });
    }
    if let Some(done) = current.take() {
        shots.push(done);
    }
    let target_count = target_count.ok_or(FormatError::Parse {
        line: 1,
        message: "missing `targets` statement".to_string(),
    })?;
    let scene = SceneSpec {
        shots,
        target_count,
        host_layers,
        bounds,
    };
    scene.validate()?;
    Ok(scene)
}

fn parse_shot_field(
    reader: &mut LineReader<'_>,
    keyword: &str,
    shot: &mut ShotSpec,
) -> Result<(), FormatError> {
    match keyword {
        "priority" => {
            shot.priority = reader.i32()?;
        }
        "layers" => {
            shot.host_layers = reader.u32()?;
        }
        "position" => {
            shot.authored_position = reader.vec3()?;
        }
        "rotation" => {
            let (x, y, z, w) = (reader.f64()?, reader.f64()?, reader.f64()?, reader.f64()?);
            shot.authored_rotation = Quat::new(x, y, z, w);
        }
        "fov" => {
            shot.fov_degrees = reader.f64()?;
        }
        "up" => {
            shot.up = reader.vec3()?;
        }
        "tween" => {
            let duration = reader.f64()?;
            let transition_name = reader.next()?;
            let transition = Transition::from_name(transition_name)
                .ok_or_else(|| reader.err(format!("unknown transition `{transition_name}`")))?;
            let ease_name = reader.next()?;
            let ease = Ease::from_name(ease_name)
                .ok_or_else(|| reader.err(format!("unknown ease `{ease_name}`")))?;
            shot.tween = crate::spec::TweenSpec {
                duration_seconds: duration,
                transition,
                ease,
            };
        }
        "follow" => {
            shot.follow = parse_follow(reader)?;
        }
        "lookat" => {
            shot.look_at = parse_look_at(reader)?;
        }
        "lock" => {
            let flags = [reader.next()?, reader.next()?, reader.next()?];
            let values = reader.vec3()?;
            let flag = |token: &str, axis: &str| -> Result<bool, FormatError> {
                match token {
                    "-" => Ok(false),
                    t if t == axis => Ok(true),
                    _ => Err(reader.err(format!(
                        "invalid lock flag `{token}` (expected `{axis}` or `-`)"
                    ))),
                }
            };
            shot.axis_lock = Some(AxisLock {
                lock_x: flag(flags[0], "x")?,
                lock_y: flag(flags[1], "y")?,
                lock_z: flag(flags[2], "z")?,
                values,
            });
        }
        "noise" => {
            let seed = reader.i64()?;
            let amplitude = reader.f64()?;
            let frequency = reader.f64()?;
            let rotational = match reader.next()? {
                "rot:on" => true,
                "rot:off" => false,
                other => {
                    return Err(reader.err(format!(
                        "invalid noise flag `{other}` (expected rot:on|rot:off)"
                    )));
                }
            };
            let positional = match reader.next()? {
                "pos:on" => true,
                "pos:off" => false,
                other => {
                    return Err(reader.err(format!(
                        "invalid noise flag `{other}` (expected pos:on|pos:off)"
                    )));
                }
            };
            let rotational_multiplier = reader.vec3()?;
            let positional_multiplier = reader.vec3()?;
            shot.noise = Some(NoiseSpec {
                seed,
                amplitude,
                frequency,
                rotational,
                positional,
                rotational_multiplier,
                positional_multiplier,
            });
        }
        _ => {
            return Err(reader.err(format!("unknown shot statement `{keyword}`")));
        }
    }
    reader.expect_end()
}

fn parse_follow(reader: &mut LineReader<'_>) -> Result<FollowSpec, FormatError> {
    let mode = reader.next()?;
    match mode {
        "none" => Ok(FollowSpec::None),
        "glued" => {
            let target = reader.u32()?;
            let damping = reader.optional_damping()?;
            Ok(FollowSpec::Glued { target, damping })
        }
        "simple" => {
            let target = reader.u32()?;
            let offset = reader.vec3()?;
            let damping = reader.optional_damping()?;
            Ok(FollowSpec::Simple {
                target,
                offset,
                damping,
            })
        }
        "group" => {
            let targets = reader.target_list()?;
            let offset = reader.vec3()?;
            let distance_keyword = reader.next()?;
            let distance = match distance_keyword {
                "distance" => GroupDistance::Fixed(reader.f64()?),
                "auto" => GroupDistance::Auto {
                    min: reader.f64()?,
                    max: reader.f64()?,
                    divisor: reader.f64()?,
                },
                other => {
                    return Err(
                        reader.err(format!("expected `distance` or `auto`, found `{other}`"))
                    );
                }
            };
            let damping = reader.optional_damping()?;
            Ok(FollowSpec::Group {
                targets,
                offset,
                distance,
                damping,
            })
        }
        "path" => {
            let target = reader.u32()?;
            let offset = reader.vec3()?;
            reader.expect("points")?;
            let points_token = reader.next()?;
            let mut points = Vec::new();
            for part in points_token.split(';') {
                let coords: Vec<&str> = part.split(',').collect();
                if coords.len() != 3 {
                    return Err(reader.err(format!("invalid path point `{part}`")));
                }
                let mut values = [0.0f64; 3];
                for (i, coord) in coords.iter().enumerate() {
                    values[i] = parse_f64(coord)
                        .ok_or_else(|| reader.err(format!("invalid float `{coord}`")))?;
                }
                points.push(Vec3::new(values[0], values[1], values[2]));
            }
            let damping = reader.optional_damping()?;
            Ok(FollowSpec::Path {
                target,
                offset,
                points,
                damping,
            })
        }
        "framed" => {
            let target = reader.u32()?;
            let offset = reader.vec3()?;
            reader.expect("distance")?;
            let distance = reader.f64()?;
            reader.expect("aspect")?;
            let aspect = reader.f64()?;
            reader.expect("deadzone")?;
            let dead_zone_width = (reader.f64()?, reader.f64()?);
            let dead_zone_height = (reader.f64()?, reader.f64()?);
            let dead_zone_depth = (reader.f64()?, reader.f64()?);
            let mut center_on_active = true;
            if reader.peek() == Some("center-on-active") {
                reader.next()?;
                center_on_active = reader.bool()?;
            }
            let damping = reader.optional_damping()?;
            Ok(FollowSpec::Framed {
                target,
                offset,
                distance,
                dead_zone_width,
                dead_zone_height,
                dead_zone_depth,
                aspect,
                center_on_active,
                damping,
            })
        }
        other => Err(reader.err(format!("unknown follow mode `{other}`"))),
    }
}

fn parse_look_at(reader: &mut LineReader<'_>) -> Result<LookAtSpec, FormatError> {
    let mode = reader.next()?;
    match mode {
        "none" => Ok(LookAtSpec::None),
        "mimic" => {
            let target = reader.u32()?;
            let offset = reader.vec3()?;
            let damping_seconds = reader.optional_damping_seconds()?;
            Ok(LookAtSpec::Mimic {
                target,
                offset,
                damping_seconds,
            })
        }
        "simple" => {
            let target = reader.u32()?;
            let offset = reader.vec3()?;
            let damping_seconds = reader.optional_damping_seconds()?;
            Ok(LookAtSpec::Simple {
                target,
                offset,
                damping_seconds,
            })
        }
        "group" => {
            let targets = reader.target_list()?;
            let offset = reader.vec3()?;
            let damping_seconds = reader.optional_damping_seconds()?;
            Ok(LookAtSpec::Group {
                targets,
                offset,
                damping_seconds,
            })
        }
        other => Err(reader.err(format!("unknown lookat mode `{other}`"))),
    }
}
