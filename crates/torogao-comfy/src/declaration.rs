//! The job declaration (C1 §3): one document, hashed whole
//! to form the job hash. This parser is the declaration's
//! validator of record — the gen-seat broker's comfy route
//! wraps it exactly as its edit route wraps the T2 broker's
//! parser, and its refusals are the broker's refusals,
//! unchanged.
//!
//! The declaration names: the workflow by SHA-256, the
//! parameter bindings (parameters are data, never an edited
//! workflow file), every model artefact by hash, every node
//! pack by manifest hash, the complete fetch list (empty by
//! default — everything is already on primo; a non-empty
//! list is itself an Owner-visible event), seeds, the round
//! budget, the output destination, the idempotency key, the
//! lane, the canon pin, and the requester. Semantic checks
//! that need the registry (schema binding, artefact sets,
//! pack pins) run in the driver at submit; this parser owns
//! the document's shape and its bounds.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::{FETCH_BYTES_MAX, ROUND_BUDGET_MAX, Refusal, RefusalKind, is_sha256_hex, refuse};

/// The lane a job runs in (C1 §9). Records and outputs stay
/// in their lane's storage; the driver offers no operation
/// that copies across lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// Safe-for-work lane.
    Sfw,
    /// Not-safe-for-work lane (this programme's lane).
    Nsfw,
}

impl Lane {
    /// The wire name, as declared and as recorded.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Sfw => "sfw",
            Self::Nsfw => "nsfw",
        }
    }
}

/// A model artefact named in a declaration, by hash
/// (C1 §5). The filename is display metadata; the hash is
/// the identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRef {
    /// The artefact's role in the workflow (checkpoint,
    /// vae, lora, …).
    pub role: String,
    /// The SHA-256 of the artefact's bytes.
    pub sha256: String,
    /// Where the artefact comes from (an estate-local
    /// source label; provenance, D-1461).
    pub source: String,
}

/// A node pack named in a declaration, by manifest hash
/// (C1 §5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackRef {
    /// The pack's name.
    pub name: String,
    /// The SHA-256 of the pack's manifest.
    pub manifest_sha256: String,
}

/// One declared fetch (C1 §4): an artefact to obtain before
/// execution, named before approval with its expected hash
/// and byte ceiling. An undeclared fetch does not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchDecl {
    /// The source: an estate-local path or `file://` URL
    /// (the local fetcher's whole vocabulary — this
    /// contract is local-only, C1 §1.5).
    pub source: String,
    /// The expected SHA-256 of the fetched bytes.
    pub sha256: String,
    /// The byte ceiling the fetch must not exceed.
    pub bytes_max: u64,
    /// The licence / provenance note (D-1461).
    pub licence: String,
    /// The plain file name the verified artefact is
    /// installed under (never a path).
    pub dest_name: String,
}

/// A child job's parentage (C1 §6.4): the parent job hash
/// and the exact parent output hash the child consumes —
/// never a "latest output" path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentRef {
    /// The parent job's hash.
    pub job_hash: String,
    /// The parent output's SHA-256.
    pub output_sha256: String,
}

/// A validated job declaration. Produced only by
/// [`parse_declaration`].
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    /// The registered workflow's graph SHA-256.
    pub workflow_sha256: String,
    /// Parameter bindings by schema name. Scalar kinds hold
    /// scalars; artefact kinds (canvas / design_view) hold
    /// `{"sha256": …, "path": …}` objects.
    pub parameters: BTreeMap<String, Value>,
    /// Every model artefact the workflow touches, by hash.
    pub models: Vec<ModelRef>,
    /// Every node pack the workflow needs, by manifest
    /// hash.
    pub node_packs: Vec<PackRef>,
    /// The complete fetch list (empty when everything the
    /// job needs is already local under a verified hash).
    pub fetches: Vec<FetchDecl>,
    /// The seed(s): one per round, in round order.
    pub seeds: Vec<u64>,
    /// The round budget: a positive cap on generation
    /// rounds (attempts do not consume it, C1 §7).
    pub round_budget: u32,
    /// Where finalised outputs publish, relative to the
    /// lane's records root (a plain directory name).
    pub output_subdir: Option<String>,
    /// The idempotency key: same key + same declaration
    /// returns the existing job; same key + different
    /// declaration is `idempotency_conflict`.
    pub idempotency_key: String,
    /// The job's lane.
    pub lane: Lane,
    /// The canon snapshot hash the job is pinned to, when
    /// the requester carries one (DESIGN §2.3).
    pub canon_pin: Option<String>,
    /// The requesting agent/operator identity.
    pub requester: String,
    /// Parentage, when this job is a child of a recorded
    /// job.
    pub parent: Option<ParentRef>,
}

