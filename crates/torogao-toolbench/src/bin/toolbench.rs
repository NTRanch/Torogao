//! The toolbench binary: the Slint hand surface over
//! the torogao tool registry, plus two headless modes
//! for gates and scripts (`--dump`, `--call`).
//!
//! All behaviour lives in the library and in
//! `torogao_cli::registry`; this file wires models and
//! callbacks, and holds the per-tool edited values as
//! view state (the bench mutates nothing else).

#![forbid(unsafe_code)]

use serde_json::{Map, Value};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use torogao_toolbench::{
    FieldRow, ToolForm, ToolbenchWindow, collect_args, dump_json, field_row, forms, invoke,
    outcome_json, tool_row,
};

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--dump") {
        println!(
            "{}",
            serde_json::to_string(&dump_json()).unwrap_or_default()
        );
        return std::process::ExitCode::SUCCESS;
    }
    if args.first().map(String::as_str) == Some("--call") {
        let (Some(name), Some(raw)) = (args.get(1), args.get(2)) else {
            eprintln!("usage: toolbench --call <tool> <args-json>");
            return std::process::ExitCode::from(2);
        };
        let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
            eprintln!("args must be a JSON object");
            return std::process::ExitCode::from(2);
        };
        let result = invoke(name, &parsed);
        println!(
            "{}",
            serde_json::to_string(&outcome_json(&result)).unwrap_or_default()
        );
        return if result.is_error {
            std::process::ExitCode::from(2)
        } else {
            std::process::ExitCode::SUCCESS
        };
    }
    match run_bench() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("toolbench: {error}");
            std::process::ExitCode::from(2)
        }
    }
}

fn run_bench() -> Result<(), slint::PlatformError> {
    let window = ToolbenchWindow::new()?;
    let all_forms = Rc::new(forms());
    let values: Rc<RefCell<HashMap<String, Map<String, Value>>>> =
        Rc::new(RefCell::new(HashMap::new()));
    let selected: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));

    let rows: Vec<_> = all_forms.iter().map(tool_row).collect();
    window.set_tools(ModelRc::new(VecModel::from(rows)));

    let weak = window.as_weak();
    let forms_for_select = all_forms.clone();
    let values_for_select = values.clone();
    let selected_for_select = selected.clone();
    window.on_tool_selected(move |index| {
        let Some(window) = weak.upgrade() else { return };
        let Some(form) = forms_for_select.get(index as usize) else {
            return;
        };
        *selected_for_select.borrow_mut() = Some(index as usize);
        window.set_selected_index(index);
        window.set_selected_title(form.title.clone().into());
        window.set_selected_description(form.description.clone().into());
        window.set_selected_posture(form.posture.clone().into());
        window.set_fields(field_model(
            form,
            values_for_select.borrow().get(&form.name),
        ));
        window.set_status_line(if form.gate.is_empty() {
            "".into()
        } else {
            format!("gate: {}", form.gate).into()
        });
    });

    let forms_for_edit = all_forms.clone();
    let values_for_edit = values.clone();
    let selected_for_edit = selected.clone();
    window.on_field_edited(move |index, text| {
        store_value(
            &forms_for_edit,
            &values_for_edit,
            &selected_for_edit,
            index,
            Value::String(text.to_string()),
        );
    });

    let forms_for_toggle = all_forms.clone();
    let values_for_toggle = values.clone();
    let selected_for_toggle = selected.clone();
    window.on_field_toggled(move |index, checked| {
        store_value(
            &forms_for_toggle,
            &values_for_toggle,
            &selected_for_toggle,
            index,
            Value::String(checked.to_string()),
        );
    });

    let weak = window.as_weak();
    let forms_for_run = all_forms.clone();
    let values_for_run = values.clone();
    let selected_for_run = selected.clone();
    window.on_run_clicked(move || {
        let Some(window) = weak.upgrade() else { return };
        let Some(index) = *selected_for_run.borrow() else {
            return;
        };
        let Some(form) = forms_for_run.get(index) else {
            return;
        };
        let stored = values_for_run.borrow().get(&form.name).cloned();
        let empty = Map::new();
        let args = match collect_args(form, stored.as_ref().unwrap_or(&empty)) {
            Ok(args) => args,
            Err(message) => {
                window.set_status_line(message.into());
                return;
            }
        };
        let result = invoke(&form.name, &args);
        let outcome = outcome_json(&result);
        window.set_result_text(
            serde_json::to_string_pretty(&outcome)
                .unwrap_or_default()
                .into(),
        );
        window.set_status_line(if result.is_error {
            format!("{}: {}", result.error_code, result.error_message).into()
        } else {
            "ok".into()
        });
    });

    window.run()
}

/// The form model for one tool, prefilled from its
/// stored edited values.
fn field_model(form: &ToolForm, stored: Option<&Map<String, Value>>) -> ModelRc<FieldRow> {
    let rows: Vec<FieldRow> = form
        .fields
        .iter()
        .map(|field| {
            let value = stored
                .and_then(|map| map.get(&field.name))
                .and_then(Value::as_str)
                .unwrap_or_default();
            field_row(field, value)
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// Stores one edited field value under the selected
/// tool's name.
fn store_value(
    forms: &[ToolForm],
    values: &Rc<RefCell<HashMap<String, Map<String, Value>>>>,
    selected: &Rc<RefCell<Option<usize>>>,
    field_row: i32,
    value: Value,
) {
    let Some(form_index) = *selected.borrow() else {
        return;
    };
    let Some(form) = forms.get(form_index) else {
        return;
    };
    let Ok(row) = usize::try_from(field_row) else {
        return;
    };
    let Some(field) = form.fields.get(row) else {
        return;
    };
    let field_name = field.name.clone();
    values
        .borrow_mut()
        .entry(form.name.clone())
        .or_default()
        .insert(field_name, value);
}
