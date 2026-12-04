# M6 phase B: editor

Goal: the editor never loses work, and long clips are easy to cut. Phase B of the M6 polish milestone.

## What is in it

- **The mix saves itself.** Volume and mute changes are saved about half a second after the last change, and before an export, a bake or leaving the player. Save mix and Revert mix are gone; Reset mix puts every track back to 100 percent and unmuted. Solo stays a listening aid and is not saved.
- **Undo and Redo.** Buttons in the transport row, plus Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z. They cover splits, deletes, reorders, edge drags and the mix. Quick changes to the same thing, like dragging a volume slider, count as one step. Up to 100 steps per clip, cleared when the player closes.
- **Escape stays in the player.** It no longer goes back to the library. Use the Library button.
- **Timeline ruler and zoom.** A time ruler sits above the tracks. Ctrl with the mouse wheel zooms around the pointer, the wheel alone scrolls a zoomed timeline, and the minus, plus and Fit buttons do the same by mouse. The view follows the playhead while playing. The closest zoom shows two seconds.
- **Rename audio tracks.** Double-click a track name to change it, for example to Game, Mic or Discord. "Use for all <game> clips" renames that track in every clip of the game and in clips of it imported later. Exports carry the new names in the track titles.

## How to test

1. Change a track's volume and mute another, then go back to the library and open the clip again. The mix is as you left it.
2. Split a clip twice, delete a part, drag an edge, then press Undo four times. The clip is back to one segment. Redo brings the changes back.
3. Press Escape in the player. Nothing happens.
4. On a long clip, Ctrl and scroll over the timeline to zoom in. The ruler shows finer steps. Play, and the view follows the playhead. Press Fit.
5. Double-click Track 2, type Mic, tick "Use for all <game> clips" and press Rename. Open another clip of that game; its second track is Mic. Import a new clip of that game; its second track is Mic too.
6. Export with separate tracks and check the track titles in a player such as VLC or mpv.
