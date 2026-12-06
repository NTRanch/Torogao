#include "meshfit_triangulate_shim.h"

#include "meshfit_triangulate.h"

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <vector>

namespace meshfit {

void triangulate(const Eigen::MatrixXd& V, const Eigen::MatrixXi& E,
                 const Eigen::MatrixXd& H, Eigen::MatrixXd& V2,
                 Eigen::MatrixXi& F2) {
    std::vector<double> v(static_cast<size_t>(V.rows()) * 2);
    for (Eigen::Index i = 0; i < V.rows(); ++i) {
        v[2 * static_cast<size_t>(i)] = V(i, 0);
        v[2 * static_cast<size_t>(i) + 1] = V(i, 1);
    }
    std::vector<std::int32_t> e(static_cast<size_t>(E.rows()) * 2);
    for (Eigen::Index i = 0; i < E.rows(); ++i) {
        e[2 * static_cast<size_t>(i)] = static_cast<std::int32_t>(E(i, 0));
        e[2 * static_cast<size_t>(i) + 1] = static_cast<std::int32_t>(E(i, 1));
    }
    std::vector<double> h(static_cast<size_t>(H.rows()) * 2);
    for (Eigen::Index i = 0; i < H.rows(); ++i) {
        h[2 * static_cast<size_t>(i)] = H(i, 0);
        h[2 * static_cast<size_t>(i) + 1] = H(i, 1);
    }

    double* outV = nullptr;
    std::size_t outNV = 0;
    std::int32_t* outF = nullptr;
    std::size_t outNF = 0;
    std::size_t anomalies = 0;
    const int rc = meshfit_triangulate(
        v.data(), static_cast<std::size_t>(V.rows()), e.data(),
        static_cast<std::size_t>(E.rows()), h.data(),
        static_cast<std::size_t>(H.rows()), &outV, &outNV, &outF, &outNF,
        &anomalies);
    if (rc < 0 || outV == nullptr) {
        // Fail hard, as the upstream Triangle path did on bad input
        // (it printed and exited); a scaffold built on a silently
        // wrong triangulation would corrupt the optimization.
        std::fprintf(stderr,
                     "meshfit::triangulate: hard failure (rc=%d), aborting\n",
                     rc);
        std::abort();
    }
    if (anomalies > 0) {
        std::fprintf(stderr,
                     "meshfit::triangulate: warning: %zu anomalies (skipped "
                     "segments / unlocatable holes / incomplete refinement)\n",
                     anomalies);
    }

    V2.resize(static_cast<Eigen::Index>(outNV), 2);
    for (std::size_t i = 0; i < outNV; ++i) {
        V2(static_cast<Eigen::Index>(i), 0) = outV[2 * i];
        V2(static_cast<Eigen::Index>(i), 1) = outV[2 * i + 1];
    }
    F2.resize(static_cast<Eigen::Index>(outNF), 3);
    for (std::size_t i = 0; i < outNF; ++i) {
        F2(static_cast<Eigen::Index>(i), 0) = outF[3 * i];
        F2(static_cast<Eigen::Index>(i), 1) = outF[3 * i + 1];
        F2(static_cast<Eigen::Index>(i), 2) = outF[3 * i + 2];
    }
    meshfit_triangulate_free(outV, outNV, outF, outNF);
}

} // namespace meshfit
