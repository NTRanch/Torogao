origin_lane: g8-bevy-leg-20261212 (Pax lane, G-8 Bevy verdict leg)
content_label: tooling lesson — verdict harness exit discipline
evidence: ~/workspace/g8-bevy-leg-20261212/RECORD.md (P1 caveat); primo /mnt/bulk2/pax-g8-bevy-leg/run-artefact.log; primo /mnt/bulk2/pax-g8-cure/player-harness/src/main.rs

Finding: the G-8 player harness printed its terminal verdict
(PLAYER-SAMPLE + PLAYER-OK) and called exit(0), but the
process did not terminate — it hung in graphics teardown
(wgpu/Vulkan validation errors in the log) and had to be
killed by the driver's external 240 s timeout (shell RC=124).
The static-control run exited cleanly (RC=2), so the hang is
path-dependent, not constant. The cure lane's earlier
"wedged" runs were a different failure (pre-Update startup,
pre-reboot graphics stack), but the class lesson stands:

A verdict harness's printed verdict line is its contract;
if the process can hang after printing it, every driver
must (a) bound the run externally, (b) treat the printed
verdict as the terminal evidence, and (c) never read the
shell exit code as the verdict. Harness-side cure class for
future verdict harnesses: flush stdout and hard-exit
(process::exit after an explicit flush is what this harness
does — the hang sits below it, in library teardown), or
print the verdict and park by design with the driver
expected to kill. Recorded during the G-8 Bevy leg, which
returned PLAYER-OK PASS on the printed evidence
(measured Head y-swing 0.1006105 vs expected ~0.105;
static control 0.0000001).
