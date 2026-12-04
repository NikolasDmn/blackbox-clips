# Blackbox Clips: Design Doc

Dec 3, 2026 · Nick

Blackbox Clips is a self-owned library for game clips: import a clip, trim it, set the volume of each audio track, label it, and replay it with every track playable or mutable on its own. It replaces Motrix-style tools without ads, accounts or upsells.

## Overview

**Problem.** Game clips pile up in per-game folders. Existing tools are ad-supported, heavy, or treat the recording as one mixed audio stream. Clips from OBS often carry separate tracks for game, mic and voice chat, and the useful thing is hearing them separately.

**Goals**

- Import clips from per-game folders into one library with minimal clicks.
- Do basic edits only: cut, and per-track volume and mute. Everything is plain ffmpeg.
- Name clips and add people, tags and notes, then find clips again by game, person or tag.
- Play back with every audio track independently mutable and adjustable.
- Stay small, fast, offline and ad-free. Run on Windows and Linux now, in Docker as a web app later.

**Non-goals for v1**

- No timeline editor, transitions, text, filters or multi-layer video.
- No cloud sync, accounts, or sharing links.
- No auto-detection of people or highlights.
- No mobile app.

## Decisions already made

These come from the planning Q&A and should be treated as fixed unless a spike proves them wrong.

| Topic | Decision |
| --- | --- |
| Platforms | Windows and Linux. macOS is not a target. |
| Delivery | Desktop app first, designed so the same core runs as a Docker web app later. |
| Core language | Rust. One binary serves as the desktop core now and the server later. |
| Library model | Clips are copied into an app-owned library. On each import the user chooses to keep or delete the original after a verified copy; default is keep. A global Save storage mode makes delete the default and also unlocks destructive edits. |
| Discovery | Watched source folders feed a "new" inbox. Game name comes from the folder name. Import is one click per clip or per batch. |
| People | A reusable People list with autocomplete and optional aliases. Clips link to people. |
| Editing | Non-destructive. Cuts (one or several segments per clip) and per-track volume and mute are stored as metadata and rendered on export. In Save storage mode a Bake action can also apply them to the library file permanently. |
| Cutting | Default is fast stream copy that snaps to keyframes. Frame-accurate re-encode is an option on export. |
| Source formats | Unknown and mixed. The app probes every file on import and must handle any container, track count or codec ffmpeg can read. |
| Look | Clean, minimal dark UI with a few terminal touches (hairline borders, titled panels, monospace for data) on a Plex-style layout: sidebar of games, grid of clips, detail pane. |
| Later phases | GIF export, thumbnail strip with hover scrub. |

## Core user flows

**1. Import**

1. The user adds source folders once (for example `D:\Clips` or `~/Videos/Clips`). Each direct subfolder is a game.
2. The watcher lists video files not yet imported in an Inbox view, grouped by game.
3. The user selects one or many and presses Import. A dialog offers keep or delete original (default keep).
4. The app copies the file into the library, verifies size and hash, probes it, builds the playback proxy and thumbnail, and creates the clip record.
5. The new clip opens in the editor if it was a single import, otherwise a toast reports the batch.

**2. Edit and annotate**

1. Open a clip. The player shows the video, one lane per audio track, and a trim bar.
2. Mark the parts to keep by dragging on the segment bar or splitting at the playhead. Delete any segment to cut that part out. Set volume and mute for each track.
3. Fill in name, people, tags, notes. Game defaults to the source folder and can be changed.
4. Changes autosave as metadata. Nothing is rendered yet.

**3. Export**

1. Press Export. Choose whether the segments become separate files or are joined into one, the cut mode (fast or frame-accurate), and whether to keep tracks separate or mix them down.
2. ffmpeg renders to a new file in the library's exports folder, with progress shown.
3. Optionally attach the result to the clip as an "edited version".

**4. Browse and watch**

1. Filter the grid by game, person, tag or text. Sort by date recorded, date added or name.
2. Open any clip and play it. Mute or solo any audio track live without changing saved settings, or save the mix as the clip's default.

