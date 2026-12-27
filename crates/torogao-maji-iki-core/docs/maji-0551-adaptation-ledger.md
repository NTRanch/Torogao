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

## Pass 3 (2026-12-27, Lane A) — the 646-signature remainder

Owner ruling 2026-12-27 13:43 PT discharged the pass-2 not-run
limit. All 646 remaining signatures were comprehended firsthand
from the recovered 0.551 decompile (comprehension layer:
`MAJI-0551-COMPREHENSION-PASS3-20261227.md` beside the pass-1/2
file on hatch) and are disposed here. New modules:
`harness0551` (dev-harness cores), `config0551` (AutoPlayConfig),
`walk0551` (autowalk mathematics and tactics), `share0551`
(replay-share decision cores); gates: `tests/harness0551_gate.rs`,
`tests/config0551_gate.rs`, `tests/walk0551_gate.rs`,
`tests/share0551_gate.rs`. The G-2 keeper-critical persisted-format
quarantine is untouched: no quarantined serialisation core was
re-implemented; the pass-3 share/export paths work over
host-supplied text, exactly as in the earlier passes.

Pass-3 totals: 419 ADAPTED / 227 NOT ADAPTED of 646.

### Pass 3 — Dbg (1)

- Dbg.Log — NOT ADAPTED — UnityEngine.Debug.Log sink; no behaviour to port

### Pass 3 — AutoPlayHandStats (4)

- AutoPlayHandStats.AddDamage — ADAPTED — harness0551
- AutoPlayHandStats.AddBulletDeleted — ADAPTED — harness0551
- AutoPlayHandStats.AddCancelledByBlack — ADAPTED — harness0551
- AutoPlayHandStats.AppendJson — ADAPTED — harness0551

### Pass 3 — AutoPlayLayerHide (3)

- AutoPlayLayerHide.Apply — NOT ADAPTED — Unity Camera scene surface (cullingMask on live cameras)
- AutoPlayLayerHide.Restore — NOT ADAPTED — Unity Camera scene surface (cullingMask on live cameras)
- AutoPlayLayerHide.DescribeCameras — NOT ADAPTED — Unity Camera scene surface (cullingMask on live cameras)

### Pass 3 — AutoPlayScreenshot (3)

- AutoPlayScreenshot.Capture — NOT ADAPTED — ScreenCapture API + PNG file write
- AutoPlayScreenshot.LangCode — ADAPTED — harness0551
- AutoPlayScreenshot.Sanitize — ADAPTED — harness0551

### Pass 3 — AutoPlayEventLog (7)

- AutoPlayEventLog.Setup — NOT ADAPTED — host file lifecycle (log path, rotation)
- AutoPlayEventLog.Initialize — NOT ADAPTED — host file lifecycle (deletes the old log, writes the init events)
- AutoPlayEventLog.Append — ADAPTED — harness0551
- AutoPlayEventLog.AppendInternal — ADAPTED — harness0551
- AutoPlayEventLog.Flush — ADAPTED — harness0551
- AutoPlayEventLog.LoopTick — ADAPTED — harness0551
- AutoPlayEventLog.OnQuit — ADAPTED — harness0551

### Pass 3 — AutoPlayProduct (12)

- AutoPlayProduct.IsSettingsAvailable — ADAPTED — harness0551
- AutoPlayProduct.IsDriving — ADAPTED — harness0551
- AutoPlayProduct.IsHandingOff — ADAPTED — harness0551
- AutoPlayProduct.GetSegment — ADAPTED — harness0551
- AutoPlayProduct.GetSegmentSetting — ADAPTED — harness0551
- AutoPlayProduct.CycleSegmentSetting — ADAPTED — harness0551
- AutoPlayProduct.GetPolicy — ADAPTED — harness0551
- AutoPlayProduct.OnFloorStart — ADAPTED — harness0551
- AutoPlayProduct.OnPauseMenuClosed — ADAPTED — harness0551
- AutoPlayProduct.OnExplorationEnd — ADAPTED — harness0551
- AutoPlayProduct.OnHandoffAccepted — ADAPTED — harness0551
- AutoPlayProduct.IsAnySegmentAuto — ADAPTED — harness0551

### Pass 3 — ReplayShareIndex (10)

- ReplayShareIndex.VerIndexPath — NOT ADAPTED — host filesystem path surface
- ReplayShareIndex.RefreshIfStale — ADAPTED — share0551
- ReplayShareIndex.AgeSec — ADAPTED — share0551
- ReplayShareIndex.Invalidate — NOT ADAPTED — host cache-invalidation hook
- ReplayShareIndex.ReadPaths — NOT ADAPTED — host filesystem enumeration over share roots
- ReplayShareIndex.Load — ADAPTED — share0551
- ReplayShareIndex.VerOf — ADAPTED — share0551
- ReplayShareIndex.All — ADAPTED — share0551
- ReplayShareIndex.Entries — ADAPTED — share0551
- ReplayShareIndex.Count — ADAPTED — share0551

### Pass 3 — ReplayShareBundle (15)

