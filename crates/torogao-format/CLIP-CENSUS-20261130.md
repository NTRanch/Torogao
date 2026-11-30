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