## Functional spec for v1

| Area | Requirement |
| --- | --- |
| Sources | Add and remove watched folders. Each subfolder name is the game. Files placed directly in the root go to an "Unsorted" game. Supported by whatever ffmpeg can decode; common extensions (mp4, mkv, mov, webm, avi) are scanned. |
| Inbox | Lists unimported files with game, size, duration and modified time. Multi-select import. Already-imported files are recognised by content hash, not name. |
| Import | Copy into library, verify, probe with ffprobe, create proxy and thumbnail, write DB row. Resumable if the app closes mid-copy. Optional delete of original after verification. |
| Clip metadata | Name, game, date recorded (from container tag, else file time), people, tags, free-text notes, favourite flag. Technical fields (codec, resolution, fps, duration, track list) are read-only. |
| People | Create, rename, merge, delete. Aliases. Autocomplete when tagging. Filter library by one or more people. |
| Tags | Free-form, case-insensitive, autocomplete, rename and merge. |
| Editor | A clip holds an ordered list of segments to keep. Split at the playhead, drag segment edges, delete or reorder segments. Removing a middle part is two segments with a gap. Per-track volume 0 to 200 percent and mute. Preview plays the kept segments back to back with the saved mix, skipping removed parts. Optional shortcuts for split and delete. |
| Playback | Video plus every audio track played together, each with its own mute, solo and gain slider and a level meter. Live changes do not alter saved settings until saved. |
| Export | Render the saved segments and mix with ffmpeg, either as one separate file per segment or joined into one file. A preset sets resolution, frame rate, codec, bitrate and an optional size limit, and the dialog warns when a clip is too long to meet the limit at acceptable quality. Fast copy mode and frame-accurate mode. Keep separate tracks or mix down to one. Progress and cancel. |
| Library views | Games sidebar, clip grid with thumbnails, detail pane. Search across name, notes, people, tags. Sort and filter. |
| Settings | Library location, watched folders, ffmpeg path override, default import behaviour (keep or delete originals), Save storage mode and its options, default encoder, export presets and size warnings, theme tweaks. |
| Quality bar | Opens a 5 minute 1080p60 clip with 3 audio tracks in under 1 second after the proxy exists. UI stays responsive during import and export. No network access at all in the desktop build. |

## Data model and library layout

SQLite is the source of truth for metadata. Since M6 the library folder holds only what the user cares about (clips, exports and the library trash), and the database, playback cache, scratch files and logs live in the app's data folder (`AppData\Local\Blackbox Clips` on Windows, `~/.local/share/Blackbox Clips` on Linux, or `BLACKBOX_DATA`). A small `.blackbox-library` marker in the library folder holds its id, and the data folder is keyed by that id, so moving the library folder keeps its metadata. Libraries made before M6 are migrated on first launch. Library files change only through an explicit delete or, in Save storage mode, a bake.

**On-disk layout**

```
<library>/
  .blackbox-library             id marker
  clips/<game>/<name>.<ext>     imported originals
  exports/<game>/<name>.mp4     rendered edits
  trash/clips, trash/baked      removed clips and pre-bake versions
<data>/libraries/<id>/
  blackbox.db                   SQLite database (WAL mode)
  blackbox.lock                 one app per library
  cache/<clip_id>/
    proxy.mp4                   H.264 + AAC, playable in any webview
    a0.m4a a1.m4a ...           one file per audio track
    thumb.jpg                   poster frame
    waveforms.json              peaks per track
  tmp/  logs/
```

The `cache/` folder can be deleted at any time and is rebuilt on demand. The library folder alone carries no metadata: copying it to another computer brings the clips but not people, tags, cuts or mixes.

**Schema (v1)**

