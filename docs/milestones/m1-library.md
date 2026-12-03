# M1: library

Goal: watched source folders feed an inbox, clips import into the library with a hash-verified copy, and the library shows them as a grid. Originals are never touched in M1; deleting them comes in M5.

## What is in it

- **Library folder.** Default is "Blackbox Clips" in your Videos folder (or home folder). Override with `--library DIR` or `BLACKBOX_LIBRARY`. Layout follows the design doc: `blackbox.db`, `clips/<game>/`, `cache/<clip id>/` (proxy, one audio file per track, thumbnail), `exports/`, `tmp/`, plus `logs/timing.log`.
- **Database.** SQLite in WAL mode with numbered migrations (`core/migrations/`). The schema version lives in `PRAGMA user_version`. A database from a newer app version is refused, not altered.
- **Watched folders and inbox.** Add folders by path, or with the folder dialog in the desktop app. Each direct subfolder is a game, deeper folders flatten into it, and loose files go to Unsorted. A file shows as "still recording" until it has not changed for 3 seconds. Files are matched by BLAKE3 hash, so a renamed copy of an imported clip shows as "in library". The watcher reacts to file events and rescans every minute as a safety net.
- **Import.** Copies to `tmp/`, fsyncs, renames into `clips/<game>/`, then reads the copy back and checks size and hash. A file ffprobe cannot read fails the job and leaves no clip record and no copy behind. Two identical files imported together become one clip.
- **Prepare playback.** After import a second job writes the thumbnail first, then the proxy (stream copy for H.264, a one-time x264 encode otherwise), then one AAC file per audio track.
- **Jobs.** Stored in the database. Jobs that were running when the app closed start again on the next launch. Two workers run at a time. Each job shows progress and can be cancelled from the jobs list in the header.
- **Library view.** Games sidebar with counts, grid with posters and durations, sort by date added, date recorded or name, and a details pane. Per the UI rules, the grid shows no track counts.
- **Launch timing.** The UI reports the time from process start to the first grid render. It is written to `logs/timing.log` in the library and printed to stderr.

The M0 sync spike is still available at `#/spike` when the app finds a `fixtures` folder next to it.

## How to test (Linux)

The test bundles include ffmpeg and ffprobe (a GPL build from BtbN/FFmpeg-Builds, licence in `FFMPEG-LICENSE.txt`), and the app uses the copies next to its executable before any on PATH. Picking the build and licence we ship for real stays an M5 task.

1. Download `blackbox-clips-linux` from the CI run of the M1 pull request, then unpack the tarball inside it.
2. Run `./blackbox-clips`. To keep test data separate, use `./blackbox-clips --library ~/bbc-test`.
3. Open the Inbox and add the folder your recorder saves to. Check that games and files look right.
4. Import a few clips, including one with several audio tracks. Watch the jobs list in the header.
5. Back in the library, check posters, durations and the details pane.
6. Close the app in the middle of an import, open it again, and check that the job finishes.
7. Send `logs/timing.log` from the library folder. It holds the launch-to-grid times.

## Results here

- Core tests cover migrations, hash-verified copy (including cancel and failure cleanup), ffprobe parsing, ffmpeg argument building, folder scanning, the API, and two end-to-end imports with real ffmpeg.
- Browser run in headless Chromium: empty library in about 0.2 s, five clips imported and prepared, inbox and library update live over server-sent events.
- Desktop shell under a virtual display on Linux: grid shows the library. Launch-to-grid was 7.1 s in a debug build on software rendering in a container. That number says nothing about a real machine; the real number has to come from your run.
