//! Field-strict validation of `prop-record/1` and
//! `prop-template/1` documents (G-P0 DESIGN section 4).
//!
//! Validation is fail-closed: the first refusal ends the run.
//! Every numeric figure in a document is a *classed figure* —
//! an object carrying its value (or, in a template, a
//! `relative` expression) plus its epistemic class and that
//! class's evidence payload. A figure with no class is
//! `PRP-CLASS`; a class whose evidence payload is missing or
//! mistyped is `PRP-SOURCE`. Unknown fields are `PRP-FIELD`,
//! named. Weapon-class law (DESIGN section 5) is enforced
//! here: sway-only channels (`PRP-WEAPON-CHANNEL`), no damage
//! fields (`PRP-CLASS-FIELD`), at least one grip
//! (`PRP-WEAPON-GRIP`), a stated mass band.

use serde_json::{Map, Value};

use crate::refusal::{R, Refusal};

/// Format id of a single named prop record.
pub const RECORD_FORMAT: &str = "prop-record/1";
/// Format id of a parameterised prop template.
pub const TEMPLATE_FORMAT: &str = "prop-template/1";

const PROP_CLASSES: [&str; 4] = ["weapon", "device", "fixture", "hand-prop"];
const EPISTEMIC_CLASSES: [&str; 5] = [
    "MEASURED",
    "DERIVED",
    "AUTHORED",
    "DEFAULTED",
    "NO-EVIDENCE",
];
const CHANNEL_KINDS: [&str; 4] = ["sway", "driven", "constraint", "deform"];
const GRIP_ROLES: [&str; 3] = ["primary", "secondary", "mount"];
const GRIP_HANDS: [&str; 4] = ["left", "right", "either", "both"];
const FIXTURE_ANCHOR_ROLES: [&str; 4] = [
    "restraint-point",
    "suspension-point",
    "mount-point",
    "support-surface",
];
const MASS_CLASSES: [&str; 3] = ["light", "standard", "heavy"];
const BLOCH_LABELS: [&str; 3] = ["sfw", "nsfw", "nsfw-pure"];
const DAMAGE_KEYS: [&str; 3] = ["damage", "dps", "damage_per_hit"];

const STATIONS_MAX: usize = 64;
const GRIPS_MAX: usize = 8;
const CHANNELS_MAX: usize = 16;
const REFS_MAX: usize = 32;

/// Validates a document of either prop format, dispatching on
/// its `format` field.
pub fn validate_document(doc: &Value) -> R<()> {
    let map = as_obj(doc, "document")?;
    match req_str(map, "format", "document")? {
        RECORD_FORMAT => validate_record(doc),
        TEMPLATE_FORMAT => validate_template(doc),
        other => Err(Refusal::new(
            "PRP-FORMAT",
            format!("unknown format `{other}`; expected {RECORD_FORMAT} or {TEMPLATE_FORMAT}"),
        )),
    }
}

/// Validates a `prop-record/1` document.
pub fn validate_record(doc: &Value) -> R<()> {
    validate_prop(doc, false)
}

/// Validates a `prop-template/1` document. Template geometry
/// and grip figures may be `relative` expressions; channel
/// figures may not (DESIGN section 4.2).
pub fn validate_template(doc: &Value) -> R<()> {
    validate_prop(doc, true)
}

