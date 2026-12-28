//! param-inject/1 — the estate parameter-injection drive
//! contract, implemented natively for torogao-live2d.
//!
//! Shape follows the spec of record (hatch
//! `~/workspace/extraction-creation-skills-20261206/c6/schema/param-inject-1.md`):
//! a WebSocket/JSON envelope (`EstateParamInject` 1.0),
//! consent-token auth with named refusals, per-capability
//! permissions, a parameter registry (the
//! `estate-faceparams/1` built-ins plus custom parameters,
//! capped at 300 global / 100 per plugin), and
//! `InjectParameterData` set/add/weight semantics with a
//! 1000 ms watchdog: a contribution expires 1000 ms after
//! receipt and the parameter reverts as if never fed.
//!
//! This module is the transport-agnostic core: it takes one
//! JSON text frame and a host clock reading (`now_ms`) and
//! returns one JSON text frame, so no wall clock enters the
//! resolution path (the crate's determinism law). The WS
//! endpoint is the `torogao-live2d-drive` bin, a thin
//! tungstenite shell over this core (tungstenite is the WS
//! stack torogao-session already carries). The resolved
//! vector is an `estate-faceparams/1` id → value map, which
//! is exactly the overrides map [`crate::evaluate`] consumes.
//!
//! Consent is an operator act: a plugin is named on the
//! host's allowlist ([`Drive::allow_plugin`]) with its
//! granted capabilities before any token is issued for it.
//! Issuance never happens for a plugin the operator has not
//! named. This surface carries no event channel, so
//! subscriptions are recorded and no events are emitted
//! (spec §6: a tree whose surface has no event channel names
//! that instead of growing one).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

/// Watchdog: a contribution expires this many ms after receipt.
pub const WATCHDOG_MS: u64 = 1000;
/// Custom-parameter caps, from the spec unchanged.
pub const GLOBAL_CUSTOM_CAP: usize = 300;
pub const PER_PLUGIN_CUSTOM_CAP: usize = 100;
/// Default WS port (the protocol of record's port).
pub const DEFAULT_PORT: u16 = 8001;

pub const CAP_CREATE_PARAMETERS: &str = "create_parameters";
pub const CAP_INJECT_PARAMETERS: &str = "inject_parameters";
pub const CAP_SUBSCRIBE_EVENTS: &str = "subscribe_events";

/// One registered parameter: a built-in or a plugin's custom.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamDef {
    pub id: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// The plugin that created it; `None` for a built-in.
    pub owner: Option<String>,
    pub explanation: String,
}

#[derive(Debug, Clone, Copy)]
struct Contribution {
    value: f32,
    weight: f32,
    at_ms: u64,
}

struct TokenRecord {
    plugin: String,
    capabilities: HashSet<String>,
    revoked: bool,
}

/// One connection's session state. A fresh session is
/// unauthenticated; `AuthenticationRequest` opens it.
#[derive(Debug, Default)]
pub struct Session {
    plugin: Option<String>,
    token: Option<String>,
    capabilities: HashSet<String>,
    subscriptions: HashSet<String>,
}

impl Session {
    pub fn new() -> Session {
        Session::default()
    }

    pub fn is_authenticated(&self) -> bool {
        self.plugin.is_some()
    }

    pub fn plugin(&self) -> Option<&str> {
        self.plugin.as_deref()
    }
}

/// The drive host: registry, tokens, and live contributions.
pub struct Drive {
    params: Vec<ParamDef>,
    allowlist: HashMap<String, HashSet<String>>,
    tokens: HashMap<String, TokenRecord>,
    set_contributions: HashMap<String, Contribution>,
    add_contributions: HashMap<String, Vec<Contribution>>,
    token_counter: u64,
}

fn builtin(id: &str, min: f32, max: f32, default: f32) -> ParamDef {
    ParamDef {
        id: id.to_string(),
        min,
        max,
        default,
        owner: None,
        explanation: String::new(),
    }
}

impl Default for Drive {
    fn default() -> Drive {
        Drive::new()
    }
}

