//! Compiled command lists.
//!
//! wolfparse preserves the editor's indent per command, and the
//! adaptation leg proved the block grammar over all 16,842 corpus
//! lists (111/112 → 401/420 → 499; 170/179 → 498). The runtime
//! does not re-derive structure while executing: each list is
//! compiled once into a [`Program`] with jump tables, and a list
//! whose structure does not validate (the grammar residual —
//! 131 known 499-mismatches) fails compilation with the problems
//! named, so executing it is a recorded structural state error,
//! not a guess.

use std::collections::BTreeMap;

use lanhua_data::model::Command;

/// What kind of block an opener opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// 111 / 112 conditional branch (segments: 401 cases, 420 else).
    Branch,
    /// 102 choice block (segments: 401 per option).
    Choice,
    /// 170 loop.
    Loop,
    /// 179 multi-way block (segments: 180 cases).
    Switch,
}

/// One segment of a branch/choice/switch block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// Index of the marker command (401 / 420 / 180).
    pub marker: usize,
    /// The marker's case value (`args[0]`); `None` for the 420
    /// else segment.
    pub case: Option<i64>,
}

/// A compiled command list.
#[derive(Debug)]
pub struct Program {
    pub commands: Vec<Command>,
    /// For an opener index, its block kind and matching end index
    /// (the 499/498 command).
    pub blocks: BTreeMap<usize, (BlockKind, usize)>,
    /// For an opener index, its segments in source order.
    pub segments: BTreeMap<usize, Vec<Segment>>,
    /// For a marker index, the index of the next marker in the
    /// same block, or the block's end index when it is the last.
    pub marker_next: BTreeMap<usize, usize>,
    /// Label name (as stored, unresolved) -> command index, from
    /// 213 commands. First definition wins.
    pub labels: BTreeMap<String, usize>,
}

/// A structural problem found while compiling a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileProblem {
    pub index: usize,
    pub message: String,
}

fn is_branch_opener(code: i64) -> Option<BlockKind> {
    match code {
        111 | 112 => Some(BlockKind::Branch),
        102 => Some(BlockKind::Choice),
        170 => Some(BlockKind::Loop),
        179 => Some(BlockKind::Switch),
        _ => None,
    }
}

struct OpenBlock {
    kind: BlockKind,
    opener: usize,
    indent: i64,
    segments: Vec<Segment>,
}

/// Compile a command list into a [`Program`], or return every
/// structural problem found.
pub fn compile(commands: Vec<Command>) -> Result<Program, Vec<CompileProblem>> {
    let mut prog = Program {
        commands,
        blocks: BTreeMap::new(),
        segments: BTreeMap::new(),
        marker_next: BTreeMap::new(),
        labels: BTreeMap::new(),
    };
    let mut problems: Vec<CompileProblem> = Vec::new();
    let mut stack: Vec<OpenBlock> = Vec::new();

    for i in 0..prog.commands.len() {
        let cmd = prog.commands[i].clone();
        match cmd.code {
            111 | 112 | 102 | 170 | 179 => {
                let kind = is_branch_opener(cmd.code).unwrap_or(BlockKind::Branch);
                stack.push(OpenBlock {
                    kind,
                    opener: i,
                    indent: cmd.indent,
                    segments: Vec::new(),
                });
            }
            401 | 420 => {
                // Segment markers of a branch/choice sit at the
                // opener's indent; a 420 (else) also marks the
                // fall-through segment of a 179 switch, whose
                // markers sit at the body indent (opener + 1).
                let case = if cmd.code == 420 {
                    None
                } else {
                    Some(cmd.args.first().copied().unwrap_or(0))
                };
                match stack.last_mut() {
                    Some(top)
                        if matches!(top.kind, BlockKind::Branch | BlockKind::Choice)
                            && top.indent == cmd.indent =>
                    {
                        top.segments.push(Segment { marker: i, case });
                    }
                    Some(top) if cmd.code == 420 && top.kind == BlockKind::Switch => {
                        top.segments.push(Segment { marker: i, case });
                    }
                    _ => problems.push(CompileProblem {
                        index: i,
                        message: format!(
                            "code {} segment marker outside a branch/choice block at its indent",
                            cmd.code
                        ),
                    }),
                }
            }
            180 => {
                // A case marker only when the innermost open
                // block is a 179 switch. Everywhere else 180 is
                // an inert numeric label/checkpoint marker: no
                // corpus command can jump to a numeric label
                // (212 jumps target string labels on 213;
                // 171/176/172 carry no operands), so it compiles
                // as an ordinary no-op command.
                if let Some(top) = stack.last_mut()
                    && top.kind == BlockKind::Switch
                {
                    top.segments.push(Segment {
                        marker: i,
                        case: Some(cmd.args.first().copied().unwrap_or(0)),
                    });
                }
            }
            499 => match stack.pop() {
                Some(top) if matches!(top.kind, BlockKind::Branch | BlockKind::Choice) => {
                    finish_block(&mut prog, top, i);
                }
                Some(top) => {
                    problems.push(CompileProblem {
                        index: i,
                        message: format!(
                            "code 499 closes a {:?} block opened at {} (expected 498)",
                            top.kind, top.opener
                        ),
                    });
                    finish_block(&mut prog, top, i);
                }
                None => problems.push(CompileProblem {
                    index: i,
                    message: "code 499 with no open block".to_string(),
                }),
            },
            498 => match stack.pop() {
                Some(top) if matches!(top.kind, BlockKind::Loop | BlockKind::Switch) => {
                    finish_block(&mut prog, top, i);
                }
                Some(top) => {
                    problems.push(CompileProblem {
                        index: i,
                        message: format!(
                            "code 498 closes a {:?} block opened at {} (expected 499)",
                            top.kind, top.opener
                        ),
                    });
                    finish_block(&mut prog, top, i);
                }
                None => problems.push(CompileProblem {
                    index: i,
                    message: "code 498 with no open block".to_string(),
                }),
            },
            213 => {
                if let Some(name) = cmd.strings.first() {
                    prog.labels.entry(name.clone()).or_insert(i);
                }
            }
            _ => {}
        }
    }
    for top in stack {
        problems.push(CompileProblem {
            index: top.opener,
            message: format!("{:?} block opened here is never closed", top.kind),
        });
    }
    if problems.is_empty() {
        Ok(prog)
    } else {
        Err(problems)
    }
}

fn finish_block(prog: &mut Program, top: OpenBlock, end: usize) {
    for pair in top.segments.windows(2) {
        prog.marker_next.insert(pair[0].marker, pair[1].marker);
    }
    if let Some(last) = top.segments.last() {
        prog.marker_next.insert(last.marker, end);
    }
    prog.blocks.insert(top.opener, (top.kind, end));
    prog.segments.insert(top.opener, top.segments);
}
