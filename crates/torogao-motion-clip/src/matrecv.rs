//! Material-channel receivers (face-animation programme,
//! Stage 5): the receiving half of the material-channel
//! contract (CONTRACT.md section 4; [`crate::facetrack::
//! MATERIAL_CHANNELS`]).
//!
//! A material channel is a name looking for a property: the
//! contract reserves the `mat.*` ids and their value ranges,
//! and a *receiver* is what a target base declares when one
//! of its materials actually exposes a property the channel
//! can bind to — "bound by name to a material property on
//! the base and in the engine alike". Until a base declares
//! a receiver for a channel, a script naming that channel is
//! censused as a named drop by the face-script compiler
//! (Stage 4 discipline). With a receiver declared, the
//! channel is emitted into the compile's companion
//! motion-clip/2 document (Owner format ruling, 2026-12-04;
//! [`crate::matclip2`]) — a torogao-motion-clip/1 document
//! cannot carry a dotted channel name (SPEC 1.3, TMC-201),
//! and the /1 grammar was not amended — and this same set
//! is the landing surface that binds a /2 document's
//! material tracks back to their properties. The crosswalk
//! census counts the reference as landed: the receiving
//! surface this stage was commissioned to build is this
//! declaration surface.
//!
//! Dual surface (estate dual-usability doctrine): the code
//! surface is this typed API ([`MaterialReceiverSet::build`]
//! over `(channel, property)` pairs); the hand surface is
//! the same declarations as plain text, one per line —
//! `mat.flush = blush_intensity` — parsed by
//! [`parse_receiver_declarations`]. Both surfaces produce
//! the identical set or the identical refusal; neither can
//! declare a channel the contract does not reserve.
//!
//! Deterministic (D-1397): receivers are B-tree ordered by
//! channel id, so every rendering of a set is stable.

use std::collections::BTreeMap;
use std::fmt;

use crate::facetrack::{FaceContractError, MATERIAL_CHANNELS, MaterialChannel};

/// One material receiver: a contract channel bound by name
/// to a material property on a target base.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MaterialReceiver {
    /// The reserved channel id (`mat.*`).
    pub channel: String,
    /// The material property the channel binds to, named as
    /// the base (and the engine) names it.
    pub property: String,
}

/// Why a receiver declaration was refused. Expected
/// failures (bad authoring input) return this; nothing here
/// panics on external data.
#[derive(Debug, Clone, PartialEq)]
pub enum MaterialReceiverError {
    /// The channel id is not in [`MATERIAL_CHANNELS`] — the
    /// contract reserves no such channel, so nothing may
    /// receive it.
    UnknownChannel {
        /// The offending channel id.
        channel: String,
    },
    /// The same channel was declared twice; a channel binds
    /// to exactly one property per base.
    DuplicateChannel {
        /// The duplicated channel id.
        channel: String,
    },
    /// The property name is empty.
    EmptyProperty {
        /// The channel whose property was empty.
        channel: String,
    },
    /// A declaration line is not `channel = property`.
    MalformedLine {
        /// The offending line, trimmed.
        line: String,
    },
}

impl fmt::Display for MaterialReceiverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MaterialReceiverError::UnknownChannel { channel } => {
                write!(f, "no material channel `{channel}` in the contract")
            }
            MaterialReceiverError::DuplicateChannel { channel } => {
                write!(f, "material channel `{channel}` declared twice")
            }
            MaterialReceiverError::EmptyProperty { channel } => {
                write!(
                    f,
                    "material channel `{channel}` binds an empty property name"
                )
            }
            MaterialReceiverError::MalformedLine { line } => {
                write!(
                    f,
                    "receiver declaration is not `channel = property`: `{line}`"
                )
            }
        }
    }
}

impl std::error::Error for MaterialReceiverError {}

