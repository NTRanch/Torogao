//! Register election for `torogao-production-spec/1`
//! (DESIGN §2, ratified by the Owner 2026-12-25).
//!
//! The election is part of the frozen spec: `register`
//! is a REQUIRED field, part of the spec hash, with no
//! default and no silent fallback (§2.1 rule 1). Scenes
//! inherit the production's register; a per-scene
//! override names scene + register and is recorded in
//! the compilation record (§2.1 rule 2). Layers do not
//! mix registers silently: a cross-register frame is a
//! declared composite with its layer list, gated as a
//! composite (§2.1 rule 3). Contamination is refused by
//! name — every refusal names the register, the key, and
//! the law it violates (§2.2 rule 7). Per-register
//! material sets are separate governed artefacts, never
//! a toggle (§2.3).

use serde::{Deserialize, Serialize};

use crate::{canonical_json, sha256_hex};

pub const SPEC_FORMAT: &str = "torogao-production-spec/1";

/// The three registers of the ratified law.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Register {
    Cel,
    StylisedReal,
    Photoreal,
}

impl Register {
    pub fn name(self) -> &'static str {
        match self {
            Register::Cel => "cel",
            Register::StylisedReal => "stylised-real",
            Register::Photoreal => "photoreal",
        }
    }
}

/// Hair shading declaration. Palette-only hair is a cel /
/// stylised-real device; a photoreal spec must name a
/// physical model (§2.2 rule 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case")]
pub enum HairMode {
    PaletteOnly,
    NamedPhysical { model: String },
}

/// The feature switches the register laws police.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Features {
    pub sss_enabled: bool,
    pub band_quantisation: bool,
    pub ramp_set: Option<String>,
    pub hair: HairMode,
}

/// A per-register material set, tagged with the register
/// it was authored for (§2.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaterialSet {
    pub name: String,
    pub register: Register,
}

/// One scene of the production; `register_override` is
/// the §2.1 rule 2 entry, recorded at compilation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneEntry {
    pub name: String,
    pub register_override: Option<Register>,
}

/// One composited layer of a frame, with the register
/// it renders under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerEntry {
    pub name: String,
    pub register: Register,
}

/// A declared cross-register composite (§2.1 rule 3):
/// the frame's full layer list, gated as a composite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompositeDecl {
    pub layers: Vec<String>,
}

/// A `torogao-production-spec/1` document. `register`
/// is `Option` only so that its absence can be refused
/// by name (`MissingRegister`); a valid spec always
/// carries the election.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProductionSpec {
    pub format: String,
    pub title: String,
    pub register: Option<Register>,
    pub features: Features,
    #[serde(default)]
    pub materials: Vec<MaterialSet>,
    #[serde(default)]
    pub scenes: Vec<SceneEntry>,
    #[serde(default)]
    pub layers: Vec<LayerEntry>,
    #[serde(default)]
    pub composite: Option<CompositeDecl>,
}

/// A refusal by name: the rule kind, the register and
/// key it fired on, and the law it enforces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub kind: &'static str,
    pub register: Option<Register>,
    pub key: &'static str,
    pub law: String,
}

