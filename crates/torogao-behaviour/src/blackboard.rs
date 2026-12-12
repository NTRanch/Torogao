//! The typed scoped blackboard (DESIGN.md §2, §5.3, §6/C1).
//!
//! A plan declares variables with types and defaults. A runtime
//! blackboard is a chain of scopes over a shared cell arena: reads
//! walk the chain upward, writes are local to one scope, and
//! declared `link`s make two names share one cell. Declared types
//! are a runtime contract here — a deliberate strengthening over
//! the studied design, which duck-types runtime writes.

use crate::error::{Error, LoadError};
use crate::runtime::limits;
use crate::value::{TypeTag, Value};
use std::collections::BTreeMap;

/// One variable declaration in a plan.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanVar {
    pub name: String,
    pub tag: TypeTag,
    pub default: Value,
    /// Name of the variable in the parent scope this variable is
    /// linked to (shares storage with), if any.
    pub link: Option<String>,
}

/// A blackboard plan: `blackboard-plan/1`.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub name: String,
    /// Name of the base plan this plan derives from, if any. A
    /// derived plan may only override values of base variables.
    pub base: Option<String>,
    pub vars: Vec<PlanVar>,
}

impl Plan {
    pub fn var(&self, name: &str) -> Option<&PlanVar> {
        self.vars.iter().find(|v| v.name == name)
    }
}

/// A validated set of plans, keyed by name (canonical order).
#[derive(Clone, Debug, Default)]
pub struct PlanSet {
    plans: BTreeMap<String, Plan>,
}

impl PlanSet {
    pub fn new() -> PlanSet {
        PlanSet {
            plans: BTreeMap::new(),
        }
    }

