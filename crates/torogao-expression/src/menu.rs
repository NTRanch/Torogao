//! Mechanism (c), menu half: expression-menu capacity and the
//! overflow law.
//!
//! A menu holds at most [`MENU_CAPACITY`] controls. Adding a toggle
//! first searches the whole menu tree for an existing control to
//! update; a genuinely new toggle that meets a full menu triggers
//! the overflow law: find-or-create the `{parent} - FEC Overflow`
//! sub-menu (creating it evicts the parent's last control into it
//! and leaves a `More expressions` link behind), and the new toggle
//! lands inside the overflow menu, recursively under the same law.

use crate::error::{ExpressionError, Result};
use crate::model::{Control, ControlKind, MENU_DEPTH_MAX, Menu};

/// The most controls one menu may hold.
pub const MENU_CAPACITY: usize = 8;
/// An overflow menu's name is its parent's name plus this suffix.
pub const OVERFLOW_SUFFIX: &str = " - FEC Overflow";
/// The link control pointing at an overflow menu is named this.
pub const OVERFLOW_LINK_NAME: &str = "More expressions";

/// Unity's `Mathf.Approximately`: a relative-epsilon float equality,
/// used by the value-distinguishing add-or-update variant.
pub fn approximately(a: f64, b: f64) -> bool {
    // Mathf.Epsilon * 8, with Mathf.Epsilon the smallest normal f32.
    const EPSILON_TERM: f64 = 8.0 * 1.175_494_35e-38;
    (b - a).abs() < (1e-6 * a.abs().max(b.abs())).max(EPSILON_TERM)
}

/// What an add-or-update call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddOutcome {
    /// An existing control was updated in place.
    Updated,
    /// The control was appended to the menu it was offered to.
    Added,
    /// The control landed in an overflow menu under the offered menu.
    AddedViaOverflow,
}

/// Add a toggle to a menu, or update the existing control with the
/// same name wherever it sits in the menu tree.
///
/// # Errors
/// [`ExpressionError::LimitExceeded`] when the menu tree is nested
/// beyond [`MENU_DEPTH_MAX`].
pub fn add_or_update_toggle(
    menu: &mut Menu,
    name: &str,
    parameter: &str,
    value: f64,
) -> Result<AddOutcome> {
    add_toggle(menu, name, parameter, value, false)
}

/// The value-distinguishing variant: an existing control matches
/// only when its name matches and its value is
/// [`approximately`] the new value; a same-named control with a
/// different value does not count as a match.
pub fn add_or_update_toggle_distinct(
    menu: &mut Menu,
    name: &str,
    parameter: &str,
    value: f64,
) -> Result<AddOutcome> {
    add_toggle(menu, name, parameter, value, true)
}

fn add_toggle(
    menu: &mut Menu,
    name: &str,
    parameter: &str,
    value: f64,
    distinct: bool,
) -> Result<AddOutcome> {
    let matches = |control: &Control| {
        control.name == name && (!distinct || approximately(control.value, value))
    };
    if let Some(control) = find_control_mut(menu, &matches, 0) {
        control.kind = ControlKind::Toggle;
        control.parameter = Some(parameter.to_string());
        control.value = value;
        return Ok(AddOutcome::Updated);
    }
    let control = Control {
        name: name.to_string(),
        kind: ControlKind::Toggle,
        parameter: Some(parameter.to_string()),
        value,
        sub_menu: None,
    };
    add_new_control(menu, control, 0)
}

/// Depth-first, display-order search for a control anywhere in the
/// menu tree.
fn find_control_mut<'a>(
    menu: &'a mut Menu,
    matches: &dyn Fn(&Control) -> bool,
    depth: usize,
) -> Option<&'a mut Control> {
    if depth > MENU_DEPTH_MAX {
        return None;
    }
    for control in &mut menu.controls {
        if matches(control) {
            return Some(control);
        }
        if let Some(sub_menu) = &mut control.sub_menu {
            if let Some(found) = find_control_mut(sub_menu, matches, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Append a new control under the capacity law (see the module
/// documentation).
fn add_new_control(menu: &mut Menu, control: Control, depth: usize) -> Result<AddOutcome> {
    if depth > MENU_DEPTH_MAX {
        return Err(ExpressionError::LimitExceeded {
            what: "menu nesting",
            limit: MENU_DEPTH_MAX,
        });
    }
    if menu.controls.len() < MENU_CAPACITY {
        menu.controls.push(control);
        return Ok(if depth == 0 {
            AddOutcome::Added
        } else {
            AddOutcome::AddedViaOverflow
        });
    }
    // The menu is full: find-or-create its overflow menu.
    let overflow_name = format!("{}{OVERFLOW_SUFFIX}", menu.name);
    let existing = menu.controls.iter().position(|control| {
        control.kind == ControlKind::SubMenu
            && control
                .sub_menu
                .as_deref()
                .is_some_and(|sub| sub.name == overflow_name)
    });
    if let Some(index) = existing {
        let sub_menu = menu.controls[index]
            .sub_menu
            .as_deref_mut()
            .expect("position() matched a control carrying a sub-menu");
        return add_new_control(sub_menu, control, depth + 1);
    }
    // Create it: the parent's last control is evicted into the new
    // overflow menu, and a link control takes the freed slot, so the
    // parent stays exactly at capacity.
    let evicted = menu
        .controls
        .pop()
        .expect("a full menu holds at least one control");
    let overflow = Menu {
        name: overflow_name,
        controls: vec![evicted],
    };
    menu.controls.push(Control {
        name: OVERFLOW_LINK_NAME.to_string(),
        kind: ControlKind::SubMenu,
        parameter: None,
        value: 0.0,
        sub_menu: Some(Box::new(overflow)),
    });
    let link = menu
        .controls
        .last_mut()
        .expect("the link control was just pushed");
    let sub_menu = link
        .sub_menu
        .as_deref_mut()
        .expect("the link control carries the overflow menu");
    add_new_control(sub_menu, control, depth + 1)
}
