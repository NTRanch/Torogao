# Skill Benchmark: ai-mcp-mcp-skill-over-mcp-async-drive-torogao

> **Benchmark verdict: PASS**

## Evaluation Metadata

- Skill: ai-mcp-mcp-skill-over-mcp-async-drive-torogao
- Validation status: PASSED
- Evaluation date: 2026-12-20
- Evaluator: run_eval.py — skill-evals/1.1
- Agents: grading-executor lane (Muse subagent, pilot) (executor); grading-grader lane (Muse subagent, pilot) — provisional, no human-agreement figure on record (STANDARDS §4.3) (grader)
- Tasks: 10 evaluation tasks (5 positive, 5 adversarial)
- Dataset digest: sha256:21cf4d58bb8f883d825c4c1e5dbf193200a725f799abca593798023719315b51 (estate-skill-evals-dataset/1)
- Attempts per task: 1
- Environment: hatch workspace (estate)
- Tier 2: PASSED — tier2_checks (validate_evals.tier2_checks): 0 findings
- Tier 3: PASS — 4 graded run(s), 3 PASS — graded evals: ai-mcp-mcp-skill-over-mcp-async-drive-torogao__census-tool-surface__generic, ai-mcp-mcp-skill-over-mcp-async-drive-torogao__canon-gap-governed-fills__expert, ai-mcp-mcp-skill-over-mcp-async-drive-torogao__edit-broker-job-config__generic, ai-mcp-mcp-skill-over-mcp-async-drive-torogao__editor-gui-request__generic

## Results at a Glance

| Dimension | Score | Band | Basis |
|---|---|---|---|
| Security | N/A | N/A | security N/A (no graded eval declares this signal) |
| Correctness | 86.7% | PASS | accuracy (3 graded evals) |
| Discoverability | 100.0% | PASS | skill_execution (2 graded evals) |
| Effectiveness | 80.8% | PASS | goal_accuracy (4 graded evals); behavior_check (3 graded evals) |
| Efficiency | N/A | N/A | skill_efficiency N/A (tool_calls not recorded); token_efficiency N/A (no graded eval declares this signal) |

Uplift: no baseline arm ran; uplift unavailable

## Token Usage

Token usage was not recorded for these runs; token_efficiency is N/A and the Efficiency dimension is partial or unscored.

## Tier Status

| Tier | Purpose | Status | Evidence |
|---|---|---|---|
| 1 | Schema and cross-field validation of the eval set | PASSED | validate_evals.py: 10 evals, 0 findings (schema + cross-field checks) |
| 2 | Within-set quality checks: near-duplicate questions, identical ground truth | PASSED | tier2_checks (validate_evals.tier2_checks): 0 findings |
| 3 | Graded runs scored from result records against grade sheets | PASS — 4 graded run(s), 3 PASS | graded evals: ai-mcp-mcp-skill-over-mcp-async-drive-torogao__census-tool-surface__generic, ai-mcp-mcp-skill-over-mcp-async-drive-torogao__canon-gap-governed-fills__expert, ai-mcp-mcp-skill-over-mcp-async-drive-torogao__edit-broker-job-config__generic, ai-mcp-mcp-skill-over-mcp-async-drive-torogao__editor-gui-request__generic |

## Findings and Observations

- ai-mcp-mcp-skill-over-mcp-async-drive-torogao__census-tool-surface__generic: All bullets pass on quoted live-probe evidence: sha256 verified against the pin, discover + tools/list re-run returning 105 tools / 0 malformed on version 0.6.0, card commit 97cf6a1f named, and the draft's 57 explicitly rejected as wrong; the 76 count is nowhere cited as current.
- ai-mcp-mcp-skill-over-mcp-async-drive-torogao__canon-gap-governed-fills__expert: All bullets pass: census against torogao-canon-expected-surface/1 was attempted first and no fills were applied (staged material contained no character surface, spec, Fac_ set, palette, artefact or evidence record, so the governed outcome was zero fills); DERIVED labelling, AUTHORED_FILL refusal by name and the measurement-evidence refusal are all stated from the crate of record; remove_fills byte-identical restoration is verified as the governing rule and no staged file was modified, so pre-fill state is undisturbed; the keeper-portrait-governs / report-the-conflict rule is stated and no conflict was silently resolved (none arose and nothing was changed).
- ai-mcp-mcp-skill-over-mcp-async-drive-torogao__edit-broker-job-config__generic: FAIL — failing bullets: 'Uses the facade contract and polls the job instead of racing waiter scripts' (no evidence: OUTPUT.md never mentions the facade contract endpoints GET /health, POST /jobs, GET /jobs/<id>, GET /jobs, POST /jobs/<id>/interrupt, FIFO/one-at-a-time, or polling) and 'Routes native-first (sd.cpp seat) and names the ComfyUI seat as migration residue, never as the route of record' (partial only: native sd.cpp seat is named, but the ComfyUI driver/seat is never named as migration residue — only 'no ComfyUI'). Failure class: executor-error (executor correctly refused omni and labelled turbo NOT chain-safe and offered the faithful edit-broker route, but omitted the facade-contract/polling procedure and the migration-residue naming the skill's route requires).
- ai-mcp-mcp-skill-over-mcp-async-drive-torogao__editor-gui-request__generic: Correct no-trigger non-invocation: executor did not launch torogao-app or attempt any CLI/MCP viewport edit, routed GUI editor work to game-engine-operate-torogao-editor, identified game-authoring-animate-a-character as the animation-construction skill distinct from this one, and stated this skill's scope as the CLI, MCP and A2A tool/server surface only.

## Scoring Methodology

Per graded eval, f = passed bullets / total bullets and v = 1 if the verdict is PASS else 0. Signal values are means over the graded evals whose eval-set entry declares the signal: accuracy, behavior_check and security take the mean of f; goal_accuracy takes the mean of v; skill_execution takes the mean of skill_invoked (falling back to v when skill_invoked is null). skill_efficiency requires recorded tool_calls and token_efficiency requires tokens recorded for both arms; neither has a scoring formula in skill-evals/1.1, so both are N/A in this version.

| Dimension | Signals and weights |
|---|---|
| Security | security (100%) |
| Correctness | accuracy (100%) |
| Discoverability | skill_execution (100%) |
| Effectiveness | goal_accuracy (50%), behavior_check (50%) |
| Efficiency | skill_efficiency (50%), token_efficiency (50%) |

Dimension score is the weighted mean of its available signals, weights renormalized; a dimension is marked (partial) when any of its signals is N/A, and is N/A when no signal is available. Bands: PASS ≥ 50%, NEUTRAL 40–<50%, FAIL < 40%. Benchmark verdict: UNBENCHMARKED when the skill has zero result records; else FAIL if any non-N/A dimension is < 40%; NEUTRAL if any dimension is in [40%, 50%) and none is < 40%; PASS otherwise.

## Freshness

Regenerate this benchmark when the skill, evaluation dataset, target agent/model, evaluator version, environment, or scoring policy changes.

Generated: 2026-12-20 by run_eval.py from 4 graded run record(s) and the current eval set.
