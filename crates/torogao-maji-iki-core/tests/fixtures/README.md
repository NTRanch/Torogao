# Maji_Iki gate fixtures

Tracked test fixtures for the `torogao-maji-iki-core` gate battery
(s3_gate, s4_gate, prove_gate). Until 2026-12-25 these gates read a
seat-local `data/csv` + `s1-in` tree at the workspace root that was
never tracked in git, so every clean clone failed them. The fixtures
below are the data of record, verified byte-for-byte before landing;
the `MAJI_IKI_CSV_DIR` / `MAJI_IKI_S1_DIR` environment overrides still
win over these defaults for seats holding live data.

## csv/ — the 0.551 tables with CG-5 completion (18 files, 6,935 data rows)

Adopted 2026-12-25 (cure programme Lane B, census gap CG-5).
Source of record: the decoded 0.551 text holding at primo
`/mnt/bulk2/originals/Maji_Iki/art-0551-decoded/text-0551/`
(18 CSVs + `SHA256SUMS.txt`; all 18 raw SHA-256 verified against
that manifest before adoption — raw hashes in the lane record,
hatch `~/workspace/maji-iki-cure-20261225/work-b.md`). The adopted
set is the raw 0.551 set plus completion fills only: JA cells are
byte-identical to raw, and every EN/ZH cell already present
upstream is unchanged.

Completion used the S5 method identically for EN (CG-5a) and ZH
(CG-5b): a gap is a JA-present, target-empty cell; fills come from
the carry order aligned fixture row (same key + same JA) → keyed
dictionary (file-field + JA) → global JA dictionary → fresh
translation in the S5 glossary/register of record, with
fragment-level slot splits for Fadv/Sadv. The 9 KabeMes `本文_en`
lines are the Owner-ruled AUTHORED English of 2026-12-19, carried
by key. Final census: 15,615 JA-present cells; EN gaps 0, ZH gaps
0. EN fills: aligned 4,688 / keyed 350 / global 33 / fresh 1,078 /
authored 9 (upstream-present 9,469 untouched). ZH fills: keyed
133 / global 144 / fresh 5,716 (upstream-present 9,625
untouched). No cell was left uncompletable.

Two byte-level normalizations against raw, both proven
cell-identical: Handbook raw is LF-only and the adopted set uses
CRLF (the fixture convention; the 0.470 Handbook fixture is also
CRLF); LocalText raw quotes exactly one field redundantly
(`help_addfunc_move` EN, no comma/quote/newline in the value) and
minimal quoting drops those quotes.

The 0.551 Fadv set also adds a seventh usage class, `ADV`
(42 rows; the 0.470 census had exactly the six classes in
`FADV_USAGES`, which now lists seven).

Adopted SHA-256 (pinned in `tests/data0551_gate.rs`; any byte
drift fails that gate):

    676b5611aed61469a48e324b198154fef32a1ca80d81056c3e3cdad61620ae5d  Adv_Text_csv.csv
    0f077af9f485b46f5d96fd1bb7710113461b0955726c947b5ca84cc8995432a7  Fadv_Text_csv.csv
    d1b2ccde79171411b64f81c7301e935369c4702f80e370a83cbd45121852777f  Handbook_Text_csv.csv
    24a255f3012cd7b48e19b82d5e334d9812a3b5930e425a5fc9eb71b9ad30fa51  KabeMes_Text_csv.csv
    9c0526c6d389480ead0f7e4af648ef640def4d6421740ec726fda6ea8476c635  LocalText_csv.csv
    9b18b86226ae284652f115cb45943e293b11e1aade869ed05adbce558bcb75a8  LvupSkill_Eichi_Text_csv.csv
    76195131dcaec7d501f547c3c30230e750e136992dce26b220ee24b8fe280e57  LvupSkill_Fetish_Text_csv.csv
    11e362961bfbd580c6d0ac6dacb68fc3d9e8564164a6cf1dbee71cbf13eb1549  LvupSkill_Hands_Text_csv.csv
    0ad98703c98e08926bc30197803a901bca896499e3a142c03654f794e98b1393  LvupSkill_Kaiseki_Text_csv.csv
    6aa20c599918e42380c5846fb7c1dcb6cd94b5074c495e1cae68fa7cc0da8ad4  LvupSkill_Kinshoko_Text_csv.csv
    1fb28f038013e544a2aadbdb1c0896207d82dff17435e6f0c73fd5abd175b7af  LvupSkill_Map_Text_csv.csv
    d6f9868eeb7a22b08152b3447f656c8ce5c53e80fb67c6cce7c037de5ef85354  LvupSkill_Menu_Text_csv.csv
    522bd404786e008463b5be26f0f146e9bfe138a0d59843618c4f187df82be93e  LvupSkill_Nyuyoku_Text_csv.csv
    f8b8cbabfffdc585445aa8208e8b025187b7b1e9f5d55549743d8a2e9de52052  LvupSkill_Seiko_Text_csv.csv
    c544ed49b765e67e418c5bc8c0d9a74f78e479e5007a5973fc2b25effd2cadc4  LvupSkill_Suimin_Text_csv.csv
    c4e1d5d13809b64ce2dacbe4c3a9768b7a83b4b5910ddf68fb50204a83aa3570  Mes_Text_csv.csv
    83542e3fe5f2b1224849445cf5cd3f081c221eb9a98ba0b8e6c0de301938107f  Prof_Text_csv.csv
    b410a7e94644a56de367e419446480c01584ad9428197874ef613cf0c581ae12  Sadv_Text_csv.csv

