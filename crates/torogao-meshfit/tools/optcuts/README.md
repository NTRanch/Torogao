# Vendored OptCuts — the meshfit unwrap stage binary

This tree vendors the consumed set of
[OptCuts](https://github.com/liminchen/OptCuts) @
`cd2302671af7954f263b0ea93d8419aa943d54be` (MIT) as the binary
behind torogao-meshfit's `unwrap` stage (`meshfit unwrap`, in
`crates/torogao-meshfit/src/unwrap.rs`).

## What "consumed set" means

The study build (Study 1, blender-plugins studies, 2026-12-05)
compiled OptCuts on primo; the vendored files are exactly the
sources and headers that build consumed — 8 OptCuts translation
units, the libigl headers they include (header-only configuration),
the bundled Eigen/GLFW/glad/stb_image files they pull in — taken
mechanically from the build's dependency (`.d`) files, plus the
licence texts in LICENSES.md. 549 files, ~5.9 MB. Everything else
in the upstream clone — including its GPL/AGPL surface (CGAL,
TetGen, LIM, AntTweakBar) and Triangle — is not here; see
PATCHES.md for the Triangle resolution and LICENSES.md for the
licence map.

## Build

```sh
./build.sh        # cargo-builds ../triangulate, then CMake here
# → build/OptCuts_bin
```

Requirements: Rust (cargo), CMake, Clang, system oneTBB, OpenGL and
X11 development libraries. The viewer code is compiled in (as in
the study build) but the stage only ever runs the binary headless
(mode 100).

## Run

Do not invoke the binary directly; use the stage, which validates
and splits the input, invokes the binary per connected component,
and merges the results:

```sh
meshfit unwrap <in.obj> <out.obj>
```

The stage finds the binary via `$TOROGAO_MESHFIT_OPTCUTS` or at
`tools/optcuts/build/OptCuts_bin` relative to this crate.
