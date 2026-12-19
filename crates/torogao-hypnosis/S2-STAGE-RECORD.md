# Hypnosis Master — S2 Stage Record (2026-12-19)

Stage: S2 — CM machine, economy, saves, replay (BUILD-PLAN §S2).
Branch: `pax/hypnosis-master-build-20261219`. Gate: **PASS**.

## Gate results

Battery (`crates/torogao-hypnosis-core/tests/s2_gate.rs`, 75 items
+ 1 command-stack test = 76 tests, all passing):

| Section | Items | Pass |
|---|---|---|
| CM (caps/gates) | 10 | 10 |
| YD (thresholds) | 6 | 6 |
| LV (levels/tiers) | 6 | 6 |
| EC (economy) | 21 | 21 |
| DAY (rollover) | 8 | 8 |
| AR (CM arithmetic) | 6 | 6 |
| SV (saves) | 15 | 15 |
| DET (replay) | 3 | 3 |

Core crate total: 76 (s2_gate) + 6 + 9 (other suites) = 91 tests
passing, 0 failing. Title crate: all suites passing.
Replay twin-run (hypnosis-replay bin, battery fixture
`BATTERY_SCRIPT`, seed 20261219): byte-identical across twin runs;
final checksum **003de7447c4b1d8c** (25 steps).
Save battery incl. corrupted-primary recovery (SV-09), double
corruption (SV-10) and total corruption (SV-11): PASS.

## Reclassed items: AUTHORED-Q1 → RECOVERED (G3 annex governs)

The battery spec's Q1 block was written before G3 landed. Every
item G3 covers is reclassed here; where spec and annex conflicted,
the annex governed and the assertion was rewritten (named):

- **S2-CM-01…04** — spec asserted CMDu stops at MaxCMDu
  (30/50/60/80). RECOVERED: the add clamps flat at **100** for
  everyone; MaxCMDu is the UI denominator only. Assertions now
  drive CMDu to 100 and assert it exceeds the denominator.
- **S2-CM-06…09** — spec asserted HGDu stops at MaxHGDu (12/10).
  RECOVERED: HGDu += Data clamped at **100** upper-only; MaxHGDu
  has no consumer in the mutation path.
- **S2-CM-10** — spec asserted cap-0 rows stay 0. RECOVERED: no
  per-row cap exists; zero-denominator rows take adds under the
  flat-100 clamp.
- **S2-YD-01…06** — spec asserted ConfSXNeedYD gates Sx1Lucy at
  YD 2. RECOVERED: the table is **dead config** (zero consumers);
  it loads and collapses to one distinct row, and gates nothing.
  The code-side YD gate is **sleep-SX at YD level >= 5**;
  YD-02/03/04 now assert that gate (closed at 4, open at 5,
  floor thereafter).
- **S2-LV-04** — level behaviour past the table: the one-level /
  overflow-discarded semantics are RECOVERED; the extension past
  Lv 77 uses the verified closed form (see authored list).
- **S2-EC-08** — massage YD is RECOVERED as a formula:
  BaseMSGAddYD 20 + Σ owned items' AddGirlYDIncreaseSpeed
  (Σ = 0 over the real ConfShopItem table — every row carries 0 —
  so the censused +20 holds exactly in play).
- **S2-AR-01** — RECOVERED: per-action CMDu deltas are
  dialogue-node parameters; no fixed delta table exists.
- **S2-AR-02** — RECOVERED: success is the deterministic gate
  CMDu >= node threshold (default 100); no RNG. Completion
  thresholds are the hard-coded code pairing **BossGirl 30 /
  RenQiGirl 50 / NvFangDongGirl 60**, which supersedes the
  census's ConfNPC pairing for RenQiGirl/BossGirl (hero-review
  rule 13 correction to CENSUS A2, per the G3 evaluation).
- **S2-AR-03** — RECOVERED: YD gains flow through the single
  recovered level/exp writer (massage formula in EC-08).
- **S2-AR-04** — RECOVERED: HGDu adds are plain clamp-100 adds;
  unknown-char adds are no-ops.
- **S2-DAY-06** — RECOVERED: no decay exists in any CM/YD/HGDu
  path; rollover leaves every meter unchanged (was authored 0).