## hardcoded/ — the CG-6 level0 hardcoded-text table (1 file, 3,232 rows)

`HardcodedText_csv.csv` (SHA-256
`27f9242ced9866c9c42c1a07c4e7d2211b56693765912cdd038eb9ae6ae72e03`):
the scene-embedded strings of the 0.551 tree
(`Magi-Iki_Data/level0` + `sharedassets0.assets`) that live
outside the 18 CSVs, as a named table with one row per string and
its source key `(SourceFile, PathId, Class, FieldPath)`. Census:
level0 GameObject `m_Name` 2,119 / TextMesh `m_Text` 554 /
MonoBehaviour string leaves 388; sharedassets0.assets GameObject
146 / TextMesh 25 / MonoBehaviour 0. 1,075 unique texts, 0 empty.
Extraction route: fathom `expand_unity_monobehaviours` for the
MonoBehaviour leaves, plus an in-lane SerializedFile parser for
GameObject/TextMesh (the missing T5 rung; built in-lane and
validated byte-for-byte against fathom's proven level0 object
table, 8,620 objects). Reconciliation: a raw UTF-8 scan of level0
found 85 unique Japanese strings, 0 unattributed. Named
unreachable: the four refused MonoBehaviour classes (level0
path_ids 8527 Field, 8548 Adv, 8553 Save, 8555 Cal) are the T6
measurement limit, not CG-6. This file lives outside `csv/`
because the prove gate's declared asset population is exactly
the 18 census CSV tables plus the 9 S1 documents.

## csv/ (superseded 2026-12-25) — the S5-completed 0.470 tables (18 files, 5,273 data rows)

The S5 completion output of record: hatch
`~/workspace/maji-iki-build-20261219/s5-out/csv/`. The copies staged
here were taken from primo
`~/.local/share/pax/maji-s1-restore-20261219/data/csv/` and verified
sha256-identical to the hatch output of record, all 18 files:

    5ee9fa0b55128787296c91b6e313c36a075fb286cbc57c88dff2f279d0ac3140  Adv_Text_csv.csv
    cb4f5271526ecc9c14857dbc2168b4cd269fe2a09a49ccae8f1bd53fc7a1c75a  Fadv_Text_csv.csv
    f15767684c1c6bed4efd08c1679f3f81bb7904837f900ae00dee8416bbb82c28  Handbook_Text_csv.csv
    24a255f3012cd7b48e19b82d5e334d9812a3b5930e425a5fc9eb71b9ad30fa51  KabeMes_Text_csv.csv
    4b4b7a4b504dc8c096b33cfd06c84df0d2e182218042c6c8bed926675e128356  LocalText_csv.csv
    456c7ac40151ee7d1226ec5952ecb39252a9596f256dfc91fdc7739a1946268d  LvupSkill_Eichi_Text_csv.csv
    2c0fae0d56737af03db91f74a849a42b40352e9058b1eeefe9439423e3922dac  LvupSkill_Fetish_Text_csv.csv
    1101d9d8341d2c870541e146bada3579532b1aaf190f4023bcc4373a3a364011  LvupSkill_Hands_Text_csv.csv
    d53b5cf2a25b7e4f02ff04cbeabea67ed29c44facadcc983849a7da54c7a20b2  LvupSkill_Kaiseki_Text_csv.csv
    f1bfb196493569fa28bc915ef8f0a27614d30c675e73511350929022d6f0ee54  LvupSkill_Kinshoko_Text_csv.csv
    1fb28f038013e544a2aadbdb1c0896207d82dff17435e6f0c73fd5abd175b7af  LvupSkill_Map_Text_csv.csv
    8004049f1ee8d5bef42ea4bdde6ea20a8a1ab4c0e3d071d714e12169ace6b5db  LvupSkill_Menu_Text_csv.csv
    d099b1f6d8a3dc3ae409212c49fb4de2240be91598b11be99cf6166f1164363b  LvupSkill_Nyuyoku_Text_csv.csv
    58d926c805aabe003c78201e54ece6681f75e3180abc0d06244d0997fecaa39a  LvupSkill_Seiko_Text_csv.csv
    0605c421424506c41b169e5b4b685dd3c5b50aee2733bee041563e6d6bff0fec  LvupSkill_Suimin_Text_csv.csv
    3f62aa619a91674a7838b83bbc4f1c3acbe6c44011ecb740224709435fd336ad  Mes_Text_csv.csv
    174d311986b2329e0a7548b700882de523bb6a87b8a13a04017c9d31460e582d  Prof_Text_csv.csv
    0d4fce3cf60ecaf32d53fe7d4b6c98987680fd60d842e982dd4b10e707bab52f  Sadv_Text_csv.csv

## s1-in/ — the S1 frozen pose documents (9 files)

`import-report.json` and the four `reactions-*.json` are the S1
twin-run documents (copies of record: primo
`~/.local/share/pax/maji-s1-restore-20261219/s1-in/`). The four
`pose-*.json` are the mesh-geometry amendment of 2026-12-21
(sprite-part-mesh/1 folded into the pose documents; copies of record:
primo `~/.local/share/pax/maji-mesh-fold-20261221/out1/`, twin-run
identical to `out2/`). All nine files hash-match the `S1_FILE_HASHES`
pins in `tests/s4_gate.rs`, which re-verifies them on every run.
