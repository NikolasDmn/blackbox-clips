# M7 phase B: player and export

## What is in it

- **Listening volume.** A Volume slider in the player and in Showcase sets how loud playback is on this computer. It is remembered per device and is never part of a clip's saved mix, so exports and other viewers are not affected.
- **Drag to scrub.** Press and drag on the ruler or any track lane to move through the clip.
- **Loop.** A Loop checkbox next to "Skip cut parts" (now on the Segments row) starts again from the first kept part at the end.
- **Full view.** Uses real fullscreen where the webview allows it, and shows a control bar on hover with play, time, a scrub bar and a mute button per track. Showcase has a Full view button too.
- **Transport row.** "Skip cut parts" moved to the Segments row and the details toggle to the view bar, so the transport fits on one line at 1280 px.
- **Delete key.** Removes the selected segment, the same as the Delete button.
- **Export file name and place.** The Export dialog has a File name field (empty uses the clip name) and says which folder the file goes to.
- **Finished exports.** When an export finishes, a note at the bottom right offers Show in folder and Copy. Finished export jobs in the jobs panel have the same buttons. Each export row now records the job that made it (migration 0010).
- **Escape.** Closes only the topmost dialog, menu or panel.
- **Unsaved fields.** Closing or hiding the window saves a field that still has focus, such as a half-written note.

## How to test

1. Open a clip, lower Volume, then export with "Squash tracks into one". The export is at full level; the slider position is kept after a restart.
2. Drag across a track lane and watch the playhead follow.
3. Tick Loop and let the clip reach its end. It starts over.
4. Press Full view. Move the mouse to see the bar, mute a track from it, and press Escape to leave.
5. Export with a file name, wait for the note at the bottom right, and use Show in folder and Copy.
6. Open the jobs panel, then the Export dialog, and press Escape. Only the dialog closes.
