origin_lane: remesh-landing-20261213 (Pax lane, remesh Route-C landing)
content_label: build-harness trap — shared CARGO_TARGET_DIR across sibling worktrees can silently re-run the wrong tree's test binaries
evidence: ~/workspace/remesh-stage-build-20261212/RECORD.md (Landing section, 2026-12-13); lane seat logs (primo) /mnt/bulk2/pax-scratch/remesh-landing-20261213/{base2,landed,landed2}.log — landed.log lib suite 172 tests with 0 remesh:: tests; landed2.log (post-cure) lib suite 178 with all 6 branch tests by name

Finding: when several git worktrees of one repo share a
single CARGO_TARGET_DIR (the estate's standard seat shape),
cargo's mtime-based fingerprints can judge a merged
worktree's test binaries FRESH against a baseline worktree's
just-built artifacts — the two worktrees' sources carry the
same -C metadata hash, and if the merged tree's file mtimes
predate the baseline build's fingerprint timestamp, the
"landed battery" silently executes the BASELINE tree's
binaries. It happened on this landing: the first landed
battery read 275/0, identical to the baseline, with the
branch's six tests entirely absent from the suite listing.
Suite COUNTS did not expose it (275 == 275 by coincidence of
the count arithmetic); the tells were (1) the identical lib
metadata hash across the two runs and (2) the branch's test
NAMES missing from the executed suite.

Proposed standing control (for Pax to adopt at gate time):
a landed battery is not evidence until its log's executed
test-name list is diffed against the branch's expected new
test names (presence by name, not counts); and a multi-
worktree battery seat either gives the landed worktree its
own CARGO_TARGET_DIR or runs `cargo clean -p <touched
crates>` + touches the merged files before the landed run.
The cure on this landing: clean -p torogao-meshfit
-p torogao-garment-build + touch of the four merged files;
the re-run read 281/0 with all six branch tests present.
