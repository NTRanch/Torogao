# Maji_Iki gate fixtures

Tracked test fixtures for the `torogao-maji-iki-core` gate battery
(s3_gate, s4_gate, prove_gate). Until 2026-12-25 these gates read a
seat-local `data/csv` + `s1-in` tree at the workspace root that was
never tracked in git, so every clean clone failed them. The fixtures
below are the data of record, verified byte-for-byte before landing;
the `MAJI_IKI_CSV_DIR` / `MAJI_IKI_S1_DIR` environment overrides still
win over these defaults for seats holding live data.

## csv/ — the S5-completed tables (18 files, 5,273 data rows)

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
