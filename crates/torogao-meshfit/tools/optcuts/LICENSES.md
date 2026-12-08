# Licence index for the vendored OptCuts tree

Every licence text below is vendored alongside the code it covers,
at the path given. This index is the map; the texts are the record.

| Component | Path in this tree | Licence | Text |
|---|---|---|---|
| OptCuts | `src/`, repository root files | MIT | `LICENSE.txt` |
| libigl 1.2.1 | `ext/libigl/include/` | MPL-2.0 (file-level) | `ext/libigl/LICENSE.md`, `ext/libigl/LICENSE.MPL2` |
| Eigen | `ext/libigl/external/eigen/` | MPL-2.0 (file-level); two files carry LGPL-2.1-or-later portions — see the LGPL note below | `ext/libigl/external/eigen/COPYING.MPL2`, `COPYING.README`, `COPYING.LGPL` |
| GLFW 3.3 | `ext/libigl/external/glfw/` | zlib-style | `ext/libigl/external/glfw/LICENSE.md` |
| stb_image | `ext/libigl/external/stb_image/` | Public domain (dual MIT, per the header text) | licence text inline in `stb_image.h` / `stb_image_write.h` |
| glad | `ext/libigl/external/glad/` | No licence file in the upstream tree (generated loader; recorded as found — see the Study 1 report addendum) | — |
| meshfit-triangulate (estate) | `../triangulate/` | MIT (estate code) | `../triangulate/Cargo.toml` package metadata; spade dependency below |
| spade 2.15.1 (dependency of the above; not vendored as source — a pinned crates.io dependency, `=2.15.1`) | — | MIT OR Apache-2.0; the estate elects **MIT** | ships with the crate from crates.io |
| oneTBB | system library, not vendored | Apache-2.0 | system package |

## LGPL-2.1-or-later portions inside Eigen (notice added 2026-12-07)

Two files in the Eigen subset carry third-party portions under the
GNU Lesser General Public License, version 2.1 or (at the recipient's
option) any later version. Both are compiled into `OptCuts_bin` (the
LDL path is load-bearing in the solver):

| File | Portion | Attribution |
|---|---|---|
| `ext/libigl/external/eigen/Eigen/src/OrderingMethods/Amd.h` | AMD ordering routine, adapted from the CSparse library | © Timothy A. Davis (CSparse, 2006) |
| `ext/libigl/external/eigen/Eigen/src/SparseCholesky/SimplicialCholesky_impl.h` | LDL factorisation functions, adapted from the LDL library | © Timothy A. Davis (LDL, 2005) |

The full LGPL-2.1 text is vendored at
`ext/libigl/external/eigen/COPYING.LGPL` (sha256
`dc626520dcd53a22f727af3ee42c770e56c97a64fe3adb063799d8ab032fe551`,
byte-identical to the canonical FSF text as distributed upstream by
Eigen). The remainder of the Eigen subset is MPL-2.0 at file level,
as indexed in the table above.

Basis of record: `OptCuts_bin` is an internal build tool and is not
distributed in any product; the LGPL obligations for these two
portions are discharged by this notice-keeping — the licence text
vendored in-tree and the covered files named here — under the
Owner's accept-with-obligations ruling of 2026-12-07. (A third file
sometimes suspected, `Eigen/src/IterativeLinearSolvers/
IncompleteLUT.h`, is not LGPL-covered: it is MPL-2.0 with a
documented relicense permission from the SPARSKIT author.)

Explicitly NOT in this tree (excluded by construction, verified by
the path census in the landing record): Triangle (non-commercial
licence — replaced, see PATCHES.md patch 3), CGAL and TetGen
(GPL), LIM and AntTweakBar (copyleft surface present in the upstream
clone but never compiled, linked, or included by the study build),
and libigl's `igl/copyleft/*` headers (zero in the include census).
