# Clip census — torogao-lane detail (2026-11-30)

Companion to the shared census record
(`format-ingest-plan-20261130/CLIP-CENSUS-REPAIR-RECORD.md` on
the VM), which carries counts and the SFW hash map. Per-clip
detail for torogao-lane clips lives here, in this repo, per
the Bloch split. Commission: Owner ruling 2026-11-30 (the
compiler renormalises at freeze; census-and-repair pass over
the estate's frozen clips).

## Method

Every file under the torogao and lumen trees on primo and
the lane record dirs on the VM whose bytes carry the format
string was parsed as JSON and classified mechanically
(format, freeze hash, loop shape, rotation-key norm stats);
one exemplar per distinct file content was then run through
the shared core's parser (`lumen_engine::clip::parse_clip`,
post-float-fix build) for the verdict of record, with the
refusal chain walked in memory (renormalise / loop
false→null) so stacked defects all surface. Estate totals:
1,779 files, 378 distinct contents, 700 frozen files, 171
distinct frozen files, 162 distinct freeze hashes, 115 clip
names. (Six of the matched files are the census pass's own
gate artefacts, named in the shared record.)

## Torogao-lane verdicts

Parses clean (verdict OK) — every distinct frozen clip of
the Lana and MoonDeep tranches and rig probes, including:
lana/act t1-1-iii `1d464290`, t1-2-ii `136353a7`,
t1-3-xvii `4a57bacd`; the full lana/react set (afterglow,
building, composed, light_pleasure, near_orgasm, orgasm,
overstimulation, squirt_event × t0–t3, bust_motion.t1,
hair_swing.t1, zone3_clamp.t1 — two freeze variants each,
the tranche-1 originals and the calibrated re-freezes, all
OK); lana/companion idle.t1 `40f1df0c` (see repair 3 — its
hash did not verify), idle.t2 `d3166f3f` and `fb6fac9d`,
look.t1 `9d5c078a` (repair 3), finger_gun.t1 `ce7b6617`
(repair 3); lana/rigprobe reach `07ff61c0`, weightshift
`02b56f47`; the moondeep tranche-1 set (petra, sable,
solenne, tamsin, umbra, vesper, wrenna — blink_look,
idle_breath, mouth_patterns and each character's signature
clip, all OK), moondeep party-rigs and rigs sets,
moondeep/shared/breath_idle `a96ad1ef`,
moondeep/solenne_wrenna skel3d set (see named list N1),
sloane/kama clips-v2 set (see N2), mocap spike fixture
`e3affe93`, vela-idle-stage4 `3b273319`.

### Defective and repaired

1. **lana/bench/h2_battery_wave** (bench golden, this
   repo's hand-animation branch) — frozen by the h0 compiler
   with nlerp-sampled keys stored unnormalised: 233 of 392
   rotation keys outside the parser's 1e-3 tolerance, worst
   deviation 0.112989 → TG-CLIP-QUATERNION-NORM.
   **Repaired** under the renormalise discipline (376 keys
   at the 1e-9 threshold, directions unchanged, tangents
   untouched, op-logged, re-frozen): freeze `7fb9e3bf…` →
   `bbe09d20…`, perturbation 0.0838° (the VMD lane's bound,
   reproduced). Commit `94f02f0` on
   `pax/hand-animation-h0h1-20261127`. Replica copies of the
   defective freeze remain in four other bench worktrees
   (drawn-clip-spike, grease-pencil-adaptation,
   torogao-desktop-t1/t2, gen-seat-broker golden dirs) and
   in the H2 lane's gate dir (frozen and freeze-null working
   twins) — branch snapshots and run evidence, not rewritten;
   they take the repair by merge. The VMD lane's proof copy
   and its repaired twin are that lane's evidence (see the
   shared record's rule-13 note on the twin's hash).