impl Refusal {
    fn new(kind: &'static str, register: Option<Register>, key: &'static str, law: String) -> Self {
        Refusal {
            kind,
            register,
            key,
            law,
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.register {
            Some(register) => write!(
                f,
                "REFUSED {}: register {}, key \"{}\": {}",
                self.kind,
                register.name(),
                self.key,
                self.law
            ),
            None => write!(
                f,
                "REFUSED {}: key \"{}\": {}",
                self.kind, self.key, self.law
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// What a successful compilation records: the election,
/// the spec hash it was taken over, every per-scene
/// override (§2.1 rule 2 — reported, never silent), and
/// the declared composite's layer list when present.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CompilationRecord {
    pub format: String,
    pub title: String,
    pub register: Register,
    pub spec_hash: String,
    pub scene_overrides: Vec<(String, Register)>,
    pub composite_layers: Option<Vec<String>>,
}

impl ProductionSpec {
    pub fn parse(text: &str) -> Result<ProductionSpec, Refusal> {
        let spec: ProductionSpec = serde_json::from_str(text).map_err(|e| {
            Refusal::new(
                "MalformedSpec",
                None,
                "format",
                format!("not a {SPEC_FORMAT} document: {e}"),
            )
        })?;
        if spec.format != SPEC_FORMAT {
            return Err(Refusal::new(
                "MalformedSpec",
                None,
                "format",
                format!("format is \"{}\", expected \"{SPEC_FORMAT}\"", spec.format),
            ));
        }
        Ok(spec)
    }

    /// The elected register, or the `MissingRegister`
    /// refusal: no default, no silent fallback.
    pub fn register(&self) -> Result<Register, Refusal> {
        self.register.ok_or_else(|| {
            Refusal::new(
                "MissingRegister",
                None,
                "register",
                "register election is required, part of the spec hash, with no default \
                 and no silent fallback (register law §2.1 rule 1)"
                    .to_string(),
            )
        })
    }

    pub fn canonical_bytes(&self) -> Vec<u8> {
        let value = serde_json::to_value(self).unwrap_or(serde_json::Value::Null);
        canonical_json(&value)
    }

    pub fn spec_hash(&self) -> String {
        sha256_hex(&self.canonical_bytes())
    }

    /// Validate the spec against the register law. On
    /// success the compilation record carries the
    /// election, the hash, and every override.
    pub fn validate(&self) -> Result<CompilationRecord, Refusal> {
        let register = self.register()?;
        let features = &self.features;

        // (a) The cel law forbids SSS (§2.2 rule 4).
        if register == Register::Cel && features.sss_enabled {
            return Err(Refusal::new(
                "CelSssRefused",
                Some(register),
                "features.sss_enabled",
                "the cel law forbids SSS (SSS = 0; SSS bleed is a melt under cel law \
                 §2.2 rule 4)"
                    .to_string(),
            ));
        }
        // (b) Band quantisation is a cel device; the
        // photoreal law is physical (§2.2 rule 5).
        if register == Register::Photoreal && features.band_quantisation {
            return Err(Refusal::new(
                "PhotorealBandQuantisationRefused",
                Some(register),
                "features.band_quantisation",
                "the photoreal law is physical and energy-conserving; band \
                 quantisation is a cel device (register law §2.2 rule 5)"
                    .to_string(),
            ));
        }
        // (c) The stylised-real law requires a NAMED
        // ramp set (§2.2 rules 6-7).
        if register == Register::StylisedReal {
            let named = features
                .ramp_set
                .as_ref()
                .is_some_and(|r| !r.trim().is_empty());
            if !named {
                return Err(Refusal::new(
                    "StylisedRealUnnamedRampSetRefused",
                    Some(register),
                    "features.ramp_set",
                    "the stylised-real law requires a NAMED ramp set; an unnamed or \
                     empty ramp set is refused (register law §2.2 rule 7)"
                        .to_string(),
                ));
            }
        }
        // (d) Photoreal hair shades under a named
        // physical model (§2.2 rule 5).
        if register == Register::Photoreal && features.hair == HairMode::PaletteOnly {
            return Err(Refusal::new(
                "PhotorealPaletteHairRefused",
                Some(register),
                "features.hair",
                "palette-only hair is a cel / stylised-real device; photoreal hair \
                 shades under a named physical model (register law §2.2 rule 5)"
                    .to_string(),
            ));
        }
        // (e) Per-register material sets are separate
        // governed artefacts, never a toggle (§2.3).
        for set in &self.materials {
            if set.register != register {
                return Err(Refusal::new(
                    "MaterialRegisterMismatchRefused",
                    Some(register),
                    "materials",
                    format!(
                        "material set \"{}\" is tagged register {}; per-register \
                         material sets are separate governed artefacts, never a \
                         toggle (register law §2.3)",
                        set.name,
                        set.register.name()
                    ),
                ));
            }
        }
        // (f) Layers do not mix registers silently
        // (§2.1 rule 3): any layer rendering under a
        // register other than the frame's makes the
        // frame a composite, which must be declared
        // with its full layer list.
        let foreign = self.layers.iter().any(|l| l.register != register);
        if foreign {
            match &self.composite {
                None => {
                    return Err(Refusal::new(
                        "UndeclaredCrossRegisterLayersRefused",
                        Some(register),
                        "layers",
                        "layers of differing registers share one frame with no \
                         declared composite; a cross-register composite must be \
                         declared in the spec with its layer list (register law \
                         §2.1 rule 3)"
                            .to_string(),
                    ));
                }
                Some(decl) => {
                    let mut declared: Vec<&str> = decl.layers.iter().map(String::as_str).collect();
                    let mut actual: Vec<&str> =
                        self.layers.iter().map(|l| l.name.as_str()).collect();
                    declared.sort_unstable();
                    actual.sort_unstable();
                    if declared != actual {
                        return Err(Refusal::new(
                            "CompositeLayerListIncompleteRefused",
                            Some(register),
                            "composite.layers",
                            "the declared composite's layer list does not name \
                             every layer of the frame; a composite is gated as a \
                             composite over its declared list (register law §2.1 \
                             rule 3)"
                                .to_string(),
                        ));
                    }
                }
            }
        }

        let scene_overrides: Vec<(String, Register)> = self
            .scenes
            .iter()
            .filter_map(|s| s.register_override.map(|r| (s.name.clone(), r)))
            .collect();
        Ok(CompilationRecord {
            format: SPEC_FORMAT.to_string(),
            title: self.title.clone(),
            register,
            spec_hash: self.spec_hash(),
            scene_overrides,
            composite_layers: self.composite.as_ref().map(|c| c.layers.clone()),
        })
    }
}
