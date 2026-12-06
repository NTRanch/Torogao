/* meshfit_triangulate — C ABI for the estate triangulation stage.
 *
 * Reimplements the semantics of Shewchuk's Triangle as invoked by
 * OptCuts through igl::triangle::triangulate with flags "qYQ":
 *   - constrained Delaunay triangulation of a planar straight-line
 *     graph (points V, segments E),
 *   - regions containing a hole point H are left untriangulated,
 *     as is everything outside the segment-bounded region,
 *   - quality refinement: no angle below 20 degrees (bare "-q"),
 *     pursued by interior Steiner points only — segments are never
 *     split (the "-Y" prohibition),
 *   - quiet.
 * The engine is spade (MIT OR Apache-2.0; MIT elected), not Triangle:
 * no Triangle code is used, linked, or shipped. See
 * tools/optcuts/PATCHES.md patch 3 and the landing record.
 *
 * Output vertex order: all input points first, in input order
 * (duplicates included, at their input positions), then Steiner
 * points in insertion order. Output faces are counter-clockwise.
 *
 * Returns 0 on clean success; 1 on success with anomalies (skipped
 * conflicting segments, an unlocatable hole point, or an incomplete
 * refinement) with the anomaly count in *out_anomalies; a negative
 * value on hard error (outputs untouched). On success *out_v owns
 * *out_nv * 2 doubles and *out_f owns *out_nf * 3 int32_t; release
 * both with meshfit_triangulate_free.
 */
#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

int32_t meshfit_triangulate(const double *v, size_t nv,
                            const int32_t *e, size_t ne,
                            const double *h, size_t nh,
                            double **out_v, size_t *out_nv,
                            int32_t **out_f, size_t *out_nf,
                            size_t *out_anomalies);

void meshfit_triangulate_free(double *v, size_t nv, int32_t *f, size_t nf);

#ifdef __cplusplus
}
#endif
