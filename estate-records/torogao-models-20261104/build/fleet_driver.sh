#!/bin/bash
# Torogao cast models — fleet driver (primo). Sequential, nice'd.
# Per girl: build -> gate (a) -> gate (c) -> neutral anim -> arc anim
# -> mp4 + replay proof. Prima's rig is already built+gated; her
# anim/clip steps are included via the ALL list with SKIP_BUILD.
B=/home/phaedrus/.cache/azoth/blender-official/blender-5.2.3-linux-x64/blender
R=$HOME/.local/share/pax/torogao-models-20261104
TB=$HOME/.local/share/pax/torogao-baseline-9c9601c/target/debug/torogao
PACKS=$HOME/.local/share/pax/torogao-baseline-9c9601c/packs
BL="nice -n 10 timeout --kill-after=10s 1800s $B -b -Y --factory-startup --offline-mode -noaudio -t 4 --python-exit-code 1"

mkdir -p $R/replay-proof
cp -r $R/build/replay-proof/* $R/replay-proof/ 2>/dev/null
if [ ! -x $R/replay-proof/target/release/replay-proof ]; then
  (cd $R/replay-proof && cargo build --release > build.log 2>&1)
fi
RP=$R/replay-proof/target/release/replay-proof

run_girl() {
  g=$1
  d=$R/$g
  mkdir -p $d/evidence
  cp $R/build/build_character.py $R/build/gate_fleet.py $R/build/gate_torogao.py \
     $R/build/${g}_spec.json $d/ 2>/dev/null
  if [ ! -f $d/$g.glb ]; then
    $BL -P $d/build_character.py -- $d ${g}_spec.json > $d/build.log 2>&1
    echo "build rc=$?" >> $d/status.txt
  fi
  if [ ! -f $d/evidence/gate_blender.json ]; then
    $BL -P $d/gate_fleet.py -- $d > $d/gatea.log 2>&1
    echo "gatea rc=$?" >> $d/status.txt
    TOROGAO_PACKS_DIR=$PACKS python3 $d/gate_torogao.py $TB $d/$g.glb \
      $d/expression-map.json $d/evidence/gate_torogao.json > $d/gatec.log 2>&1
    echo "gatec rc=$?" >> $d/status.txt
  fi
  for kind in neutral arc; do
    out=$d/anim-$kind
    if [ ! -f $out/anim_gate.json ]; then
      $BL -P $R/build/anim.py -- $d $R/build/shows/$g-$kind.json $out \
        > $d/anim-$kind.log 2>&1
      echo "anim-$kind rc=$?" >> $d/status.txt
    fi
    if [ -d $out/frames ] && [ ! -f $out/$g-$kind.mp4 ]; then
      ffmpeg -y -loglevel error -framerate 24 -i $out/frames/f_%04d.png \
        -c:v libx264 -pix_fmt yuv420p -crf 18 -movflags +faststart \
        $out/$g-$kind.mp4 >> $d/status.txt 2>&1
      echo "ffmpeg-$kind rc=$?" >> $d/status.txt
    fi
    if [ ! -f $out/replay-proof.json ]; then
      python3 $R/build/gen_clip.py $R/build/shows/$g-$kind.json $d/$g.glb \
        $out/$g > $out/gen_clip.log 2>&1
      $RP $out/$g.clip.json $out/$g-skeleton.json $out/$g-channels.json \
        > $out/replay-proof.json 2>&1
      echo "replay-$kind rc=$?" >> $d/status.txt
    fi
  done
  echo "GIRL-DONE $g" >> $R/fleet-progress.txt
}

for g in prima yui alma sloane lux piper; do
  run_girl $g
done
echo done > $R/fleet.done