impl Drive {
    /// A drive with the `estate-faceparams/1` built-ins
    /// registered and no plugins allowed yet.
    pub fn new() -> Drive {
        let params = vec![
            builtin("ParamAngleX", -30.0, 30.0, 0.0),
            builtin("ParamAngleY", -30.0, 30.0, 0.0),
            builtin("ParamAngleZ", -30.0, 30.0, 0.0),
            builtin("ParamEyeLOpen", 0.0, 1.0, 1.0),
            builtin("ParamEyeROpen", 0.0, 1.0, 1.0),
            builtin("ParamEyeBallX", -1.0, 1.0, 0.0),
            builtin("ParamEyeBallY", -1.0, 1.0, 0.0),
            builtin("ParamBrowLY", -1.0, 1.0, 0.0),
            builtin("ParamBrowRY", -1.0, 1.0, 0.0),
            builtin("ParamMouthOpenY", 0.0, 1.0, 0.0),
            builtin("ParamMouthForm", -1.0, 1.0, 0.0),
        ];
        Drive {
            params,
            allowlist: HashMap::new(),
            tokens: HashMap::new(),
            set_contributions: HashMap::new(),
            add_contributions: HashMap::new(),
            token_counter: 0,
        }
    }

    /// The operator consent act: name a plugin and the
    /// capabilities its token will carry. Without this, the
    /// plugin's token request is refused.
    pub fn allow_plugin(&mut self, plugin: &str, capabilities: &[&str]) {
        self.allowlist.insert(
            plugin.to_string(),
            capabilities.iter().map(|cap| cap.to_string()).collect(),
        );
    }

    /// Host-side revocation of any token, by value.
    pub fn revoke_token(&mut self, token: &str) {
        if let Some(record) = self.tokens.get_mut(token) {
            record.revoked = true;
        }
    }

    fn param(&self, id: &str) -> Option<&ParamDef> {
        self.params.iter().find(|param| param.id == id)
    }

    fn issue_token(&mut self, plugin: &str) -> String {
        // One live token per plugin: re-present the existing
        // one rather than issuing a second.
        if let Some((token, _)) = self.tokens.iter().find(|(_, record)| {
            record.plugin == plugin && !record.revoked
        }) {
            return token.clone();
        }
        let capabilities = self.allowlist.get(plugin).cloned().unwrap_or_default();
        let token = self.new_token();
        self.tokens.insert(
            token.clone(),
            TokenRecord {
                plugin: plugin.to_string(),
                capabilities,
                revoked: false,
            },
        );
        token
    }

    fn new_token(&mut self) -> String {
        self.token_counter += 1;
        let mut bytes = [0_u8; 16];
        let filled = std::fs::File::open("/dev/urandom")
            .and_then(|mut file| {
                use std::io::Read;
                file.read_exact(&mut bytes)
            })
            .is_ok();
        if !filled {
            // Fallback entropy: hash of counter + process id +
            // monotonic instant. Only reached where /dev/urandom
            // is unreadable; tokens stay opaque and unique.
            let seed = format!(
                "{}:{}:{:?}",
                self.token_counter,
                std::process::id(),
                std::time::Instant::now()
            );
            let mut state: u64 = 0xcbf2_9ce4_8422_2325;
            for (index, byte) in seed.bytes().enumerate() {
                state ^= u64::from(byte) << ((index % 8) * 8);
                state = state.wrapping_mul(0x0000_0100_0000_01b3);
                bytes[index % 16] ^= (state >> 32) as u8;
            }
        }
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Handle one JSON text frame for `session` at host time
    /// `now_ms`; returns the response frame. Refusals are
    /// `APIError` frames with a named `errorID` (spec §7).
    pub fn handle(&mut self, session: &mut Session, text: &str, now_ms: u64) -> String {
        let request: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(_) => {
                return error_frame(&Value::Null, "malformed_request", "frame is not JSON");
            }
        };
        let request_id = request.get("requestID").cloned().unwrap_or(Value::Null);
        if request.get("apiName").and_then(Value::as_str) != Some("EstateParamInject") {
            return error_frame(
                &request_id,
                "malformed_request",
                "apiName is not EstateParamInject",
            );
        }
        let Some(message_type) = request.get("messageType").and_then(Value::as_str) else {
            return error_frame(
                &request_id,
                "malformed_request",
                "messageType is missing or not a string",
            );
        };
        let data = request.get("data").cloned().unwrap_or_else(|| json!({}));
        let result = match message_type {
            "AuthenticationTokenRequest" => self.token_request(&data),
            "AuthenticationRequest" => self.authenticate(session, &data),
            "RevokeAuthenticationRequest" => self.revoke(session),
            "CreateParameterRequest" => self.create_parameter(session, &data),
            "DeleteParameterRequest" => self.delete_parameter(session, &data),
            "ParameterListRequest" => self.parameter_list(session),
            "InjectParameterDataRequest" => self.inject(session, &data, now_ms),
            "SubscribeEventsRequest" => self.subscribe(session, &data),
            _ => Err(("unknown_message_type", "unknown messageType".to_string())),
        };
        match result {
            Ok(payload) => response_frame(&request_id, message_type, payload),
            Err((error_id, message)) => error_frame(&request_id, error_id, &message),
        }
    }