2. **prima-body / lux-body** (hv-proof-scene working
   copies, this repo) — three stacked defects: `loop: false`;
   22 final keys per clip with interp `linear` where no
   segment follows (TG-CLIP-INTERP); op_log holding one bare
   string. The HV format pass (2026-11-29) had already
   determined the correct form in its frozen corpus copies
   (`94f6680c` / `831b3289`). **Repaired** to that form
   (values untouched; channel data now identical to the
   format-pass copies): commit `3b2bd0f` on
   `pax/clip-freeze-renormalise-20261130`. Both parse OK.
   Replica working copies in ~20 worktrees and two VM
   vendored trees carry the pre-repair bytes (snapshots).
3. **ache companion clips** (lana/companion idle.t1,
   finger_gun.t1, look.t1 — ache repo) — frozen locally by
   Blender-side Python; recorded hashes never reproduced
   under the Rust canonical form → TG-CLIP-FREEZE-MISMATCH
   (values sound; norms ≤ 1e-6). **Repaired** by thaw +
   re-freeze under the emission discipline (perturbation
   0.0000°): `40f1df0c…` → `fb1c034b…`, `ce7b6617…` →
   `69de639c…`, `9d5c078a…` → `30cb4340…`. Commits `ddeecd9`
   + `c6d89ee` on ache branch `pax/clip-census-repair-20261130`
   (manifest and the main.rs ruling pointer updated in the
   same act).

### Refusals by design (no action)

The torogao-format malformed golden set (12 documents,
including freeze-mismatch and unresolved-tangent) refuses
with its typed codes — that is its function.
`lana-tranche1-20261127/scratch/perturbed.clip.json` is a
deliberate tamper-test copy of orgasm.t1 (freeze mismatch
by construction). `lana/companion/idle.t2` copy
`fb6fac9d…` in the model-animation lane's evidence dir is
that lane's planted negative control (TG-CLIP-TANGENT-STRAY)
— a control, not a clip of record; the admitted idle.t2 is
`d3166f3f…`.

### Named list — no repair (follow-up ruling territory)