fn validate_prop(doc: &Value, template: bool) -> R<()> {
    let ctx = if template { "template" } else { "record" };
    let map = as_obj(doc, ctx)?;
    let format = req_str(map, "format", ctx)?;
    let expected = if template {
        TEMPLATE_FORMAT
    } else {
        RECORD_FORMAT
    };
    if format != expected {
        return Err(Refusal::new(
            "PRP-FORMAT",
            format!("{ctx}: format must be {expected}, got `{format}`"),
        ));
    }
    let class = req_str(map, "class", ctx)?;
    if !PROP_CLASSES.contains(&class) {
        return Err(Refusal::new(
            "PRP-TYPE",
            format!("{ctx}: unknown class `{class}`"),
        ));
    }
    // The damage scan runs before field-strictness: a weapon
    // record carrying a damage field is refused by its own
    // code (PRP-CLASS-FIELD), not as a generic unknown field.
    if class == "weapon" {
        scan_damage(doc, ctx)?;
    }
    let mut allowed: Vec<&str> = vec![
        "format",
        "version",
        "id",
        "class",
        "identity",
        "geometry",
        "grips",
        "fixture_anchors",
        "physics",
        "channels",
        "style_binding",
        "impact_profile",
        "provenance",
    ];
    if template {
        allowed.push("derived_params");
    }
    field_strict(map, &allowed, ctx)?;
    let version = req(map, "version", ctx)?;
    match version.as_i64() {
        Some(v) if v >= 1 => {}
        _ => {
            return Err(Refusal::new(
                "PRP-TYPE",
                format!("{ctx}: version must be an integer >= 1"),
            ));
        }
    }
    let id = req_str(map, "id", ctx)?;
    if !id.contains(':') {
        return Err(Refusal::new(
            "PRP-TYPE",
            format!("{ctx}: id `{id}` is not namespaced (`<namespace>:<slug>`)"),
        ));
    }
    if template {
        check_derived_params(map)?;
    }
    check_identity(map, ctx)?;
    check_geometry(map, ctx, class, template)?;
    check_grips(map, ctx, class, template)?;
    check_fixture_anchors(map, ctx, class)?;
    check_physics(map, ctx, class)?;
    check_channels(map, ctx, class)?;
    check_style_binding(map, ctx)?;
    check_impact_profile(map, ctx, class)?;
    check_provenance(map, ctx)?;
    Ok(())
}