    fn token_request(&mut self, data: &Value) -> Result<Value, (&'static str, String)> {
        let plugin = required_str(data, "pluginName")?;
        required_str(data, "pluginDeveloper")?;
        if !self.allowlist.contains_key(plugin) {
            return Err((
                "permission_denied",
                format!("plugin {plugin} is not on the operator allowlist; consent not granted"),
            ));
        }
        let token = self.issue_token(plugin);
        Ok(json!({ "authenticationToken": token }))
    }

    fn authenticate(
        &mut self,
        session: &mut Session,
        data: &Value,
    ) -> Result<Value, (&'static str, String)> {
        let plugin = required_str(data, "pluginName")?;
        let token = required_str(data, "authenticationToken")?;
        let valid = self.tokens.get(token).is_some_and(|record| {
            !record.revoked && record.plugin == plugin
        });
        if !valid {
            return Err((
                "auth_token_invalid",
                "token is unknown, revoked, or issued to another plugin".to_string(),
            ));
        }
        let record = self.tokens.get(token).expect("validated above");
        session.plugin = Some(plugin.to_string());
        session.token = Some(token.to_string());
        session.capabilities = record.capabilities.clone();
        Ok(json!({ "authenticated": true, "pluginName": plugin }))
    }

    fn revoke(&mut self, session: &mut Session) -> Result<Value, (&'static str, String)> {
        require_auth(session)?;
        let token = session.token.take().unwrap_or_default();
        self.revoke_token(&token);
        session.plugin = None;
        session.capabilities.clear();
        session.subscriptions.clear();
        Ok(json!({ "revoked": true }))
    }