```sql
create table game   (id integer primary key, name text unique not null);
create table source (id integer primary key, path text unique not null);
create table person (id integer primary key, name text unique not null, aliases text);
create table tag    (id integer primary key, name text unique not null collate nocase);

create table clip (
  id integer primary key,
  game_id integer not null references game(id),
  name text not null,
  notes text default '',
  file_path text not null,          -- relative to library
  content_hash text unique not null,
  recorded_at text,                 -- ISO 8601
  added_at text not null,
  duration_ms integer, width integer, height integer, fps real,
  container text, video_codec text,
  favourite integer not null default 0,
  baked_at text, original_hash text   -- set by bake (Save storage mode)
);

create table audio_track (
  clip_id integer references clip(id) on delete cascade,
  idx integer,                      -- ffmpeg audio stream index
  label text,                       -- user-editable, e.g. Game, Mic, Discord
  codec text, channels integer,
  gain real not null default 1.0,   -- saved default mix
  muted integer not null default 0,
  primary key (clip_id, idx)
);

create table clip_person (clip_id integer references clip(id) on delete cascade, person_id integer references person(id), primary key (clip_id, person_id));
create table clip_tag    (clip_id integer references clip(id) on delete cascade, tag_id integer references tag(id),       primary key (clip_id, tag_id));

create table segment (
  clip_id integer references clip(id) on delete cascade,
  position integer,                 -- playback and join order
  start_ms integer not null, end_ms integer not null,
  primary key (clip_id, position)
);

create table preset (
  id integer primary key, name text unique not null,
  width integer, height integer,    -- null = source
  fps real,                         -- null = source
  codec text,                       -- null = global default
  video_kbps integer,               -- null = auto from size_limit_mb
  audio_kbps integer,
  size_limit_mb real                -- null = no limit
);
create table setting (key text primary key, value text);  -- default codec, container, gpu, quality floors

create table export (
  id integer primary key, clip_id integer references clip(id) on delete cascade,
  file_path text, created_at text, mode text, settings_json text
);
```

Segments live in their own table from v1. A clip with no segment rows means the whole clip is kept, so a fresh import needs none. Segment times are source-clip milliseconds, must not overlap, and `position` gives the playback and join order. Use numbered migrations from day one.

## Architecture

A single Rust core owns all state and media work. The desktop app and a later Docker server are thin shells around it, and the web UI only ever talks HTTP.

```
[ Tauri shell (desktop) ]     [ Docker shell (later) ]
            \                        /
             [ Svelte SPA, HTTP + SSE only ]
                        |
        [ Rust core: axum API, SQLite, job queue,
          folder watcher, ffmpeg/ffprobe sidecar ]
```

The Tauri shell starts the core in-process and opens the UI in a webview. The Docker shell runs the same core as a server and serves the same UI to a browser. Because the UI never calls a Tauri-only API, moving to Docker later is packaging work, not a rewrite.

**API sketch**

- `GET /clips`, `GET /clips/:id`, `PATCH /clips/:id` with filters for game, person, tag and text
- `GET/POST /people`, `GET/POST /tags`, `GET /games`
- `GET /inbox`, `POST /import` with the keep-or-delete choice
- `GET /media/:clip_id/proxy.mp4` and `/media/:clip_id/audio/:n.m4a`, both with HTTP range support
- `POST /clips/:id/export` and `GET /jobs`, plus a server-sent events stream for progress and inbox changes
- Bind to `127.0.0.1` with a random per-launch token in desktop mode, so other local programs cannot call the API.

## Multi-track audio playback

This is the hardest technical piece and the main reason for the app. A browser video element plays one audio track and exposes no reliable way to mix several, so the design does not depend on it.

**Approach: proxy plus WebAudio.** On import the core builds a cache bundle per clip:

