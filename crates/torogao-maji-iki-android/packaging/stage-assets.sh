#!/usr/bin/env bash
# Stage the Maji_Iki verification build's APK assets:
# the play data of record (csv + s1 + mesh-bounds from the
# campaign bank), the decoded texture PNG tree (the player's
# MAJI_IKI_TEX_DIR default holding, PNG files only, relative
# paths preserved), and the player's first-choice font
# (IBM Plex Sans JP, the desktop build's own pick).
# Output: packaging/assets-stage/{maji-data/**,maji-assets.txt}
set -euo pipefail
PKG="crates/torogao-maji-iki-android/packaging"
STAGE="$PKG/assets-stage"
DATA="$HOME/.local/share/preservation/p-primo-maji-play-data-campaign-20261225"
TEX="/mnt/bulk2/originals/Maji_Iki/art-0551-decoded/sprites-0551"
FONT="/usr/share/fonts/TTF/IBMPlexSansJP-Regular.ttf"

rm -rf "$STAGE"
mkdir -p "$STAGE/maji-data/tex"
cp -r "$DATA/csv" "$STAGE/maji-data/csv"
cp -r "$DATA/s1" "$STAGE/maji-data/s1"
cp -r "$DATA/mesh-bounds" "$STAGE/maji-data/mesh-bounds"
# The bank is read-only (E-22 hardening) and cp -r carries those
# modes into the stage; make the staged copies writable so the
# next run can clean the stage up. The bank itself is untouched.
chmod -R u+w "$STAGE/maji-data/csv" "$STAGE/maji-data/s1" "$STAGE/maji-data/mesh-bounds"
(cd "$TEX" && find . -name '*.png' -print0) | while IFS= read -r -d '' f; do
    mkdir -p "$STAGE/maji-data/tex/$(dirname "$f")"
    cp "$TEX/$f" "$STAGE/maji-data/tex/$f"
done
cp "$FONT" "$STAGE/maji-data/font.ttf"
(cd "$STAGE" && find maji-data -type f | LC_ALL=C sort > maji-assets.txt)
echo "staged files: $(wc -l < "$STAGE/maji-assets.txt")"
du -sh "$STAGE"
echo "STAGE-DONE"
