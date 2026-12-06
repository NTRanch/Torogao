# Patches carried by this vendored tree

Canon pin: OptCuts `liminchen/OptCuts` @
`cd2302671af7954f263b0ea93d8419aa943d54be`. The vendored files are
the study clone's working tree at that pin, restricted to the
consumed set (the translation units and headers the study build
actually compiled/included, taken mechanically from the build's
dependency files; see README.md). The study applied three patches;
this file records how each is carried here.

## Patch 1 — system oneTBB (ABSORBED, not vendored)

Study change: `cmake/OptCutsDependencies.cmake` in the clone was
modified to resolve TBB via `find_package(TBB QUIET)` against the
system oneTBB instead of building the bundled copy.

Carried here by construction: upstream's `cmake/` tree is not part
of the consumed set and is not vendored. The estate `CMakeLists.txt`
in this directory does `find_package(TBB REQUIRED)` against the
system oneTBB directly. No TBB source ships in this tree.

## Patch 2 — Eigen Transpositions.h Clang fix (INHERITED in the copy)

Study change: in the bundled Eigen,
`Eigen/src/Core/Transpositions.h` line 387, `trt.derived()` →
`trt` (the `.derived()` call does not compile under Clang 23).

The vendored copy was taken from the study clone's working tree, so
the fix is already in the vendored file — verified mechanically:
vendored `ext/libigl/external/eigen/Eigen/src/Core/Transpositions.h`
sha256 `4b0a6fac4718fe1d06cb7eaf3a619b4aadc4766b7fdc4a68d2fcbf23a404260e`,
byte-identical to the study clone's patched file, and the clone's
`git status` shows exactly patches 1–2 as its working-tree
modifications.

## Patch 3 — Triangle excision (ESTATE patch, new)

The study's patch 3 was build-invocation only (pip-venv CMake
3.27.9 + Clang 23, `-std=c++14`); the estate build keeps Clang and
C++14 but uses the system CMake, since the estate `CMakeLists.txt`
needs nothing version-specific (upstream GLFW's own CMake, which
required the older CMake, is not used). Named deviation, no
behavioural content.

The Triangle replacement is also recorded as patch 3, the estate's
own patch to the vendored sources:

- `src/Scaffold.cpp`: `#include <igl/triangle/triangulate.h>` →
  `#include "meshfit_triangulate_shim.h"`, and the call
  `igl::triangle::triangulate(UV_bnds, E, H, "qYQ", airMesh.V, airMesh.F)`
  → `meshfit::triangulate(UV_bnds, E, H, airMesh.V, airMesh.F)`.
  These are the only two edited lines in the vendored OptCuts
  sources.
- `shim/meshfit_triangulate_shim.{h,cpp}` (new, estate, MIT):
  implements exactly the `"qYQ"` semantics over the C ABI of
  `../triangulate` (the `meshfit-triangulate` crate: spade 2.15.1,
  MIT OR Apache-2.0, estate elects MIT; quality refinement toward
  Triangle's bare-`-q` 20-degree default, constraint edges never
  split per `-Y`, hole points honoured).
- Excluded by construction (present in the upstream clone, NOT in
  this tree): `external/triangle/triangle.c`, `triangle.h`,
  `include/igl/triangle/triangulate.{cpp,h}` — and the whole
  GPL/AGPL surface (CGAL, TetGen, LIM, AntTweakBar). The exclusion
  is verified mechanically in the landing record (path census of
  this tree: zero matches).

Why Triangle had to go: Triangle 1.6 is distributed under a
non-commercial licence ("you may not sell or include this product
in a product for sale without a licence"), incompatible with
shipping OptCuts inside torogao. The runtime-need census (landing
record) proved `igl::triangle::triangulate` IS on the executed
unwrap path — `Optimizer` constructs `Scaffold` with scaffolding
enabled in the study configuration, and the Scaffold constructor
calls it unconditionally — so exclusion-by-non-use (route (a)) was
not available and the replacement (route (b)) was built.

## Build-level note: EIGEN_MPL2_ONLY (tried, reverted)

`EIGEN_MPL2_ONLY` was tried as a build-level licence guard (the
study build did not define it; it only removes code paths). It
does not work with libigl 1.2.1: `igl::min_quad_with_fixed`
compiles its LDLT solver member out under the define and the
build fails with `no member named 'ldlt' in
'igl::min_quad_with_fixed_data<double>'` (min_quad_with_fixed.cpp:458;
reproduced 2026-12-05 on the vendored tree). Reverted to the
study-identical configuration. Eigen licence hygiene rests on the
consumed-set census instead: the Eigen headers in this tree are
exactly the ones the study build included (mechanically, from its
dependency files), and Eigen is MPL-2.0 at file level.