- ReplayShareBundle.Tick — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.RefreshIfStale — ADAPTED — share0551
- ReplayShareBundle.AgeSec — ADAPTED — share0551
- ReplayShareBundle.StartFetch — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.OnDone — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.Parse — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.WriteSplit — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.AllSplitFilesExist — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.DeleteOutOfRangeVerFiles — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.WriteAtomic — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.DeleteQuiet — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.Fail — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.InvalidateReaders — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.ReadEtag — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)
- ReplayShareBundle.WriteEtag — NOT ADAPTED — UnityWebRequest fetch + JsonUtility DTO + on-disk split-file cache machinery; the staleness arithmetic is adapted in share0551 (bundle_age_sec / bundle_refresh_due)

### Pass 3 — AnchorStateDump (15)

- AnchorStateDump.Equals — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.GetHashCode — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.Write — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.WriteFile — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.ArmBattleDump — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.TryWriteBattle — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.ArmEnemyDump — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.TryWriteEnemies — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.DumpSceneBehaviours — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.PathOf — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.DumpStatics — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.DumpObject — NOT ADAPTED — host reflection + Unity scene graph + file IO
- AnchorStateDump.Format — ADAPTED — harness0551
- AnchorStateDump.FormatItem — ADAPTED — harness0551
- AnchorStateDump.Fnv — ADAPTED — harness0551

### Pass 3 — ReplayFiles (28)

- ReplayFiles.IsPlayableVer — ADAPTED — share0551
- ReplayFiles.IsPlayable — ADAPTED — share0551
- ReplayFiles.BodyId — ADAPTED — formats0551 (pass-2 era, pre-existing)
- ReplayFiles.BodyLines — ADAPTED — formats0551 (pass-2 era, pre-existing)
- ReplayFiles.CompareScore — ADAPTED — share0551
- ReplayFiles.BestKey — ADAPTED — share0551
- ReplayFiles.Write — ADAPTED — share0551 (slot policy core; the file write itself is host IO)
- ReplayFiles.CopyToBest — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.Prune — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.List — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.Best — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.ForSlot — ADAPTED — share0551
- ReplayFiles.Any — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.CountCached — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.LatestPath — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.ReadText — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.ReadBytes — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.ListShared — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.SharedForId — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.ImportShared — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.ExportForShare — ADAPTED — share0551 (text transform; start-state strip/peek are host closures)
- ReplayFiles.IsDevDataRecord — ADAPTED — share0551
- ReplayFiles.ExportToSharedDir — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.WriteMigrated — ADAPTED — share0551
- ReplayFiles.PruneShared — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.CountShared — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.ReadInfo — NOT ADAPTED — host file / gzip / directory / cache shell; the pure cores are adapted in share0551 and formats0551
- ReplayFiles.ReadHeader — ADAPTED — share0551

### Pass 3 — AutoDebugFieldMarkers (5)

- AutoDebugFieldMarkers.Tick — NOT ADAPTED — dev-only Unity LineRenderer overlay on the live scene
- AutoDebugFieldMarkers.HideAll — NOT ADAPTED — dev-only Unity LineRenderer overlay on the live scene
- AutoDebugFieldMarkers.EnsureCreated — NOT ADAPTED — dev-only Unity LineRenderer overlay on the live scene
- AutoDebugFieldMarkers.MakeLine — NOT ADAPTED — dev-only Unity LineRenderer overlay on the live scene
- AutoDebugFieldMarkers.FieldToWorld — NOT ADAPTED — dev-only Unity LineRenderer overlay on the live scene

### Pass 3 — AutoWalkDirScore (15)

- AutoWalkDirScore.MakeDirs — ADAPTED — walk0551
- AutoWalkDirScore.Dir — ADAPTED — walk0551
- AutoWalkDirScore.DirCs — ADAPTED — walk0551
- AutoWalkDirScore.Begin — ADAPTED — walk0551
- AutoWalkDirScore.Term — ADAPTED — walk0551
- AutoWalkDirScore.Add — ADAPTED — walk0551
- AutoWalkDirScore.Penalty — ADAPTED — walk0551
- AutoWalkDirScore.Block — ADAPTED — walk0551
- AutoWalkDirScore.ConeCos — ADAPTED — walk0551
- AutoWalkDirScore.BlockDir — ADAPTED — walk0551
- AutoWalkDirScore.AddDir — ADAPTED — walk0551
- AutoWalkDirScore.PenaltyDir — ADAPTED — walk0551
- AutoWalkDirScore.Choose — ADAPTED — walk0551
- AutoWalkDirScore.Nearest — ADAPTED — walk0551
- AutoWalkDirScore.TopBlocker — ADAPTED — walk0551

### Pass 3 — AutoWalkTactics (50)