impl From<FaceContractError> for MaterialReceiverError {
    fn from(error: FaceContractError) -> Self {
        match error {
            FaceContractError::UnknownMaterialChannel { channel } => {
                MaterialReceiverError::UnknownChannel { channel }
            }
            // classify_face_channel yields no other error for
            // a non-empty `mat.*` id; an empty id is reported
            // as an unknown channel rather than hidden.
            other => MaterialReceiverError::UnknownChannel {
                channel: other.to_string(),
            },
        }
    }
}

/// The set of material receivers one target base declares,
/// keyed by channel id. This is the material analogue of
/// the face-script compiler's panel census: the panel says
/// which morph channels a base carries; this set says which
/// material channels it can receive.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MaterialReceiverSet {
    receivers: BTreeMap<String, MaterialReceiver>,
}

impl MaterialReceiverSet {
    /// Build a set from `(channel, property)` declarations.
    /// Every channel must be reserved by the contract, every
    /// property name non-empty, and no channel may repeat —
    /// the first violation refuses the whole set (a base
    /// either declares a coherent receiver set or none).
    pub fn build(
        declarations: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, MaterialReceiverError> {
        let mut set = MaterialReceiverSet::default();
        for (channel, property) in declarations {
            set.declare(channel, property)?;
        }
        Ok(set)
    }

    /// Declare one receiver on this set.
    pub fn declare(
        &mut self,
        channel: String,
        property: String,
    ) -> Result<(), MaterialReceiverError> {
        contract_channel(&channel)?;
        if property.trim().is_empty() {
            return Err(MaterialReceiverError::EmptyProperty { channel });
        }
        if self.receivers.contains_key(&channel) {
            return Err(MaterialReceiverError::DuplicateChannel { channel });
        }
        self.receivers
            .insert(channel.clone(), MaterialReceiver { channel, property });
        Ok(())
    }

    /// Does this set receive `channel`?
    pub fn receives(&self, channel: &str) -> bool {
        self.receivers.contains_key(channel)
    }

    /// The receiver for `channel`, if declared.
    pub fn receiver(&self, channel: &str) -> Option<&MaterialReceiver> {
        self.receivers.get(channel)
    }

    /// Every receiver, in channel-id order.
    pub fn receivers(&self) -> impl Iterator<Item = &MaterialReceiver> {
        self.receivers.values()
    }

    /// The received channel ids, in order — the shape the
    /// crosswalk checker's `ReceiverRegistry` consumes.
    pub fn channel_ids(&self) -> Vec<String> {
        self.receivers.keys().cloned().collect()
    }

    /// How many receivers the set declares.
    pub fn len(&self) -> usize {
        self.receivers.len()
    }

    /// Whether the set declares no receivers.
    pub fn is_empty(&self) -> bool {
        self.receivers.is_empty()
    }
}

/// The receiver set that receives every channel the
/// contract reserves, each bound to the property the
/// channel's own name denotes (the part after `mat.`).
/// This is the set of record for the crosswalk registry:
/// the Stage 5 receiver mechanism in this crate receives
/// the whole contract table, so a crosswalk reference to
/// any reserved channel has a landed receiver. A base that
/// exposes fewer properties declares a smaller set through
/// [`MaterialReceiverSet::build`] and is censused against
/// its own set by the face-script compiler.
pub fn full_receiver_set() -> MaterialReceiverSet {
    let mut set = MaterialReceiverSet::default();
    for entry in MATERIAL_CHANNELS {
        let property = entry.id.strip_prefix("mat.").unwrap_or(entry.id);
        set.declare(entry.id.to_string(), property.to_string())
            .expect("contract channels always declare");
    }
    set
}

/// Parse the hand surface: receiver declarations as plain
/// text, one `channel = property` per line. Blank lines and
/// lines starting with `#` are ignored. Any malformed line,
/// unknown channel, empty property, or duplicate refuses
/// the whole text — a partial set is never returned.
pub fn parse_receiver_declarations(
    text: &str,
) -> Result<MaterialReceiverSet, MaterialReceiverError> {
    let mut declarations: Vec<(String, String)> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((channel, property)) = line.split_once('=') else {
            return Err(MaterialReceiverError::MalformedLine {
                line: line.to_string(),
            });
        };
        declarations.push((channel.trim().to_string(), property.trim().to_string()));
    }
    MaterialReceiverSet::build(declarations)
}

