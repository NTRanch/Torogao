//! The scripted-session format: one action per line, `#`
//! comments. Scripts drive the shell deterministically — actions
//! are executed in order, `wait N` renders N ticks between
//! actions, and nothing in a scripted run reads the wall clock,
//! so two runs of one script produce identical route logs.
//!
//! ```text
//! shot title
//! key confirm        # New Game
//! wait 30
//! shot start
//! key right          # one tile step per key action
//! key right
//! warp 1 5 5         # debug warp (logged as such)
//! save
//! key left
//! load
//! quit
//! ```

use crate::shell::Key;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Key(Key),
    Wait(u64),
    Shot(String),
    Warp(i64, i64, i64),
    Choose(usize),
    Save,
    Load,
    Quit,
}

pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (lineno, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let bad = |what: &str| format!("script line {}: {what}", lineno + 1);
        let step = match parts[0] {
            "key" => {
                let key = match parts.get(1).copied() {
                    Some("up") => Key::Up,
                    Some("down") => Key::Down,
                    Some("left") => Key::Left,
                    Some("right") => Key::Right,
                    Some("confirm") => Key::Confirm,
                    Some("cancel") => Key::Cancel,
                    Some("save") => Key::Save,
                    Some("load") => Key::Load,
                    Some("debug") => Key::Debug,
                    other => return Err(bad(&format!("unknown key {other:?}"))),
                };
                Step::Key(key)
            }
            "wait" => Step::Wait(
                parts
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| bad("wait needs a tick count"))?,
            ),
            "shot" => Step::Shot(
                parts
                    .get(1)
                    .ok_or_else(|| bad("shot needs a name"))?
                    .to_string(),
            ),
            "warp" => {
                let n: Vec<i64> = parts[1..].iter().filter_map(|s| s.parse().ok()).collect();
                if n.len() != 3 {
                    return Err(bad("warp needs <map> <x> <y>"));
                }
                Step::Warp(n[0], n[1], n[2])
            }
            "choose" => Step::Choose(
                parts
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| bad("choose needs an index"))?,
            ),
            "save" => Step::Save,
            "load" => Step::Load,
            "quit" => Step::Quit,
            other => return Err(bad(&format!("unknown action {other:?}"))),
        };
        steps.push(step);
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_session() {
        let steps = parse(
            "# c\nshot title\nkey confirm\nwait 30\nwarp 1 5 5\nchoose 2\nsave\nload\nquit\n",
        )
        .unwrap();
        assert_eq!(
            steps,
            vec![
                Step::Shot("title".to_string()),
                Step::Key(Key::Confirm),
                Step::Wait(30),
                Step::Warp(1, 5, 5),
                Step::Choose(2),
                Step::Save,
                Step::Load,
                Step::Quit,
            ]
        );
        assert!(parse("frobnicate\n").is_err());
    }
}
