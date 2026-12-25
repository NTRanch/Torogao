//! The estate replay body-line grammar: one text line per
//! recorded [`Input`], the body form the replay exposure
//! (cure programme Lane E, work-e.md §2) records and plays,
//! and the subset of the AutoPlay input stream (§3) that maps
//! onto the estate state.
//!
//! ```text
//! PHASE <name>        SetPhase          (Title|Home|FieldDungeon|Adv|Classroom|SexRoom)
//! ADVANCE <u8>        AdvanceTime
//! END_DAY <0|1>       EndDay { dream_scene_available }
//! CONSUME_DREAM       ConsumeDreamEvent
//! CHAOS_WIN <0|1>     SetChaosNoiseWin
//! LEAP <0|1>          TimeLeap { chaos_stage_shipped }
//! FLOOR <u32>         GenerateFloor { seed }
//! DEPLOY <usize>      DeployHand
//! TICKS <u32>         BattleTicks
//! RNG <u32>           RngDraws
//! ```
//!
//! The grammar is deliberately the estate's own (the recorded
//! body is estate data inside the `.detreplay.gz` envelope);
//! it is not the original's body vocabulary, whose lines drive
//! a state machine the estate build does not carry.

use torogao_maji_iki_core::phase::Phase;
use torogao_maji_iki_core::replay::Input;

/// The stable text name of a phase (the inverse of
/// [`parse_phase`]).
#[must_use]
pub fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Title => "Title",
        Phase::Home => "Home",
        Phase::FieldDungeon => "FieldDungeon",
        Phase::Adv => "Adv",
        Phase::Classroom => "Classroom",
        Phase::SexRoom => "SexRoom",
    }
}

/// The phase for a stable text name, if one exists.
#[must_use]
pub fn parse_phase(name: &str) -> Option<Phase> {
    match name {
        "Title" => Some(Phase::Title),
        "Home" => Some(Phase::Home),
        "FieldDungeon" => Some(Phase::FieldDungeon),
        "Adv" => Some(Phase::Adv),
        "Classroom" => Some(Phase::Classroom),
        "SexRoom" => Some(Phase::SexRoom),
        _ => None,
    }
}

