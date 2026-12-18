// Grammar data for the estate L-system engine.
//!
//! A grammar is an axiom string plus a set of production rules,
//! one per predecessor character. This mirrors the artefact of
//! record (`lsystem_v2_basic.blend`, L-Systems v2 by sagado):
//! its `rewriting_system.md` text states the rule form as a
//! single character, the `=` sign, then an arbitrary replacement
//! string (example given there: `X=F++//F`), and the preset
//! bundles carry the same pairs as named fields per symbol.
//!
//! Bounds: at most [`MAX_RULES`] rules, each replacement at most
//! [`MAX_REPLACEMENT_BYTES`] bytes, the axiom at most
//! [`MAX_AXIOM_BYTES`] bytes. All limits are refused with a typed
//! error before any allocation beyond them.

use super::LSystemError;

/// Maximum number of production rules in one grammar.
pub const MAX_RULES: usize = 64;
/// Maximum axiom length, in bytes.
pub const MAX_AXIOM_BYTES: usize = 65_536;
/// Maximum replacement-string length per rule, in bytes.
pub const MAX_REPLACEMENT_BYTES: usize = 65_536;

/// An L-system grammar: an axiom and its production rules.
///
/// Rules are stored sorted by predecessor character so the
/// grammar's canonical form (and therefore every downstream
/// serialisation) is independent of construction order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grammar {
    axiom: String,
    rules: Vec<(char, String)>,
}

impl Grammar {
    /// Build a grammar from an axiom and `(predecessor,
    /// replacement)` pairs.
    ///
    /// Rejects: an over-long axiom or replacement, more than
    /// [`MAX_RULES`] rules, or a duplicate predecessor (the
    /// artefact's rule bundles key rules by symbol, so a second
    /// rule for the same symbol has no meaning there either).
    pub fn new(axiom: &str, rules: &[(char, &str)]) -> Result<Self, LSystemError> {
        if axiom.len() > MAX_AXIOM_BYTES {
            return Err(LSystemError::AxiomTooLong { bytes: axiom.len() });
        }
        if rules.len() > MAX_RULES {
            return Err(LSystemError::TooManyRules { count: rules.len() });
        }
        let mut sorted: Vec<(char, String)> = Vec::with_capacity(rules.len());
        for &(pred, replacement) in rules {
            if replacement.len() > MAX_REPLACEMENT_BYTES {
                return Err(LSystemError::ReplacementTooLong {
                    predecessor: pred,
                    bytes: replacement.len(),
                });
            }
            if sorted.iter().any(|&(p, _)| p == pred) {
                return Err(LSystemError::DuplicateRule { predecessor: pred });
            }
            sorted.push((pred, replacement.to_owned()));
        }
        sorted.sort_by_key(|&(pred, _)| pred);
        Ok(Self {
            axiom: axiom.to_owned(),
            rules: sorted,
        })
    }

    /// Parse rules from the artefact's textual form: one rule
    /// per string, `X=replacement` — a single character, the
    /// `=` sign, then the replacement (which may be empty and
    /// may itself contain `=`; only the first `=` separates).
    ///
    /// This is the form the artefact's Custom path accepts in
    /// its Rule 1..4 string inputs, parsed there by its
    /// Get Rule Components group (split on `=`, first character
    /// is the predecessor). Empty strings are skipped: the
    /// artefact's unused Rule inputs are empty.
    pub fn parse_rule_strings(rule_strings: &[&str]) -> Result<Vec<(char, String)>, LSystemError> {
        let mut parsed: Vec<(char, String)> = Vec::with_capacity(rule_strings.len());
        for (index, raw) in rule_strings.iter().enumerate() {
            if raw.is_empty() {
                continue;
            }
            let Some((head, replacement)) = raw.split_once('=') else {
                return Err(LSystemError::RuleMissingEquals { index });
            };
            let mut head_chars = head.chars();
            let Some(pred) = head_chars.next() else {
                return Err(LSystemError::RuleMissingEquals { index });
            };
            if head_chars.next().is_some() {
                return Err(LSystemError::RulePredecessorNotSingleChar { index });
            }
            if replacement.len() > MAX_REPLACEMENT_BYTES {
                return Err(LSystemError::ReplacementTooLong {
                    predecessor: pred,
                    bytes: replacement.len(),
                });
            }
            if parsed.iter().any(|&(p, _)| p == pred) {
                return Err(LSystemError::DuplicateRule { predecessor: pred });
            }
            parsed.push((pred, replacement.to_owned()));
        }
        if parsed.len() > MAX_RULES {
            return Err(LSystemError::TooManyRules {
                count: parsed.len(),
            });
        }
        parsed.sort_by_key(|&(pred, _)| pred);
        Ok(parsed)
    }

    /// The grammar's axiom string.
    pub fn axiom(&self) -> &str {
        &self.axiom
    }

    /// The production rules, sorted by predecessor character.
    pub fn rules(&self) -> &[(char, String)] {
        &self.rules
    }

    /// The replacement for `symbol`, or `None` when the grammar
    /// has no rule for it (the symbol then rewrites to itself).
    pub fn replacement_for(&self, symbol: char) -> Option<&str> {
        self.rules
            .binary_search_by_key(&symbol, |&(pred, _)| pred)
            .ok()
            .map(|index| self.rules[index].1.as_str())
    }
}