impl Declaration {
    /// The declaration as a canonical JSON document — the
    /// exact value whose canonical bytes hash to the job
    /// hash. Field order here is irrelevant (canonical
    /// serialisation sorts keys); the field SET is the
    /// frozen form.
    pub fn to_value(&self) -> Value {
        let parameters: serde_json::Map<String, Value> = self
            .parameters
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        serde_json::json!({
            "workflow": self.workflow_sha256,
            "parameters": parameters,
            "models": self.models.iter().map(|m| serde_json::json!({
                "role": m.role, "sha256": m.sha256, "source": m.source,
            })).collect::<Vec<_>>(),
            "node_packs": self.node_packs.iter().map(|p| serde_json::json!({
                "name": p.name, "manifest_sha256": p.manifest_sha256,
            })).collect::<Vec<_>>(),
            "fetches": self.fetches.iter().map(|f| serde_json::json!({
                "source": f.source, "sha256": f.sha256, "bytes_max": f.bytes_max,
                "licence": f.licence, "dest_name": f.dest_name,
            })).collect::<Vec<_>>(),
            "seeds": self.seeds,
            "round_budget": self.round_budget,
            "output_subdir": self.output_subdir,
            "idempotency_key": self.idempotency_key,
            "lane": self.lane.name(),
            "canon_pin": self.canon_pin,
            "requester": self.requester,
            "parent": self.parent.as_ref().map(|p| serde_json::json!({
                "job_hash": p.job_hash, "output_sha256": p.output_sha256,
            })),
        })
    }
}

/// The job hash: SHA-256 of the frozen declaration's
/// canonical bytes (C1 §2). Approval binds to this hash;
/// any change to the declaration produces a new one.
pub fn job_hash(declaration: &Declaration) -> String {
    crate::sha256_hex(&crate::canonical_bytes(&declaration.to_value()))
}

/// Parse and validate a declaration document. Refusal
/// leaves no trace: no job, no files, no queue entry.
pub fn parse_declaration(body: &Value) -> Result<Declaration, Refusal> {
    let object = body
        .as_object()
        .ok_or_else(|| refuse(RefusalKind::Validation, "declaration must be a JSON object"))?;
    refuse_unknown_fields(
        object,
        &[
            "workflow",
            "parameters",
            "models",
            "node_packs",
            "fetches",
            "seeds",
            "round_budget",
            "output_subdir",
            "idempotency_key",
            "lane",
            "canon_pin",
            "requester",
            "parent",
        ],
    )?;
    let workflow_sha256 = parse_sha256_field(object, "workflow")?;
    let parameters = parse_parameters(object)?;
    let models = parse_models(object)?;
    let node_packs = parse_packs(object)?;
    let fetches = parse_fetches(object)?;
    let seeds = parse_seeds(object)?;
    let round_budget = parse_round_budget(object)?;
    let output_subdir = parse_output_subdir(object)?;
    let idempotency_key = parse_required_string(object, "idempotency_key", 128)?;
    let lane = match object.get("lane").and_then(Value::as_str) {
        Some("sfw") => Lane::Sfw,
        Some("nsfw") => Lane::Nsfw,
        Some(other) => {
            return Err(refuse(
                RefusalKind::Validation,
                format!("unknown lane {other:?}: expected \"sfw\" or \"nsfw\""),
            ));
        }
        None => {
            return Err(refuse(RefusalKind::Validation, "missing string field lane"));
        }
    };
    let canon_pin = match object.get("canon_pin") {
        None | Some(Value::Null) => None,
        Some(value) => Some(parse_sha256_text(value, "canon_pin")?),
    };
    let requester = parse_required_string(object, "requester", 128)?;
    let parent = parse_parent(object)?;
    Ok(Declaration {
        workflow_sha256,
        parameters,
        models,
        node_packs,
        fetches,
        seeds,
        round_budget,
        output_subdir,
        idempotency_key,
        lane,
        canon_pin,
        requester,
        parent,
    })
}