fn flag(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

/// Serialise one input to its body line (no trailing newline).
#[must_use]
pub fn input_line(input: &Input) -> String {
    match *input {
        Input::SetPhase(phase) => format!("PHASE {}", phase_name(phase)),
        Input::AdvanceTime(slices) => format!("ADVANCE {slices}"),
        Input::EndDay {
            dream_scene_available,
        } => format!("END_DAY {}", flag(dream_scene_available)),
        Input::ConsumeDreamEvent => "CONSUME_DREAM".to_string(),
        Input::SetChaosNoiseWin(won) => format!("CHAOS_WIN {}", flag(won)),
        Input::TimeLeap {
            chaos_stage_shipped,
        } => format!("LEAP {}", flag(chaos_stage_shipped)),
        Input::GenerateFloor { seed } => format!("FLOOR {seed}"),
        Input::DeployHand(index) => format!("DEPLOY {index}"),
        Input::BattleTicks(ticks) => format!("TICKS {ticks}"),
        Input::RngDraws(draws) => format!("RNG {draws}"),
    }
}

fn parse_flag(text: &str, line: &str) -> Result<bool, String> {
    match text {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(format!("body line {line:?}: flag {text:?} is not 0 or 1")),
    }
}

fn parse_num<T: std::str::FromStr>(text: &str, line: &str, what: &str) -> Result<T, String> {
    text.parse::<T>()
        .map_err(|_| format!("body line {line:?}: {what} {text:?} does not parse"))
}

/// Parse one body line back to its input. Unknown verbs and
/// malformed arguments are refused by name.
pub fn parse_input_line(line: &str) -> Result<Input, String> {
    let (verb, arg) = match line.split_once(' ') {
        Some((verb, arg)) => (verb, Some(arg)),
        None => (line, None),
    };
    let need = |arg: Option<&str>| -> Result<String, String> {
        arg.map(str::to_string)
            .ok_or_else(|| format!("body line {line:?}: {verb} needs an argument"))
    };
    match verb {
        "PHASE" => {
            let name = need(arg)?;
            parse_phase(&name)
                .map(Input::SetPhase)
                .ok_or_else(|| format!("body line {line:?}: unknown phase {name:?}"))
        }
        "ADVANCE" => Ok(Input::AdvanceTime(parse_num(&need(arg)?, line, "slices")?)),
        "END_DAY" => Ok(Input::EndDay {
            dream_scene_available: parse_flag(&need(arg)?, line)?,
        }),
        "CONSUME_DREAM" => {
            if arg.is_some() {
                return Err(format!(
                    "body line {line:?}: CONSUME_DREAM takes no argument"
                ));
            }
            Ok(Input::ConsumeDreamEvent)
        }
        "CHAOS_WIN" => Ok(Input::SetChaosNoiseWin(parse_flag(&need(arg)?, line)?)),
        "LEAP" => Ok(Input::TimeLeap {
            chaos_stage_shipped: parse_flag(&need(arg)?, line)?,
        }),
        "FLOOR" => Ok(Input::GenerateFloor {
            seed: parse_num(&need(arg)?, line, "seed")?,
        }),
        "DEPLOY" => Ok(Input::DeployHand(parse_num(&need(arg)?, line, "index")?)),
        "TICKS" => Ok(Input::BattleTicks(parse_num(&need(arg)?, line, "ticks")?)),
        "RNG" => Ok(Input::RngDraws(parse_num(&need(arg)?, line, "draws")?)),
        _ => Err(format!("body line {line:?}: unknown verb {verb:?}")),
    }
}

/// Serialise a whole sequence to body text (one line per
/// input, newline-terminated).
#[must_use]
pub fn inputs_to_body(inputs: &[Input]) -> String {
    let mut out = String::new();
    for input in inputs {
        out.push_str(&input_line(input));
        out.push('\n');
    }
    out
}

/// Parse body text back to a sequence. Blank lines are
/// skipped; the first malformed line refuses the whole body
/// by name and line number.
pub fn body_to_inputs(text: &str) -> Result<Vec<Input>, String> {
    let mut inputs = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let input = parse_input_line(line).map_err(|e| format!("input {}: {e}", index + 1))?;
        inputs.push(input);
    }
    Ok(inputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use torogao_maji_iki_core::replay::canonical_script;

    #[test]
    fn every_variant_round_trips() {
        let cases = [
            Input::SetPhase(Phase::Title),
            Input::SetPhase(Phase::SexRoom),
            Input::AdvanceTime(10),
            Input::EndDay {
                dream_scene_available: true,
            },
            Input::EndDay {
                dream_scene_available: false,
            },
            Input::ConsumeDreamEvent,
            Input::SetChaosNoiseWin(true),
            Input::TimeLeap {
                chaos_stage_shipped: false,
            },
            Input::GenerateFloor { seed: 0xA51 },
            Input::DeployHand(2),
            Input::BattleTicks(40),
            Input::RngDraws(3),
        ];
        for input in cases {
            assert_eq!(parse_input_line(&input_line(&input)), Ok(input));
        }
    }

    #[test]
    fn the_canonical_script_round_trips_as_a_body() {
        let script = canonical_script();
        let body = inputs_to_body(&script);
        assert_eq!(body_to_inputs(&body), Ok(script));
    }

    #[test]
    fn malformed_lines_are_refused_by_name() {
        assert!(parse_input_line("JUMP 3").is_err());
        assert!(parse_input_line("PHASE Moon").is_err());
        assert!(parse_input_line("ADVANCE ten").is_err());
        assert!(parse_input_line("END_DAY 2").is_err());
        assert!(parse_input_line("CONSUME_DREAM now").is_err());
        assert!(parse_input_line("FLOOR").is_err());
        assert!(body_to_inputs("TICKS 5\nJUMP 3\n").is_err());
    }
}