fn scan_damage(value: &Value, ctx: &str) -> R<()> {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                if DAMAGE_KEYS.contains(&key.as_str()) {
                    return Err(Refusal::new(
                        "PRP-CLASS-FIELD",
                        format!(
                            "{ctx}: weapon record carries a `{key}` field; weapon \
                             records carry no combat statistics (DESIGN section 5)"
                        ),
                    ));
                }
                scan_damage(item, ctx)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                scan_damage(item, ctx)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn check_derived_params(map: &Map<String, Value>) -> R<()> {
    let Some(raw) = map.get("derived_params") else {
        return Ok(());
    };
    let params = as_obj(raw, "template.derived_params")?;
    if params.len() > 16 {
        return Err(Refusal::new(
            "PRP-TEMPLATE",
            "template.derived_params: more than 16 derived parameters",
        ));
    }
    for (name, expr) in params {
        let expr = as_obj(expr, "template.derived_params")?;
        field_strict(expr, &["param", "factor"], "template.derived_params")?;
        req_str(expr, "param", "template.derived_params")?;
        let factor = req(expr, "factor", "template.derived_params")?;
        if !factor.is_number() {
            return Err(Refusal::new(
                "PRP-TYPE",
                format!("template.derived_params.{name}: factor must be a number"),
            ));
        }
    }
    Ok(())
}

fn check_identity(map: &Map<String, Value>, ctx: &str) -> R<()> {
    let identity = as_obj(req(map, "identity", ctx)?, "identity")?;
    field_strict(
        identity,
        &["name", "description", "wielder", "bloch"],
        "identity",
    )?;
    req_str(identity, "name", "identity")?;
    req_str(identity, "description", "identity")?;
    match req(identity, "wielder", "identity")? {
        Value::Null => {}
        Value::String(_) => {}
        _ => {
            return Err(Refusal::new(
                "PRP-TYPE",
                "identity.wielder must be a character spec hash string or null",
            ));
        }
    }
    let bloch = as_obj(req(identity, "bloch", "identity")?, "identity.bloch")?;
    field_strict(bloch, &["origin_lane", "content_label"], "identity.bloch")?;
    req_str(bloch, "origin_lane", "identity.bloch")?;
    let label = req_str(bloch, "content_label", "identity.bloch")?;
    if !BLOCH_LABELS.contains(&label) {
        return Err(Refusal::new(
            "PRP-TYPE",
            format!("identity.bloch: unknown content_label `{label}`"),
        ));
    }
    Ok(())
}

fn check_geometry(map: &Map<String, Value>, ctx: &str, class: &str, template: bool) -> R<()> {
    let geometry = as_obj(req(map, "geometry", ctx)?, "geometry")?;
    field_strict(
        geometry,
        &[
            "stations",
            "overall",
            "balance",
            "silhouette_tolerance",
            "built_glb",
        ],
        "geometry",
    )?;
    let stations = as_arr(req(geometry, "stations", "geometry")?, "geometry.stations")?;
    if stations.is_empty() || stations.len() > STATIONS_MAX {
        return Err(Refusal::new(
            "PRP-GEOMETRY",
            format!(
                "geometry.stations: {} stations, outside 1..={STATIONS_MAX}",
                stations.len()
            ),
        ));
    }
    if class == "weapon" && stations.len() < 2 {
        return Err(Refusal::new(
            "PRP-GEOMETRY",
            "geometry.stations: a weapon names at least two stations (butt to tip)",
        ));
    }
    let mut last_at: Option<f64> = None;
    for (i, station) in stations.iter().enumerate() {
        let sctx = format!("geometry.stations[{i}]");
        let station = as_obj(station, &sctx)?;
        field_strict(
            station,
            &["name", "at_mm", "width_mm", "depth_mm", "section"],
            &sctx,
        )?;
        req_str(station, "name", &sctx)?;
        req_str(station, "section", &sctx)?;
        let at = check_figure(req(station, "at_mm", &sctx)?, &sctx, template)?;
        check_figure(req(station, "width_mm", &sctx)?, &sctx, template)?;
        check_figure(req(station, "depth_mm", &sctx)?, &sctx, template)?;
        if let Some(at) = at {
            if let Some(prev) = last_at {
                if at <= prev {
                    return Err(Refusal::new(
                        "PRP-GEOMETRY",
                        format!(
                            "geometry.stations[{i}]: at_mm {at} is not after the \
                             previous station {prev}; stations run along the axis in order"
                        ),
                    ));
                }
            }
            last_at = Some(at);
        }
    }
    let overall = as_obj(req(geometry, "overall", "geometry")?, "geometry.overall")?;
    field_strict(
        overall,
        &["length_mm", "width_mm", "height_mm"],
        "geometry.overall",
    )?;
    for key in ["length_mm", "width_mm", "height_mm"] {
        check_figure(
            req(overall, key, "geometry.overall")?,
            "geometry.overall",
            template,
        )?;
    }
    let balance = req(geometry, "balance", "geometry")?;
    check_figure(balance, "geometry.balance", template)?;
    if figure_class(balance)? != "DERIVED" {
        return Err(Refusal::new(
            "PRP-CLASS",
            "geometry.balance: balance is DERIVED from the stations, never authored \
             freehand (DESIGN section 4.3)",
        ));
    }
    let tolerance = req(geometry, "silhouette_tolerance", "geometry")?;
    if let Some(t) = check_figure(tolerance, "geometry.silhouette_tolerance", template)? {
        if !(t > 0.0 && t <= 0.5) {
            return Err(Refusal::new(
                "PRP-GEOMETRY",
                format!("geometry.silhouette_tolerance: {t} is outside (0, 0.5]"),
            ));
        }
    }
    check_built_glb(geometry)?;
    Ok(())
}

fn check_built_glb(geometry: &Map<String, Value>) -> R<()> {
    match req(geometry, "built_glb", "geometry")? {
        Value::Null => Ok(()),
        Value::Object(glb) => {
            field_strict(
                glb,
                &["path", "sha256", "build_manifest_freeze"],
                "geometry.built_glb",
            )?;
            req_str(glb, "path", "geometry.built_glb")?;
            for key in ["sha256", "build_manifest_freeze"] {
                let hash = req_str(glb, key, "geometry.built_glb")?;
                if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(Refusal::new(
                        "PRP-TYPE",
                        format!("geometry.built_glb.{key}: not a sha256 hex string"),
                    ));
                }
            }
            Ok(())
        }
        _ => Err(Refusal::new(
            "PRP-TYPE",
            "geometry.built_glb must be null until the foundry runs, then an object",
        )),
    }
}

