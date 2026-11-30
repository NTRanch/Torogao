#!/bin/bash
# D-1001 rebuild 3 — Yui re-render with the build-2 lift restored.
# anim.py argv order is: GDIR SHOWP OUTNAME, run from inside the girl dir.
set -u
R=~/.local/share/pax/torogao-models-20261104-r3
BL=/home/phaedrus/.cache/azoth/blender-official/blender-5.2.3-linux-x64/blender
TORO=~/.local/share/pax/torogao-baseline-9c9601c
cd "$R/yui" || exit 1
rm -rf anim-neutral anim-arc
for kind in neutral arc; do
  nice -n 10 "$BL" -b "$R/yui/yui.blend" --python "$R/build/anim.py" --python-expr "RUN=True" -- \
    "$R/yui" "$R/build/yui-$kind-show-lifted.json" "anim-$kind" \
    > "$R/yui/anim-$kind.log" 2>&1
  echo "anim-$kind blender_rc=$? frames=$(ls anim-$kind/frames 2>/dev/null | wc -l)" >> "$R/yui/status-fix.txt"
  ffmpeg -y -v error -framerate 24 -i "anim-$kind/frames/f_%04d.png" \
    -c:v libx264 -pix_fmt yuv420p -crf 17 "yui-$kind.mp4" \
    > "$R/yui/ffmpeg-$kind-fix.log" 2>&1
  echo "ffmpeg-$kind rc=$?" >> "$R/yui/status-fix.txt"
  python3 "$R/build/gen_clip.py" "$R/build/yui-$kind-show-lifted.json" \
    "$R/yui/yui.glb" "$R/yui/anim-$kind/yui" > "$R/yui/anim-$kind/gen_clip.log" 2>&1
  echo "genclip-$kind rc=$?" >> "$R/yui/status-fix.txt"
  python3 "$TORO/packs/torogao-motion-clip/tools/proof_replay.py" \
    --clip "$R/yui/anim-$kind/yui.clip.json" --skeleton "$R/yui/anim-$kind/yui-skeleton.json" \
    --out "$R/yui/anim-$kind/replay-proof.json" > "$R/yui/anim-$kind/replay.log" 2>&1
  echo "replay-$kind rc=$?" >> "$R/yui/status-fix.txt"
done
echo "YUI-FIX2-DONE" >> "$R/progress.txt"
