#!/bin/sh
# torogao-rig-engine launcher (the user service runs this).
# State and tools live beside the deployed copy unless the
# environment overrides them. The service is the Rust binary
# `torogao-rig-engine` (crate crates/torogao-rig-engine),
# staged beside this script at deploy time; a PATH lookup is
# the fallback.
set -eu
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export TOROGAO_RIG_ENGINE_HOME="${TOROGAO_RIG_ENGINE_HOME:-$HERE}"
export TOROGAO_RIG_ENGINE_TOOLS="${TOROGAO_RIG_ENGINE_TOOLS:-$HERE/tools}"
if [ -x "$HERE/torogao-rig-engine" ]; then
  exec "$HERE/torogao-rig-engine"
fi
exec torogao-rig-engine