fn check_grips(map: &Map<String, Value>, ctx: &str, class: &str, template: bool) -> R<()> {
    let grips = as_arr(req(map, "grips", ctx)?, "grips")?;
    if grips.len() > GRIPS_MAX {
        return Err(Refusal::new(
            "PRP-GEOMETRY",
            format!("grips: {} grips, over the {GRIPS_MAX} bound", grips.len()),
        ));
    }
    if class == "weapon" && grips.is_empty() {
        return Err(Refusal::new(
            "PRP-WEAPON-GRIP",
            "grips: a weapon with no grip block is a depiction, not a weapon \
             record (DESIGN section 5)",
        ));
    }
    let mut primaries = 0usize;
    for (i, grip) in grips.iter().enumerate() {
        let gctx = format!("grips[{i}]");
        let grip = as_obj(grip, &gctx)?;
        field_strict(
            grip,
            &["role", "hand", "origin_mm", "axis", "wrap", "span_mm"],
            &gctx,
        )?;
        let role = req_str(grip, "role", &gctx)?;
        if !GRIP_ROLES.contains(&role) {
            return Err(Refusal::new(
                "PRP-TYPE",
                format!("{gctx}: unknown grip role `{role}`"),
            ));
        }
        if role == "primary" {
            primaries += 1;
        }
        let hand = req_str(grip, "hand", &gctx)?;
        if !GRIP_HANDS.contains(&hand) {
            return Err(Refusal::new(
                "PRP-TYPE",
                format!("{gctx}: unknown grip hand `{hand}`"),
            ));
        }
        check_vec3_figures(req(grip, "origin_mm", &gctx)?, &gctx, template)?;
        check_axis(req(grip, "axis", &gctx)?, &gctx)?;
        req_str(grip, "wrap", &gctx)?;
        match grip.get("span_mm") {
            None | Some(Value::Null) => {}
            Some(span) => {
                check_figure(span, &gctx, template)?;
            }
        }
    }
    if primaries > 1 {
        return Err(Refusal::new(
            "PRP-GEOMETRY",
            "grips: more than one primary grip",
        ));
    }
    Ok(())
}

fn check_axis(raw: &Value, ctx: &str) -> R<()> {
    let axis = as_arr(raw, ctx)?;
    if axis.len() != 3 {
        return Err(Refusal::new(
            "PRP-GEOMETRY",
            format!("{ctx}: grip axis must have exactly 3 components"),
        ));
    }
    let mut norm_sq = 0.0f64;
    for component in axis {
        let v = component.as_f64().ok_or_else(|| {
            Refusal::new(
                "PRP-TYPE",
                format!("{ctx}: grip axis components are numbers"),
            )
        })?;
        norm_sq += v * v;
    }
    if (norm_sq.sqrt() - 1.0).abs() > 1e-6 {
        return Err(Refusal::new(
            "PRP-GEOMETRY",
            format!(
                "{ctx}: grip axis is not a unit vector (norm {})",
                norm_sq.sqrt()
            ),
        ));
    }
    Ok(())
}

fn check_fixture_anchors(map: &Map<String, Value>, ctx: &str, class: &str) -> R<()> {
    let raw = map.get("fixture_anchors");
    if class == "fixture" {
        match raw {
            None | Some(Value::Null) => {
                return Err(Refusal::new(
                    "PRP-FIXTURE-ANCHOR",
                    "fixture_anchors: a fixture declares at least one fixture \
                     anchor (DESIGN section 4.5)",
                ));
            }
            _ => {}
        }
    }
    let Some(raw) = raw else { return Ok(()) };
    if raw.is_null() {
        return Ok(());
    }
    let anchors = as_arr(raw, "fixture_anchors")?;
    if anchors.is_empty() && class == "fixture" {
        return Err(Refusal::new(
            "PRP-FIXTURE-ANCHOR",
            "fixture_anchors: a fixture declares at least one fixture anchor",
        ));
    }
    let mut names: Vec<&str> = Vec::new();
    for (i, anchor) in anchors.iter().enumerate() {
        let actx = format!("fixture_anchors[{i}]");
        let anchor = as_obj(anchor, &actx)?;
        field_strict(anchor, &["name", "role", "at_mm", "load_class"], &actx)?;
        let name = req_str(anchor, "name", &actx)?;
        if names.contains(&name) {
            return Err(Refusal::new(
                "PRP-FIXTURE-ANCHOR",
                format!("fixture_anchors: duplicate anchor name `{name}`"),
            ));
        }
        names.push(name);
        let role = req_str(anchor, "role", &actx)?;
        if !FIXTURE_ANCHOR_ROLES.contains(&role) {
            return Err(Refusal::new(
                "PRP-TYPE",
                format!("{actx}: unknown fixture anchor role `{role}`"),
            ));
        }
        check_vec3_figures(req(anchor, "at_mm", &actx)?, &actx, false)?;
        match anchor.get("load_class") {
            None | Some(Value::Null) | Some(Value::String(_)) => {}
            _ => {
                return Err(Refusal::new(
                    "PRP-TYPE",
                    format!("{actx}: load_class must be a string or null"),
                ));
            }
        }
    }
    let _ = ctx;
    Ok(())
}

