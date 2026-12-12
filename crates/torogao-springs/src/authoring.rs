//! Aux-chain authoring for the parametric builder (G-6 item 2).
//!
//! The builder authors a character from a spec: skeleton,
//! weights, panel. Until this lane it had no surface for the
//! auxiliary chains the reference rigs carry in bulk (hair
//! chains, skirt chains, breast chains). `author_aux_chains`
//! is that surface, dual-usable by construction: the same
//! function is the code surface (exact, deterministic) and the
//! data a hand surface edits (a list of [`AuxChainSpec`]s).
//!
//! For each spec it emits:
//! - the skeleton additions: joints named
//!   `sb_<kind>_<label>_<i>` (i from 1), parented root→j1→j2…,
//!   with rest offsets along the spec's rest direction — the
//!   `sb_*` naming of record from the fleet bake hand-off;
//! - one payload [`Region`] per kind, whose chains reference
//!   exactly those joints, with the spec's spring params.
//!
//! Consistency is structural, and the battery asserts it: every
//! joint a payload chain names is either a skeleton joint or an
//! authored addition, and no authored name collides with the
//! skeleton or another addition. A spec naming a missing root
//! joint, a duplicate label, or an out-of-range shape is a
//! typed refusal (`TG-SPR-004`), never a silent skip.

use crate::payload::{Chain, Region, RegionKind, SpringParams};
use crate::{SpringError, SpringResult, TG_SPR_AUTHORING};

/// The aux-chain kinds the builder authors. These are the
/// three the G-6 work order names; the payload's soft-tissue
/// kinds (buttock/thigh/belly/upper_arm) arrive by payload
/// derive, not by chain authoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuxKind {
    Hair,
    Skirt,
    Breast,
}

impl AuxKind {
    pub fn region_kind(self) -> RegionKind {
        match self {
            AuxKind::Hair => RegionKind::Hair,
            AuxKind::Skirt => RegionKind::Skirt,
            AuxKind::Breast => RegionKind::Breast,
        }
    }
    pub fn name(self) -> &'static str {
        self.region_kind().name()
    }
}

/// One aux chain to author.
#[derive(Debug, Clone, PartialEq)]
pub struct AuxChainSpec {
    pub kind: AuxKind,
    /// Skeleton joint the chain hangs from (must exist).
    pub root_joint: String,
    /// Label distinguishing chains of a kind: `l`, `r`, `back`,
    /// `front_l`, … (unique per kind+root).
    pub label: String,
    /// Number of authored joints in the chain (1..=8).
    pub segments: usize,
    /// Rest length of each segment, metres (0, 0.5].
    pub segment_len: f64,
    /// Rest direction of the chain (need not be unit; it is
    /// normalised). Segments step along it from the root.
    pub rest_dir: [f64; 3],
    /// Spring params for the kind's payload region. All chains
    /// of one kind in one authoring call share the region, so
    /// their params must agree — a disagreement is a refusal,
    /// not a silent pick.
    pub params: SpringParams,
}

/// One authored skeleton joint.
#[derive(Debug, Clone, PartialEq)]
pub struct AuthoredJoint {
    pub name: String,
    pub parent: String,
    /// Rest offset from the parent joint, metres.
    pub rest_offset: [f64; 3],
}

/// The authoring result: skeleton additions + the payload
/// regions binding them.
#[derive(Debug, Clone, PartialEq)]
pub struct AuthoredAux {
    pub joints: Vec<AuthoredJoint>,
    pub regions: Vec<Region>,
}

fn refuse(why: impl Into<String>) -> SpringError {
    SpringError::new(TG_SPR_AUTHORING, why)
}

pub fn author_aux_chains(skeleton: &[String], specs: &[AuxChainSpec]) -> SpringResult<AuthoredAux> {
    let mut joints: Vec<AuthoredJoint> = Vec::new();
    let mut regions: Vec<Region> = Vec::new();
    let mut seen_labels: Vec<(AuxKind, String, String)> = Vec::new();
    for spec in specs {
        if !skeleton.iter().any(|j| j == &spec.root_joint) {
            return Err(refuse(format!(
                "{} chain `{}`: root joint `{}` is not in the skeleton",
                spec.kind.name(),
                spec.label,
                spec.root_joint
            )));
        }
        if spec.label.is_empty()
            || !spec
                .label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(refuse(format!("chain label `{}` is not a valid joint-name fragment", spec.label)));
        }
        if seen_labels
            .iter()
            .any(|(k, l, r)| *k == spec.kind && *l == spec.label && *r == spec.root_joint)
        {
            return Err(refuse(format!(
                "duplicate {} chain label `{}` on root `{}`",
                spec.kind.name(),
                spec.label,
                spec.root_joint
            )));
        }
        seen_labels.push((spec.kind, spec.label.clone(), spec.root_joint.clone()));
        if spec.segments == 0 || spec.segments > 8 {
            return Err(refuse(format!(
                "{} chain `{}`: segments {} outside 1..=8",
                spec.kind.name(),
                spec.label,
                spec.segments
            )));
        }
        if !(spec.segment_len > 0.0 && spec.segment_len <= 0.5) || !spec.segment_len.is_finite() {
            return Err(refuse(format!(
                "{} chain `{}`: segment_len {} outside (0, 0.5]",
                spec.kind.name(),
                spec.label,
                spec.segment_len
            )));
        }
        let dl = (spec.rest_dir[0].powi(2) + spec.rest_dir[1].powi(2) + spec.rest_dir[2].powi(2)).sqrt();
        if !(dl > 0.0) || !dl.is_finite() {
            return Err(refuse(format!("{} chain `{}`: rest_dir has no direction", spec.kind.name(), spec.label)));
        }
        let dir = [
            spec.rest_dir[0] / dl * spec.segment_len,
            spec.rest_dir[1] / dl * spec.segment_len,
            spec.rest_dir[2] / dl * spec.segment_len,
        ];
        // Skeleton additions for this chain.
        let mut names = Vec::with_capacity(spec.segments);
        let mut parent = spec.root_joint.clone();
        for i in 1..=spec.segments {
            let name = format!("sb_{}_{}_{}", spec.kind.name(), spec.label, i);
            if skeleton.iter().any(|j| j == &name) || joints.iter().any(|j: &AuthoredJoint| j.name == name) {
                return Err(refuse(format!("authored joint `{name}` collides with an existing joint")));
            }
            joints.push(AuthoredJoint { name: name.clone(), parent: parent.clone(), rest_offset: dir });
            parent = name.clone();
            names.push(name);
        }
        let chain = Chain {
            name: format!("{}_{}_chain", spec.kind.name(), spec.label),
            joints: names,
            end_offset: dir,
        };
        // Group into the kind's region (params must agree).
        if let Some(region) = regions.iter_mut().find(|r: &&mut Region| r.kind == spec.kind.region_kind()) {
            if region.params != spec.params {
                return Err(refuse(format!(
                    "{} chains disagree on spring params within one authoring call",
                    spec.kind.name()
                )));
            }
            region.chains.push(chain);
        } else {
            regions.push(Region {
                name: spec.kind.name().to_string(),
                kind: spec.kind.region_kind(),
                params: spec.params,
                chains: vec![chain],
            });
        }
    }
    Ok(AuthoredAux { joints, regions })
}
