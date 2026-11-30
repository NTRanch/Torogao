#!/bin/bash
# D-1001 rebuild 3 — primo driver. Sequential, nice'd, one girl at a
# time. Usage:
#   rebuild3_driver.sh pilot   -> Prima phase 1 only
#   rebuild3_driver.sh phase1  -> all six, phase 1 (build, gates,
#                                 hairline, neutral anim + mp4)
#   rebuild3_driver.sh arcs    -> all six, phase 2 (arc anim + mp4,
#                                 clip export, replay proof)
B=/home/phaedrus/.cache/azoth/blender-official/blender-5.2.3-linux-x64/blender
R=$HOME/.local/share/pax/torogao-models-20261104-r3
TB=$HOME/.local/share/pax/torogao-baseline-9c9601c/target/debug/torogao
PACKS=$HOME/.local/share/pax/torogao-baseline-9c9601c/packs
BL="nice -n 10 timeout --kill-after=10s 1800s $B -b -Y --factory-startup --offline-mode -noaudio -t 4 --python-exit-code 1"

prep_replay() {
  mkdir -p $R/replay-proof
  cp -r $R/build/replay-proof/* $R/replay-proof/ 2>/dev/null
  if [ ! -x $R/replay-proof/target/release/replay-proof ]; then
    (cd $R/replay-proof && cargo build --release > build.log 2>&1)
  fi
}

phase1_girl() {
  g=$1
  d=$R/$g
  mkdir -p $d/evidence $d/evidence-v3 $d/evidence-v2ref
  cp $R/build/build_character.py $R/build/gate_fleet.py $R/build/gate_torogao.py \
     $R/build/hairline_gate.py $R/build/${g}_spec.json $d/ 2>/dev/null
  cp $R/build/expression-map.json $R/build/param-map.json $d/ 2>/dev/null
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
  if [ ! -f $d/evidence-v3/hairline_metric.json ]; then
    $BL -P $R/build/hairline_gate.py -- $d/$g.blend $d/${g}_spec.json \
      $d/evidence-v3 > $d/hairline-v3.log 2>&1
    echo "hairline-v3 rc=$?" >> $d/status.txt
  fi
  if [ ! -f $d/evidence-v2ref/hairline_metric.json ]; then
    $BL -P $R/build/hairline_gate.py -- $R/v2ref/$g/$g.blend \
      $d/${g}_spec.json $d/evidence-v2ref > $d/hairline-v2.log 2>&1
    echo "hairline-v2 rc=$?" >> $d/status.txt
  fi
  out=$d/anim-neutral
  if [ ! -f $out/anim_gate.json ]; then
    $BL -P $R/build/anim.py -- $d $R/build/shows/$g-neutral.json $out \
      > $d/anim-neutral.log 2>&1
    echo "anim-neutral rc=$?" >> $d/status.txt
  fi
  if [ -d $out/frames ] && [ ! -f $out/$g-neutral.mp4 ]; then
    ffmpeg -y -loglevel error -framerate 24 -i $out/frames/f_%04d.png \
      -c:v libx264 -pix_fmt yuv420p -crf 18 -movflags +faststart \
      $out/$g-neutral.mp4 >> $d/status.txt 2>&1
    echo "ffmpeg-neutral rc=$?" >> $d/status.txt
  fi
  echo "PHASE1-DONE $g" >> $R/progress.txt
}

arc_girl() {
  g=$1
  d=$R/$g
  RP=$R/replay-proof/target/release/replay-proof
  out=$d/anim-arc
  if [ ! -f $out/anim_gate.json ]; then
    $BL -P $R/build/anim.py -- $d $R/build/shows/$g-arc.json $out \
      > $d/anim-arc.log 2>&1
    echo "anim-arc rc=$?" >> $d/status.txt
  fi
  if [ -d $out/frames ] && [ ! -f $out/$g-arc.mp4 ]; then
    ffmpeg -y -loglevel error -framerate 24 -i $out/frames/f_%04d.png \
      -c:v libx264 -pix_fmt yuv420p -crf 18 -movflags +faststart \
      $out/$g-arc.mp4 >> $d/status.txt 2>&1
    echo "ffmpeg-arc rc=$?" >> $d/status.txt
  fi
  for kind in neutral arc; do
    o=$d/anim-$kind
    if [ ! -f $o/replay-proof.json ]; then
      python3 $R/build/gen_clip.py $R/build/shows/$g-$kind.json $d/$g.glb \
        $o/$g > $o/gen_clip.log 2>&1
      $RP $o/$g.clip.json $o/$g-skeleton.json $o/$g-channels.json \
        > $o/replay-proof.json 2>&1
      echo "replay-$kind rc=$?" >> $d/status.txt
    fi
  done
  echo "ARC-DONE $g" >> $R/progress.txt
}

case "$1" in
  pilot)
    phase1_girl prima
    echo done > $R/pilot.done
    ;;
  phase1)
    for g in prima yui alma sloane lux piper; do phase1_girl $g; done
    echo done > $R/phase1.done
    ;;
  arcs)
    prep_replay
    for g in prima yui alma sloane lux piper; do arc_girl $g; done
    echo done > $R/arcs.done
    ;;
esac
