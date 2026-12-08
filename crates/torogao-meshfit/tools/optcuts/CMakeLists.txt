# Estate build for the vendored OptCuts stage binary.
#
# See README.md (provenance and the consumed-set definition),
# PATCHES.md (the study patches and how each is carried here), and
# LICENSES.md (licence index). Differences from upstream's build:
# system oneTBB (study patch 1, absorbed — upstream's cmake/ tree is
# not vendored), no CGAL/TetGen/LIM/AntTweakBar surface (excluded by
# construction: those sources are not in this tree), and Triangle is
# replaced by the estate meshfit-triangulate crate (patch 3).
cmake_minimum_required(VERSION 3.20)
project(meshfit_optcuts C CXX)

set(CMAKE_CXX_STANDARD 14)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

set(ROOT ${CMAKE_CURRENT_SOURCE_DIR})
set(IGL ${ROOT}/ext/libigl)
set(EIGEN_DIR ${IGL}/external/eigen)
set(GLAD_DIR ${IGL}/external/glad)
set(GLFW_DIR ${IGL}/external/glfw)
set(STB_DIR ${IGL}/external/stb_image)

find_package(TBB REQUIRED)
find_package(OpenGL REQUIRED)
find_package(X11 REQUIRED)
find_package(Threads REQUIRED)

# --- Triangle replacement (patch 3): Rust staticlib from the sibling
# crate; build.sh builds it before invoking CMake.
set(TRIANGULATE_LIB
    ${ROOT}/../triangulate/target/release/libmeshfit_triangulate.a)
if(NOT EXISTS ${TRIANGULATE_LIB})
  message(FATAL_ERROR
    "libmeshfit_triangulate.a not found — build via build.sh, which "
    "builds the triangulate crate first.")
endif()

# --- GLFW 3.3, X11 only: exactly the translation units the study
# build consumed (mechanical .d-file census; see the landing record).
set(_GLFW_X11 1)
configure_file(${GLFW_DIR}/src/glfw_config.h.in
               ${CMAKE_BINARY_DIR}/glfw/glfw_config.h @ONLY)
add_library(glfw STATIC
  ${GLFW_DIR}/src/context.c
  ${GLFW_DIR}/src/egl_context.c
  ${GLFW_DIR}/src/glx_context.c
  ${GLFW_DIR}/src/init.c
  ${GLFW_DIR}/src/input.c
  ${GLFW_DIR}/src/linux_joystick.c
  ${GLFW_DIR}/src/monitor.c
  ${GLFW_DIR}/src/osmesa_context.c
  ${GLFW_DIR}/src/posix_thread.c
  ${GLFW_DIR}/src/posix_time.c
  ${GLFW_DIR}/src/vulkan.c
  ${GLFW_DIR}/src/window.c
  ${GLFW_DIR}/src/x11_init.c
  ${GLFW_DIR}/src/x11_monitor.c
  ${GLFW_DIR}/src/x11_window.c
  ${GLFW_DIR}/src/xkb_unicode.c)
target_include_directories(glfw PUBLIC ${GLFW_DIR}/include
                           PRIVATE ${CMAKE_BINARY_DIR}/glfw ${GLFW_DIR}/src)
target_compile_definitions(glfw PRIVATE _GLFW_USE_CONFIG_H)

# --- glad (generated loader; no licence file in the upstream tree,
# see LICENSES.md)
add_library(glad STATIC ${GLAD_DIR}/src/glad.c)
target_include_directories(glad PUBLIC ${GLAD_DIR}/include)

# --- the OptCuts binary: the eight translation units the study
# build compiled, the shim, and the two libigl helper units it
# consumed (writePNG, igl_stb_image). libigl is header-only in this
# configuration, as in the study build.
add_executable(OptCuts_bin
  ${ROOT}/src/main.cpp
  ${ROOT}/src/Optimizer.cpp
  ${ROOT}/src/TriMesh.cpp
  ${ROOT}/src/Scaffold.cpp
  ${ROOT}/src/Energy/Energy.cpp
  ${ROOT}/src/Energy/SymDirichletEnergy.cpp
  ${ROOT}/src/Utils/IglUtils.cpp
  ${ROOT}/src/LinSysSolver/EigenLibSolver.cpp
  ${ROOT}/shim/meshfit_triangulate_shim.cpp
  ${STB_DIR}/igl_stb_image.cpp)
# (igl/png/writePNG.cpp is in the consumed census as a textual
# inclusion of its header in this header-only configuration, not as
# a translation unit; compiling it standalone double-defines it.)
target_include_directories(OptCuts_bin PRIVATE
  ${ROOT}/src
  ${ROOT}/src/Energy
  ${ROOT}/src/Utils
  ${ROOT}/src/LinSysSolver
  ${ROOT}/src/UnitTest
  ${ROOT}/shim
  ${ROOT}/../triangulate/include
  ${IGL}/include
  ${EIGEN_DIR}
  ${STB_DIR})
# NOTE: EIGEN_MPL2_ONLY is deliberately NOT defined here. It was
# tried first (it only removes code paths), but libigl 1.2.1's
# igl::min_quad_with_fixed compiles its LDLT solver member out
# under it and the build fails (`no member named 'ldlt'`); the
# study build did not define it either. Eigen licence hygiene
# rests on the consumed-set census instead: the Eigen headers in
# this tree are exactly the ones the study build included, and
# Eigen is MPL-2.0 at file level. See PATCHES.md.
target_link_libraries(OptCuts_bin PRIVATE
  TBB::tbb
  glfw
  glad
  OpenGL::GL
  ${TRIANGULATE_LIB}
  X11::X11
  Threads::Threads
  dl
  rt
  m)