- AutoWalkTactics.Val (overload 1) — ADAPTED — walk0551
- AutoWalkTactics.Val (overload 2) — ADAPTED — walk0551
- AutoWalkTactics.At — ADAPTED — walk0551
- AutoWalkTactics.Tactic — ADAPTED — walk0551
- AutoWalkTactics.BuildAll — ADAPTED — walk0551
- AutoWalkTactics.LegacyValue — ADAPTED — walk0551
- AutoWalkTactics.BuildOvr — ADAPTED — walk0551
- AutoWalkTactics.LoadOverrides — ADAPTED — walk0551
- AutoWalkTactics.SetOvr — ADAPTED — walk0551
- AutoWalkTactics.TryParseVal — ADAPTED — walk0551
- AutoWalkTactics.ScanTopKeys — ADAPTED — walk0551
- AutoWalkTactics.Harness — ADAPTED — walk0551
- AutoWalkTactics.StageNow — ADAPTED — walk0551
- AutoWalkTactics.Get — ADAPTED — walk0551
- AutoWalkTactics.On — ADAPTED — walk0551
- AutoWalkTactics.TacticOfRow — ADAPTED — walk0551
- AutoWalkTactics.PatrolRadiusRatio — ADAPTED — walk0551
- AutoWalkTactics.PatrolPeriod — ADAPTED — walk0551
- AutoWalkTactics.FarmHpFloor — ADAPTED — walk0551
- AutoWalkTactics.CampLeash — ADAPTED — walk0551
- AutoWalkTactics.CampAvoidScale — ADAPTED — walk0551
- AutoWalkTactics.CampDrainHpFloor — ADAPTED — walk0551
- AutoWalkTactics.CrouchRange — ADAPTED — walk0551
- AutoWalkTactics.CrouchSafe — ADAPTED — walk0551
- AutoWalkTactics.CrouchFastSpeed — ADAPTED — walk0551
- AutoWalkTactics.CrouchFastRadius — ADAPTED — walk0551
- AutoWalkTactics.HolePushRange — ADAPTED — walk0551
- AutoWalkTactics.SpiritChargeTarget — ADAPTED — walk0551
- AutoWalkTactics.RingRescue — ADAPTED — walk0551
- AutoWalkTactics.RingUnsealMinDeckLv — ADAPTED — walk0551
- AutoWalkTactics.InkBoxClearRadius — ADAPTED — walk0551
- AutoWalkTactics.BossMargin — ADAPTED — walk0551
- AutoWalkTactics.BossMarginDanger — ADAPTED — walk0551
- AutoWalkTactics.RingAvoidRadius — ADAPTED — walk0551
- AutoWalkTactics.RingShield — ADAPTED — walk0551
- AutoWalkTactics.RingShieldMargin — ADAPTED — walk0551
- AutoWalkTactics.RingShieldReach — ADAPTED — walk0551
- AutoWalkTactics.ZakoContactBand — ADAPTED — walk0551
- AutoWalkTactics.BulletDodgeRadius — ADAPTED — walk0551
- AutoWalkTactics.WindupFlee — ADAPTED — walk0551
- AutoWalkTactics.StarGuard — ADAPTED — walk0551
- AutoWalkTactics.NoiseShapeOn — ADAPTED — walk0551
- AutoWalkTactics.NoiseConeMarginDeg — ADAPTED — walk0551
- AutoWalkTactics.NoiseSideMargin — ADAPTED — walk0551
- AutoWalkTactics.NoiseBandMargin — ADAPTED — walk0551
- AutoWalkTactics.NoiseBandEngage — ADAPTED — walk0551
- AutoWalkTactics.NoiseConePrepDist — ADAPTED — walk0551
- AutoWalkTactics.NoiseConeSideRun — ADAPTED — walk0551
- AutoWalkTactics.NoiseConePassDist — ADAPTED — walk0551
- AutoWalkTactics.Observe — ADAPTED — walk0551

### Pass 3 — AutoPlayInput (11)

- AutoPlayInput.Setup — NOT ADAPTED — host input loop / file lifecycle
- AutoPlayInput.Initialize — NOT ADAPTED — host input loop / file lifecycle
- AutoPlayInput.GetAutoPlayDir — ADAPTED — save0551 (pass-2 era, pre-existing)
- AutoPlayInput.GetUnlockPath — NOT ADAPTED — host input loop / file lifecycle
- AutoPlayInput.ConsumeFrame — NOT ADAPTED — host input loop / file lifecycle
- AutoPlayInput.ConsumeFrameCore — NOT ADAPTED — host input loop / file lifecycle
- AutoPlayInput.ReadFollowingMouseOps — NOT ADAPTED — host input loop / file lifecycle
- AutoPlayInput.ReadNextLine — ADAPTED — harness0551
- AutoPlayInput.ParseLine — ADAPTED — harness0551
- AutoPlayInput.MakeBasic — ADAPTED — harness0551
- AutoPlayInput.RequestQuit — NOT ADAPTED — host input loop / file lifecycle

### Pass 3 — AutoWalkController (10)

- AutoWalkController.GetContactDistForKind — ADAPTED — walk0551
- AutoWalkController.TryComputeWalkVector — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkController.ShadowTick — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkController.LiveTick — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkController.ShadowHumanCols — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkController.ShadowPosCols — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkController.TryComputeWalkVectorProduct — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkController.TryComputeWalkVectorCore — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkController.GetLeverGachaVector — ADAPTED — walk0551
- AutoWalkController.TryGetClosestDropItem — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551

### Pass 3 — AutoPlayConfig (230)

