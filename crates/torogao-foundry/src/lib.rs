//! torogao-foundry — the parametric character factory, native.
//!
//! Two builders live here, ported from the foundry kit's Blender
//! scripts (`tools/foundry/build_template.py`,
//! `tools/foundry/build_character.py`) under the class-5 Python-walk
//! commission: same inputs, same outputs, no Blender host.
//!
//! * `foundry-build-template` — the proportion-template/1 part kit
//!   (lofted parts + canonical armature, rigid skinning).
//! * `foundry-build-character` — the D-654 character builder
//!   (parametric body/hair/outfit parts, Fac_ morphs, build record).
//!
//! Parity is gated against oracles captured in primo
//! /opt/Blender 5.3.0 before the port (see the class-5 remainder
//! account). The geometry core (`part`) mirrors the Python
//! accumulator's construction order exactly, so vertex/face order —
//! and therefore every count and hash in the build record — is the
//! same by construction, not by approximation.
//!
//! The factory's pure-Python tooling lives here too (class-3 leg
//! of the same walk): one CLI binary, `torogao-foundry`, with six
//! subcommands mirroring the six Python tools —
//!
//!   template-to-spec   (template_to_spec.py)
//!   spring-derivation  (spring_derivation.py)
//!   physics-gate       (physics_gate.py)
//!   measure            (measure_factory.py)
//!   build              (foundry_build.py)
//!   gate               (gate.py)
//!
//! The `build` and `gate` subcommands drive build_character.py
//! under Blender exactly as the Python driver/gate did; the
//! class-5 native builder above is the tree's builder of record,
//! and re-pointing these subcommands at it is the coordinator's
//! consolidation follow-up.

pub mod armature;
pub mod docstrings;
pub mod foundry_build;
pub mod gate;
pub mod gate_tables;
pub mod geom;
pub mod glb;
pub mod measure;
pub mod normals;
pub mod part;
pub mod physics_gate;
pub mod pyjson;
pub mod spec;
pub mod spring;
pub mod template_to_spec;