fn check_physics(map: &Map<String, Value>, ctx: &str, class: &str) -> R<()> {
    let physics = as_obj(req(map, "physics", ctx)?, "physics")?;
    field_strict(physics, &["mass", "sway_preset"], "physics")?;
    match req(physics, "mass", "physics")? {
        Value::Null => {
            if class == "weapon" {
                return Err(Refusal::new(
                    "PRP-CLASS-FIELD",
                    "physics.mass: a weapon record states its mass class and kg \
                     band (DESIGN section 5)",
                ));
            }
        }
        Value::Object(mass) => {
            field_strict(mass, &["class", "kg_band"], "physics.mass")?;
            let mass_class = req_str(mass, "class", "physics.mass")?;
            if !MASS_CLASSES.contains(&mass_class) {
                return Err(Refusal::new(
                    "PRP-TYPE",
                    format!("physics.mass: unknown mass class `{mass_class}`"),
                ));
            }
            let band = as_arr(
                req(mass, "kg_band", "physics.mass")?,
                "physics.mass.kg_band",
            )?;
            if band.len() != 2 {
                return Err(Refusal::new(
                    "PRP-TYPE",
                    "physics.mass.kg_band: exactly [lo, hi]",
                ));
            }
            let lo = check_figure(&band[0], "physics.mass.kg_band", false)?;
            let hi = check_figure(&band[1], "physics.mass.kg_band", false)?;
            if let (Some(lo), Some(hi)) = (lo, hi) {
                if lo > hi {
                    return Err(Refusal::new(
                        "PRP-GEOMETRY",
                        format!("physics.mass.kg_band: lo {lo} exceeds hi {hi}"),
                    ));
                }
            }
        }
        _ => {
            return Err(Refusal::new(
                "PRP-TYPE",
                "physics.mass must be an object or null",
            ));
        }
    }
    match req(physics, "sway_preset", "physics")? {
        Value::Null => Ok(()),
        Value::Object(preset) => {
            field_strict(preset, &["format", "name"], "physics.sway_preset")?;
            let format = req_str(preset, "format", "physics.sway_preset")?;
            if format != "torogao-template/1" {
                return Err(Refusal::new(
                    "PRP-TYPE",
                    "physics.sway_preset: format must be torogao-template/1",
                ));
            }
            req_str(preset, "name", "physics.sway_preset")?;
            Ok(())
        }
        _ => Err(Refusal::new(
            "PRP-TYPE",
            "physics.sway_preset must be an object or null",
        )),
    }
}

