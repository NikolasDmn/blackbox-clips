#!/usr/bin/env bash
# Build the clip set the sync spike ships with: 1, 2 and 3 tracks (the usual
# cases), 6 tracks (edge case) and a long 1080p60 clip for the quality bar.
#
# Usage: scripts/make-fixtures.sh [OUT_DIR]   (default: fixtures)
set -euo pipefail
here=$(dirname "$0")
out=${1:-fixtures}

"$here/make-fixture.sh" "$out/1 track"   1 60
"$here/make-fixture.sh" "$out/2 tracks"  2 60
"$here/make-fixture.sh" "$out/3 tracks"  3 60
"$here/make-fixture.sh" "$out/6 tracks"  6 60
CRF=34 "$here/make-fixture.sh" "$out/3 tracks 5 min 1080p60" 3 300 1080 60

# The spike only needs the cache bundle.
rm -f "$out"/*/source.mkv