    fn create_parameter(
        &mut self,
        session: &Session,
        data: &Value,
    ) -> Result<Value, (&'static str, String)> {
        require_cap(session, CAP_CREATE_PARAMETERS)?;
        let plugin = session.plugin.clone().unwrap_or_default();
        let name = required_str(data, "parameterName")?;
        if name.is_empty()
            || name.len() > 64
            || !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err((
                "parameter_invalid",
                "parameterName must match [A-Za-z0-9_]{1,64}".to_string(),
            ));
        }
        if self.param(name).is_some() {
            return Err((
                "parameter_exists",
                format!("parameter {name} already exists"),
            ));
        }
        let min = required_num(data, "min")?;
        let max = required_num(data, "max")?;
        let default = required_num(data, "defaultValue")?;
        if !matches!(min.partial_cmp(&max), Some(std::cmp::Ordering::Less))
            || default < min
            || default > max
        {
            return Err((
                "parameter_invalid",
                "min < max and defaultValue inside the range are required".to_string(),
            ));
        }
        let custom: Vec<&ParamDef> =
            self.params.iter().filter(|param| param.owner.is_some()).collect();
        let mine = custom
            .iter()
            .filter(|param| param.owner.as_deref() == Some(plugin.as_str()))
            .count();
        if custom.len() >= GLOBAL_CUSTOM_CAP || mine >= PER_PLUGIN_CUSTOM_CAP {
            return Err((
                "parameter_cap_exceeded",
                format!(
                    "custom parameter cap exceeded ({} global, {} per plugin)",
                    GLOBAL_CUSTOM_CAP, PER_PLUGIN_CUSTOM_CAP
                ),
            ));
        }
        self.params.push(ParamDef {
            id: name.to_string(),
            min,
            max,
            default,
            owner: Some(plugin),
            explanation: data
                .get("explanation")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        });
        Ok(json!({ "parameterName": name }))
    }

    fn delete_parameter(
        &mut self,
        session: &Session,
        data: &Value,
    ) -> Result<Value, (&'static str, String)> {
        require_cap(session, CAP_CREATE_PARAMETERS)?;
        let plugin = session.plugin.clone().unwrap_or_default();
        let name = required_str(data, "parameterName")?;
        let Some(index) = self.params.iter().position(|param| param.id == name) else {
            return Err((
                "parameter_unknown",
                format!("parameter {name} does not exist"),
            ));
        };
        if self.params[index].owner.as_deref() != Some(plugin.as_str()) {
            return Err((
                "parameter_invalid",
                format!("parameter {name} is not a custom parameter of this plugin"),
            ));
        }
        self.params.remove(index);
        // Deleting a parameter drops its contributions with it.
        self.set_contributions.remove(name);
        self.add_contributions.remove(name);
        Ok(json!({ "parameterName": name }))
    }

    fn parameter_list(&self, session: &Session) -> Result<Value, (&'static str, String)> {
        require_cap(session, CAP_INJECT_PARAMETERS)?;
        let describe = |param: &ParamDef| {
            json!({
                "parameterName": param.id,
                "explanation": param.explanation,
                "min": param.min,
                "max": param.max,
                "defaultValue": param.default,
            })
        };
        Ok(json!({
            "defaultParameters": self
                .params
                .iter()
                .filter(|param| param.owner.is_none())
                .map(describe)
                .collect::<Vec<_>>(),
            "customParameters": self
                .params
                .iter()
                .filter(|param| param.owner.is_some())
                .map(describe)
                .collect::<Vec<_>>(),
        }))
    }

    fn inject(
        &mut self,
        session: &Session,
        data: &Value,
        now_ms: u64,
    ) -> Result<Value, (&'static str, String)> {
        require_cap(session, CAP_INJECT_PARAMETERS)?;
        let mode = required_str(data, "mode")?;
        if mode != "set" && mode != "add" {
            return Err((
                "malformed_request",
                "mode must be \"set\" or \"add\"".to_string(),
            ));
        }
        let Some(values) = data.get("values").and_then(Value::as_array) else {
            return Err((
                "malformed_request",
                "values must be an array".to_string(),
            ));
        };
        // Validate the whole request first: an unknown id or a
        // bad weight refuses everything, no partial application.
        let mut accepted: Vec<(String, f32, f32)> = Vec::with_capacity(values.len());
        for entry in values {
            let id = required_str(entry, "id")?;
            let Some(def) = self.param(id) else {
                return Err((
                    "parameter_unknown",
                    format!("parameter {id} does not exist"),
                ));
            };
            let value = required_num(entry, "value")?;
            let weight = match entry.get("weight") {
                None => 1.0,
                Some(raw) => raw.as_f64().map(|number| number as f32).ok_or((
                    "malformed_request",
                    "weight must be a number".to_string(),
                ))?,
            };
            if !(0.0..=1.0).contains(&weight) {
                return Err((
                    "weight_out_of_range",
                    format!("weight {weight} is outside 0..=1"),
                ));
            }
            accepted.push((id.to_string(), value.clamp(def.min, def.max), weight));
        }
        for (id, value, weight) in &accepted {
            let contribution = Contribution {
                value: *value,
                weight: *weight,
                at_ms: now_ms,
            };
            if mode == "set" {
                // One exclusive writer: the latest set
                // contribution is the only set contribution.
                self.set_contributions.insert(id.clone(), contribution);
            } else {
                self.add_contributions
                    .entry(id.clone())
                    .or_default()
                    .push(contribution);
            }
        }
        Ok(json!({ "injected": accepted.len() }))
    }

    fn subscribe(
        &self,
        session: &mut Session,
        data: &Value,
    ) -> Result<Value, (&'static str, String)> {
        require_cap(session, CAP_SUBSCRIBE_EVENTS)?;
        let event = required_str(data, "eventType")?;
        session.subscriptions.insert(event.to_string());
        // Recorded only: this surface has no event channel, so
        // no events are emitted (see the module doc).
        Ok(json!({ "subscribed": true, "eventType": event }))
    }

    /// Resolve the driven parameter vector at `now_ms`, in
    /// `estate-faceparams/1` shape (id → value for every
    /// registered parameter). `live` is the host tracker's
    /// current vector; it counts only when `face_found` is
    /// true, otherwise each parameter's live value is its
    /// default. Expired contributions are dropped first.
    pub fn resolve(
        &mut self,
        now_ms: u64,
        live: &BTreeMap<String, f32>,
        face_found: bool,
    ) -> BTreeMap<String, f32> {
        let expired = |contribution: &Contribution| {
            now_ms.saturating_sub(contribution.at_ms) >= WATCHDOG_MS
        };
        self.set_contributions.retain(|_, c| !expired(c));
        self.add_contributions.retain(|_, list| {
            list.retain(|c| !expired(c));
            !list.is_empty()
        });
        let mut resolved = BTreeMap::new();
        for def in &self.params {
            let live_value = if face_found {
                live.get(&def.id).copied().unwrap_or(def.default)
            } else {
                def.default
            }
            .clamp(def.min, def.max);
            let effective = if let Some(set) = self.set_contributions.get(&def.id) {
                live_value * (1.0 - set.weight) + set.value * set.weight
            } else if let Some(adds) = self.add_contributions.get(&def.id) {
                let total: f32 = adds.iter().map(|c| c.value).sum();
                let weight = adds.iter().map(|c| c.weight).fold(0.0_f32, f32::max);
                let total = total.clamp(def.min, def.max);
                live_value * (1.0 - weight) + total * weight
            } else {
                live_value
            };
            resolved.insert(def.id.clone(), effective);
        }
        resolved
    }
}