fn check_channels(map: &Map<String, Value>, ctx: &str, class: &str) -> R<()> {
    let channels = as_arr(req(map, "channels", ctx)?, "channels")?;
    if channels.len() > CHANNELS_MAX {
        return Err(Refusal::new(
            "PRP-CHANNEL",
            format!(
                "channels: {} channels, over the {CHANNELS_MAX} bound",
                channels.len()
            ),
        ));
    }
    let mut ids: Vec<&str> = Vec::new();
    for (i, channel) in channels.iter().enumerate() {
        let cctx = format!("channels[{i}]");
        let channel = as_obj(channel, &cctx)?;
        let id = req_str(channel, "id", &cctx)?;
        if ids.contains(&id) {
            return Err(Refusal::new(
                "PRP-CHANNEL",
                format!("channels: duplicate channel id `{id}`"),
            ));
        }
        ids.push(id);
        let kind = req_str(channel, "kind", &cctx)?;
        if !CHANNEL_KINDS.contains(&kind) {
            return Err(Refusal::new(
                "PRP-CHANNEL",
                format!("{cctx}: unknown channel kind `{kind}`"),
            ));
        }
        if class == "weapon" && kind != "sway" {
            return Err(Refusal::new(
                "PRP-WEAPON-CHANNEL",
                format!(
                    "{cctx}: a weapon record may carry sway channels only; \
                     `{kind}` channel `{id}` refused (DESIGN sections 4.6, 5)"
                ),
            ));
        }
        match kind {
            "sway" => {
                field_strict(
                    channel,
                    &[
                        "id",
                        "kind",
                        "grip_role",
                        "period_frames",
                        "amplitude_rad",
                        "damping",
                        "phase_rad",
                    ],
                    &cctx,
                )?;
                req_str(channel, "grip_role", &cctx)?;
                let period = check_figure(req(channel, "period_frames", &cctx)?, &cctx, false)?;
                if let Some(p) = period {
                    if p < 1.0 || p.fract() != 0.0 {
                        return Err(Refusal::new(
                            "PRP-CHANNEL",
                            format!("{cctx}: sway period_frames {p} is not a positive integer"),
                        ));
                    }
                }
                check_figure(req(channel, "amplitude_rad", &cctx)?, &cctx, false)?;
                let damping = check_figure(req(channel, "damping", &cctx)?, &cctx, false)?;
                if let Some(d) = damping {
                    if !(0.0..=1.0).contains(&d) {
                        return Err(Refusal::new(
                            "PRP-CHANNEL",
                            format!("{cctx}: sway damping {d} is outside [0, 1]"),
                        ));
                    }
                }
                if let Some(phase) = channel.get("phase_rad") {
                    check_figure(phase, &cctx, false)?;
                }
            }
            "driven" => {
                field_strict(channel, &["id", "kind", "note"], &cctx)?;
                req_str(channel, "note", &cctx)?;
            }
            "constraint" => {
                field_strict(
                    channel,
                    &["id", "kind", "limb_anchor", "fixture_anchor"],
                    &cctx,
                )?;
                req_str(channel, "limb_anchor", &cctx)?;
                let fixture_anchor = req_str(channel, "fixture_anchor", &cctx)?;
                // Declaration-level cross-check: when the
                // record itself declares fixture anchors, a
                // constraint naming an undeclared one is a
                // defect now, not at evaluation time (G-P2).
                if let Some(anchors) = map.get("fixture_anchors").and_then(Value::as_array) {
                    let declared = anchors
                        .iter()
                        .any(|a| a.get("name").and_then(Value::as_str) == Some(fixture_anchor));
                    if !declared {
                        return Err(Refusal::new(
                            "PRP-CHANNEL",
                            format!(
                                "{cctx}: constraint channel names fixture anchor \
                                 `{fixture_anchor}`, which the record does not declare"
                            ),
                        ));
                    }
                }
            }
            "deform" => {
                field_strict(channel, &["id", "kind", "geometry_ref", "follows"], &cctx)?;
                req_str(channel, "geometry_ref", &cctx)?;
                let follows = as_arr(req(channel, "follows", &cctx)?, &cctx)?;
                if follows.is_empty() {
                    return Err(Refusal::new(
                        "PRP-CHANNEL",
                        format!("{cctx}: a deform channel follows at least one body anchor"),
                    ));
                }
            }
            _ => unreachable!("channel kind checked above"),
        }
    }
    Ok(())
}

fn check_style_binding(map: &Map<String, Value>, ctx: &str) -> R<()> {
    match map.get("style_binding") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(binding)) => {
            field_strict(binding, &["format", "id"], "style_binding")?;
            let format = req_str(binding, "format", "style_binding")?;
            if format != "lumen-style-table/1" {
                return Err(Refusal::new(
                    "PRP-TYPE",
                    "style_binding: format must be lumen-style-table/1 (no second \
                     style system, DESIGN section 4.1)",
                ));
            }
            req_str(binding, "id", "style_binding")?;
            Ok(())
        }
        _ => Err(Refusal::new(
            "PRP-TYPE",
            format!("{ctx}: style_binding must be an object or null"),
        )),
    }
}

