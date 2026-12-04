# M7 phase D: inbox and import

## What is in it

- **Preview.** Each inbox row has a ▶ button that plays the file where it is, before importing it. Only files the inbox lists can be played this way. Formats the webview can't play say so; they still import.
- **Shift-click.** Click a row, then Shift-click another to tick or untick the whole range.
- **Game chips.** A game chip that disappears (all its files imported or ignored) stops filtering, so the table doesn't sit empty with nothing highlighted.
- **Drop by path.** In the desktop app, dropped files are imported from where they are, like inbox files: one copy and one hash check instead of an upload plus a copy. The browser build still uploads. Uploads are now staged in the app's data folder, not in the library folder; a leftover `uploads` folder in the library is removed once empty.
- **Files still recording.** On Windows a file that another program still has open for writing is skipped by auto-import, and a manual import of it fails with a clear message instead of copying half a recording.

## How to test

1. Put a few clips in a watched folder. Press ▶ on one; it plays. Press Escape.
2. Click the first row and Shift-click the third. Three rows are ticked.
3. Filter by a game, import all of its files. The filter resets to All games.
4. In the desktop app, drop a 2 GB clip on the window and import it. It shows up quickly and no `uploads` folder appears in the library.
5. On Windows, start a recording in OBS into a watched folder with auto-import on. Nothing is imported until the recording stops.
