# M3: player and editor

Goal: open a clip, hear every audio track in sync with live mute, solo and volume, and cut it without touching the file.

## What is in it

- **Open a clip.** Double-click a card, or select it and press Open in the details pane. The player starts right away. The time from the click to the video playing is logged as `click_to_playing` in `logs/timing.log`; the budget is 0.5 s.
- **Track lanes.** One lane per audio track with its own colour, a waveform, mute (M), solo (S), a volume slider from 0 to 200 percent (double-click resets it to 100) and a level meter. Changes are live. "Save mix" stores them as the clip's default and "Revert mix" goes back to the saved one. The saved mix is applied every time the clip opens.
- **Waveforms.** Built after the playback files, so a clip can play before its lanes fill in. Clips prepared by M1 get theirs in the background on the next launch.
- **Cuts.** The segment bar shows the parts to keep. Split at the playhead, select a segment and delete it, drag a segment's edges, or move it earlier or later in the play order. Cut parts show faint in the lanes. With "Skip cut parts" on, playback plays the kept segments in order and jumps over the rest. Cuts save as soon as they change. A segment is at least 0.5 s long and segments cannot overlap; the core checks the same rules. "Reset cuts" keeps the whole clip again.
- **Shortcuts (optional).** Space plays or pauses, Left and Right step 1 s (5 s with Shift), S splits, Delete removes the segment under the playhead, 1 to 9 mute a track, Esc goes back. Every action also has a button.
- **Sync.** A track is restarted only after two drift readings in a row over 40 ms, so one noisy reading no longer causes an audible restart.

The library file is never changed. Cuts and the mix are rows in the database until an export (M4) reads them.

## How to test

1. Import a clip with two or three audio tracks and let it finish preparing.
2. Double-click it. It should start playing quickly.
3. Mute and solo tracks while it plays, and drag the volume sliders. Save the mix, go back, open it again and check that the mix is restored.
4. Split at two points, select the middle segment and delete it. Play from just before the cut and check that it jumps over the cut.
5. Drag a segment edge, move a segment later in the order, and check playback follows the new order.
6. Restart the app and check that the cuts and the mix are still there.
7. Send `logs/timing.log` so we can check click-to-playing on your machine.

## Results here

- Core tests cover waveform peaks, segment rules, the saved mix, and both over the API. The end-to-end import test now also checks the waveforms.
- UI tests cover splitting, deleting, reordering, edge dragging, and the preview logic that skips cut parts.
- Headless Chromium against the server, 30 s clip with three tracks: click to playing 162 ms. Split, delete, save mix and skip cut parts all worked, and the saved state came back after reopening.
