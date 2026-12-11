// Parallel string rewriting — the artefact's expansion core.
//!
//! Semantics, from the artefact's own `rewriting_system.md`:
//! the rewriting operation *parallely* applies the grammar
//! rules starting from the axiom, for the given number of
//! iterations. The artefact's Custom Rule group implements
//! this by slicing the string and iterating character by
//! character, applying the corresponding rule when one exists
//! (a sequential string-replace would be incorrect, as the
//! text itself notes). A symbol with no rule rewrites to
//! itself.
//!
//! Length guard, from the same group's warning node ("String
//! length greater than limit during rewrite rule. Skipping
//! some iterations") and the LSystem Main interface's
//! `Max Str Length` input (default 100 there): before each
//! iteration, if the current string's length exceeds the
//! limit, the remaining iterations are skipped and counted in
//! the result. Length is measured in characters, matching the
//! artefact's String Length node.

use super::LSystemError;
use super::grammar::Grammar;

/// Hard ceiling on requested iterations, whatever the caller
/// asks for: expansion cost is exponential in iterations, so
/// the request itself is bounded before any work happens.
pub const MAX_ITERATIONS: u32 = 10_000;

/// Work limits for one expansion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpandLimits {
    /// Maximum current-string length, in characters, tolerated
    /// before the remaining iterations are skipped. Mirrors the
    /// artefact's `Max Str Length` input.
    pub max_str_len_chars: usize,
}

impl ExpandLimits {
    /// The artefact's own defaults (LSystem Main interface:
    /// Max Str Length = 100).
    pub fn artefact_default() -> Self {
        Self {
            max_str_len_chars: 100,
        }
    }

    /// Effectively uncapped length (iterations still bounded
    /// by [`MAX_ITERATIONS`] and by the per-step allocation
    /// the caller's string budget implies).
    pub fn uncapped() -> Self {
        Self {
            max_str_len_chars: usize::MAX,
        }
    }
}

/// The result of an expansion: every intermediate string, so
/// callers can take any iteration's output, plus how many of
/// the requested iterations the length guard skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expansion {
    /// `steps[0]` is the axiom; `steps[k]` is the string after
    /// `k` applied iterations. When the guard stops expansion
    /// early the vector simply ends at the last applied step.
    pub steps: Vec<String>,
    /// Requested iterations that were not applied because the
    /// current string exceeded the length limit.
    pub iterations_skipped: u32,
}

impl Expansion {
    /// The final (most-rewritten) string.
    pub fn final_string(&self) -> &str {
        self.steps
            .last()
            .expect("expansion always holds at least the axiom")
    }

    /// Iterations actually applied.
    pub fn iterations_applied(&self) -> u32 {
        u32::try_from(self.steps.len() - 1).expect("step count is bounded by MAX_ITERATIONS")
    }
}

/// Expand `grammar` for `iterations` parallel rewriting steps.
///
/// Rejects a request above [`MAX_ITERATIONS`]. Within the
/// request, the length guard may stop expansion early; that
/// is reported in the result, not treated as an error (the
/// artefact warns and continues with the string it has).
pub fn expand(
    grammar: &Grammar,
    iterations: u32,
    limits: ExpandLimits,
) -> Result<Expansion, LSystemError> {
    if iterations > MAX_ITERATIONS {
        return Err(LSystemError::TooManyIterations {
            requested: iterations,
        });
    }
    let mut steps: Vec<String> = Vec::with_capacity(usize::try_from(iterations + 1).unwrap_or(1));
    steps.push(grammar.axiom().to_owned());
    let mut skipped: u32 = 0;
    for step_index in 0..iterations {
        let current = steps.last().expect("steps is never empty");
        if current.chars().count() > limits.max_str_len_chars {
            skipped = iterations - step_index;
            break;
        }
        let mut next = String::with_capacity(current.len());
        for symbol in current.chars() {
            match grammar.replacement_for(symbol) {
                Some(replacement) => next.push_str(replacement),
                None => next.push(symbol),
            }
        }
        steps.push(next);
    }
    Ok(Expansion {
        steps,
        iterations_skipped: skipped,
    })
}

/// The artefact's render preparation (its Clean String group):
/// the non-drawing symbols `A`, `B`, `G`, `X`, `Y` are removed
/// from the string before turtle interpretation. Those are
/// exactly the rewriting-only symbols the artefact's presets
/// use; the group is a fixed replace chain, one per symbol,
/// each replacing the symbol with the empty string.
pub fn clean(string: &str) -> String {
    string
        .chars()
        .filter(|&symbol| !matches!(symbol, 'A' | 'B' | 'G' | 'X' | 'Y'))
        .collect()
}