fn check_impact_profile(map: &Map<String, Value>, ctx: &str, class: &str) -> R<()> {
    match map.get("impact_profile") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(profile)) => {
            if class != "weapon" {
                return Err(Refusal::new(
                    "PRP-CLASS-FIELD",
                    "impact_profile: only a weapon record carries an impact \
                     profile reference (DESIGN section 5)",
                ));
            }
            field_strict(profile, &["format", "id"], "impact_profile")?;
            let format = req_str(profile, "format", "impact_profile")?;
            if format != "combat-impact-profile/1" {
                return Err(Refusal::new(
                    "PRP-TYPE",
                    "impact_profile: format must be combat-impact-profile/1",
                ));
            }
            req_str(profile, "id", "impact_profile")?;
            Ok(())
        }
        _ => Err(Refusal::new(
            "PRP-TYPE",
            format!("{ctx}: impact_profile must be an object or null"),
        )),
    }
}

fn check_provenance(map: &Map<String, Value>, ctx: &str) -> R<()> {
    let provenance = as_obj(req(map, "provenance", ctx)?, "provenance")?;
    field_strict(
        provenance,
        &["governing_references", "admission_evidence", "written_by"],
        "provenance",
    )?;
    let refs = as_arr(
        req(provenance, "governing_references", "provenance")?,
        "provenance.governing_references",
    )?;
    if refs.len() > REFS_MAX {
        return Err(Refusal::new(
            "PRP-PROVENANCE",
            format!(
                "provenance.governing_references: {} references, over the {REFS_MAX} bound",
                refs.len()
            ),
        ));
    }
    for (i, reference) in refs.iter().enumerate() {
        let rctx = format!("provenance.governing_references[{i}]");
        let reference = as_obj(reference, &rctx)?;
        field_strict(
            reference,
            &["what", "path", "sha256", "id", "freeze"],
            &rctx,
        )?;
        req_str(reference, "what", &rctx)?;
    }
    req_str(provenance, "admission_evidence", "provenance")?;
    req_str(provenance, "written_by", "provenance")?;
    Ok(())
}

/// Checks one classed figure. Returns its value when it has
/// one (`None` for a NO-EVIDENCE figure). When `allow_relative`
/// is set (template geometry and grips), a figure may carry a
/// `relative` expression instead of a literal value.
pub fn check_figure(raw: &Value, ctx: &str, allow_relative: bool) -> R<Option<f64>> {
    let figure = as_obj(raw, ctx)?;
    field_strict(
        figure,
        &[
            "value",
            "relative",
            "class",
            "instrument",
            "relation",
            "inputs",
            "basis",
            "defaults_row",
            "tolerance_mm",
        ],
        ctx,
    )?;
    let class = figure_class(raw)?;
    // The class's evidence payload is required and typed.
    match class {
        "MEASURED" => {
            req_str(figure, "instrument", ctx).map_err(|_| source_err(ctx, class))?;
        }
        "DERIVED" => {
            req_str(figure, "relation", ctx).map_err(|_| source_err(ctx, class))?;
            let inputs = figure.get("inputs").and_then(Value::as_array);
            match inputs {
                Some(list) if !list.is_empty() && list.iter().all(Value::is_string) => {}
                _ => return Err(source_err(ctx, class)),
            }
        }
        "AUTHORED" => {
            req_str(figure, "basis", ctx).map_err(|_| source_err(ctx, class))?;
        }
        "DEFAULTED" => {
            req_str(figure, "defaults_row", ctx).map_err(|_| source_err(ctx, class))?;
        }
        _ => {}
    }
    if let Some(tolerance) = figure.get("tolerance_mm") {
        if !tolerance.is_number() {
            return Err(Refusal::new(
                "PRP-TYPE",
                format!("{ctx}: tolerance_mm must be a number"),
            ));
        }
    }
    let relative = figure.get("relative");
    let value = figure.get("value");
    if class == "NO-EVIDENCE" {
        if relative.is_some() || matches!(value, Some(v) if !v.is_null()) {
            return Err(Refusal::new(
                "PRP-CLASS",
                format!(
                    "{ctx}: a NO-EVIDENCE figure carries no value; the absence \
                         itself is the record"
                ),
            ));
        }
        return Ok(None);
    }
    if let Some(relative) = relative {
        if !allow_relative {
            return Err(Refusal::new(
                "PRP-TEMPLATE",
                format!(
                    "{ctx}: a relative figure is only allowed in template \
                         geometry and grips"
                ),
            ));
        }
        let relative = as_obj(relative, ctx)?;
        field_strict(relative, &["param", "factor"], ctx)?;
        req_str(relative, "param", ctx)?;
        if !req(relative, "factor", ctx)?.is_number() {
            return Err(Refusal::new(
                "PRP-TYPE",
                format!("{ctx}: relative factor must be a number"),
            ));
        }
        return Ok(None);
    }
    match value {
        Some(Value::Number(n)) => {
            let v = n.as_f64().ok_or_else(|| {
                Refusal::new(
                    "PRP-TYPE",
                    format!("{ctx}: figure value is not a finite number"),
                )
            })?;
            if !v.is_finite() {
                return Err(Refusal::new(
                    "PRP-TYPE",
                    format!("{ctx}: figure value is not finite"),
                ));
            }
            Ok(Some(v))
        }
        _ => Err(Refusal::new(
            "PRP-CLASS",
            format!("{ctx}: figure of class {class} carries no value"),
        )),
    }
}

