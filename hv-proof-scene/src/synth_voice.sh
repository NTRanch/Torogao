#!/usr/bin/env bash
# HV proof scene — Prima voice lines via the ADMITTED clone route:
# ZONOS3-Mini ggml, Design-C speaker embedding (D-1485), seed 42.
# Files only; nothing is played (audio silence rule).
set -u
W=/home/phaedrus/.local/share/pax/hv-proof-scene-20261129/wt/hv-proof-scene
GGML=/home/phaedrus/.local/share/pax/prima-voice-pack-20261113/zonos3-repo/servers/ggml
EMB=/home/phaedrus/.local/share/pax/prima-voice-pack-20261113/zonos/emb-C.npy
cd "$GGML" || exit 1
declare -a LINES=(
  "I know exactly how this works, Lux. It does not work on me."
  "I read the whole syllabus. Twice. I am completely immune."
  "Still... not... working..."
  "Yes. I am listening now."
)
for i in 1 2 3 4; do
  out="$W/audio/prima-line-$i.wav"
  if [ -s "$out" ]; then echo "skip $out"; continue; fi
  ./build/zonos3-cli gguf/backbone-ptq.gguf --tts "${LINES[$((i-1))]}" "$out" \
    --speaker-embedding "$EMB" --seed 42 || exit 1
  echo "wrote $out"
done
echo VOICE-DONE