/// The contract entry for a channel id, or the refusal the
/// contract itself gives for an unreserved id.
fn contract_channel(channel: &str) -> Result<&'static MaterialChannel, MaterialReceiverError> {
    match crate::facetrack::classify_face_channel(channel) {
        Ok(crate::facetrack::FaceChannelClass::Material(entry)) => Ok(entry),
        Ok(crate::facetrack::FaceChannelClass::Morph) => {
            Err(MaterialReceiverError::UnknownChannel {
                channel: channel.to_string(),
            })
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_set_receives_the_whole_contract_table() {
        let set = full_receiver_set();
        assert_eq!(set.len(), MATERIAL_CHANNELS.len());
        for entry in MATERIAL_CHANNELS {
            assert!(set.receives(entry.id), "missing receiver {}", entry.id);
            let receiver = set.receiver(entry.id).expect("receiver");
            assert_eq!(receiver.property, entry.id.strip_prefix("mat.").unwrap());
        }
        // The set of record feeds the crosswalk registry in
        // channel order.
        let ids = set.channel_ids();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
    }

    #[test]
    fn unknown_channel_is_refused_by_name() {
        // Planted control: a channel the contract does not
        // reserve can never gain a receiver.
        let error = MaterialReceiverSet::build([(
            "mat.iris_pattern_hexagram".to_string(),
            "hexagram".to_string(),
        )])
        .expect_err("unreserved channel must refuse");
        assert_eq!(
            error,
            MaterialReceiverError::UnknownChannel {
                channel: "mat.iris_pattern_hexagram".to_string()
            }
        );
    }

    #[test]
    fn duplicate_and_empty_declarations_are_refused() {
        let duplicate = MaterialReceiverSet::build([
            ("mat.flush".to_string(), "blush".to_string()),
            ("mat.flush".to_string(), "flush_amount".to_string()),
        ])
        .expect_err("duplicate channel must refuse");
        assert!(matches!(
            duplicate,
            MaterialReceiverError::DuplicateChannel { .. }
        ));
        let empty = MaterialReceiverSet::build([("mat.flush".to_string(), " ".to_string())])
            .expect_err("empty property must refuse");
        assert!(matches!(empty, MaterialReceiverError::EmptyProperty { .. }));
        let morph = MaterialReceiverSet::build([("Fac_Tng_Out".to_string(), "tongue".to_string())])
            .expect_err("a morph channel is not a material receiver");
        assert!(matches!(
            morph,
            MaterialReceiverError::UnknownChannel { .. }
        ));
    }

    #[test]
    fn hand_surface_parses_to_the_code_surface() {
        let text = "\
# Prima base material receivers
mat.flush = blush_intensity

mat.iris_pattern_spiral = iris_spiral_weight
";
        let set = parse_receiver_declarations(text).expect("declarations parse");
        assert_eq!(set.len(), 2);
        assert_eq!(
            set.receiver("mat.flush").expect("flush").property,
            "blush_intensity"
        );
        assert!(set.receives("mat.iris_pattern_spiral"));
        assert!(!set.receives("mat.iris_pattern_heart"));

        let malformed = parse_receiver_declarations("mat.flush blush_intensity")
            .expect_err("a line without `=` must refuse");
        assert!(matches!(
            malformed,
            MaterialReceiverError::MalformedLine { .. }
        ));
        let unknown = parse_receiver_declarations("mat.bogus = x")
            .expect_err("an unreserved channel must refuse from text too");
        assert!(matches!(
            unknown,
            MaterialReceiverError::UnknownChannel { .. }
        ));
    }
}
