//! Register binding for `cel-spec/1` (programme Phase
//! 2, Phase 1 residual 3): the elected register of a
//! production spec, bound into the cel spec layer.
//!
//! `cel-spec/1` IS the cel register's law (SK-0702), so
//! the binding is exact: a production that elects `cel`
//! binds by name — the bound spec carries
//! `"register": "cel"` as data, and [`CelSpec::register`]
//! validates it. A production electing any other
//! register is refused BY NAME here: a non-cel register
//! cannot bind into cel-spec/1, because per-register
//! material sets are separate governed artefacts, never
//! a toggle (register law §2.3). The refusal names the
//! register, the key, and the law.
//!
//! [`CelSpec::register`]: crate::cel::CelSpec

use crate::cel::CelSpec;
use crate::error::RenderError;

/// Bind `register` into a cel spec given as JSON: the
/// spec must parse and validate as a `CelSpec`, and the
/// register must be `cel`. On success the returned spec
/// is the same spec with its register field set.
pub fn bind_cel_register(
    cel_json: &serde_json::Value,
    register: &str,
) -> Result<CelSpec, RenderError> {
    if register != "cel" {
        return Err(RenderError::Document(format!(
            "REFUSED CelSpecRegisterMismatch: register {register}, key \"register\": \
             cel-spec/1 is the cel register's law (SK-0702); a {register} production \
             cannot bind into cel-spec/1 — per-register material sets are separate \
             governed artefacts, never a toggle (register law §2.3)"
        )));
    }
    let mut spec: CelSpec = serde_json::from_value(cel_json.clone()).map_err(|e| {
        RenderError::Document(format!("cel spec does not parse as cel-spec/1 data: {e}"))
    })?;
    if let Some(existing) = &spec.register {
        if existing != register {
            return Err(RenderError::Document(format!(
                "REFUSED CelSpecRegisterMismatch: register {existing}, key \"register\": \
                 the cel spec is already bound to register {existing}; rebinding to \
                 {register} is refused by name (register law §2.3)"
            )));
        }
    }
    spec.register = Some(register.to_string());
    spec.validate()?;
    Ok(spec)
}