1. `proxy.mp4`: video only. If the source is already H.264 in an MP4-compatible stream, remux with `-c:v copy -an`. On Windows, AV1 is remuxed too, since WebView2 plays it (with GPU decode where available) and some NVIDIA AV1 recordings decode in hardware but not in dav1d. Otherwise (HEVC, VP9 in MKV and similar) transcode once with a fast preset. If the transcode fails because the start of the video does not decode, the proxy starts at the first clean key frame and the gap is filled with black, so the timeline still matches the audio. AV1 MP4s from NVIDIA Instant Replay can carry an index with wrong frame sizes (it assumes a steady frame rate while the game ran slower). When such a clip fails to decode, the core re-splits the video at its temporal delimiters, times each frame from the chunk it sits in between the audio, and writes a repaired copy (`source.mp4`) to the clip's cache folder. Proxy, thumbnail, export and bake read that copy. The original is never changed.
2. One audio file per source track, for example `ffmpeg -i in.mkv -map 0:a:N -c:a aac -b:a 160k a{N}.m4a`. Cheap, and it lets each track be decoded separately.
3. `waveforms.json` with downsampled peaks per track for the lane display.

The viewer plays the proxy in a muted `<video>`. Each audio file is loaded into an `AudioBuffer` (or a `MediaElementAudioSourceNode` for long clips) and routed through its own `GainNode` into the destination. Mute is gain 0, solo mutes the others, and an `AnalyserNode` per track drives the level meter.

**Sync.** The video element is the master clock. A small scheduler starts every audio source at `video.currentTime` and re-seeks any source whose drift exceeds about 40 ms. Seek, pause and playback-rate changes restart all sources together. Keep this logic in one `MultiTrackPlayer` class with no UI code so it can be tested alone.

**Saved vs live state.** Playback state (mute, solo, gain) is live. The saved default mix lives in `audio_track.gain` and `muted` and is applied on open. Gain and mute changes are saved as they happen (debounced, and flushed before an export or bake); solo stays live only. "Reset mix" puts every track back to 100 percent and unmuted, and Undo covers both cuts and the mix.

**Fallback if the webview misbehaves.** WebKitGTK on Linux has weaker media support than WebView2 on Windows. Milestone 0 is a spike to prove this design on both. If sync is unreliable, the fallback is to serve the UI in the user's normal browser from the local server (the same code path Docker mode uses), and the second fallback is embedding libmpv with an `amix` filter graph and per-track volume controlled over IPC.

## Non-destructive editing and export

Editing never touches the library file. The editor only writes metadata: the list of segments to keep, and per-track gain and mute. An export turns that metadata into an ffmpeg command. The core builds the command from a typed `ExportPlan` struct, never from string concatenation of user input.

**Fast cut (default).** Video is stream-copied, so it is instant and lossless, but the start snaps back to the previous keyframe. Audio is always re-encoded because gain changes need it. Tracks stay separate:

```
ffmpeg -ss 12.000 -to 31.500 -i clip.mkv \
  -filter_complex "[0:a:0]volume=1.0[a0];[0:a:1]volume=0.4[a1]" \
  -map 0:v:0 -map "[a0]" -map "[a1]" \
  -c:v copy -c:a aac -b:a 192k -movflags +faststart out.mp4
```

The editor reads keyframe times once with `ffprobe -skip_frame nokey -select_streams v:0 -show_entries frame=pts_time -of csv` and shows the real snapped start next to the chosen in-point, so nothing surprises the user.

**Frame-accurate.** Same command with `-c:v libx264 -crf 18 -preset veryfast` in place of `-c:v copy`. A later phase can add hardware encoders (NVENC, VAAPI) behind a setting.

**Mix down.** Replace the per-track maps with one mixed output:

```
-filter_complex "[0:a:0]volume=1.0[a0];[0:a:1]volume=0.4[a1];[a0][a1]amix=inputs=2:normalize=0[mix]" -map 0:v:0 -map "[mix]"
```

**Several segments: multiple exports, or cutting the middle out**

A clip holds an ordered list of segments to keep. Splitting at the playhead and deleting the piece between two splits removes a middle section; dragging a segment edge trims it. The Export dialog offers two outputs for the same list:

- **Separate files.** Each segment becomes its own file, for example 8:10 to 9:30 and 10:30 to 11:25 of one recording. Files are named `<name> (1)`, `<name> (2)` unless the user names each one. An option adds every result to the library as a new clip that inherits game, people and tags. This runs one single-segment command per segment, as above, as separate jobs.
- **Joined into one file.** The kept segments play back to back and the removed parts disappear. This is the case of cutting something said in the middle out of a clip.