- AutoPlayConfig.Setup — NOT ADAPTED — host file IO + JsonUtility load + one-shot debug commands
- AutoPlayConfig.Initialize — NOT ADAPTED — host file IO + JsonUtility load
- AutoPlayConfig.CheckHotReload — NOT ADAPTED — host file-mtime watch + reload
- AutoPlayConfig.TryLoad — NOT ADAPTED — host file IO + JsonUtility parse
- AutoPlayConfig.IsSkipBattle — ADAPTED — config0551
- AutoPlayConfig.IsSkipTrap — ADAPTED — config0551
- AutoPlayConfig.GetGameSpeedMultiplier — ADAPTED — config0551
- AutoPlayConfig.IsInvinciblePlayerHp — ADAPTED — config0551
- AutoPlayConfig.IsSealDream13 — ADAPTED — config0551
- AutoPlayConfig.IsReleaseJailbreakCap — ADAPTED — config0551
- AutoPlayConfig.GetLoop5ReleasedEp — ADAPTED — config0551
- AutoPlayConfig.GetDbgLoop5FriendMask — ADAPTED — config0551
- AutoPlayConfig.IsDbgChaosTrueRoute — ADAPTED — config0551
- AutoPlayConfig.IsDbgLoop5KoharuFound — ADAPTED — config0551
- AutoPlayConfig.GetDebugLoop5KoharuCircle — ADAPTED — config0551
- AutoPlayConfig.GetDebugLoop5F14MagicKey — ADAPTED — config0551
- AutoPlayConfig.IsDebugLoop5F14NoDark — ADAPTED — config0551
- AutoPlayConfig.GetDebugLoop5F14TakenAtSec — ADAPTED — config0551
- AutoPlayConfig.GetDebugLoop5F14TakenLimitSec — ADAPTED — config0551
- AutoPlayConfig.GetDebugLoop5S22MagicKey — ADAPTED — config0551
- AutoPlayConfig.IsDbgLoop5RematchDirect — ADAPTED — config0551
- AutoPlayConfig.IsDbgLinkAll — ADAPTED — config0551
- AutoPlayConfig.GetDbgLoop5ForceEnd — ADAPTED — config0551
- AutoPlayConfig.IsInvinciblePlayerGrab — ADAPTED — config0551
- AutoPlayConfig.IsLatchAnyPhase — ADAPTED — config0551
- AutoPlayConfig.GetSynthUi — ADAPTED — config0551
- AutoPlayConfig.GetUiStyle — ADAPTED — config0551
- AutoPlayConfig.GetSynthUiPitch — ADAPTED — config0551
- AutoPlayConfig.GetSynthUiWidth — ADAPTED — config0551
- AutoPlayConfig.GetDebugHandbookDiscover — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoteSpread — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoteReveal — ADAPTED — config0551
- AutoPlayConfig.GetPaizuriBossUvX — ADAPTED — config0551
- AutoPlayConfig.GetPaizuriArinaY — ADAPTED — config0551
- AutoPlayConfig.IsAutoWalkToGoal — ADAPTED — config0551
- AutoPlayConfig.IsAutoWalkOnlyFromPauseMenu — ADAPTED — config0551
- AutoPlayConfig.IsAutoWalkLegacyRouting — ADAPTED — config0551
- AutoPlayConfig.IsAutoWalkDropItemFallback — ADAPTED — config0551
- AutoPlayConfig.GetGoalRushHpRatio — ADAPTED — config0551
- AutoPlayConfig.IsDbgShowKeyGainInInitialSummon — ADAPTED — config0551
- AutoPlayConfig.IsDbgChaosShufflePreview — ADAPTED — config0551
- AutoPlayConfig.IsDbgHideFieldMarkers — ADAPTED — config0551
- AutoPlayConfig.IsDbgShowFieldMarkers — ADAPTED — config0551
- AutoPlayConfig.IsDbgHideAdvUi — ADAPTED — config0551
- AutoPlayConfig.GetDebugAddDropBuff — ADAPTED — config0551
- AutoPlayConfig.GetDebugAddSpeedUnits — ADAPTED — config0551
- AutoPlayConfig.AppendReserveEffective — ADAPTED — config0551
- AutoPlayConfig.GetDebugBossHpRate — ADAPTED — config0551
- AutoPlayConfig.IsDebugGatekeeperBossFloor — ADAPTED — config0551
- AutoPlayConfig.MhActive — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhFloor — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhLen — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhChain — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhSpawnSide — ADAPTED — config0551
- AutoPlayConfig.IsDebugMhAllHoles — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhTraps — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhSpawnMultPct — ADAPTED — config0551
- AutoPlayConfig.IsDebugMhClearTraps — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhShrinkPerMin — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhLenMin — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhShotAlive — ADAPTED — config0551
- AutoPlayConfig.IsDebugMhGatekeeper — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhGkTimePct — ADAPTED — config0551
- AutoPlayConfig.IsDebugMhIsland — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhIslandTrigger — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhIslandAt — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhIslandSharePct — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhIslandPool — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhIslandPoolPhase — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhIslandPoolLinkAdd — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhIslandGap — ADAPTED — config0551
- AutoPlayConfig.GetDebugStartAcmeLv — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhIslandWarnSec — ADAPTED — config0551
- AutoPlayConfig.GetDebugMhTrapKind — ADAPTED — config0551
- AutoPlayConfig.GetDebugBattleStartMagicKey — ADAPTED — config0551
- AutoPlayConfig.GetDebugAddHitbackUnits — ADAPTED — config0551
- AutoPlayConfig.GetDebugAddHpUnits — ADAPTED — config0551
- AutoPlayConfig.GetDebugAddPullUnits — ADAPTED — config0551
- AutoPlayConfig.GetDebugAddCooltimeUnits — ADAPTED — config0551
- AutoPlayConfig.GetDebugAddStuckUnits — ADAPTED — config0551
- AutoPlayConfig.GetDebugAddSeikanUnits — ADAPTED — config0551
- AutoPlayConfig.GetDebugAddHitstopUnits — ADAPTED — config0551
- AutoPlayConfig.GetDebugSeikanUnitPct — ADAPTED — config0551
- AutoPlayConfig.GetDebugSeikanUnitCap — ADAPTED — config0551
- AutoPlayConfig.GetDebugMagiikiSeikanPow — ADAPTED — config0551
- AutoPlayConfig.GetDebugEnemyEvadePermille — ADAPTED — config0551
- AutoPlayConfig.GetDebugEnemyPassThrough — ADAPTED — config0551
- AutoPlayConfig.GetDebugEnemyPassRepulsePermille — ADAPTED — config0551
- AutoPlayConfig.GetDebugDefenseHitback — ADAPTED — config0551
- AutoPlayConfig.GetDebugEnemyEvadeAccel — ADAPTED — config0551
- AutoPlayConfig.GetDebugEnemyEvadeAccelPermille — ADAPTED — config0551
- AutoPlayConfig.GetDebugEnemyEvadeAccelDs — ADAPTED — config0551
- AutoPlayConfig.GetDebugSeihekiCritPct — ADAPTED — config0551
- AutoPlayConfig.GetDebugSeihekiCrit — ADAPTED — config0551
- AutoPlayConfig.GetDebugStartFloor — ADAPTED — config0551
- AutoPlayConfig.IsDebugFieldVerify — ADAPTED — config0551
- AutoPlayConfig.GetDebugFieldPassage — ADAPTED — config0551
- AutoPlayConfig.GetDebugFieldLenMax — ADAPTED — config0551
- AutoPlayConfig.IsFieldZakoClampOwnCircle — ADAPTED — config0551
- AutoPlayConfig.IsFieldDockEnabled — ADAPTED — config0551
- AutoPlayConfig.GetDebugFieldGap — ADAPTED — config0551
- AutoPlayConfig.GetDebugFieldDockSpeed — ADAPTED — config0551
- AutoPlayConfig.GetSpawnClusterHalfDeg — ADAPTED — config0551
- AutoPlayConfig.GetSpawnClusterSepDeg — ADAPTED — config0551
- AutoPlayConfig.IsSquadEnabled — ADAPTED — config0551
- AutoPlayConfig.IsZakoDensityExpandEnabled — ADAPTED — config0551
- AutoPlayConfig.GetZakoDensityArea — ADAPTED — config0551
- AutoPlayConfig.GetSlowCircleLvOverride — ADAPTED — config0551
- AutoPlayConfig.GetBossFloorTraps — ADAPTED — config0551
- AutoPlayConfig.GetWavePatternOverride — ADAPTED — config0551
- AutoPlayConfig.GetWallStopDist — ADAPTED — config0551
- AutoPlayConfig.GetDebugFieldMainTheme — ADAPTED — config0551
- AutoPlayConfig.GetDebugFieldSubTheme — ADAPTED — config0551
- AutoPlayConfig.GetDebugFieldCamMultiX100 — ADAPTED — config0551
- AutoPlayConfig.GetDebugFieldCamSizeMaxX100 — ADAPTED — config0551
- AutoPlayConfig.GetDebugChaosDualCircle — ADAPTED — config0551
- AutoPlayConfig.GetDebugPullAnchor — ADAPTED — config0551
- AutoPlayConfig.GetDebugThirdCircleDown — ADAPTED — config0551
- AutoPlayConfig.GetDebugGoalDirDeg — ADAPTED — config0551
- AutoPlayConfig.GetDebugExtraHandcuffs — ADAPTED — config0551
- AutoPlayConfig.GetDebugSubShrinkFast — ADAPTED — config0551
- AutoPlayConfig.GetDebugZetchoActivate — ADAPTED — config0551
- AutoPlayConfig.GetDebugStartMagicKey — ADAPTED — config0551
- AutoPlayConfig.GetDebugStrayHandId — ADAPTED — config0551
- AutoPlayConfig.GetDebugRingsUnsealed — ADAPTED — config0551
- AutoPlayConfig.GetDebugPullAnchorSpeed — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseStage — ADAPTED — config0551
- AutoPlayConfig.GetDebugEliteHpPercent — ADAPTED — config0551
- AutoPlayConfig.GetDebugZakoLvCap — ADAPTED — config0551
- AutoPlayConfig.GetDebugBossHpPercent — ADAPTED — config0551
- AutoPlayConfig.GetDebugPlayerDamageX — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseConeTurnBlend — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseClashDist — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseESplit — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseESplitTrait — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseEForceWinSec — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseERescue — ADAPTED — config0551
- AutoPlayConfig.GetDebugBlindWitchShowcase — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseEGirlPullSpeed — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseEGirlPullSpeedRaw — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseEFuckCancel — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseCounterPermille — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseECapture — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseEFuse — ADAPTED — config0551
- AutoPlayConfig.NoiseSwarmCfgOn — ADAPTED — config0551
- AutoPlayConfig.IsDebugNoiseSwarmAuto — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmHands — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmSpawn — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmInterval — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmAliveMax — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmRadius — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmKind — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmField — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmHandsStep — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmKillsPerLv — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmHandsPerLv — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmLvCap — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmLvSec — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmMagiStopSec — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmFuckMult — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmFuckLvStep — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmBfPush — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmHeavyStartPct — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmHeavyFullLv — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmMixT1 — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmMixT2 — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmMixMidBase — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmMixMidArrow — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmMixLateBase — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmMixLateArrow — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmMixLateGuard — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoiseSwarmGuardCap — ADAPTED — config0551
- AutoPlayConfig.GetDebugMesStopForceOffSec — ADAPTED — config0551
- AutoPlayConfig.IsAutoWalkHoldThroughMesStop — ADAPTED — config0551
- AutoPlayConfig.GetDeterministicSeed — ADAPTED — config0551
- AutoPlayConfig.GetInputRecord — ADAPTED — config0551
- AutoPlayConfig.GetInputRecordRun — ADAPTED — config0551
- AutoPlayConfig.GetDetRenderFps — ADAPTED — config0551
- AutoPlayConfig.ShouldRecordReplay — ADAPTED — config0551
- AutoPlayConfig.ToggleReplayRecord — ADAPTED — config0551
- AutoPlayConfig.DebugReplayReverseRolls — ADAPTED — config0551
- AutoPlayConfig.DebugReplayPause — ADAPTED — config0551
- AutoPlayConfig.DebugReplaySeekCancel — ADAPTED — config0551
- AutoPlayConfig.DebugReplaySpeed — ADAPTED — config0551
- AutoPlayConfig.DebugReplayShareExport — ADAPTED — config0551
- AutoPlayConfig.DebugReplaySharePlay — ADAPTED — config0551
- AutoPlayConfig.DebugReplayShareAllowDevData — ADAPTED — config0551
- AutoPlayConfig.DebugReplayMigrate — ADAPTED — config0551
- AutoPlayConfig.DebugReplayShareForceDefeatStage — ADAPTED — config0551
- AutoPlayConfig.IsReplayShareDebugBuild — ADAPTED — config0551
- AutoPlayConfig.SaveBackupRootOverride — ADAPTED — config0551
- AutoPlayConfig.SaveBackupUseProductRoot — ADAPTED — config0551
- AutoPlayConfig.ReplayShareEndpointOverride — ADAPTED — config0551
- AutoPlayConfig.ReportEndpointOverride — ADAPTED — config0551
- AutoPlayConfig.ReplayShareUploadEnabled — ADAPTED — config0551
- AutoPlayConfig.ReplayShareFeedbackEnabled — ADAPTED — config0551
- AutoPlayConfig.ReplayShareBorrowEnabled — ADAPTED — config0551
- AutoPlayConfig.DebugLoopCounter — ADAPTED — config0551
- AutoPlayConfig.DebugInmonLv — ADAPTED — config0551
- AutoPlayConfig.DebugGrantSeiheki — ADAPTED — config0551
- AutoPlayConfig.DebugTierCleared — ADAPTED — config0551
- AutoPlayConfig.DebugZetchoReveal — ADAPTED — config0551
- AutoPlayConfig.DebugTierNotified — ADAPTED — config0551
- AutoPlayConfig.DebugTierSeedPending — ADAPTED — config0551
- AutoPlayConfig.DebugTierUncleared — ADAPTED — config0551
- AutoPlayConfig.DebugChaosBossFirst — ADAPTED — config0551
- AutoPlayConfig.DebugBoxResetStr — ADAPTED — config0551
- AutoPlayConfig.DebugBoxResetInt — ADAPTED — config0551
- AutoPlayConfig.DebugChaosLeapFloor — ADAPTED — config0551
- AutoPlayConfig.DebugTierLastPick — ADAPTED — config0551
- AutoPlayConfig.DebugForceTier — ADAPTED — config0551
- AutoPlayConfig.DebugJailbreakDecl — ADAPTED — config0551
- AutoPlayConfig.DebugSetDefeatStreak — ADAPTED — config0551
- AutoPlayConfig.AutoWalkShadowLog — ADAPTED — config0551
- AutoPlayConfig.DebugReplayStop — ADAPTED — config0551
- AutoPlayConfig.SafeInsetPx — ADAPTED — config0551
- AutoPlayConfig.ScreenSize — ADAPTED — config0551
- AutoPlayConfig.GuideEnabled — ADAPTED — config0551
- AutoPlayConfig.TouchUiForce — ADAPTED — config0551
- AutoPlayConfig.SurveyEnabled — ADAPTED — config0551
- AutoPlayConfig.DbgAdvClipShader — ADAPTED — config0551
- AutoPlayConfig.DbgAdvClipNugi — ADAPTED — config0551
- AutoPlayConfig.DbgAdvClipHaitenai — ADAPTED — config0551
- AutoPlayConfig.IgnoreRealMouse — ADAPTED — config0551
- AutoPlayConfig.GetAutoWalkTarget — ADAPTED — config0551
- AutoPlayConfig.GetDebugNoFloorClear — ADAPTED — config0551
- AutoPlayConfig.GetBattleMode — ADAPTED — config0551
- AutoPlayConfig.GetDbgSummonSkillOverrides — ADAPTED — config0551
- AutoPlayConfig.DebugReplayPlay — ADAPTED — config0551
- AutoPlayConfig.ReplayLogicKnobs — ADAPTED — config0551

