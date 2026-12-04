# M6 phase A: polish, high priority

Goal: no stuck states, no surprises on removal or a second launch, a clean library folder, and the everyday features that were missing. Phase A of the M6 polish milestone; the editor, library hygiene and the rest follow in phases B to D.

## What is in it

- **Data folder.** The database, playback cache, scratch files and logs move out of the library into the app data folder (`AppData\Local\Blackbox Clips` on Windows, `~/.local/share/Blackbox Clips` on Linux, `BLACKBOX_DATA` or the server's `--data` to override). The library folder keeps `clips/`, `exports/`, `trash/` and a small hidden `.blackbox-library` marker whose id names the data folder, so a moved library keeps its metadata. A library from an older version is migrated on first launch: the database is copied with `VACUUM INTO` and the old files are removed, and the cache and logs move over.
- **Errors instead of "preparing" forever.** A clip whose playback files could not be built shows "couldn't prepare" in the grid, the reason in plain words in Details and in the player, and a Try again button. A failed import shows "couldn't import" and the reason in the inbox row. A file the recorder still has locked is hashed again every 15 seconds. Failed and cancelled jobs have Try again in the Jobs panel, and the header shows new failures until the panel is opened. Raw ffmpeg messages stay in a tooltip.
- **The player starts a clip once it is ready.** Opening a clip that is still being prepared shows its progress and starts playing when the files are done. Waveforms load when they are built, without a time limit.
- **Job order.** Playback prep runs before queued imports and exports, so a clip plays soon after its own import even when many more are queued.
- **One app per library.** A second launch focuses the running window instead of starting another copy. The core also takes a lock in the data folder, so the server and the desktop app cannot share a library either.
- **Removed clips stay gone.** Removing a clip remembers its content, and the inbox lists the original as ignored instead of new. The inbox has Ignore for selected files and Show again for ignored ones, behind a "Show N ignored" toggle. Importing a file on purpose clears it.
- **Rename.** Details shows the clip's name with a Rename button (or double-click). The file on disk is renamed with it, and changing the game moves the file to that game's folder. If a job is using the file, the name still changes and the note says the file kept its old name.
- **Show in folder, Copy file.** Desktop app only. Details has Show in folder. The player's export list has Show and Copy (paste the file into Discord or a folder) and Open exports folder. The library footer opens the exports and library folders.
- **Layout and scaling.** The first window fits the screen (90 percent of the work area, at most 1440x900, at least 800x520) and the window keeps its size and place between launches. Settings, Interface sets the interface size from 80 to 150 percent; Ctrl with plus, minus and 0 do the same. The library sidebar and Details, and the player's Details, collapse with a button and hide on their own below about 1000 and 1180 pixels until the user sets them.
- **Multi-select.** Ctrl-click and Shift-click pick several clips. A bar above the grid adds a tag or a person, sets the game, favourites or removes them together. Enter on a card opens it.
- **Showcase tab.** Next to Library in the header. Big posters filtered by game, favourites or search; click one to watch it as edited (saved cuts and mix) at the top of the page, with Previous, Next, "Play next" and Edit.

## How to test

1. Start the new version on an existing library. Check the library folder now only has `clips`, `exports`, `trash` and the hidden marker, and that every clip, tag and cut is still there.
2. Start the app a second time. The first window comes to the front and no second window opens.
3. Put a damaged video (a few random bytes named `.mp4`) in a watched folder and import it. The inbox row says it isn't a complete video. Try again from the Jobs panel.
4. Import ten clips at once and open the first as soon as it appears. It should play before the other imports finish.
5. Remove a clip, then open the inbox. Its original is not listed as new; "Show ignored" brings it back.
6. Rename a clip and change its game, then use Show in folder and check the file name and folder.
7. Export a clip, press Copy in the player, and paste into Discord.
8. Shrink the window and try 125 and 150 percent interface size. Nothing should overflow, and the panels should toggle.
9. Ctrl-click three clips and add a tag to all of them.
10. Open Showcase, play a clip with cuts and check the cut parts are skipped and Next moves on.