A joined export re-times the segments into one stream. The frame-accurate join uses ffmpeg's `trim` and `concat` filters, with the same per-track volume as above. A 10 ms audio fade at each join avoids clicks and is left out of the example for brevity. Times are in seconds (490 to 570 is 8:10 to 9:30, 630 to 685 is 10:30 to 11:25):

```
ffmpeg -i clip.mkv -filter_complex \
"[0:v]trim=start=490:end=570,setpts=PTS-STARTPTS[v0];\
[0:a:0]atrim=start=490:end=570,asetpts=PTS-STARTPTS,volume=1.0[g0];\
[0:a:1]atrim=start=490:end=570,asetpts=PTS-STARTPTS,volume=0.4[m0];\
[0:v]trim=start=630:end=685,setpts=PTS-STARTPTS[v1];\
[0:a:0]atrim=start=630:end=685,asetpts=PTS-STARTPTS,volume=1.0[g1];\
[0:a:1]atrim=start=630:end=685,asetpts=PTS-STARTPTS,volume=0.4[m1];\
[v0][g0][m0][v1][g1][m1]concat=n=2:v=1:a=2[v][g][m]" \
-map "[v]" -map "[g]" -map "[m]" \
-c:v libx264 -crf 18 -preset veryfast -c:a aac -b:a 192k out.mp4
```

With k audio tracks the `concat` filter uses `a=k` and takes each segment's inputs in order: video, then every track. A fast joined export (stream copy using the concat demuxer with `inpoint` and `outpoint` lines) is available as an option. It snaps each segment start to a keyframe, so joins can stutter, and the dialog says so. The default for a joined export is the frame-accurate join.

**Segment rules**

- Minimum segment length is 0.5 seconds. Segments cannot overlap.
- Reordering changes the join order and the file numbering, nothing else.
- Editor preview plays the kept segments in order and skips removed parts.
- Bake in Save storage mode uses the joined plan when a clip has more than one segment, and re-encodes once.

**Rules**

- Muted tracks are dropped from the output by default; an option keeps them as silent tracks.
- Track labels are written as stream `title` metadata so players show "Game", "Mic" and so on.
- Output goes to `exports/<game>/` with a collision-safe name. A failed or cancelled export deletes its partial file.
- Run ffmpeg as a child process with `-progress pipe:1`, parse `out_time_ms`, and report percent to the UI. Cancel kills the process.
- Ship ffmpeg and ffprobe as bundled sidecar binaries in the desktop build, and install them in the Docker image. A settings override points to a system ffmpeg.
- Later phases reuse the same plan struct: export presets add a target size or resolution, thumbnails use `-ss` plus one frame, and highlight reels add a concat of several segments.

**Save storage mode (destructive edits and deleting originals)**

A setting, off by default, for people who want disk space back instead of a safety net. Turning it on shows a warning that it makes some actions permanent. It changes four things:

- **Delete originals by default.** The import dialog starts on "delete original after verified copy". The per-import choice still works in both modes. Deletion happens only after the copy matches by size and hash and ffprobe opens it. Originals go to the OS recycle bin or trash when one exists; a separate "delete permanently" option skips it, and Docker mode only deletes permanently. If a source folder is read-only or the delete fails, the import still succeeds and reports the leftover original.
- **Bake.** A Bake button appears beside Export. It renders the saved trim and mix with the same `ExportPlan` into a temporary file in the library, then checks it with ffprobe (duration within one second of the plan, expected track count). Only then does it atomically replace the library file, update the row (hash, duration, tracks), reset trim and per-track gain to their defaults because they are now applied, and clear the clip's cache so the proxy rebuilds.
- **Safety valve.** A setting "keep the previous version for N days" moves the replaced file to `<library>/trash/` first. Default is 0, meaning it is deleted immediately. Every bake shows a confirmation with the current size, the expected new size, and whether it is recoverable.
- **Delete clip.** Since M5, removing a clip in any mode moves its file to the library `trash/clips` folder. Since M6 its details (tags, people, cuts, mix) are kept in the `trashed` table, and the Trash view can restore it or delete it for good. Empty trash is a third file-deleting action next to the two in the hard rules; it only touches files already in the library trash and always asks first, naming what is lost.