fn refuse_unknown_fields(
    object: &serde_json::Map<String, Value>,
    allowed: &[&str],
) -> Result<(), Refusal> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(refuse(
                RefusalKind::Validation,
                format!("unknown field {key:?} in declaration"),
            ));
        }
    }
    Ok(())
}

fn parse_sha256_text(value: &Value, field: &str) -> Result<String, Refusal> {
    let Some(text) = value.as_str() else {
        return Err(refuse(
            RefusalKind::Validation,
            format!("{field} must be a string"),
        ));
    };
    if is_sha256_hex(text) {
        Ok(text.to_ascii_lowercase())
    } else {
        Err(refuse(
            RefusalKind::Validation,
            format!("{field} {text:?} is not a sha256: expected exactly 64 hex characters"),
        ))
    }
}

fn parse_sha256_field(
    object: &serde_json::Map<String, Value>,
    field: &str,
) -> Result<String, Refusal> {
    match object.get(field) {
        Some(value) => parse_sha256_text(value, field),
        None => Err(refuse(
            RefusalKind::Validation,
            format!("missing string field {field}"),
        )),
    }
}

fn parse_required_string(
    object: &serde_json::Map<String, Value>,
    field: &str,
    max_chars: usize,
) -> Result<String, Refusal> {
    match object.get(field).and_then(Value::as_str) {
        Some(text) if !text.is_empty() && text.chars().count() <= max_chars => Ok(text.to_string()),
        Some(_) => Err(refuse(
            RefusalKind::Validation,
            format!("{field} must be a non-empty string of at most {max_chars} characters"),
        )),
        None => Err(refuse(
            RefusalKind::Validation,
            format!("missing string field {field}"),
        )),
    }
}

fn parse_parameters(
    object: &serde_json::Map<String, Value>,
) -> Result<BTreeMap<String, Value>, Refusal> {
    let mut out = BTreeMap::new();
    match object.get("parameters") {
        None => Ok(out),
        Some(Value::Object(map)) => {
            for (name, value) in map {
                if name.is_empty() || name.chars().count() > 64 {
                    return Err(refuse(
                        RefusalKind::Validation,
                        format!("parameter name {name:?} is out of bounds"),
                    ));
                }
                out.insert(name.clone(), value.clone());
            }
            Ok(out)
        }
        Some(_) => Err(refuse(
            RefusalKind::Validation,
            "parameters must be an object",
        )),
    }
}

fn parse_models(object: &serde_json::Map<String, Value>) -> Result<Vec<ModelRef>, Refusal> {
    let Some(list) = object.get("models").and_then(Value::as_array) else {
        return Err(refuse(
            RefusalKind::Validation,
            "missing array field models: every model artefact the workflow touches \
             is named here, by hash (C1 section 3)",
        ));
    };
    let mut out = Vec::with_capacity(list.len());
    let mut seen = std::collections::BTreeSet::new();
    for item in list {
        let role = item
            .get("role")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| refuse(RefusalKind::Validation, "model entry needs a role"))?;
        let sha256 = match item.get("sha256") {
            Some(value) => parse_sha256_text(value, "model sha256")?,
            None => {
                return Err(refuse(
                    RefusalKind::Validation,
                    "model entry needs a sha256",
                ));
            }
        };
        let source = item
            .get("source")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| refuse(RefusalKind::Validation, "model entry needs a source"))?;
        if !seen.insert(sha256.clone()) {
            return Err(refuse(
                RefusalKind::Validation,
                format!("model {sha256} is named twice"),
            ));
        }
        out.push(ModelRef {
            role: role.to_string(),
            sha256,
            source: source.to_string(),
        });
    }
    Ok(out)
}

