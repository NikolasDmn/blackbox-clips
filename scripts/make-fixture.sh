#!/usr/bin/env bash
# Generate a sync-test clip and its playback cache bundle.
#
# The source is an MKV with H.264 video and N AAC tracks. Every whole
# second the video flashes white and all tracks beep at once, each at its
# own pitch, so any drift between tracks is audible as a flam and any
# audio/video offset is visible against the flash.
#
# Output (in OUT_DIR):
#   source.mkv   the "recording"
#   proxy.mp4    video only, remuxed (design doc: -c:v copy -an)
#   a0.m4a ...   one file per audio track
#
# Usage: scripts/make-fixture.sh OUT_DIR [TRACKS] [SECONDS] [HEIGHT] [FPS]
set -euo pipefail

out=${1:?usage: make-fixture.sh OUT_DIR [TRACKS] [SECONDS] [HEIGHT] [FPS]}
tracks=${2:-3}
secs=${3:-60}
height=${4:-720}
fps=${5:-30}
width=$(( height * 16 / 9 ))
ff=${FFMPEG:-ffmpeg}

mkdir -p "$out"

flash="drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='lt(mod(t\,1)\,0.1)'"
clock="drawtext=text='%{pts\:hms}':fontsize=h/8:fontcolor=white:box=1:boxcolor=black@0.6:x=(w-tw)/2:y=h-th-h/12"
frame="drawtext=text='frame %{n}':fontsize=h/20:fontcolor=white:box=1:boxcolor=black@0.6:x=h/24:y=h/24"

# 50 ms beep at the start of each second, 0.5 amplitude.
beep() { echo "aevalsrc=exprs='if(lt(mod(t\,1)\,0.05)\,0.5*sin(2*PI*$1*t)\,0)|if(lt(mod(t\,1)\,0.05)\,0.5*sin(2*PI*$1*t)\,0)':s=48000:d=$secs"; }

inputs=(-f lavfi -i "testsrc2=size=${width}x${height}:rate=${fps}:duration=${secs}")
maps=(-map "[v]")
meta=()
for (( n = 0; n < tracks; n++ )); do
  # Pitches 440, 660, 880, ... so every track is easy to tell apart.
  inputs+=(-f lavfi -i "$(beep $(( 440 + 220 * n )))")
  maps+=(-map "$(( n + 1 )):a")
  meta+=("-metadata:s:a:$n" "title=Track $(( n + 1 ))")
done

"$ff" -hide_banner -loglevel error -y "${inputs[@]}" \
  -filter_complex "[0:v]${flash},${clock},${frame}[v]" \
  "${maps[@]}" \
  -c:v libx264 -preset veryfast -crf "${CRF:-28}" -g $(( fps * 2 )) -pix_fmt yuv420p \
  -c:a aac -b:a 128k "${meta[@]}" \
  "$out/source.mkv"

# Cache bundle, using the commands from the design doc.
"$ff" -hide_banner -loglevel error -y -i "$out/source.mkv" \
  -map 0:v:0 -c:v copy -an -movflags +faststart "$out/proxy.mp4"

for (( n = 0; n < tracks; n++ )); do
  "$ff" -hide_banner -loglevel error -y -i "$out/source.mkv" \
    -map "0:a:$n" -c:a aac -b:a 160k "$out/a$n.m4a"
done

echo "fixture written to $out (${secs}s ${width}x${height}@${fps}, ${tracks} audio tracks)"