Bake uses fast stream copy by default, so cuts snap to keyframes. If the user picks frame-accurate, the video is re-encoded once and that loss is permanent, which the confirmation states explicitly. Because the content hash changes after a bake, the database keeps `original_hash` so a re-added copy of the source file is still recognised as already imported. Add `baked_at` and `original_hash` columns to `clip`.

## Encoding presets and size targets

Every export and bake goes through one global encoder setting plus a list of presets. A size limit becomes a computed bitrate, and the app warns before producing a clip that would look bad.

**Global encoder (Settings, Encoding).** Default codec (H.264, HEVC or AV1), container (MP4), GPU encoding (auto, off, or a chosen encoder), a quality-versus-speed choice, and default audio. H.264 is the default because it plays everywhere. The encoders map to ffmpeg as `libx264`, `libx265` and `libsvtav1` on the CPU, and `*_nvenc`, `*_amf`, `*_qsv` or `*_vaapi` on a GPU. At startup the core lists `ffmpeg -encoders` and runs a one-frame test encode with each GPU encoder, so the settings only offer ones that work on this machine.

**Presets.** Each preset has a name, resolution, frame rate, audio bitrate, an optional size limit in MB, an optional fixed video bitrate, and an optional codec (empty means the global default). Shipped presets are editable, since chat apps change their upload limits:

| Preset | Resolution | Frame rate | Limit or bitrate |
| --- | --- | --- | --- |
| Original | source | source | none, stream copy where possible |
| High | 1080p | 60 | 12 Mbps |
| Discord | 720p | 30 | max 20 MB |
| Small | 480p | 30 | max 8 MB |

The Export dialog picks a preset and lets the user override resolution, frame rate, size limit, video bitrate, audio and codec for this export only. A Result panel shows the final container, codec, size and bitrate before anything runs.

**Size targets.** The video bitrate is worked out from the limit and the length of the kept segments, with a 3 percent margin for container overhead:

```
total_kbps = (limit_MB * 8000 * 0.97) / duration_s
video_kbps = total_kbps - audio_kbps
```

Encoders that support it run two passes (`libx264`, `libx265`, `libsvtav1`); others run one pass with `-b:v`, `-maxrate` and `-bufsize`. After encoding the core checks the file size. If it is over the limit it retries once at 5 percent lower bitrate, and after that it reports the shortfall instead of looping. Example for 720p30 at 1200 kbps video and 96 kbps audio:

```
ffmpeg -y -i in.mkv -vf scale=-2:720,fps=30 -c:v libx264 -b:v 1200k -pass 1 -an -f null /dev/null
ffmpeg -i in.mkv -vf scale=-2:720,fps=30 -c:v libx264 -b:v 1200k -pass 2 -c:a aac -b:a 96k out.mp4
```

Use `NUL` instead of `/dev/null` on Windows. With several segments the same encoder settings apply to the joined trim and concat graph from the segments section.

**Quality check and warning.** Every resolution and frame rate has a minimum video bitrate. The H.264 defaults are 6.0 Mbps for 1080p60, 4.0 for 1080p30, 2.5 for 720p30 and 1.0 for 480p30. HEVC and AV1 use 60 percent of these. They are rough starting points, not measurements, and the user can edit them in Settings. If the computed video bitrate falls below the floor, the dialog shows a Low quality warning with the numbers and offers three computed fixes:

1. Shorten the clip to the longest duration that still meets the floor: `limit_MB * 8000 * 0.97 / (floor_kbps + audio_kbps)` seconds. For a 20 MB limit at 720p30 that is about 59 seconds.
2. Step down to the largest resolution whose floor is met at the current length.
3. Raise the limit to the size the clip needs at the floor, with a note that the target app may refuse it.