fn parse_packs(object: &serde_json::Map<String, Value>) -> Result<Vec<PackRef>, Refusal> {
    let mut out = Vec::new();
    match object.get("node_packs") {
        None => Ok(out),
        Some(Value::Array(list)) => {
            for item in list {
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| refuse(RefusalKind::Validation, "pack entry needs a name"))?;
                let manifest_sha256 = match item.get("manifest_sha256") {
                    Some(value) => parse_sha256_text(value, "pack manifest_sha256")?,
                    None => {
                        return Err(refuse(
                            RefusalKind::Validation,
                            "pack entry needs a manifest_sha256",
                        ));
                    }
                };
                out.push(PackRef {
                    name: name.to_string(),
                    manifest_sha256,
                });
            }
            Ok(out)
        }
        Some(_) => Err(refuse(
            RefusalKind::Validation,
            "node_packs must be an array",
        )),
    }
}

fn parse_fetches(object: &serde_json::Map<String, Value>) -> Result<Vec<FetchDecl>, Refusal> {
    let mut out = Vec::new();
    match object.get("fetches") {
        None => Ok(out),
        Some(Value::Array(list)) => {
            for item in list {
                let source = item
                    .get("source")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| refuse(RefusalKind::Validation, "fetch entry needs a source"))?;
                let sha256 = match item.get("sha256") {
                    Some(value) => parse_sha256_text(value, "fetch sha256")?,
                    None => {
                        return Err(refuse(
                            RefusalKind::Validation,
                            "fetch entry needs a sha256",
                        ));
                    }
                };
                let bytes_max = item
                    .get("bytes_max")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| {
                        refuse(RefusalKind::Validation, "fetch entry needs a bytes_max")
                    })?;
                if bytes_max == 0 || bytes_max > FETCH_BYTES_MAX {
                    return Err(refuse(
                        RefusalKind::Validation,
                        format!(
                            "fetch bytes_max {bytes_max} is out of bounds (1..={FETCH_BYTES_MAX})"
                        ),
                    ));
                }
                let licence = item
                    .get("licence")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        refuse(
                            RefusalKind::Validation,
                            "fetch entry needs a licence/provenance note (D-1461)",
                        )
                    })?;
                let dest_name = item
                    .get("dest_name")
                    .and_then(Value::as_str)
                    .filter(|s| {
                        !s.is_empty()
                            && !s.contains('/')
                            && !s.contains('\\')
                            && *s != "."
                            && *s != ".."
                    })
                    .ok_or_else(|| {
                        refuse(
                            RefusalKind::Validation,
                            "fetch dest_name must be a plain file name",
                        )
                    })?;
                out.push(FetchDecl {
                    source: source.to_string(),
                    sha256,
                    bytes_max,
                    licence: licence.to_string(),
                    dest_name: dest_name.to_string(),
                });
            }
            Ok(out)
        }
        Some(_) => Err(refuse(RefusalKind::Validation, "fetches must be an array")),
    }
}

fn parse_seeds(object: &serde_json::Map<String, Value>) -> Result<Vec<u64>, Refusal> {
    match object.get("seeds") {
        Some(Value::Array(list)) if !list.is_empty() => {
            let mut out = Vec::with_capacity(list.len());
            for item in list {
                let Some(seed) = item.as_u64() else {
                    return Err(refuse(
                        RefusalKind::Validation,
                        "seeds must be non-negative integers",
                    ));
                };
                out.push(seed);
            }
            Ok(out)
        }
        _ => Err(refuse(
            RefusalKind::Validation,
            "missing field seeds: at least one seed is required (an unnamed seed \
             would make the job unrepeatable)",
        )),
    }
}

