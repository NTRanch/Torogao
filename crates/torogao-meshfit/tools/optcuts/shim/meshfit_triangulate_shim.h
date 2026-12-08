#pragma once

#include <Eigen/Core>

namespace meshfit {

// Drop-in replacement for the single call OptCuts makes to
// igl::triangle::triangulate (Scaffold.cpp), whose flags were "qYQ":
// constrained Delaunay triangulation of the scaffold PSLG, quality
// refinement toward a 20-degree minimum angle by interior Steiner
// points only (segments are never split), regions containing a hole
// point left untriangulated, quiet.
//
// Implemented by the estate's meshfit-triangulate crate (spade,
// MIT OR Apache-2.0) behind the C ABI in meshfit_triangulate.h —
// no Triangle code is used, linked, or shipped. See ../PATCHES.md,
// patch 3, and ../README.md for the resolution record.
void triangulate(const Eigen::MatrixXd& V, const Eigen::MatrixXi& E,
                 const Eigen::MatrixXd& H, Eigen::MatrixXd& V2,
                 Eigen::MatrixXi& F2);

} // namespace meshfit