### Pass 3 — ReplayShare (91)

- ReplayShare.IsHandUnlocked — ADAPTED — share0551
- ReplayShare.HandIdsByNum — ADAPTED — share0551
- ReplayShare.UnlockedHandIds — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.CurrentZetchoTag — ADAPTED — share0551
- ReplayShare.ClearRankAtRunEnd — ADAPTED — share0551
- ReplayShare.MaxRank — ADAPTED — share0551
- ReplayShare.Rank — ADAPTED — share0551
- ReplayShare.ShelfTier — ADAPTED — share0551
- ReplayShare.RankFor — ADAPTED — share0551
- ReplayShare.RecordRank — ADAPTED — share0551
- ReplayShare.EntryTier — ADAPTED — share0551
- ReplayShare.IsTierRuleRecord — ADAPTED — share0551
- ReplayShare.LoopOk — ADAPTED — share0551
- ReplayShare.Need — ADAPTED — share0551
- ReplayShare.CanDo — ADAPTED — share0551
- ReplayShare.Candidates — ADAPTED — share0551
- ReplayShare.DefeatFloorFor — ADAPTED — share0551
- ReplayShare.ReachesFloor — ADAPTED — share0551
- ReplayShare.ShouldOffer — ADAPTED — share0551
- ReplayShare.InOfferRange — ADAPTED — share0551
- ReplayShare.OnShelfTierChanged — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.ShelfStageDisplayName — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.CountShelfSkips — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.CandidatesCached — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.IsNormalStage — ADAPTED — share0551
- ReplayShare.OfferRowVisible — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.NoteReturn — ADAPTED — share0551
- ReplayShare.OnStageRankUp — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnFloorStartPlay — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnBossSpawnPlay — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.NoteDefeatFloor — ADAPTED — share0551
- ReplayShare.PreviewDefeatForWatch — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnDefeatWatchRestored — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.RestoreBossSeen — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.HasShelfFor — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.ClearDefeatFloor — ADAPTED — share0551
- ReplayShare.SeekFloorFor — ADAPTED — share0551
- ReplayShare.ApplySeek — ADAPTED — share0551
- ReplayShare.TakeUnlockNotice — ADAPTED — share0551
- ReplayShare.ParseShelfRow — ADAPTED — share0551
- ReplayShare.ShelfEntry — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.ShelfFloorsDump — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.ShelfVersDump — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.ShelfLoopsDump — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.ShelfColumnDump — ADAPTED — share0551
- ReplayShare.DumpPerStage — ADAPTED — share0551
- ReplayShare.ShelfRowCount — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.ReplaceTags — ADAPTED — share0551
- ReplayShare.DisplayWidth — ADAPTED — share0551
- ReplayShare.RowDiffText — ADAPTED — share0551
- ReplayShare.PickShelfRow (overload 1) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.PickShelfRow (overload 2) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.LogShelfOpen — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.IsSafeId — ADAPTED — share0551
- ReplayShare.ClaboIdForHeader — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.StartFetch — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnFetchDone — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnRunRecorded (overload 1) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnRunRecorded (overload 2) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.Upload (overload 1) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.Upload (overload 2) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnUploadDone (overload 1) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnUploadDone (overload 2) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.UploadSkip — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.AnswerAsk — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.FbSent — ADAPTED — share0551
- ReplayShare.MarkFeedback — ADAPTED — share0551
- ReplayShare.OnSharedPlayEnd (overload 1) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnSharedPlayEnd (overload 2) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnSharedPlayEnd (overload 3) — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnSharedDesync — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.AnswerFeedback — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.SendFeedback — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.FbSkip — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.ToggleUploadSetting — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.ToggleRankUploadSetting — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.CanOpenAskNow — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.Tick — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.Toast — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.EnsureDefeatStreak — ADAPTED — share0551
- ReplayShare.DefeatStreak — ADAPTED — share0551
- ReplayShare.CanBorrowNow — ADAPTED — share0551
- ReplayShare.OpenShelf — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.RequestBorrowConfirm — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.AnswerBorrowConfirm — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.OnBorrowPlayEnd — ADAPTED — share0551
- ReplayShare.BorrowSent — ADAPTED — share0551
- ReplayShare.MarkBorrowSent — ADAPTED — share0551
- ReplayShare.SendBorrow — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.BorrowSkip — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551
- ReplayShare.TickDebug — NOT ADAPTED — network / UI surface in the original (UnityWebRequest, shelf UI, toasts, popups); no separable pure core beyond the decision functions adapted in share0551