The user can still choose Export anyway. The warning never blocks. Warnings can be switched off in Settings, Size warnings.

**Where it is stored.** Presets and the global encoder live in the `preset` and `setting` tables (see the schema). The last-used preset is remembered per game.

## Import, folder watching and the inbox

- **Scan.** On start and on a watcher event, walk each watched source folder. A direct subfolder is a game; deeper nesting is flattened into that game. Use the `notify` crate for events and a periodic rescan as a safety net, because network and removable drives drop events.
- **Stability check.** Skip a file until its size and modified time have not changed for a few seconds, so a clip still being written by the recorder is not imported half-finished.
- **Dedup.** Hash content (a fast hash such as BLAKE3 over the whole file). A file whose hash is already in `clip.content_hash` is shown as "already imported" and never copied twice.
- **Copy.** Stream to a temporary name inside the library, fsync, rename into `clips/<game>/`, then verify the hash. Only after that, and only if the user chose it, delete the original.
- **Job queue.** Import, proxy build and export run as background jobs in a bounded worker pool with persisted state, so a crash mid-import resumes or cleanly retries. The UI shows a jobs panel with progress and cancel.
- **Probe.** `ffprobe -v error -show_format -show_streams -of json` provides duration, resolution, fps, codecs, the audio track list and the container creation time. Default track labels are "Track 1", "Track 2" or the stream title when the recorder wrote one. A name the user gave a track for the whole game (`game_track_label`) wins over both.
- **Failure handling.** An unreadable or corrupt file stays in the inbox with an error badge and a retry action. It never creates a half-made clip record.

## UI and UX

The look is clean and minimal with a few terminal touches, and the layout is a media library. Full mockups are in `docs/design/ui/`.

**Visual language**

- Dark graphite, flat surfaces, thin hairline borders, small corner radius, no shadows, glows or gradients. A clean sans-serif for text and a monospace face only for data such as timecodes, sizes and paths. Panels carry small titles set into their top border, a nod to terminal UIs.
- One calm mint accent for selection and primary actions. Each audio track keeps its own colour (blue, rose, sand) so it is recognisable in lanes and the mixer.
- A slim monospace status line at the bottom shows clip count, running jobs and library size. No modes and no key-hint strips.

**Layout**

- Left sidebar: Inbox (with count), All clips, Favourites, then games with clip counts, then People and Tags sections.
- Centre: thumbnail grid or compact list. A toolbar holds search, sort and filters.
- Right detail pane: poster, name, game, people chips, tags, notes, track list, and Open and Export buttons.
- Player view replaces the centre and right panes: video on top, track lanes with waveforms and mute, solo and gain controls beneath, a segment bar at the bottom for splitting, deleting and reordering pieces, and a metadata drawer on the right.

**Shortcuts (optional)**

| Key | Action |
| --- | --- |
| Space | Play or pause |
| Left / Right | Step back or forward (Shift for 5 seconds) |
| S | Split at the playhead |
| Delete | Remove the segment under the playhead |
| 1 to 9 | Mute or unmute audio track N |
| E | Export |
| Ctrl+F | Search the library |
| Esc | Back or close dialog |

Everything is reachable by mouse. Shortcuts are a convenience; there are no vim-style navigation keys and no command palette.

## Milestones

Five milestones take the app from a risk spike to a packaged v1. Each ends with a gate that must pass before the next one starts.

| Milestone | Scope | Gate |
| --- | --- | --- |
| M0 Spike | Prove multi-track sync (proxy plus WebAudio) in WebView2 on Windows and WebKitGTK on Linux. | Three tracks stay in sync within about 40 ms through seeks on both OSes, or a fallback is chosen. |
| M1 Library | Core, SQLite schema and migrations, watcher, inbox, import with hash-verified copy, probe, thumbnails, library grid. | Import a folder of real clips and browse them. |
| M2 Player | Proxy and per-track audio build, `MultiTrackPlayer`, lanes with waveforms, per-track mute, solo and gain. Segments: split, delete, reorder; save mix. | Open a clip and mute and solo every track live; saved segments and mix survive a restart. |
| M3 Export | Segment export (separate or joined), mix down, encoding presets, size targets and quality warnings, jobs with progress and cancel. | A joined export plays correctly and a Discord preset lands under its limit. |
| M4 Ship | Save storage mode (bake, delete originals), settings, bundled ffmpeg sidecar, Windows and Linux packages. | Installable on a clean Windows and Linux machine. |
| Later | Thumbnail hover scrub, GIF export. Docker web mode. | n/a |

