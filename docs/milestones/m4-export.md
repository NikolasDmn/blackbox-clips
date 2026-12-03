# M4: export

Goal: render a clip's saved cuts and mix to a file, as separate files or joined into one, at a chosen size.

## What is in it

- **Export dialog.** Press Export in the player (or E). Choose:
  - a file per segment, or all segments joined into one file (only asked when there are several segments);
  - a fast cut that copies the video, or a frame-accurate cut that re-encodes;
  - tracks kept separate, or mixed down to one;
  - whether muted tracks are dropped (the default) or kept as silence.
- **Presets.** Original, High (1080p60, 12 Mbps), Discord (720p30, 20 MB) and Small (480p30, 8 MB). Every value can be changed for one export. The last preset used is remembered per game. Presets never scale up: on a 720p clip, "1080p" means the source size.
- **Result panel.** Files, length, codec, resolution, bitrate and the expected size, before anything runs. Fast cuts say that each part starts at the keyframe before it.
- **Size limits.** A limit becomes a two-pass H.264 bitrate with a 3 percent margin. If the file still comes out over the limit, it is encoded once more at 5 percent less; if it is still over, the job says by how much instead of trying again.
- **Low quality warning.** When the bitrate a limit leaves is under the floor for that size (6 Mbps at 1080p60, 4 at 1080p30, 2.5 at 720p30, 1 at 480p30), the dialog shows the numbers and offers three fixes: the longest length that fits, a smaller resolution, or a bigger limit. "Export anyway" still works.
- **Jobs.** Each output file is its own job with progress and cancel. Files go to `exports/<game>/` in the library with a name that never overwrites another; a failed or cancelled export leaves no partial file. Track names are written into the file so players show "Game", "Mic" and so on. The player's details pane lists the clip's exports.
- **Commands.** Every ffmpeg command is built from the typed `ExportPlan`. Joined frame-accurate exports use `trim` and `concat` with a 10 ms audio fade at each join. Joined fast exports use the concat demuxer.

Not in this milestone: HEVC, AV1 and GPU encoders, and adding exports back to the library as new clips.

## How to test

1. Open a clip with two or three tracks, mute one, and save the mix.
2. Cut it into two segments and export with the defaults. Check that you get two files, each with the unmuted tracks, named after the clip with (1) and (2).
3. Export again joined into one file, frame-accurate, mixed down. Check that the cut part is gone, the join does not click, and there is one audio track.
4. Pick Discord on a long clip and check the warning and its fixes. Export anyway and check the file is under 20 MB.
5. Cancel an export halfway and check that no partial file is left in `exports/`.

## Results here

- Core tests cover the ffmpeg arguments for every case (fast and accurate, single and joined, separate tracks and mixdown, two passes, quoting), the planner, the estimate and the quality warning with the design doc's numbers.
- An end-to-end test exports a three-track clip with real ffmpeg: two separate fast files with the muted track dropped and track names kept, and one joined, frame-accurate, mixed-down file under a 1 MB limit. No partial or temporary files are left.
- In the app: a 10 s 360p clip exported with a 2 MB limit came out at 1.5 MB.
