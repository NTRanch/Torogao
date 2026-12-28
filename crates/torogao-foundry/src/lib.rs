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

pub mod armature;
pub mod geom;
pub mod glb;
pub mod normals;
pub mod part;
pub mod spec;