### Pass 3 — AutoWalkSteering (117)

- AutoWalkSteering.AvoidTerm — ADAPTED — walk0551
- AutoWalkSteering.ZakoSkip — ADAPTED — walk0551
- AutoWalkSteering.Initial — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.Reset — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.SeekRow (overload 1) — ADAPTED — walk0551
- AutoWalkSteering.SeekRow (overload 2) — ADAPTED — walk0551
- AutoWalkSteering.DebugDumpSPItemVisualOnce — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.DebugDumpDropItemOnce — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.DebugDumpTutorialItemVisualOnce — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.IsDangerStar — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidTotals — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.BlockedByName — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.SbCached — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.KinorinEngageLabel — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.DefenseAvoidScale — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.SumDeckHandLv — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.SumDefenseHandLv — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidZako — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidBoss — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidVacuum — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.IsConeRush — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.IsConePassNear — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.ConeRelDeg — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.ConeSectorDanger — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidBossWindup — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidBullet — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidRing — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.WallExcess — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidWall — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidHole — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidBlock — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidGate — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidSlowCircle — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AvoidTelegraph — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.Always — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AutoCalm — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.NotEvade — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.NotGoalEvade — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.NotGoalEvadeOrRush — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.CampOnly — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PatrolLow — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.BossSiegeOn — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.UrgencyAvoidScale — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickOverride — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickIntercept — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickKinorin — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickRingRescue — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickRingEscape — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.NoiseCounterRooms — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickNoiseCounterFlee — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.HolePushOn — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.RayWallAngle — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.AngleInHole — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickHolePush — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.CrouchFireOn — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickCrouchFire — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.SpiritOn — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickSpiritLure — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickCamp — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.CampYields — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.FindCampTrap — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.IsPuruTrap — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickStomp — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickNoiseAttack — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickRingNeeded — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.IsRingNeeded — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.RushOnly — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickHighNear — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickHigh — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickLow — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickRing — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickPatrol — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.BossSiegeTicks — ADAPTED — walk0551 — adapted as the boss_siege_ticks input of CureMemory::progress_stage2 in walk0551
- AutoWalkSteering.BossSiegeDist — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickBossSiege — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.RingShieldOn — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickRingShield — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.BossOnField — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickFarm — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.WedgeOn — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickNoiseWedge — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.NoiseShapeRow — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickNoiseConePass — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PickNoiseWideBand — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.ObserveTactics — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.TryGetRescueStep — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.TryGetRingSteering — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.RingHasBusiness (overload 1) — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.RingHasBusiness (overload 2) — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.CircleHasZako — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.ComputeReachableCircles — ADAPTED — walk0551
- AutoWalkSteering.FirstDiagHopOnPath — ADAPTED — walk0551
- AutoWalkSteering.FirstPullHopOnPath — ADAPTED — walk0551
- AutoWalkSteering.IsLoopEdgePullable — ADAPTED — walk0551 — adapted as the CircleGeom::edge_pullable contract point in walk0551
- AutoWalkSteering.PickupKey — ADAPTED — walk0551
- AutoWalkSteering.InkNearSolidBox — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.IsPickupBlocked — ADAPTED — walk0551
- AutoWalkSteering.NotePickupContact — ADAPTED — walk0551
- AutoWalkSteering.BlockPickupKey — ADAPTED — walk0551
- AutoWalkSteering.PassableOverlap — ADAPTED — walk0551 — adapted as the CircleGeom::passable_overlap contract point in walk0551
- AutoWalkSteering.BeyondWalkLimit — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.IsReachablePos — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.CircleReachable — ADAPTED — walk0551
- AutoWalkSteering.StrayInterceptPos — ADAPTED — walk0551
- AutoWalkSteering.TryGetRingStep — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.TryResolveAutoWalkTarget — ADAPTED — walk0551
- AutoWalkSteering.TryGetAutoWalkSteering — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.Lap — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.SecName — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.SecList — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.PerfTick — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.TickProgress — ADAPTED — walk0551
- AutoWalkSteering.ExcludeRow — ADAPTED — walk0551
- AutoWalkSteering.ProgressStage1 — ADAPTED — walk0551
- AutoWalkSteering.ProgressStage2 — ADAPTED — walk0551
- AutoWalkSteering.SteerCore — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551
- AutoWalkSteering.TryGetAutoWalkTarget — NOT ADAPTED — live Field/Chara scene-graph steering in the original; no separable pure core beyond the mathematics adapted in walk0551

