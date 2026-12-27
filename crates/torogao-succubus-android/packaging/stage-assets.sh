#!/usr/bin/env bash
# Stage the Delilah verification build's bundled data into
# packaging/assets-stage (the maji shell's stage-assets.sh
# shape). Sources are the seats of record on primo; every
# file is copied --reflink=never and hashed after staging.
#
# Contents (the player's runtime-loaded data, never embedded
# in the binary — the same fence as the desktop seat):
#   succubus-data/setting-values.json   (RE seat recovered/)
#   succubus-data/text/r5/keyed-tables.json (RE seat text/)
#   succubus-data/fonts/<the font chain's three faces>
#     IBM Plex Sans JP Regular (primary), IBM Plex Sans TC
#     Regular (the zh-TW fallback leg of the section 9(e)
#     font cure), DejaVu Sans (the U+25B8 prompt leg) —
#     system font files from primo /usr/share/fonts/TTF.
set -euo pipefail

SEAT="$HOME/.local/share/pax/delilah-android-20261227/tree"
PKG="$SEAT/crates/torogao-succubus-android/packaging"
STAGE="$PKG/assets-stage"
RESEAT="$HOME/.local/share/pax/succubus-successor-re-20261220"
FONTS="/usr/share/fonts/TTF"

rm -rf "$STAGE"
mkdir -p "$STAGE/succubus-data/text/r5" "$STAGE/succubus-data/fonts"

cp --reflink=never "$RESEAT/recovered/setting-values.json" \
    "$STAGE/succubus-data/setting-values.json"
cp --reflink=never "$RESEAT/text/r5/keyed-tables.json" \
    "$STAGE/succubus-data/text/r5/keyed-tables.json"
for f in IBMPlexSansJP-Regular.ttf IBMPlexSansTC-Regular.ttf DejaVuSans.ttf; do
    cp --reflink=never "$FONTS/$f" "$STAGE/succubus-data/fonts/$f"
done

(cd "$STAGE" && find succubus-data -type f | sort > succubus-assets.txt)
cat "$STAGE/succubus-assets.txt"
sha256sum $(find "$STAGE" -type f | sort)
echo "STAGE-DONE"