- **N1. moondeep/solenne_wrenna skel3d set (9 clips,**
  m0_register … m7_spent_drink + the struck m5_outcome):
  frozen locally 2026-11-27; the core's first refusal is
  TG-CLIP-FIELD-TOO-LONG — the `rig` field is a free-text
  provenance string (e.g. "solenne dd93ae6c… + wrenna
  24246992… (LIP-cured GLBs, lip-cure evidence/cured)"),
  not the 64-hex hierarchy identity the format requires.
  A two-body clip's canonical rig identity is a format
  question, not a mechanical extraction; verdicts behind
  the first refusal were not reached. Repair needs a
  ruling on the two-body rig-identity convention.
- **N2. sloane/kama clips (3) and prima-partner-sway:**
  hybrid-dialect documents (frame_range / target_rig /
  string targets / loop `{looping, range}`) that borrow
  the format string but are not canonical-schema clips.
  Converting them is an authoring act for their lane.
- **N3. routec set (13 working documents, hucow**
  experiment): route-C dialect — `range` as a list,
  `freeze` as a bare string, rig a prose label, `loop`
  boolean (true ×11, false ×2). First refusal
  TG-CLIP-RIG-IDENTITY. Experiment records; conversion
  belongs to that lane if ever wanted.
- **N4. lana/rigprobe reach_f0 variant**
  (`lana-rig-iteration-tranche1-a2-20261129/clips/reach_f0.clip.json`):
  TG-CLIP-LOOP-RANGE — range {0,0} against loop 0..=210; a
  frame-0 probe artefact of the rig-iteration lane. The
  admitted reach is `07ff61c0…`.
- **N5. moondeep umbra pose intake records (2,**
  torogao-hand-animation intake): op_log op text 180 / 211
  bytes, over the 128 limit (TG-CLIP-FIELD-TOO-LONG).
  Working intake documents; shortening provenance prose is
  that lane's editorial act.

## Compiler and core fixes (this pass)

- torogao-format `freeze_document` renormalises rotation
  key values before hashing and op-logs the step
  (`d625fcd` on `pax/clip-freeze-renormalise-20261130`);
  goldens loop-hold `6c55d19d…` → `9b12c965…` and pose
  `a18821cf…` → `a19d2cb4…` regenerated under the law;
  FORMATS.md records the law and the new hashes.
- lumen-engine: serde_json `float_roundtrip` enabled
  (`3a1e87d` on lumen `pax/clip-census-repair-20261130`) —
  without it the core parsed canonical decimals 1 ULP off
  and refused compiler-frozen clips with
  TG-CLIP-FREEZE-MISMATCH. Consequence recorded in the
  shared record: artefacts frozen through the defective
  parser (the VMD lane's renormalize_clip output) carry
  hashes only the defective parser reproduces.

### N1 resolution — executed 2026-11-30 (Owner ruling 09:00 PT)

The Owner ruled the two-body rig-identity convention: **bind rig
identity to the canonical rig hash**. The set is repaired as
follows; the shared record carries the summary
(`CLIP-CENSUS-REPAIR-RECORD.md` §8), this entry is the torogao-lane
detail.

**Derivation (rule 4).** The estate convention: `rig` = SHA-256
of the hierarchy definition document's bytes (single-body
precedent: `moondeep-rig-hierarchy.json` → `eac603dd…`, the hash
every MoonDeep clip carries; combat lane: skeleton file bytes).
Evidence chain, each link mechanical:

1. The prose string in all nine clips — "solenne
   dd93ae6c60c6ff7d + wrenna 242469920bd5d49a (LIP-cured GLBs,
   lip-cure evidence/cured)" — names the authoring GLBs by
   truncated file hash. Measured: `solenne.glb` sha256 =
   `dd93ae6c60c6ff7d550645e3e6c18fccb8a7e63c0e82c00efdd83686e6763b88`,
   `wrenna.glb` sha256 =
   `242469920bd5d49ac7ff4d91fc2964401458e3dd451b82b62b9b3ccf2a9328b2`;
   the lane's `build_scene.py` imports exactly those two files
   from `moondeep-lip-cure-20261127/evidence/cured/`.
2. Independent cross-check on the GLBs: both skins have 54
   joints, name lists equal; rest proportions differ (hips/head
   chain-translation heights 0.9411/1.5179 m vs 0.9189/1.4821 m)
   — two distinct bodies sharing one namespace.
3. Every channel target in all nine clips lies in the
   `moondeep-rig-hierarchy/1` namespace or its `partner:` image
   (zero exceptions, counted mechanically).

**The definition.** `moondeep-rig-hierarchy-2body.json` (in the
skel3d lane dir beside the clips): the /1 document's joints and
parameters, primary unprefixed + `partner:`-prefixed, with the
base hash and both GLB hashes recorded in-document. Its
serializer was first proven to reproduce the /1 file's hash
byte-exactly (`eac603dd…` from a re-serialisation of the parsed
/1 document + trailing newline) — the extension is written in
the same bytes discipline. **Canonical rig hash:
`8e63d7b3a588951af635495e626a8b14d5205cede6d817b0135a7481967ca243`**
(sha256 of the definition file, 3,829 B).

**Stacked defects the compiler's refusal chain surfaced behind
the rig refusal** (all repaired in the same act; channel values
never touched):

- Final-key `interp` `linear` → `step` on every channel of every
  clip (10–22 per clip) — the prima/lux defect class (shared
  record §3).
- `loop {start:0,end:0}` → `null` on m2_surrender and m6_climax:
  the authoring script `author2.py` `base(name, n, loop)` writes
  `{0,0}` exactly when called with `loop=False` (m2 line 78, m6
  line 201) — the determined reading, not a guess.
- m1_embrace op `seq` 90 → 3 (its position; format law counts
  seq from 0 by ones; the 90 is recorded here and in the sidecar).
- 16 op texts over the 128-byte limit (132–345 B) compressed to
  ≤128 B. All numeric tokens of each original survive in the
  compression except m6_climax seq 2, whose ten per-girl values
  (840->180, ->620, 700, 400, 500 / ->420, ->260, 350, 350 +
  tear 400) are carried by the verbatim sidecar instead.
  **All 16 original texts are preserved verbatim** in
  `skel3d/op-log-originals.json` (sha256
  `a9ccf054578e81744280aa8de4a722c44649892a9d0a57d87c35a6984b752320`),
  keyed by clip + original seq, and each repaired clip's appended
  op entry names the compression and the sidecar. (Contrast N5:
  those are another lane's working intake documents and stay
  that lane's editorial act; this set was under an explicit
  repair ruling.)

**Re-freeze** with the torogao compiler of record
(`motion-clip-check --freeze`, this branch's build):
compiler stamp `torogao-format motion_clip h0 (2026-11-30)`,
band `tier2-1e-6`. The freeze renormalised rotation keys per
the 2026-11-30 format law and appended its own op entry per
clip (renormalised keys: m0 964, m1 2,626, m2 773, m3 4,217,
m4 4,221, m5 3,558, m6 2,998, m7 1,446 — the census had
measured worst norm deviation 0.000001 for this set; direction
deviation after repair ≤ 2.2e-16, so the perturbation is
0.0000° to four places). Freeze map (local-freeze → compiler):

- m0_register `424f62dd…` → `978c87931eb11d61db71935702d68981bb5181cf74a4ac7f847890a24779611d`
- m1_embrace `04b22737…` → `08b3c2a66202ff741cc770278884f174acb7cbde3277d9cf4d4321505c821bf7`
- m2_surrender `bd57218d…` → `43eebd556e68cb88282143a9540123887c5eb7110f41266aa6d3a8245180db96`
- m3_suckling `e8e2eabc…` → `1d5fcc9c2dece820e33f83a4e6ebfa42f763755cb861c8d8a0f19520cb7e52dd`
- m4_milking `ca769e22…` → `bcb57c1ea9181bcc67ada5a9315f9062a62bda13a2b05719158cf9289a2574e4`
- m5_abandon `2b5789aa…` → `461527822e83d81301f821003d47c00b8853ecf6b0c7a8f7dfec0bc5b06a9586`
- m6_climax `9444be48…` → `b3a1ad9d34ff03d841c7404609f2927dbed5071fa736be1e03d21ae4f431fb38`
- m7_spent_drink `2a76672f…` → `ad113dc231ac0cb6297bcf61b176d18e1cee55c2574276c36b2205c65b4e1145`

**Verifier record.** Twin-freeze byte-identity ×8;
torogao-format validator OK ×8 (freeze hashes reproduce);
shared-core parser (`lumen_engine::clip::parse_clip`) OK ×8;
channel census identical to the originals (same targets,
frames, interps after the final-key form fix; every key
byte-exact or a direction-preserving renormalisation);
binding checker `verify_rig_binding.py` (kept beside the clips
and in the gate dir): BOUND ×8. Planted controls — all
REFUSED: (1) m0 frozen against the single-body hash
`eac603dd…`: the formal freeze succeeds (any 64-hex passes the
shape check), the binding checker refuses on hash mismatch —
a wrong-rig binding is exactly what the checker exists to
catch; (2) the original prose-rig m0: refused; (3) repaired m1
checked against the single-body definition: refused on hash
and on all nine `partner:` joint targets lying outside that
namespace. Gate artefacts (originals at census hashes, thawed
documents, frozen outputs, controls, scripts): primo
`~/.local/share/pax/clip-census-repair-20261130/gate/skel3d-rig/`.

**Remainder — the struck ninth.** `work/STRUCK_m5_outcome_
superseded_by_M7.json` is NOT rewritten: it is a struck
artefact retained as evidence (rule 13; superseded by M7 under
the lane's Correction #3), file sha256 unchanged
(`8464e691…`). Its rig derivation is the same as the eight
above; binding it is a follow-on act if the Owner wants the
struck copy annotated rather than pristine. The gap-closure
lane's staged m3 copy likewise takes the repair by merge.