    pub fn add(&mut self, plan: Plan) -> Result<(), LoadError> {
        if plan.vars.len() > limits::MAX_PLAN_VARS {
            return Err(LoadError::PlanTooLarge {
                vars: plan.vars.len(),
            });
        }
        let mut seen = std::collections::BTreeSet::new();
        for v in &plan.vars {
            if v.name.len() > limits::MAX_NAME_LEN {
                return Err(LoadError::NameTooLong {
                    name: v.name.clone(),
                });
            }
            if !seen.insert(v.name.clone()) {
                return Err(LoadError::DuplicateVar {
                    plan: plan.name.clone(),
                    var: v.name.clone(),
                });
            }
            if !v.tag.accepts(v.default.tag()) && v.tag != TypeTag::Any {
                return Err(LoadError::DefaultTypeMismatch {
                    plan: plan.name.clone(),
                    var: v.name.clone(),
                    expected: v.tag,
                    found: v.default.tag(),
                });
            }
        }
        if self.plans.contains_key(&plan.name) {
            return Err(LoadError::DuplicatePlan {
                name: plan.name.clone(),
            });
        }
        self.plans.insert(plan.name.clone(), plan);
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&Plan> {
        self.plans.get(name)
    }

    /// Cross-plan validation: base plans exist; derived plans only
    /// override base variables, with compatible types.
    pub fn validate(&self) -> Result<(), LoadError> {
        for plan in self.plans.values() {
            if let Some(base_name) = &plan.base {
                let base = self
                    .plans
                    .get(base_name)
                    .ok_or_else(|| LoadError::UnknownPlan {
                        name: base_name.clone(),
                    })?;
                for v in &plan.vars {
                    let bv = base
                        .var(&v.name)
                        .ok_or_else(|| LoadError::DerivedUnknownVar {
                            plan: plan.name.clone(),
                            var: v.name.clone(),
                        })?;
                    if v.tag != bv.tag {
                        return Err(LoadError::ScopeMismatch {
                            plan: plan.name.clone(),
                            var: v.name.clone(),
                            detail: format!(
                                "derived plan redeclares type {} but base declares {}",
                                v.tag.name(),
                                bv.tag.name()
                            ),
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// The effective variable list of a plan: base variables (in
    /// base order) with derived overrides applied, then any
    /// variables the plan itself declares when it has no base.
    pub fn effective_vars(&self, plan: &Plan) -> Vec<PlanVar> {
        match &plan.base {
            None => plan.vars.clone(),
            Some(base_name) => {
                let base = self.plans.get(base_name).expect("validated base plan");
                let mut out = base.vars.clone();
                for v in &plan.vars {
                    if let Some(slot) = out.iter_mut().find(|b| b.name == v.name) {
                        slot.default = v.default.clone();
                        slot.link = v.link.clone().or_else(|| slot.link.clone());
                    }
                }
                out
            }
        }
    }
}

struct Cell {
    tag: TypeTag,
    value: Value,
}

struct Scope {
    parent: Option<usize>,
    vars: BTreeMap<String, usize>,
}

/// A runtime blackboard: an arena of cells plus a forest of
/// scopes. Scope ids are stable for the life of the blackboard.
pub struct Blackboard {
    cells: Vec<Cell>,
    scopes: Vec<Scope>,
}

impl Default for Blackboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Blackboard {
    pub fn new() -> Blackboard {
        Blackboard {
            cells: Vec::new(),
            scopes: Vec::new(),
        }
    }

    pub fn scope_count(&self) -> usize {
        self.scopes.len()
    }

    /// Create an empty scope, optionally parented.
    pub fn new_scope(&mut self, parent: Option<usize>) -> Result<usize, Error> {
        let id = self.scopes.len();
        self.scopes.push(Scope {
            parent,
            vars: BTreeMap::new(),
        });
        Ok(id)
    }

    /// Instantiate a plan into a new scope parented at
    /// `parent_scope`. Plan links are resolved against the parent
    /// scope's *local* variables: a link naming a variable the
    /// parent scope does not hold locally, or whose declared type
    /// is incompatible, is refused with `ScopeMismatch` — the
    /// misdeclared-scope refusal. On refusal no scope is created.
    pub fn instantiate(
        &mut self,
        plans: &PlanSet,
        plan_name: &str,
        parent_scope: Option<usize>,
    ) -> Result<usize, LoadError> {
        let plan = plans.get(plan_name).ok_or_else(|| LoadError::UnknownPlan {
            name: plan_name.to_string(),
        })?;
        let vars = plans.effective_vars(plan);
        // Pre-validate links before mutating anything.
        for v in &vars {
            if let Some(target) = &v.link {
                let parent = parent_scope.ok_or_else(|| LoadError::ScopeMismatch {
                    plan: plan.name.clone(),
                    var: v.name.clone(),
                    detail: "variable declares a link but the scope has no parent".to_string(),
                })?;
                let cell = self.scopes[parent].vars.get(target).ok_or_else(|| {
                    LoadError::ScopeMismatch {
                        plan: plan.name.clone(),
                        var: v.name.clone(),
                        detail: format!(
                            "link target `{target}` is not a variable of the parent scope"
                        ),
                    }
                })?;
                let parent_tag = self.cells[*cell].tag;
                if !v.tag.accepts(parent_tag) || !parent_tag.accepts(v.tag) {
                    return Err(LoadError::ScopeMismatch {
                        plan: plan.name.clone(),
                        var: v.name.clone(),
                        detail: format!(
                            "linked variable `{target}` has type {} but this plan declares {}",
                            parent_tag.name(),
                            v.tag.name()
                        ),
                    });
                }
            }
        }
        if self.cells.len() + vars.len() > limits::MAX_BLACKBOARD_CELLS {
            return Err(LoadError::PlanTooLarge {
                vars: self.cells.len() + vars.len(),
            });
        }
        let scope = self.scopes.len();
        self.scopes.push(Scope {
            parent: parent_scope,
            vars: BTreeMap::new(),
        });
        for v in &vars {
            if let Some(target) = &v.link {
                let parent = parent_scope.expect("link pre-validated");
                let cell = self.scopes[parent].vars[target];
                self.scopes[scope].vars.insert(v.name.clone(), cell);
            } else {
                let cell = self.cells.len();
                self.cells.push(Cell {
                    tag: v.tag,
                    value: v.default.clone(),
                });
                self.scopes[scope].vars.insert(v.name.clone(), cell);
            }
        }
        Ok(scope)
    }

    fn find_cell(&self, mut scope: usize, name: &str) -> Option<usize> {
        loop {
            if let Some(cell) = self.scopes[scope].vars.get(name) {
                return Some(*cell);
            }
            scope = self.scopes[scope].parent?;
        }
    }

    /// Read a variable, walking the scope chain upward.
    pub fn get_var(&self, scope: usize, name: &str) -> Option<Value> {
        self.find_cell(scope, name)
            .map(|c| self.cells[c].value.clone())
    }

    pub fn has_var(&self, scope: usize, name: &str) -> bool {
        self.find_cell(scope, name).is_some()
    }

    pub fn has_local_var(&self, scope: usize, name: &str) -> bool {
        self.scopes[scope].vars.contains_key(name)
    }

    /// Write a variable in the given scope only (the studied
    /// local-write rule): an existing local variable is updated in
    /// place — through a link, that writes the shared cell — and a
    /// variable that exists only in a parent scope is shadowed by
    /// a new local variable, never written through. Declared types
    /// are enforced; a mismatch is refused and changes nothing.
    pub fn set_var(&mut self, scope: usize, name: &str, value: Value) -> Result<(), Error> {
        if let Some(&cell) = self.scopes[scope].vars.get(name) {
            let slot = &mut self.cells[cell];
            if !slot.tag.accepts(value.tag()) {
                return Err(Error::TypeMismatch {
                    var: name.to_string(),
                    expected: slot.tag,
                    found: value.tag(),
                });
            }
            if matches!(value, Value::Float(f) if !f.is_finite()) {
                return Err(Error::TypeMismatch {
                    var: name.to_string(),
                    expected: slot.tag,
                    found: value.tag(),
                });
            }
            slot.value = value;
            return Ok(());
        }
        if self.scopes[scope].vars.len() >= limits::MAX_BLACKBOARD_VARS_PER_SCOPE {
            return Err(Error::BlackboardFull {
                limit: limits::MAX_BLACKBOARD_VARS_PER_SCOPE,
            });
        }
        if self.cells.len() >= limits::MAX_BLACKBOARD_CELLS {
            return Err(Error::BlackboardFull {
                limit: limits::MAX_BLACKBOARD_CELLS,
            });
        }
        if matches!(value, Value::Float(f) if !f.is_finite()) {
            return Err(Error::TypeMismatch {
                var: name.to_string(),
                expected: TypeTag::Any,
                found: value.tag(),
            });
        }
        let tag = value.tag();
        let cell = self.cells.len();
        self.cells.push(Cell { tag, value });
        self.scopes[scope].vars.insert(name.to_string(), cell);
        Ok(())
    }

    /// The root scope of the chain containing `scope`.
    pub fn top(&self, mut scope: usize) -> usize {
        while let Some(p) = self.scopes[scope].parent {
            scope = p;
        }
        scope
    }

    /// Canonical dump of one scope's local variables, sorted by
    /// name: used by save/restore stability checks and debugging.
    pub fn dump_scope(&self, scope: usize) -> String {
        let mut out = String::new();
        for (name, &cell) in &self.scopes[scope].vars {
            out.push_str(&format!(
                "{name} = {}\n",
                self.cells[cell].value.to_literal()
            ));
        }
        out
    }
}
