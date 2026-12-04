# M6 phase D: the rest

Goal: close the remaining items from the polish audit. Phase D of the M6 polish milestone.

## What is in it

- **Connection banner.** If the core stops answering, every view shows "Lost connection to the Blackbox core" under the header with Try again.
- **Remembered library view.** The chosen game, people, tags, favourites filter and sort come back on the next launch. Search text does not.
- **Inbox.** Each file shows its length. A damaged file is flagged as "couldn't import" as soon as it is scanned, before anyone imports it. Hidden files such as `._clip.mp4` are skipped. Each watched folder has "Import new clips automatically", off by default; it never deletes originals.
- **Faster, smaller.** The inbox scan reads the database once per pass and updates the list at most twice a second. While jobs run, the library reloads less often. Library cards off screen skip layout. Finished jobs older than 30 days, inbox rows for deleted files, and a timing log over 1 MB are trimmed at startup. Deleting originals after import no longer reads the original a third time when it has not changed since the scan; the library copy is still hashed.
- **Right-click on a clip.** Open, add to or remove from favourites, Export, Show in folder (desktop) and Remove from library.
- **Export presets.** Settings, Encoding lists presets with Duplicate. Copies can be edited and deleted; the shipped presets stay as they are.
- **Player.** Previous and next clip in the library's current order, frame steps (buttons, or comma and full stop), playback speed from 0.25x to 2x, and a full view that fills the window (F, Escape to leave). Details in the player now shows the same facts as in the library: recorded date, resolution and size, audio tracks, path and Show in folder.
- **Organize.** Tags can be added here like people. A tag made here stays until it is used and later dropped from its last clip.
- **Plain job names.** Importing, Preparing for playback, Building audio waveforms, Exporting, Applying edits to the file, Moving the library.
- **Tray.** With start at sign-in on, the app keeps a tray icon however it was started, and closing the window keeps it running there; Quit is in the tray menu. With it off there is no tray and closing quits. If a tray icon can't be made, closing quits.
- **ffmpeg ends with the app on Windows.** Every ffmpeg the app starts is put in a Windows job object that the system closes when the app exits, even after a crash.
- **Header.** On pages with "‹ Library", the logo is no longer a second link home.
- **Dev only.** The M0 sync spike page is left out of release builds.

## How to test

1. Stop the server or kill the core while the app is open. The banner shows; start it again and press Try again.
2. Pick a game and a tag in the library, sort by name, restart. The same view comes back.
3. Put a few random bytes named `bad.mp4` in a watched folder. The inbox flags it without an import. Turn on "Import new clips automatically" and drop a real clip in; it imports on its own and the original stays.
4. Right-click a clip and try each item.
5. In Settings, duplicate Discord, change its size limit to 50 MB, save, and export with it.
6. In the player, use Next clip, step a few frames, set speed to 0.5x, and press F.
7. Turn on start at sign-in, restart, close the window. The tray icon stays; Quit from its menu.
8. On Windows, start a long export and end the app from Task Manager. No ffmpeg.exe is left running.
