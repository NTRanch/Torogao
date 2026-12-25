//! Register binding (Phase 1 residual 3): the elected
//! register of a `torogao-production-spec/1` bound into
//! the two spec layers beneath it — render3d's
//! `cel-spec/1` (via `torogao_render3d::register_bind`)
//! and the scene spec layer (`torogao-scene-spec/1`).
//! Every refusal of the register law is preserved by
//! name: the production spec is validated by the Phase 1
//! law first, and each layer refuses a mismatched
//! register by its own name.

use serde::{Deserialize, Serialize};
use torogao_phase1::register::ProductionSpec;
use torogao_scene_spec::SceneSpec;

use crate::doc::EditorRefusal;

/// The `register.bind` payload: the production spec
/// text, and optionally the cel spec (JSON) and the
/// scene spec (text) to bind its register into.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisterBind {
    pub production: String,
    #[serde(default)]
    pub cel: Option<serde_json::Value>,
    #[serde(default)]
    pub scene: Option<String>,
}

/// What a successful binding records: the production's
/// spec hash and register, the bound cel spec's
/// canonical hash (when a cel spec was bound), and the
/// bound scene spec's checksum (when a scene was bound).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BindRecord {
    pub register: String,
    pub spec_hash: String,
    pub cel_hash: Option<String>,
    pub scene_checksum: Option<String>,
}

/// Bind the production spec's elected register into the
/// cel and scene spec layers. Refusals by name are
/// preserved verbatim from the layer that raises them.
pub fn bind(payload: &RegisterBind) -> Result<BindRecord, EditorRefusal> {
    let spec = ProductionSpec::parse(&payload.production)
        .map_err(|r| EditorRefusal::new(r.kind, format!("key {:?}: {}", r.key, r.law)))?;
    let record = spec
        .validate()
        .map_err(|r| EditorRefusal::new(r.kind, format!("key {:?}: {}", r.key, r.law)))?;
    let register = record.register.name();

    let cel_hash = match &payload.cel {
        Some(cel_json) => {
            let bound = torogao_render3d::register_bind::bind_cel_register(cel_json, register)
                .map_err(|e| EditorRefusal::new("CelSpecBindRefused", e.to_string()))?;
            let value = serde_json::to_value(&bound).unwrap_or(serde_json::Value::Null);
            Some(crate::sha256_hex(&crate::canonical_json(&value)))
        }
        None => None,
    };

    let scene_checksum = match &payload.scene {
        Some(scene_text) => {
            let mut scene = SceneSpec::parse(scene_text)
                .map_err(|e| EditorRefusal::new("MalformedScene", e))?;
            if !scene.register.is_empty() && scene.register != register {
                return Err(EditorRefusal::new(
                    "SceneRegisterMismatchRefused",
                    format!(
                        "scene {:?} is already bound to register {:?}; the production \
                         elects {register:?} — per-register artefacts are separate \
                         governed artefacts, never a toggle (register law §2.3)",
                        scene.id, scene.register
                    ),
                ));
            }
            scene.register = register.to_string();
            Some(format!("{:016x}", scene.checksum()))
        }
        None => None,
    };

    Ok(BindRecord {
        register: register.to_string(),
        spec_hash: record.spec_hash,
        cel_hash,
        scene_checksum,
    })
}
