# Licence index for the vendored OptCuts tree

Every licence text below is vendored alongside the code it covers,
at the path given. This index is the map; the texts are the record.

| Component | Path in this tree | Licence | Text |
|---|---|---|---|
| OptCuts | `src/`, repository root files | MIT | `LICENSE.txt` |
| libigl 1.2.1 | `ext/libigl/include/` | MPL-2.0 (file-level) | `ext/libigl/LICENSE.md`, `ext/libigl/LICENSE.MPL2` |
| Eigen | `ext/libigl/external/eigen/` | MPL-2.0 (file-level) | `ext/libigl/external/eigen/COPYING.MPL2`, `COPYING.README` |
| GLFW 3.3 | `ext/libigl/external/glfw/` | zlib-style | `ext/libigl/external/glfw/LICENSE.md` |
| stb_image | `ext/libigl/external/stb_image/` | Public domain (dual MIT, per the header text) | licence text inline in `stb_image.h` / `stb_image_write.h` |
| glad | `ext/libigl/external/glad/` | No licence file in the upstream tree (generated loader; recorded as found — see the Study 1 report addendum) | — |
| meshfit-triangulate (estate) | `../triangulate/` | MIT (estate code) | `../triangulate/Cargo.toml` package metadata; spade dependency below |
| spade 2.15.1 (dependency of the above; not vendored as source — a pinned crates.io dependency, `=2.15.1`) | — | MIT OR Apache-2.0; the estate elects **MIT** | ships with the crate from crates.io |
| oneTBB | system library, not vendored | Apache-2.0 | system package |

Explicitly NOT in this tree (excluded by construction, verified by
the path census in the landing record): Triangle (non-commercial
licence — replaced, see PATCHES.md patch 3), CGAL and TetGen
(GPL), LIM and AntTweakBar (copyleft surface present in the upstream
clone but never compiled, linked, or included by the study build),
and libigl's `igl/copyleft/*` headers (zero in the include census).
