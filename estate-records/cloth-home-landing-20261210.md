# Landing note — cloth crates homed (2026-12-10)

Owner ruling 2026-12-10 (Matt): "Home them in torogao" — the NeDO
clean-room cloth crates `clothstep` and `clothcontact` move from the
programme workspace (`~/workspace/video-re-cleanroom-20261210/cloth/`)
into this tree as workspace members under `crates/`.

- Branch: `pax/cloth-home-20261210` off main `ccfdbaa4`.
- Placement: `crates/clothcontact`, `crates/clothstep` (the tree's
  crates live under `crates/`; the non-prefixed names follow the
  deform-approx / lane-gate precedent). `clothstep`'s path
  dependency on `clothcontact` (`../clothcontact`) is unchanged —
  the crates land as siblings, as in the programme workspace.
- Sources byte-identical to the programme workspace except: each
  crate's `src/lib.rs` gains a two-line provenance pointer, and each
  manifest pins `license = "Apache-2.0"` (the crates' licence of
  record; this workspace's package licence is BSD-2-Clause — the
  per-crate pin follows the `crates/lane-gate` precedent) and
  carries its clippy lint table locally (`[lints.clippy]`
  `all = "warn"`, the programme workspace's posture; this tree's
  root defines no workspace lints). Each crate carries a
  `PROVENANCE.md` citing the programme record. No third-party code
  is included; both crates are estate-authored clean-room
  implementations (see the PROVENANCE.md files).
- Gates (primo, brokered, 2026-12-10):
  - Battery of record: `cargo test -p torogao` — 93 passed / 0
    failed, identical to the `ccfdbaa4` baseline of record
    (mcp-apps-rollout-20261209 addendum, torogao extraction);
    `cargo clippy -p torogao -- -D warnings` clean;
    `cargo fmt -p torogao -- --check` clean.
  - Homed crates: `cargo test -p clothstep -p clothcontact` —
    clothcontact 29 passed / 0 failed; clothstep 22 passed / 0
    failed (11 adversarial + 11 validation). Note: the programme's
    B1 build record states 21 clothstep tests (10 validation); the
    programme source as homed carries 11 validation tests — one was
    added during the B3/B4 phase, after the B1 record was written.
    The homing moved the source as it stands.
  - `cargo fmt --check -p clothstep -p clothcontact` clean;
    `cargo clippy -p clothstep -p clothcontact --all-targets` clean.
  - Toolchain: the tree pin nightly-2026-10-30; rustfmt + clippy
    per the toolchain-of-record matrix (night-hardening T-B).
- The programme workspace copies remain in place as record
  artefacts; this tree is the code of record from this landing.
  Full record:
  `~/workspace/video-re-cleanroom-20261210/records/HOME-cloth-torogao-20261210.md`.