- **S2-CM-05** — Mary's denominators (80/10) are the template
  pair per the S3 character data; her state clamp is the
  RECOVERED flat 100. Application to Mary remains the DESIGN §2
  authored decision.

Unchanged by G3: LV-01…03 (CENSUSED table integrity), LV-05
(authored tiers), LV-06, EC-01…07/09…21 except EC-08, DAY-01/02/05
(censused shapes), AR-05 (CENSUSED initial skills), AR-06, and the
SV/DET estate-discipline items.

## Authored values (nothing below is censused or recovered)

1. **Stamina max/start = 100** (S2-EC-15). Constraint: >= the
   largest censused cost (40); start == max.
2. **CM tiers 1–3 = thirds of MaxCMDu** (S2-LV-05), boundaries
   per the spec's authored table (30: 10/20; 50: 17/34; 60:
   20/40; 80: 27/54). Constraint: monotonic, all tiers reachable
   within every denominator, tier is a pure function of
   (CMDu, denominator).
3. **YD past Lv 77**: closed-form extension Exp(Lv) = 50·(Lv+1).
   Constraint (LV-04): no wrap, no error, no row-78 index. The
   original's uncapped ConfYDExp lookup is reproduced in
   behaviour, not its crash.
4. **Clock**: hour is a plain counter within the day; the day
   advances only via Sleep (S2-EC-16); start hour 0. No day
   length is asserted anywhere (none is censused).
5. **Day-30 trigger** (S2-DAY-04): sleeping on day 30 ends the
   campaign on BigEndTalk; day never displays 31; no earlier
   rollover ends it.
6. **Rollover scope** (DAY-03/07/08): resets talked-today and
   restores stamina to max; touches nothing else. Reset
   *mechanism* is authored; the flag pair itself is censused.
7. **Refusal rules** (EC-12/13): insufficient stamina/money
   refuses the whole action. The QiMiDu prerequisite in
   BuyCmSkill treats the ConfSkillCost (Price, QiMiDu) pair as
   the purchase gate (spec §4.1); the recovered buy function
   itself records ownership only — the build's command is the
   graph-flow consumer of the table. No-double-grant (AR-06) is
   an authored rule under its stated constraint.
8. **Initial-skill grant moment** = new game (AR-05 IDs are
   censused; the moment is authored).
9. **WashWC time cost**: none — the artefact carries none and
   none was invented (I-4).
10. **Save format**: estate format (magic HMSAVE1, canonical
    line serialisation, FNV-1a 64 checksum tag over the whole
    payload, tmp/rotate-2-generations/verify-after-write). The
    discipline is DESIGN §4's; the tag algorithm and byte format
    are authored. Canonical bytes are pinned byte-for-byte in
    SV-14, which is what makes cross-target checksum identity a
    construction property (per-target proof is S7's).
11. **RNG**: SplitMix64, seeded, battle-only (the CM paths draw
    nothing — recovered). Algorithm choice is authored estate
    discipline; the seed is an explicit replay/save input.
12. **Start room** `RoomHome`: authored placeholder for the
    position field (navigation is S3's surface).
13. **Massage Σ fixture**: AR-03 proves the Σ term with a
    synthetic shop item (AddGirlYDIncreaseSpeed 5) because every
    real ConfShopItem row carries 0; the fixture is named in the
    test, not shipped data.

## Data of record

58 Conf* tables + Localization copied from the extraction seat
into `crates/torogao-hypnosis/data/conf/` (BOM stripped from the
JSON tables; Localization kept verbatim as .tsv). The core loads
them at test/bin time through the S0 input discipline
(`Tables::from_texts`); no recovered code or assets ship.

## Tooling delta

- The S2 core is the first consumer of the estate command-stack
  standard in a game-state crate: one `Command` enum + `Engine`
  (execute/undo/redo, inspectable history) carries every mutation
  in CM/economy/replay alike — replay and live play share the
  path by construction.
- `hypnosis-replay` bin: script-file or fixture replay to
  per-step + final checksums; HYPNOSIS_CONF_DIR overrides the
  data home.
