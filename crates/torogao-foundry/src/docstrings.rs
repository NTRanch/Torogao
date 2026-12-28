// Module docstrings of the Python originals, printed verbatim on
// CLI misuse (the Python mains print __doc__ and exit 2).
pub const TEMPLATE_TO_SPEC_DOC: &str = r#"template_to_spec.py — the proportion-template -> foundry-spec converter.

    python3 template_to_spec.py <template.json> <delta.json> <out_spec.json>

Consumes a `proportion-template/1` spec (stature-normalized proportion
system, measured from the Stylised Base Mesh oracle pair) plus a
`foundry-delta/1` character delta (stature, hair, palette/garment
overrides) and emits a foundry spec for build_character.py (the D-654
builder, hash of record b50faeb2...).

The foundry frame is canonical: the builder's skeleton (bone_table),
weight bands, face sculpt and hair are constants of a 1.68 m frame,
scaled only by (radial_scale, z_scale). The converter therefore derives
exactly the spec-addressable surfaces from the template:

  * torso/pelvis/head section radii, resampled at the canonical
    z stations in stature-fraction space (the template's measured
    shape is preserved; the canonical skeleton heights are not the
    template's to move);
  * leg section radii from the template thigh/shank station profiles
    (hip->knee, knee->ankle), at the canonical leg z stations;
  * the arm chain (shoulder/elbow/wrist) and arm radii from the
    template arm joints and station profiles (girth-equivalent
    circle radii: the factory arm is a circular tube);
  * the hand from the template hand, per finger, with phalange
    lengths solved so the curled fingertip lands on the template's
    tip_dist invariant (the hand spec is NOT scaled by the builder,
    so hand values are emitted in metres at the target stature);
  * bust placement/amp from the template bust station and measured
    breast projection depth.

Everything the factory fixes is emitted at its canonical value and
the difference from the template is recorded, per landmark, in the
spec's `proportion_projection` block — no proportion information is
silently lost. The output is a pure function of the two inputs
(byte-identical across runs and across the lumen/torogao trees)."#;
pub const SPRING_DERIVATION_DOC: &str = r#"spring_derivation.py — foundry spring derivation (Physics Atelier
adoption, torogao tree).

    python3 spring_derivation.py <physics-section.json> [out.json]
    # or from code:  spring_derivation.derive_physics(section)

Consumes a `foundry-physics/1` section (a foundry spec's optional
`physics` block, or a standalone section file) and derives the PMX
rigid-body + type-0 6DOF spring-joint record set for its parts, plus
any helper-bone constructs, using the Physics Atelier v0.9 preset /
feel-profile vocabulary in spring_profiles.json (this tree's own
copy; lumen carries an equivalent copy in its tree — same names,
same numbers, no shared file).

Provenance and bounds (Owner commission 2026-12-19; assessment:
hatch ~/workspace/physics-atelier-assessment-20261219/DETERMINATION.md):
adopted are the per-part preset vocabulary, the four feel profiles
as per-axis multiplier matrices with mass/damping adjustments, the
capsule sizing and static-anchor pairing, the collision-group
planning, and the helper-bone local-jiggle pattern. NOT adopted: the
artefact's editor UI, its preview oscillator, and the per-vertex
costume-cloth mode (REFERENCE only). The artefact is a study
original; it was read statically and never executed. This module is
an independent implementation of the mechanism the census records.

Record vocabulary is the tool's own (PMX-bound): rigid bodies carry
name/en/bone/group/mask/shape/size/pos/rot/mass/damp/adamp/bounce/
friction/mode; joints carry name/en/type/a/b/pos/rot/lo/hi/alo/ahi/
spring/aspring. `mask` is the internal exclusion mask (bit g set =
the body does not collide with group g); PMX serialization stores
its inverse (mask ^ 0xffff). Shape: 0 sphere, 2 capsule. Mode:
0 static (bone-following anchor), 2 dynamic. Joint coordinates:
X is left/right; movement/rotation limits are symmetric (+/-).

The physics section:

    {"format": "foundry-physics/1",
     "height": <model height, in the same units as the bone data>,
     "bones": [{"name": ..., "parent": <name|null>, "pos": [x,y,z],
                "tail": [x,y,z] (optional), "layer": 0 (optional)}],
     "existing_rigids": [ <rigid records, bone by name> ],
     "existing_joints": [ <joint records, a/b = existing rigid
                           indices> ],
     "parts": [{"bone": <name>, "preset": <key, optional — matched
                 from the bone name when absent>,
                "profile": <profile id or index, optional —
                 default "standard">}],
     "vertices": [{"pos": [x,y,z],
                   "weights": [[<bone name>, w], ...],
                   "deform": "BDEF"|"SDEF"|"QDEF",
                   "excluded": false}],
     "helper_bones": [{"parent_bone": <name>, "label": <str>,
                       "center": [x,y,z], "radius": r,
                       "strength": s,
                       "half": {"x": seam, "sign": +/-1} (optional),
                       "mirror": {"seam_x": x} (optional),
                       "preset": <key> + "profile": ... (optional:
                        also hang a rigid+joint set from the new
                        bone)}]}

Derivation is a pure function of (section, profiles): the same
inputs always produce byte-identical records when dumped with
json.dump(..., sort_keys=True)."#;
pub const MEASURE_FACTORY_DOC: &str = r#"measure_factory.py — the factory-route landmark instrument.

    python3 measure_factory.py <build.glb> <stature_m> [stations.json]

Reads a build_character.py GLB (merged body mesh + mixamorig
armature) and emits the 27-landmark measurement set of the
proportion-template gate, in stature fractions, plus raw metre
values where the gate needs them. One instrument reads the control
build (canonical spec) and the template-derived builds, so both
figures come from the same code (estate W-2 discipline).

Landmark definitions are the template instrument's (tools/measure.py
of the base-mesh programme), adapted to the factory artefact, which
has no part-separated kit: parts are recovered from the skin weights
(dominant bone per vertex) and the skeleton from the GLB node tree.

Frame: glTF is Y-up; positions are mapped back to the foundry frame
(metres, Z-up, front = -Y, character-left = +X) at load:
foundry = (x_g, -z_g, y_g).

Girths: the factory body is a set of discrete loft rings, so girths
are measured per ring and interpolated, never from z-bands that can
fall between rings. Torso rings (24+ segments) use the extent
ellipse (Ramanujan); limb rings (12-16 segments) use the PCA ellipse
of the ring's vertices (orientation- and polygon-count-free: for
angle-uniform ring sampling the covariance eigenvalues are a^2/2,
b^2/2). Limb girth landmarks evaluate the interpolated girth(t) at
the template instrument's band centres."#;