The bands are in order, not to scale. M0 comes first because multi-track sync decides whether the UI runs in a webview, a browser, or on libmpv, and every later milestone depends on that answer.

## Risks and open questions

| Risk | Why it matters | Mitigation |
| --- | --- | --- |
| Webview audio sync, especially WebKitGTK on Linux | The core feature depends on several audio sources staying locked to video | Milestone 0 spike on both OSes; fallbacks are browser-served UI, then libmpv |
| Proxy build time for HEVC or AV1 sources | First open of a clip could feel slow | Build proxy as part of import with progress; remux when possible; hardware decode later |
| Disk use: original plus proxy plus audio files | Library roughly doubles for transcoded clips | Remux instead of transcode where possible; cache is deletable and rebuildable; show cache size in settings |
| Keyframe-snapped fast cuts | Cuts can start up to a second or two early | Show the snapped start in the editor; one-click switch to frame-accurate |
| Recorder still writing a file | Half-written clips imported | Stability check before listing as importable |
| Windows path and long-name issues | Failed copies, bad slugs | Normalise names, test with spaces and non-ASCII, use extended-length paths |
| ffmpeg licensing when bundling | Some builds are GPL | Pick an LGPL build or document the licence; do not ship without checking |

**Open questions for later**

- Which recorders produce the clips? Probing a sample would settle codec and track-count assumptions, and a real ffprobe dump of a few clips should be added to the repo as test fixtures.
- Should "people" later support per-game nicknames? Left out of v1; the schema can add a `person_alias(game_id, ...)` table.
- Docker web mode needs auth if exposed beyond the home network. Out of scope until then, but the HTTP API must not assume localhost trust once that mode exists.
- Is a single library enough, or do some games belong on a different drive? v1 assumes one library path.

## Working agreements for the implementing project

These are instructions for whoever builds this, human or Claude.

- **Reuse before writing.** Use ffmpeg and ffprobe for all media work, SQLite for storage, the `notify` crate for watching, `axum` for the HTTP API, `rusqlite` or `sqlx` for the database, Tauri for the desktop shell, and wavesurfer.js or a small canvas for waveforms. Do not write a media decoder, a database layer or a file watcher.
- **UI stack.** A Vite single-page app in TypeScript with Svelte, talking to the core only over the HTTP API and an event stream. No Tauri-specific calls inside UI components; keep them behind one adapter module so the same UI runs in a browser later.
- **One core, two shells.** The Rust core is a library crate with a thin binary for server mode and a thin Tauri wrapper for desktop. No feature may exist in only one shell.
- **Original files are read-only** by default. All edits are metadata until an export or a bake runs. Only two explicit actions may delete or rewrite a file: deleting an original after import, and baking edits in Save storage mode. Each needs a confirmation that states what is lost.
- **Build in milestones** (previous section). Finish and demo one before starting the next. Each milestone ends with a runnable app and a short test note.
- **Test the risky parts first.** `MultiTrackPlayer`, `ExportPlan` to ffmpeg args, the hash-verified copy, and the migration runner need automated tests. Use small generated fixtures (`ffmpeg -f lavfi` sources with three audio tracks) so tests do not need real game clips.
- **Keep it small.** No accounts, telemetry, network calls or ads. If a dependency phones home, replace it. The one exception is the updater (M5.5): the Windows app reads `latest.json` from GitHub Releases once at start, which can be turned off, and downloads only when the user presses Update.
- **Ask before big forks.** If a spike shows a decision in this doc does not hold, write the finding down and propose the change instead of silently diverging.
