# M6 phase C: library hygiene

Goal: the library stays tidy and honest about what is on disk. Phase C of the M6 polish milestone.

## What is in it

- **Trash.** The library footer has a Trash link. It lists removed clips with their game, when they were removed and their size. Restore puts a clip back in its game folder with its tags, people, notes, cuts, mix and track names, and shows its original in the inbox again. Delete removes one clip's file for good, and Empty trash removes all of them; both ask first and say that it can't be undone. Files removed by older versions are listed as "No details kept" and go with Empty trash.
- **Missing files.** If a library file is deleted or moved outside the app, the clip shows "file missing" in the grid, Details explains it, and export is off for that clip. The check runs at startup, on every inbox scan and when a clip is opened. The original shows as "missing in library" in the inbox, and importing it again puts the file back without making a second clip.
- **No copy for known duplicates.** An import whose content the inbox already knows is in the library finishes without copying the file first.
- **Watched folders come back.** A watched folder that could not be watched, for example on a drive that was unplugged at startup, is tried again every 15 seconds.
- **Games.** The inbox has a Game box next to Import. Leave it empty to use each file's folder, or type or pick a game to import the selected files into. Organize now has a Games panel: rename a game, or merge it into another. Clip files move to the folder with the new name.
- **No export leftovers.** An export is rendered under a hidden `.export-<job>.part.mp4` name and only gets its real name when it worked. A failed export leaves no empty game folder. At startup, partial files from an interrupted export, and the empty placeholder older versions made, are removed.

## How to test

1. Remove a clip with tags and cuts. Open Trash from the library footer and press Restore. The clip opens with its tags, cuts and mix.
2. Remove two clips, open Trash, press Empty trash and confirm. The trash folder is empty.
3. Close the app, delete a clip's file from the library folder, and start the app. The clip shows "file missing" and export is off. In the inbox its original says "missing in library"; import it and the badge goes away.
4. Import a clip that is already in the library from the inbox with "Show already in library" on. It finishes straight away.
5. Start the app with a watched folder on an unplugged USB drive, then plug it in. New clips show up within about 15 seconds.
6. In the inbox, select two clips, type a new game name in the Game box and import. Both land in that game.
7. In Organize, rename a game and merge another into it. Check the library folder: the files are in one folder with the new name.
8. Start an export, kill the app while it runs, and start it again. The exports folder has no `.part.mp4` or empty files left.