fn source_err(ctx: &str, class: &str) -> Refusal {
    Refusal::new(
        "PRP-SOURCE",
        format!(
            "{ctx}: figure of class {class} is missing its evidence payload; \
             an unsourced figure is a spec defect (DESIGN section 4)"
        ),
    )
}

/// The epistemic class of a classed figure, or a `PRP-CLASS`
/// refusal when the class is absent or unknown.
pub fn figure_class(raw: &Value) -> R<&str> {
    let figure = as_obj(raw, "figure")?;
    match figure.get("class").and_then(Value::as_str) {
        Some(class) if EPISTEMIC_CLASSES.contains(&class) => Ok(class),
        Some(other) => Err(Refusal::new(
            "PRP-CLASS",
            format!("figure: unknown epistemic class `{other}`"),
        )),
        None => Err(Refusal::new(
            "PRP-CLASS",
            "figure: no epistemic class; every value carries its class \
             (DESIGN section 4)",
        )),
    }
}

/// The literal value of a classed figure, when it has one.
pub fn figure_value(raw: &Value) -> Option<f64> {
    raw.get("value").and_then(Value::as_f64)
}

fn check_vec3_figures(raw: &Value, ctx: &str, allow_relative: bool) -> R<()> {
    let items = as_arr(raw, ctx)?;
    if items.len() != 3 {
        return Err(Refusal::new(
            "PRP-GEOMETRY",
            format!("{ctx}: expected a [x, y, z] triple of classed figures"),
        ));
    }
    for item in items {
        check_figure(item, ctx, allow_relative)?;
    }
    Ok(())
}

/// Reads an object or refuses `PRP-TYPE`.
pub fn as_obj<'a>(value: &'a Value, ctx: &str) -> R<&'a Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| Refusal::new("PRP-TYPE", format!("{ctx}: expected an object")))
}

/// Reads an array or refuses `PRP-TYPE`.
pub fn as_arr<'a>(value: &'a Value, ctx: &str) -> R<&'a Vec<Value>> {
    value
        .as_array()
        .ok_or_else(|| Refusal::new("PRP-TYPE", format!("{ctx}: expected an array")))
}

/// A required field, or a `PRP-FIELD` refusal naming it.
pub fn req<'a>(map: &'a Map<String, Value>, key: &str, ctx: &str) -> R<&'a Value> {
    map.get(key)
        .ok_or_else(|| Refusal::new("PRP-FIELD", format!("{ctx}: missing field `{key}`")))
}

/// A required string field.
pub fn req_str<'a>(map: &'a Map<String, Value>, key: &str, ctx: &str) -> R<&'a str> {
    match req(map, key, ctx)? {
        Value::String(s) => Ok(s),
        _ => Err(Refusal::new(
            "PRP-TYPE",
            format!("{ctx}: field `{key}` must be a string"),
        )),
    }
}

/// Field-strictness: any key outside `allowed` refuses
/// `PRP-FIELD`, naming the first unknown key in sorted order
/// (deterministic refusal text).
pub fn field_strict(map: &Map<String, Value>, allowed: &[&str], ctx: &str) -> R<()> {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    for key in keys {
        if !allowed.contains(&key.as_str()) {
            return Err(Refusal::new(
                "PRP-FIELD",
                format!("{ctx}: unknown field `{key}`"),
            ));
        }
    }
    Ok(())
}