fn parse_round_budget(object: &serde_json::Map<String, Value>) -> Result<u32, Refusal> {
    match object.get("round_budget").and_then(Value::as_u64) {
        Some(n) if n >= 1 && n <= u64::from(ROUND_BUDGET_MAX) => Ok(n as u32),
        Some(n) => Err(refuse(
            RefusalKind::Validation,
            format!("round_budget {n} is out of bounds (1..={ROUND_BUDGET_MAX})"),
        )),
        None => Err(refuse(
            RefusalKind::Validation,
            "missing integer field round_budget",
        )),
    }
}

fn parse_output_subdir(object: &serde_json::Map<String, Value>) -> Result<Option<String>, Refusal> {
    match object.get("output_subdir") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text))
            if !text.is_empty()
                && !text.contains('/')
                && !text.contains('\\')
                && text != "."
                && text != ".." =>
        {
            Ok(Some(text.clone()))
        }
        Some(_) => Err(refuse(
            RefusalKind::Validation,
            "output_subdir must be a plain directory name",
        )),
    }
}

fn parse_parent(object: &serde_json::Map<String, Value>) -> Result<Option<ParentRef>, Refusal> {
    match object.get("parent") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let job_hash = match value.get("job_hash") {
                Some(v) => parse_sha256_text(v, "parent job_hash")?,
                None => {
                    return Err(refuse(RefusalKind::Validation, "parent needs a job_hash"));
                }
            };
            let output_sha256 = match value.get("output_sha256") {
                Some(v) => parse_sha256_text(v, "parent output_sha256")?,
                None => {
                    return Err(refuse(
                        RefusalKind::Validation,
                        "parent needs an output_sha256",
                    ));
                }
            };
            Ok(Some(ParentRef {
                job_hash,
                output_sha256,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn valid_body() -> Value {
        json!({
            "workflow": HASH,
            "parameters": {"seed": 2701, "prompt": "edit this"},
            "models": [{"role": "checkpoint", "sha256": HASH, "source": "primo-local"}],
            "seeds": [2701],
            "round_budget": 1,
            "idempotency_key": "test-1",
            "lane": "nsfw",
            "requester": "test-lane",
        })
    }

    #[test]
    fn a_valid_declaration_parses_and_hashes_stably() {
        let declaration = parse_declaration(&valid_body()).expect("valid");
        let hash = job_hash(&declaration);
        assert_eq!(hash.len(), 64);
        // Key order in the source document does not move
        // the job hash: the frozen form is canonical.
        let mut reordered = valid_body();
        let obj = reordered.as_object_mut().expect("object");
        let workflow = obj.remove("workflow").expect("field");
        obj.insert("workflow".to_string(), workflow);
        let again = parse_declaration(&reordered).expect("valid");
        assert_eq!(job_hash(&again), hash);
    }

    #[test]
    fn unknown_fields_and_bad_lanes_refuse() {
        let mut body = valid_body();
        body["surprise"] = json!(1);
        assert!(parse_declaration(&body).is_err());
        let mut body = valid_body();
        body["lane"] = json!("elsewhere");
        let refusal = parse_declaration(&body).expect_err("bad lane");
        assert_eq!(refusal.kind, RefusalKind::Validation);
    }

    #[test]
    fn a_fetch_needs_a_licence_note_and_a_plain_dest_name() {
        let mut body = valid_body();
        body["fetches"] = json!([{
            "source": "/tmp/x.safetensors", "sha256": HASH,
            "bytes_max": 10, "licence": "estate-local", "dest_name": "../evil",
        }]);
        assert!(parse_declaration(&body).is_err());
    }
}
