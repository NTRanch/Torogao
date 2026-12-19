# Bloch candidate — the state layer's fixture example masked two production gaps (AP-08, 2026-12-13)

Source lane: animation-parity AP-08 (state-layer production
consumption), record
`~/workspace/animation-parity-ap08-state-20261213/RECORD.md`.

Generalisable findings, each measured against the landed
`torogao-motion-state/1` surface (torogao main `da272b87`):

1. **A fixture-class worked example can make a format look
   scene-ready when its composition surface is unbuilt.**
   `torogao-motion-state/1` shipped with exactly one worked
   example (the Strobe consent flow: 1 rig, 2 layers, 5 states).
   Sequencing a production-class two-character scene through it
   (AP-08: 2 characters × 5 layers / 8 states / 6 transitions /
   8 parameters, admitted production clips) exposed that the
   format has **no scene-level composition**: a state set is
   single-rig and single-player — no scene document, no shared
   scene clock or parameter space, no cross-character condition.
   Multi-character sequencing is two players stepped in lockstep
   by code outside the format. Any future format whose only
   worked example is fixture-class should be read as
   consumption-unproven at scene scale, whatever its battery
   says. (Register sub-item: AP-08a.)

2. **A corpus mechanism's name can survive adaptation while its
   runtime shape narrows.** Papakatsu's runtime override
   controllers swap a character's whole clip assignment at
   runtime. The estate format's only runtime override is
   per-state motion-set member selection: alternates must be
   pre-registered in the same frozen document and are selected
   state-by-state; a running player cannot be re-bound to a
   second state set, and an override layer cannot sit dormant
   (override layers carry no weight/enable). The adaptation is
   real and useful — AP-08's override set is built from it and
   measurably changes 105/288 evaluated frames when removed —
   but the whole-set swap is a distinct, missing capability and
   should be registered as its own gap, not absorbed into the
   adapted mechanism's name. (Register sub-item: AP-08b.)

Applies to: every estate format with a fixture-class worked
example (state layer today; paired-scene and contact formats by
analogy), and every clean-room adaptation that borrows a corpus
mechanism's name.
