#!/usr/bin/env bash
# Build the K2 skin+deform Mojo kernel (crates/torogao-skin-deform).
# Pinned toolchain: Mojo 1.2.0 (2016d0cd), the venv at
# ~/.local/share/pax/mojo-ptx-20261127/venv on primo (override with
# $MOJO). One binary per GPU architecture — the compiler embeds
# SASS for a single --target-accelerator: sm_86 = RTX A6000,
# sm_89 = RTX 4070 Laptop.
#
# --fp-mode contract=off is LOAD-BEARING, pinned here on every
# build line: the compiler's default mode (contract=fast) fuses
# multiply-adds into FMAs and is a measured REJECT under the
# estate's bit-exactness law (torogao-mojo-ptx-20261127 record
# §4-5: 13,204 of 20,000 debug records differed on the splat
# witness). With contraction off, kernels built this way are
# bit-exact against their CPU references on both estate GPUs.
# Any Mojo upgrade re-runs the parity gate (README.md) before
# its binaries are used.
#
# The compiled binaries are local build outputs: gitignored,
# never shipped (licence note in README.md).
set -euo pipefail
cd "$(dirname "$0")"
MOJO="${MOJO:-$HOME/.local/share/pax/mojo-ptx-20261127/venv/bin/mojo}"
mkdir -p build
"$MOJO" build --fp-mode contract=off --target-accelerator sm_86 skin_deform.mojo -o build/skin_deform_sm86
"$MOJO" build --fp-mode contract=off --target-accelerator sm_89 skin_deform.mojo -o build/skin_deform_sm89
echo "built: build/skin_deform_sm86 build/skin_deform_sm89"