### Pass 3 — StateDumper (19)

- StateDumper.MakeKeys — ADAPTED — harness0551
- StateDumper.Setup — NOT ADAPTED — host polling loop + file IO
- StateDumper.Initialize — NOT ADAPTED — host polling loop + file IO
- StateDumper.LoopHeartbeat — NOT ADAPTED — host polling loop + file IO
- StateDumper.TickLogicEvents — NOT ADAPTED — host polling loop + file IO
- StateDumper.DetectLogicEvents — NOT ADAPTED — host polling loop + file IO
- StateDumper.WriteState — NOT ADAPTED — host polling loop + file IO
- StateDumper.AppendField (overload 1) — ADAPTED — harness0551
- StateDumper.AppendField (overload 2) — ADAPTED — harness0551
- StateDumper.AppendIntField — ADAPTED — harness0551
- StateDumper.AppendFloatField — ADAPTED — harness0551
- StateDumper.AppendBoolField — ADAPTED — harness0551
- StateDumper.AppendStrField — ADAPTED — harness0551
- StateDumper.AppendBulletNear — ADAPTED — harness0551
- StateDumper.EscapeJson — ADAPTED — harness0551
- StateDumper.AppendMenuItem — ADAPTED — harness0551
- StateDumper.GetBoolFromItem — ADAPTED — harness0551
- StateDumper.GetIntFromItem — ADAPTED — harness0551
- StateDumper.GetStringFromItem — ADAPTED — harness0551
