# torogao-partfit

Registration of AI-split illustration parts against their source
illustration. A layer split emits parts at mismatched scales and
positions; this crate recovers each part's placement — a
similarity transform (scale, rotation, translation) onto the
source — and measures the residual error of the placement, per
part.

Method (clean-room; the technique as described in the Live2D-like
census, hatch `live2d-like-census-20261225`):

1. An FFT error map scores every translation at which the part
   lies fully inside the source, in one pass, evaluated over a
   ladder of part scales; every rung's best placement is a
   candidate seed.
2. A median-error coordinate descent over (scale, rotation,
   translation) refines the placement from every candidate, so
   part pixels that are occluded in the source cannot drag the
   fit; the reported residual is the median plus a
   silhouette-boundary term, so a part parked inside a flat
   region cannot fake a clean fit.
3. Landmark placement (closed-form similarity least squares)
   covers parts that are mostly occluded in the source — the face
   under the hair, placed from both eyes and the mouth.

Surfaces: the library (`torogao_partfit`) for code, and the
`torogao-partfit` binary for by-hand use:

```
torogao-partfit <source.png> <part.png> [more parts...] [--cap 0.10] [--landmarks <file>]
```

Standalone-gated crate (own workspace, own gate), on the
torogao-accel precedent:

```
cargo test --release
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Torogao carries its own implementation of the method; no code is
shared with lumen's equivalent crate.