fn require_auth(session: &Session) -> Result<(), (&'static str, String)> {
    if session.is_authenticated() {
        Ok(())
    } else {
        Err((
            "not_authenticated",
            "session is not authenticated".to_string(),
        ))
    }
}

fn require_cap(session: &Session, cap: &str) -> Result<(), (&'static str, String)> {
    require_auth(session)?;
    if session.capabilities.contains(cap) {
        Ok(())
    } else {
        Err((
            "permission_denied",
            format!("missing capability: {cap}"),
        ))
    }
}

fn required_str<'a>(data: &'a Value, field: &str) -> Result<&'a str, (&'static str, String)> {
    data.get(field).and_then(Value::as_str).ok_or((
        "malformed_request",
        format!("{field} is missing or not a string"),
    ))
}

fn required_num(data: &Value, field: &str) -> Result<f32, (&'static str, String)> {
    data.get(field)
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite())
        .map(|number| number as f32)
        .ok_or((
            "malformed_request",
            format!("{field} is missing or not a finite number"),
        ))
}

fn response_frame(request_id: &Value, message_type: &str, data: Value) -> String {
    json!({
        "apiName": "EstateParamInject",
        "apiVersion": "1.0",
        "requestID": request_id,
        "messageType": format!("{message_type}Response"),
        "data": data,
    })
    .to_string()
}

fn error_frame(request_id: &Value, error_id: &str, message: &str) -> String {
    json!({
        "apiName": "EstateParamInject",
        "apiVersion": "1.0",
        "requestID": request_id,
        "messageType": "APIError",
        "data": { "errorID": error_id, "message": message },
    })
    .to_string()
}
