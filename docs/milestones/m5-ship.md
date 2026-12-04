# M5: ship

Goal: an installable Windows app with settings, the Save storage mode, and the two actions that may remove a file: deleting an original after a verified import, and baking edits.

## What is in it

- **Settings page.** Open it from the header. Sections: Storage, Playback, Encoding, ffmpeg, Startup and About. Changes are saved with "Save changes" and can be reverted until then.
- **Storage modes.** Keep everything (the default) never changes a library file. Save storage adds a Bake button in the player and a "keep previous versions for N days" option (0 by default, which deletes them right away).
- **Delete originals after import.** A checkbox in the inbox, defaulting to the setting of the same name. The original moves to the system trash only after its library copy matches it in size and BLAKE3 hash. If a check fails the original stays and the job says why. A confirmation states that the library copy becomes the only copy.
- **Bake.** In Save storage, Bake renders the saved cuts and mix with the same `ExportPlan` as exports into the library's tmp folder, checks it with ffprobe (length within a second, expected track count), and only then replaces the library file. Cuts and gains reset because they are now in the file, muted tracks are dropped, and the playback cache is rebuilt. The confirmation shows the kept length, the size now and after, and whether the old file can be recovered. Fast bakes copy the video and snap to keyframes; frame-accurate bakes re-encode once, which the dialog says is a permanent loss. The previous file goes to `trash/baked/` in the library when the safety window is on, and is purged at start once it is older than the window. The clip keeps its `original_hash`, so a re-added source file still counts as imported.
- **Remove from library.** In the player's details pane. The library file moves to `trash/clips/` in the library and is never deleted. Refused while the clip has jobs running.
- **Playback offset.** An audio offset in ms for machines where sound and picture drift apart by a constant amount (WebKitGTK is about 20 ms late).
- **Size warnings.** The export warning can be switched off.
- **ffmpeg folder.** Leave empty for the bundled copy, or point at a folder with ffmpeg and ffprobe. Used from the next start.
- **Start at sign-in.** Desktop only and off by default. The app starts hidden with a tray icon (left click opens it, the menu has Open and Quit). The setting lives in the core and the desktop shell registers the sign-in entry; the browser build shows the option as unavailable.
- **Import single files.** Drop video files anywhere on the window, or use "Add files…" in the inbox, and pick a game. The UI sends each file to the core over HTTP, so this works the same in the desktop app and in a browser; the file is staged in `uploads/` in the library and imported like an inbox file. The dropped file itself is not touched.
- **Library location.** Settings, Library: "Move library here" copies every file to an empty folder (checked by size and hash, the database as a consistent snapshot) and "Use the library in this folder" switches to an existing one. Both apply after a restart, which the desktop app does with one button. The old folder is left as it was. The choice is kept in `library-location.txt` in the user's config folder, since the database lives inside the library; `--library` and `BLACKBOX_LIBRARY` still override it.
- **Windows installer.** CI builds an NSIS installer (per-user install) with ffmpeg and ffprobe bundled next to the app and the ffmpeg licence included. The portable folder is still uploaded too.

Not in this milestone: a Linux package (the tray needs libayatana-appindicator there, which the deb build will have to depend on), watched folders in Settings (they stay in the inbox), editable presets and quality floors, and the updater (M5.5).

## How to test

1. Install from the `blackbox-clips-windows-installer` artifact. Check that it starts, imports and exports without a system ffmpeg.
2. In the inbox, tick "Delete originals after import", import a clip and confirm. Check the original is in the Recycle Bin and the clip plays.
3. In Settings switch to Save storage, set "keep previous versions" to 1 day and save. Open a clip, cut it, mute a track, save the mix and press Bake. Check the numbers in the confirmation, bake, and check the clip is now the shorter length with one track fewer, and the old file is in `trash/baked/` in the library.
4. Press "Remove from library" on a clip and check it leaves the grid and its file is in `trash/clips/`.
5. Turn on "Start at sign-in", sign out and in, and check the tray icon appears and opens the window.

## Results here

- End-to-end tests with real ffmpeg: importing with delete originals removes the original only after the copy matches; a bake in Save storage replaces the file with a 1.0 s two-track version, keeps the old file in the trash and clears the cuts; Keep mode refuses to bake; removing a clip moves its file to the trash. Settings round-trip and are validated, and start at sign-in is refused without a desktop shell.
- In the app (Chromium against the dev server): baked a 30 s clip cut to 10 s; it came back as a 10.0 s MP4 with the old MKV in `trash/baked/` and the cache rebuilt.
- The installer config was checked with a Linux release build of the same bundle settings. The NSIS build itself runs only in Windows CI.
