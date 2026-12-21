# Maji_Iki 0.551 adaptation ledger

Reconciles every entry of the 0.551 comprehension map
(`MAJI-0551-COMPREHENSION.md`, 173 entries, full-re-animation-20261219)
to a disposition in this adaptation. Homes:

- `crates/torogao-maji-iki-core/src/delta0551.rs` — the delta module
  (this ledger's "Adapted — delta0551" rows), gated by
  `crates/torogao-maji-iki-core/tests/delta0551_gate.rs`.
- `crates/torogao-maji-iki-core/src/part_rig.rs` — the 0.551 part-rig
  semantics of MAJI-RE §6 (closure §1.13), landed by the G-35 build and
  carried on this branch; those semantics are not part of the 173-entry
  map and are not double-counted here.

Dispositions: **Adapted** = implemented in the clean-room build over
estate-owned types, with gate tests. **NOT ADAPTED — named for Owner
exclusion ruling** = the entry defines a persisted byte format whose
comprehension was quarantined by the G-2 keeper mechanism test; it is
named here, with its reason, for the Owner to rule — it is not
silently excluded and not improvised from the quarantined material.

| # | Comprehension entry | Verdict | Disposition |
|---|---|---|---|
| 1 | SexPoseRig.BuildDefaultBones@91 | VERIFIED | Adapted — delta0551 |
| 2 | SexPoseRig.CreateDefault@141 | VERIFIED | Adapted — delta0551 |
| 3 | SexPoseRig.Find@148 | VERIFIED | Adapted — delta0551 |
| 4 | SexPoseRig.CollectChildren@164 | VERIFIED-WITH-CORRECTION | Adapted — delta0551 |
| 5 | SexPoseRig.SelfAndDescendants@179 | VERIFIED | Adapted — delta0551 |
| 6 | AdvAnimFrame.VoiceOnPass@53 | VERIFIED | Adapted — delta0551 |
| 7 | SexPoseRuntime.GetSeikouRoomData@57 | VERIFIED | Adapted — delta0551 |
| 8 | SexPoseRuntime.SetSeikouRoomVariant@71 | VERIFIED | Adapted — delta0551 |
| 9 | SexPoseRuntime.GetSeikouRoomVariantName@89 | VERIFIED | Adapted — delta0551 |
| 10 | SexPoseRuntime.IsSeikouRoomFlipY@94 | VERIFIED | Adapted — delta0551 |
| 11 | SexPoseRuntime.ReloadData@104 | VERIFIED | Adapted — delta0551 |
| 12 | SexPoseRuntime.GetSeikouRoomBasePos@118 | VERIFIED | Adapted — delta0551 |
| 13 | SexPoseRuntime.IsSeikouRoomKeyframeMode@128 | VERIFIED | Adapted — delta0551 |
| 14 | SexPoseRuntime.IsSeikouRoomAuthorReactions@138 | VERIFIED | Adapted — delta0551 |
| 15 | SexPoseRuntime.ComputeClipEditU@148 | VERIFIED | Adapted — delta0551 |
| 16 | SexPoseRuntime.SetEditorDirectSel@155 | VERIFIED | Adapted — delta0551 |
| 17 | AdvAnimController.GetCurrentImageID@26 | VERIFIED | Adapted — delta0551 |
| 18 | AdvAnimController.GetCurrentFrame@35 | VERIFIED | Adapted — delta0551 |
| 19 | AdvAnimController.Update@44 | VERIFIED | Adapted — delta0551 |
| 20 | AdvAnimController.ComputeShake@76 | VERIFIED | Adapted — delta0551 |
| 21 | AdvAnimController.Restart@125 | VERIFIED | Adapted — delta0551 |
| 22 | AdvAnimController.Parse@135 | VERIFIED | Adapted — delta0551 |
| 23 | AdvAnimController.ParseCore@141 | VERIFIED | Adapted — delta0551 |
| 24 | ReplayStartState.Read@96 | VERIFIED | Adapted — delta0551 |
| 25 | ReplayStartState.Write@131 | VERIFIED | Adapted — delta0551 |
| 26 | ReplayStartState.Read@184 | VERIFIED | Adapted — delta0551 |
| 27 | ReplayStartState.Write@200 | VERIFIED | Adapted — delta0551 |
| 28 | ReplayStartState.BuildBlob@244 | VERIFIED | Adapted — delta0551 |
| 29 | ReplayStartState.Serialize@264 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: BinaryFormatter blob byte format — quarantined at verification; no proposal carried as comprehension. |
| 30 | ReplayStartState.Deserialize@271 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: BinaryFormatter blob byte format — quarantined at verification; no proposal carried as comprehension. |
| 31 | ReplayStartState.ToText@277 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: GZip+Base64 blob text form — quarantined at verification; no proposal carried as comprehension. |
| 32 | ReplayStartState.FromText@287 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: GZip+Base64 blob text form — quarantined at verification; no proposal carried as comprehension. |
| 33 | ReplayStartState.CopyInto@296 | VERIFIED | Adapted — delta0551 |
| 34 | ReplayStartState.ApplyBlob@305 | VERIFIED-WITH-CORRECTION | Adapted — delta0551 |
| 35 | ReplayStartState.Capture@330 | VERIFIED | Adapted — delta0551 |
| 36 | ReplayStartState.StripForShare@347 | VERIFIED | Adapted — delta0551 |
| 37 | ReplayStartState.PeekClaboId@369 | VERIFIED | Adapted — delta0551 |
| 38 | ReplayStartState.Apply@386 | VERIFIED-WITH-CORRECTION | Adapted — delta0551 |
| 39 | ReplayStartState.TickRestore@438 | VERIFIED | Adapted — delta0551 |
| 40 | ReplayStartState.RestoreViewerAccum@465 | VERIFIED-WITH-CORRECTION | Adapted — delta0551 |
| 41 | ReplayStartState.RestoreViewerRun@476 | VERIFIED | Adapted — delta0551 |
| 42 | ReplayStartState.ForceRestore@487 | VERIFIED | Adapted — delta0551 |
| 43 | ReplayCompat.Col@53 | VERIFIED | Adapted — delta0551 |
| 44 | ReplayCompat.AuxValue@62 | VERIFIED | Adapted — delta0551 |
| 45 | ReplayCompat.RowKey@77 | VERIFIED | Adapted — delta0551 |
| 46 | ReplayCompat.LegacyRowKey@91 | VERIFIED | Adapted — delta0551 |
| 47 | ReplayCompat.EnsureRowKeys@110 | VERIFIED-WITH-CORRECTION | Adapted — delta0551 |
| 48 | ReplayCompat.MapKey@210 | VERIFIED | Adapted — delta0551 |
| 49 | ReplayCompat.IsRowConfirm@231 | VERIFIED | Adapted — delta0551 |
| 50 | ReplayCompat.OnMenuConfirm@258 | VERIFIED | Adapted — delta0551 |
| 51 | ReplayCompat.OnResummonPickConfirm@297 | VERIFIED | Adapted — delta0551 |
| 52 | ReplayCompat.OnResummonFinished@312 | VERIFIED | Adapted — delta0551 |
| 53 | ReplayCompat.TryFixResummonAtCursorRow@322 | VERIFIED | Adapted — delta0551 |
| 54 | ReplayCompat.TryFixResummonPick@368 | VERIFIED | Adapted — delta0551 |
| 55 | ReplayCompat.OnMenuCancel@402 | VERIFIED | Adapted — delta0551 |
| 56 | ReplayCompat.OnConfirmSwallowed@437 | VERIFIED | Adapted — delta0551 |
| 57 | ReplayCompat.ApplyPick@446 | VERIFIED | Adapted — delta0551 |
| 58 | ReplayCompat.ApplyPickCore@459 | VERIFIED | Adapted — delta0551 |
| 59 | ReplayCompat.OnShuffleRolled@521 | VERIFIED | Adapted — delta0551 |
| 60 | ReplayCompat.MatchRoll@560 | VERIFIED | Adapted — delta0551 |
| 61 | ReplayCompat.SameMembers@595 | VERIFIED | Adapted — delta0551 |
| 62 | ReplayPlayer.MarkRunSeeded@312 | VERIFIED | Adapted — delta0551 |
| 63 | ReplayPlayer.NextRecordedRoll@317 | VERIFIED-WITH-CORRECTION | Adapted — delta0551 |
| 64 | ReplayPlayer.HandOver@326 | VERIFIED | Adapted — delta0551 |
| 65 | ReplayPlayer.BeginSharedStop@343 | VERIFIED | Adapted — delta0551 |
| 66 | ReplayPlayer.SeekBegin@359 | VERIFIED | Adapted — delta0551 |
| 67 | ReplayPlayer.SeekToastText@374 | VERIFIED | Adapted — delta0551 |
| 68 | ReplayPlayer.OnFloorStart@384 | VERIFIED | Adapted — delta0551 |
| 69 | ReplayPlayer.OnBossSpawn@409 | VERIFIED | Adapted — delta0551 |
| 70 | ReplayPlayer.SeekLand@417 | VERIFIED | Adapted — delta0551 |
| 71 | ReplayPlayer.SeekCancel@436 | VERIFIED | Adapted — delta0551 |
| 72 | ReplayPlayer.TakeSeekLanded@448 | VERIFIED | Adapted — delta0551 |
| 73 | ReplayPlayer.TickSeekCancel@458 | VERIFIED | Adapted — delta0551 |
| 74 | ReplayPlayer.TickMenuConfirmHold@483 | VERIFIED | Adapted — delta0551 |
| 75 | ReplayPlayer.HoldBeforeNextLogicFrame@498 | VERIFIED | Adapted — delta0551 |
| 76 | ReplayPlayer.PeekNextIsMenuConfirm@529 | VERIFIED | Adapted — delta0551 |
| 77 | ReplayPlayer.PeekFollowingPick@621 | VERIFIED | Adapted — delta0551 |
| 78 | ReplayPlayer.ResetMenuConfirmHold@635 | VERIFIED | Adapted — delta0551 |
| 79 | ReplayPlayer.MarkPickHandled@654 | VERIFIED | Adapted — delta0551 |
| 80 | ReplayPlayer.OnLogicFrameEnd@659 | VERIFIED | Adapted — delta0551 |
| 81 | ReplayPlayer.CheckSnapshot@670 | VERIFIED | Adapted — delta0551 |
| 82 | ReplayPlayer.CheckAfterSim@701 | VERIFIED | Adapted — delta0551 |
| 83 | ReplayPlayer.BodyFrameOut@721 | VERIFIED | Adapted — delta0551 |
| 84 | ReplayPlayer.TryGetBodyFrameThisTick@733 | VERIFIED | Adapted — delta0551 |
| 85 | ReplayPlayer.Start@743 | VERIFIED | Adapted — delta0551 |
| 86 | ReplayPlayer.ConsumeFrame@870 | VERIFIED | Adapted — delta0551 |
| 87 | ReplayPlayer.Tick@919 | VERIFIED | Adapted — delta0551 |
| 88 | ReplayPlayer.Finish@993 | VERIFIED | Adapted — delta0551 |
| 89 | ReplayPlayer.FinishAfterClear@1022 | VERIFIED | Adapted — delta0551 |
| 90 | ReplayPlayer.AbortBeforeEntry@1051 | VERIFIED | Adapted — delta0551 |
| 91 | ReplayPlayer.EnterChaosNight@1069 | VERIFIED | Adapted — delta0551 |
| 92 | ReplayPlayer.FinishChaos@1084 | VERIFIED | Adapted — delta0551 |
| 93 | ReplayPlayer.StashChaosRuntime@1111 | VERIFIED | Adapted — delta0551 |
| 94 | ReplayPlayer.RestoreChaosRuntime@1119 | VERIFIED | Adapted — delta0551 |
| 95 | ReplayPlayer.TickDebugPlay@1136 | VERIFIED | Adapted — delta0551 |
| 96 | ReplayPlayer.Press@1153 | VERIFIED | Adapted — delta0551 |
| 97 | ReplayPlayer.Neutral@1183 | VERIFIED | Adapted — delta0551 |
| 98 | ReplayPlayer.NextBodyFrame@1192 | VERIFIED | Adapted — delta0551 |
| 99 | ReplayPlayer.ReadFollowingMouseOps@1278 | VERIFIED | Adapted — delta0551 |
| 100 | ReplayPlayer.ApplyDirective@1314 | VERIFIED | Adapted — delta0551 |
| 101 | ReplayPlayer.UpdateViewerInput@1337 | VERIFIED | Adapted — delta0551 |
| 102 | ReplayPlayer.SetViewerPaused@1422 | VERIFIED | Adapted — delta0551 |
| 103 | ReplayPlayer.RequestStopFromPauseMenu@1436 | VERIFIED | Adapted — delta0551 |
| 104 | ReplayPlayer.RequestStop@1444 | VERIFIED | Adapted — delta0551 |
| 105 | ReplayPlayer.CanStopNow@1450 | VERIFIED | Adapted — delta0551 |
| 106 | ReplayPlayer.Stop@1468 | MALFORMED | Adapted — delta0551 (body recovered in full in the recovered-0551 tree; transport stop implemented and gate-tested) |
| 107 | ReplayPlayer.ReturnToViewer@1489 | VERIFIED | Adapted — delta0551 |
| 108 | ReplayPlayer.ResetStopInput@1500 | VERIFIED | Adapted — delta0551 |
| 109 | ReplayPlayer.Toast@1520 | VERIFIED | Adapted — delta0551 |
| 110 | ReplayFiles.AnyViewerStage@173 | VERIFIED | Adapted — delta0551 |
| 111 | ReplayFiles.ParseViewerStageFunc@186 | VERIFIED | Adapted — delta0551 |
| 112 | ReplayFiles.ViewerStageFunc@195 | VERIFIED | Adapted — delta0551 |
| 113 | ReplayFiles.RotatePrefix@200 | VERIFIED | Adapted — delta0551 |
| 114 | ReplayFiles.BestSlots@209 | VERIFIED | Adapted — delta0551 |
| 115 | ReplayFiles.BestFile@218 | VERIFIED | Adapted — delta0551 |
| 116 | MenuSubChara.BuildFrameSpurts@1410 | VERIFIED | Adapted — delta0551 |
| 117 | MenuSubChara.ApplyFrameSpurt@1427 | VERIFIED | Adapted — delta0551 |
| 118 | MenuSubChara.RefreshFrameCellLive@2316 | VERIFIED | Adapted — delta0551 |
| 119 | InputRecorder.OnPlaybackDesync@194 | VERIFIED | Adapted — delta0551 |
| 120 | InputRecorder.OnRunAnchor@202 | VERIFIED | Adapted — delta0551 |
| 121 | InputRecorder.NoteRankRun@262 | VERIFIED | Adapted — delta0551 |
| 122 | InputRecorder.HeaderSafe@271 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Encodes replay-file header field values — G-2 mechanism test excluded it; not comprehended, named only. |
| 123 | InputRecorder.AbortRun@288 | VERIFIED | Adapted — delta0551 |
| 124 | InputRecorder.SuspendRunForDefeatWatch@313 | VERIFIED-WITH-CORRECTION | Adapted — delta0551 |
| 125 | InputRecorder.ResolveSuspendedRun@360 | VERIFIED | Adapted — delta0551 |
| 126 | InputRecorder.EndProductRecording@382 | VERIFIED | Adapted — delta0551 |
| 127 | InputRecorder.BuildReplayText@392 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Assembles the #DETREPLAY v2 replay-file text (the serialiser) — G-2 excluded; not comprehended, named only. |
| 128 | InputRecorder.RecordMouseOp@455 | VERIFIED | Adapted — delta0551 |
| 129 | InputRecorder.RecordPick@468 | VERIFIED | Adapted — delta0551 |
| 130 | InputRecorder.RecordGuideOp@481 | VERIFIED | Adapted — delta0551 |
| 131 | InputRecorder.RecordRoll@494 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Emits the R record line into the record stream — G-2 excluded; not comprehended, named only. |
| 132 | InputRecorder.RecordDirective@505 | VERIFIED | Adapted — delta0551 |
| 133 | InputRecorder.OnBattleAnchor@513 | VERIFIED | Adapted — delta0551 |
| 134 | InputRecorder.Capture@535 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Defines the recorded input-mask bit encoding the F-line carries — G-2 excluded; not comprehended, named only. |
| 135 | InputRecorder.CommitFrame@547 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Produces the record stream lines (D/M/C/G/K assembly + RLE) — G-2 excluded; not comprehended, named only. |
| 136 | InputRecorder.TickRunEnd@716 | VERIFIED | Adapted — delta0551 |
| 137 | InputRecorder.FinishRun@734 | VERIFIED | Adapted — delta0551 |
| 138 | InputRecorder.FinishMigrate@777 | VERIFIED | Adapted — delta0551 |
| 139 | InputRecorder.PushCurrentRun@792 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Emits a FormatRun line into the record stream — G-2 excluded; not comprehended, named only. |
| 140 | InputRecorder.FormatRun@800 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Defines the F x y mask count frame-line byte format — G-2 excluded; not comprehended, named only. |
| 141 | InputRecorder.WriteFile@805 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Assembles and writes the v1 raw replay text — G-2 excluded; not comprehended, named only. |
| 142 | PlayLog.OnBoot@57 | VERIFIED | Adapted — delta0551 |
| 143 | PlayLog.NoteEnter@69 | VERIFIED | Adapted — delta0551 |
| 144 | PlayLog.NoteClear@77 | VERIFIED | Adapted — delta0551 |
| 145 | PlayLog.NoteDeath@85 | VERIFIED | Adapted — delta0551 |
| 146 | PlayLog.NoteFloor@93 | VERIFIED | Adapted — delta0551 |
| 147 | PlayLog.BuildReport@104 | VERIFIED | Adapted — delta0551 |
| 148 | PlayLog.TickInputDevice@132 | VERIFIED | Adapted — delta0551 |
| 149 | PlayLog.CurrentInputCounts@182 | VERIFIED | Adapted — delta0551 |
| 150 | PlayLog.CurrentClear@192 | VERIFIED | Adapted — delta0551 |
| 151 | PlayLog.CurrentEnter@202 | VERIFIED | Adapted — delta0551 |
| 152 | PlayLog.VersionCount@212 | VERIFIED | Adapted — delta0551 |
| 153 | PlayLog.LibFromStage@221 | VERIFIED | Adapted — delta0551 |
| 154 | PlayLog.CurrentLib@236 | VERIFIED | Adapted — delta0551 |
| 155 | PlayLog.Bump@245 | VERIFIED | Adapted — delta0551 |
| 156 | PlayLog.Touch@256 | VERIFIED | Adapted — delta0551 |
| 157 | PlayLog.Load@262 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Deserialisation entry point of the persisted play-log format — G-2 excluded; not comprehended, named only. |
| 158 | PlayLog.Rows@284 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Splits the persisted play_log_csv container framing — G-2 excluded; not comprehended, named only. |
| 159 | PlayLog.Parse@303 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Deserialiser of the persisted play-log row format — G-2 excluded; not comprehended, named only. |
| 160 | PlayLog.Serialize@359 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Serialiser of the persisted play-log row format — G-2 excluded; not comprehended, named only. |
| 161 | PlayLog.Flush@397 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Commits rows into the persisted play_log_csv artefact — G-2 excluded; not comprehended, named only. |
| 162 | PlayLog.CountAtLeast@427 | VERIFIED | Adapted — delta0551 |
| 163 | PlayLog.Snapshot@444 | VERIFIED | Adapted — delta0551 |
| 164 | RunTrace.Arm@85 | VERIFIED | Adapted — delta0551 |
| 165 | RunTrace.Tick@126 | VERIFIED | Adapted — delta0551 |
| 166 | RunTrace.Note@150 | VERIFIED | Adapted — delta0551 |
| 167 | RunTrace.NotePos@162 | VERIFIED | Adapted — delta0551 |
| 168 | RunTrace.Add@170 | VERIFIED | Adapted — delta0551 |
| 169 | RunTrace.AddEntitySets@197 | VERIFIED | Adapted — delta0551 |
| 170 | RunTrace.BuildPoolTypes@230 | VERIFIED | Adapted — delta0551 |
| 171 | RunTrace.Emit@281 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Computes the FNV-1a entity-set checksum for exact-match desync comparison — G-2 excluded; not comprehended, named only. |
| 172 | RunTrace.WriteLine@428 | EXCLUDED-KEEPER-CRITICAL | NOT ADAPTED — named for Owner exclusion ruling: Defines the run_trace.txt line format — G-2 excluded; not comprehended, named only. |
| 173 | RunTrace.Close@438 | VERIFIED | Adapted — delta0551 |

Counts: 173 entries — 154 adapted (146 VERIFIED + 7 VERIFIED-WITH-CORRECTION + 1 MALFORMED-recovered),
19 NOT ADAPTED named for the Owner's exclusion ruling (all EXCLUDED-KEEPER-CRITICAL).

---

## Format-recovery addendum (2026-12-20, Owner ruling 21:01 PT)

The Owner deferred the exclusion ruling and commissioned a
format-recovery leg for the 19 NOT ADAPTED entries above. The leg
read the decompiled bodies firsthand in the recovered 0.551 tree
(primo `~/.local/share/pax/coder14b-title-work-20261220/maji/recovered-0551/`,
files `ReplayStartState.cs`, `InputRecorder.cs`, `PlayLog.cs`,
`RunTrace.cs`, plus `ReplayFiles.cs`, `Save.cs`, `Pla.cs`) and
censused the estate for real artefacts: **none exist** — no
`.detreplay` file, `input_rec.txt`, `play_log_csv` value, or
`run_trace.txt` survives in any holding (the 0.551 distribution zip
contains game data only; these artefacts are runtime products of a
played profile). Every verdict below is therefore code-evidenced,
backed by constructed known-answer tests (independent SHA-256 /
gzip / FNV transcriptions computed before the Rust code was
written), never artefact-evidenced. Recovered formats are
implemented in `crates/torogao-maji-iki-core/src/formats0551.rs`,
gated by `crates/torogao-maji-iki-core/tests/formats0551_gate.rs`.

| # | Entry | Recovery verdict |
|---|---|---|
| 29 | ReplayStartState.Serialize@264 | **PARTIALLY RECOVERED** — see below |
| 30 | ReplayStartState.Deserialize@271 | **PARTIALLY RECOVERED** — see below |
| 31 | ReplayStartState.ToText@277 | **RECOVERED** — one GZip member (RFC 1952) of the raw bytes, rendered Base64 (RFC 4648, padded, no line breaks). Any conforming member decodes; the original compressor's exact DEFLATE choices are not part of the format. Implemented + round-trip/KAT gated. |
| 32 | ReplayStartState.FromText@287 | **RECOVERED** — the inverse; any defect refuses the whole text, as the original's catch-all does. Implemented + gated. |
| 122 | InputRecorder.HeaderSafe@271 | **RECOVERED** — strip all control characters. Implemented. |
| 127 | InputRecorder.BuildReplayText@392 | **RECOVERED** — the full v2 header grammar in code order (see formats0551 docs), `#id=` = `ReplayFiles.BodyId` (first 8 bytes of SHA-256 over the body lines, each `'\n'`-terminated, as 16 lowercase hex). Implemented + golden-tested. |
| 131 | InputRecorder.RecordRoll@494 | **RECOVERED** — flush the open F run, emit `R {roll}`. Implemented. |
| 134 | InputRecorder.Capture@535 | **RECOVERED** — mask bits: 1 done, 2 cancel, 4 sub1, 8 sub2, 16 sp1, 32 l, 64 walker. Implemented. |
| 135 | InputRecorder.CommitFrame@547 | **RECOVERED** — the line-emission machine: F-run RLE, D-line consumes its frame, M/C/G side-band flush order, pause entry flushing the open run, K-line snapshot cadence every 600 TA frames. Game-state inputs (menu targets, score bookkeeping) are host-supplied, as with the delta module. Implemented + scenario-tested. |
| 139 | InputRecorder.PushCurrentRun@792 | **RECOVERED** — emit the open run when mask ≥ 0 and count > 0. Implemented. |
| 140 | InputRecorder.FormatRun@800 | **RECOVERED** — `F {x:R} {y:R} {mask} {count}` with .NET `"R"` float rendering. Implemented + KAT/round-trip-swept. |
| 141 | InputRecorder.WriteFile@805 | **RECOVERED** — the v1 raw text (`input_rec.txt`): magic first line, run-mode header block, `#frames=`, body lines, then the still-open run appended unflushed. UTF-8, no BOM. Implemented + golden-tested. |
| 157 | PlayLog.Load@262 | **RECOVERED** — fresh row for the version; first stored row starting `v={ver};` (or exactly `v={ver}`) parsed in. Implemented. |
| 158 | PlayLog.Rows@284 | **RECOVERED** — split the container on `'\n'`, drop empties, no trimming. Implemented. |
| 159 | PlayLog.Parse@303 | **RECOVERED** — `;`-separated `key=value`, first `=` splits, `TryParse`-or-0 assignment (a malformed value zeroes its field), `kN` slash quads, `in` slash quad; `t` is written but never parsed. Implemented + leniency-tested. |
| 160 | PlayLog.Serialize@359 | **RECOVERED** — `v=;t={RoundToInt seconds};boot=` + non-zero `kN` quads + `in` quad when any input non-zero + `last` when non-empty. Implemented + golden-tested. |
| 161 | PlayLog.Flush@397 | **RECOVERED** — replace the version's row or append; drop from the front beyond 4 rows; join `'\n'`, no trailing newline. Implemented. |
| 171 | RunTrace.Emit@281 | **RECOVERED, one named boundary** — the set-data checksum (doubled FNV-1a: per `i32`, xor value, ×16777619, xor arithmetic `>>16`, ×16777619; rendered `{len}#{hash:x8}`), the active-index value, the pool-line assembly, and all change-detection rules are implemented + KAT-tested. The boundary: scalar field values are rendered by `AnchorStateDump.Format`, a different type, so hosts supply those rendered values (`TraceDiffer::emit_field`); the `big[{count}]` collection cap (>200) likewise applies at that host rendering step. |
| 172 | RunTrace.WriteLine@428 | **RECOVERED** — `{rel}\t{key}\t{value, tabs→spaces}\n`, UTF-8 no BOM. Implemented. |

**PARTIALLY RECOVERED — Serialize/Deserialize (entries 29–30).**
Recovered: the pipeline composition (`Capture` = ToText ∘
Serialize ∘ BuildBlob; `Apply`/`StripForShare`/`PeekClaboId` the
inverse), the wire format's identity (BinaryFormatter / NRBF,
[MS-NRBF]), and the complete member census of the graph root:
`ReplayStartState+Blob` carries, in declaration order,
`data_version: int`, `pla: Pla`, and ten `ArrayList`s (`skill`,
`gacya`, `dungeon`, `story`, `memories`, `pass`, `sexroom`,
`fadv`, `yokukaiwa`, `kinstock`). The ten lists' element runtime
types are proven from `Save.cs` producers: Int32 for skill,
dungeon, story, memories, pass, sexroom, fadv, yokukaiwa; Boolean
for gacya; String for kinstock. `Pla` carries 249 serializable
fields (202 int, 26 string, 13 int[], 3 string[], 2 float, 2 bool,
1 `Dictionary<string, object>`), the tail heavily
`[OptionalField]`. **Not determined, and not improvised:** the
byte-level NRBF emission for the `Pla` graph — decisively, the
runtime value types stored in `Pla.extraData`
(`Dictionary<string, object>`), which no field declaration or
producer census in the recovered tree pins down — and there is no
real blob anywhere in the estate to known-answer-test an NRBF
writer/reader against. What would change the verdict: one real
`Capture()` output (a `#start_state=` payload from a played
0.551 profile), or an isolated run of the original capturing one.
Until then these two entries stand PARTIALLY RECOVERED for the
Owner's exclusion ruling; no NRBF code was written.

Counts after this leg: 173 entries — **171 adapted** (154 from the
adaptation leg + 17 recovered here), **2 PARTIALLY RECOVERED**
(Serialize/Deserialize), 0 silently excluded. The code-delta
class's open sub-item narrows to those two entries.
