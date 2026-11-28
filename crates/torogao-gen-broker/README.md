# torogao-gen-broker

The gen-seat broker (character-pipeline PLAN.md recommendation
#1): one primo service fronting BOTH generation seats — wai
origination and the Qwen edit route — so lanes submit jobs to
one queue instead of hand-driving two seats.

## Why

The week's generation ran on one serial, VRAM-contended seat,
hand-driven per lane: the recipe size was found by 10
consecutive OOMs, 77 commissioned regen jobs produced zero
frames at their records' close, and three lanes independently
rebuilt queue drivers (one driver bug orphaned submitted
jobs). The edit side proved the cure first — the T2 broker
(`torogao-edit-broker`, the edit engine of record) replaced
racing waiter scripts with a FIFO queue. This broker
generalises that proven pattern to both seats; it invents no
new queue discipline.

## What it does

- **One FIFO queue across both routes.** One worker thread
  runs jobs serially in submission order, whether they are
  originations or edits — one GPU, one honest order.
- **Origination** jobs are placed on the torogao-gen seat
  (`--seat-url`, default `http://127.0.0.1:8192`) as a client
  of the seat's own contract. **Edit** jobs are forwarded
  byte-for-byte to the torogao-edit-broker
  (`--edit-broker-url`, default `http://127.0.0.1:8194`) —
  wrapped, not replaced; the T2 broker remains the edit
  engine of record and its contract, labels, and fences are
  unchanged.
- **VRAM-aware sizing.** Jobs declare size + an optional
  `vram_class`. Before placing a job the broker probes the
  card (nvidia-smi; the largest GPU by capacity, or
  `--gpu-index`) and:
  - for origination, picks the largest ladder size whose
    modelled need fits the free headroom (ladder: 1.0, 0.85,
    0.7071, 0.5, 0.3536 of the requested size, axes snapped
    to multiples of 8, floor 256 px/axis). `allow_downscale:
    false` makes it the requested size or a refusal.
  - for edits (no size choice exists — the canvas IS the
    size), checks the need and refuses by name when it does
    not fit.
  - A job whose cold need plus margin exceeds the whole
    card is refused **at submit**. Every refusal names the
    need, the free reading, and the margin — lanes never
    discover OOM empirically again.
  - The need model is two measured terms per route (see
    `src/lib.rs`): a residency term charged only when the
    model is not already loaded (the seat's `model_loaded`,
    ComfyUI's `/system_stats`), plus a per-pixel activation
    term fitted to the 2026-11-27 measurements and rounded
    up. A 2,048 MiB margin is always held back.
- **Deadline + cancel, per the T2 law.** Each job runs under
  a deadline (default 1800 s, `--deadline-secs`): expiry
  interrupts the upstream and errors the job rather than
  holding the queue. Cancelling a queued job means it never
  runs; cancelling a running edit interrupts the T2 broker
  (which kills its driver); cancelling a running origination
  interrupts the seat — the seat has no mid-run hook, so the
  result is discarded when generation completes (the seat's
  own documented semantics). After a deadline the worker
  still waits for the upstream to reach a terminal state
  before placing the next job: the GPU is busy until the
  discarded run finishes, and the queue does not pretend
  otherwise. The job itself is errored at the deadline and
  its result is never delivered.
- **Broker-written sidecars.** At every terminal state the
  broker writes `sidecar.json` into the job's directory:
  route, the full prompts, the resolved seed, requested and
  chosen sizes, the **canon pin** (PLAN #2's broker half —
  the job document carries the canon snapshot's sha256 and
  the broker records it verbatim), the upstream engine and
  job id, and every artefact's sha256 — computed by the
  broker from the bytes it holds. Edit artefacts are
  **re-hashed** on arrival: if the decoded bytes do not hash
  to the sha the edit broker reported, the job fails by name
  and nothing is delivered under a borrowed hash. The poll
  response reports the sidecar and the sidecar file's own
  sha256.

## The contract

The facade engine contract, shaped as the seat and the T2
broker implement it:

| Route | Meaning |
|---|---|
| `GET /health` | `{engine, model_loaded, seat: {url, reachable, model_loaded}, edit_broker: {...}, headroom: {free_mib, total_mib}, queue_depth}` — `model_loaded` means both upstreams answered and report loaded |
| `POST /jobs` | submit a job document → `202 {id}`; refusals are `400` with the named reason |
| `GET /jobs/<id>` | job state; at a terminal state, the `sidecar` + `sidecar_sha256`; when `done`, the delivered frame as `image_png_base64` plus all artefacts (name, kind, sha256, bytes, inline bytes) |
| `GET /jobs` | `{counts, queue}` — counts by state and the FIFO order |
| `POST /jobs/<id>/interrupt` | cancel (see above) |

Loopback only. Port discipline on primo (2026-11-27): 8192
is the gen seat, 8193 is held by the rig engine, 8194 is
where the T2 broker runs when deployed for this broker (its
packaged unit's 8193 predates the rig engine; the Phase 0
live-fire ran it on 8194), **8195 is this broker**.

### The job document

```json
{
  "route": "origination" | "edit",
  "canon_pin": "<64 hex chars>",
  "vram_class": "standard" | "large",
  "origination": {
    "positive": "...", "negative": "...", "seed": 271101,
    "steps": 30, "cfg": 6.0, "width": 832, "height": 1216,
    "sampler": "dpmpp_2m", "scheduler": "karras",
    "allow_downscale": true
  },
  "edit": { ...the torogao-edit-broker job document, verbatim... }
}
```

- Exactly one route block, matching `route`; the other
  route's block is refused, not silently ignored. Unknown
  fields are refused everywhere.
- `canon_pin` is required: exactly 64 hex characters.
- `vram_class` is a declared expectation checked at submit:
  the job's cold need must fit the class ceiling
  (`standard` 24,576 MiB, `large` 45,056 MiB) or the
  declaration is refused by name.
- Origination recipe fields default to the recipe of record
  (30 steps, cfg 6.0, dpmpp_2m/karras). `seed` has **no**
  default — an unnamed seed is unrepeatable, so it is
  refused by name. Size bounds mirror the gen seat's own
  validation (axis ≤ 2048 in steps of 8, ≤ 2,097,152 total
  pixels, steps 1..=60, cfg 0..=30).
- The edit block is validated by the T2 broker's own parser
  — its refusals (Omni by name with its proof verdict,
  unknown fields, mask discipline) are this broker's
  refusals, unchanged.

## Testing

`cargo test -p torogao-gen-broker` runs the library tests
(validation, the sizing model against the measured
constants, sidecar ground truth) and the contract suite
against a stub gen seat and a stub T2 edit broker
(`tests/contract.rs`), with headroom stubbed by file
(`--headroom-file`). The live-fire acceptance — one
origination and one edit through the real seats, artefacts
sha-verified against the routes' own direct outputs — is a
GPU-gated act recorded in
`~/workspace/gen-seat-broker-20261127/RECORD.md`.

## Deployment

`packaging/torogao-gen-broker.service` is a systemd user
unit (not installed by the build — deployment is a separate
act). It starts the broker on :8195 with the seat on :8192
and the T2 broker expected on :8194.
