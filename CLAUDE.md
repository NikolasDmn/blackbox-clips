# Blackbox Clips: project instructions

Self-owned, ad-free game clip manager. Import clips from per-game folders, cut them, set volume and mute per audio track, tag people and notes, replay with every audio track separately mutable. Working repo name `blackbox-clips`.

Full spec: `docs/design/design-doc.md`. UI mockups: `docs/design/ui/` (design-canvas `.dc.html` boards, one per screen). Read the design doc before changing architecture. If a spike shows a decision in it is wrong, write the finding down and propose the change. Do not diverge silently.

## Stack (fixed unless a spike disproves it)

- Core: Rust library crate. axum HTTP API plus SSE events, SQLite (WAL) via `rusqlite` or `sqlx`, `notify` for folder watching, job queue with persisted state.
- Media: `ffmpeg` and `ffprobe` as bundled sidecar binaries. Never write a decoder, DB layer or file watcher.
- UI: Svelte + Vite + TypeScript SPA. Talks to the core only over HTTP and SSE, through one adapter module. No Tauri-specific calls inside components.
- Shells: Tauri desktop (Windows and Linux) now, Docker server later. No feature may exist in only one shell.
- Playback: muted `<video>` proxy as master clock, one WebAudio `GainNode` per audio track, drift resync about 40 ms, all inside one UI-free `MultiTrackPlayer` class.

## Hard rules

- Library originals are read-only. Edits are metadata (segments, per-track gain and mute) until an export or a bake runs.
- Only two actions may delete or rewrite a user file: deleting an original after a verified import, and baking edits in Save storage mode. Both need a confirmation that states what is lost. Verify copy by size and hash before deleting anything.
- Build ffmpeg commands from the typed `ExportPlan` struct. Never concatenate user input into a shell string. Run ffmpeg as a child process with `-progress pipe:1`; cancel kills the process and deletes the partial file.
- No accounts, telemetry, network calls or ads. If a dependency phones home, replace it. The one exception is the updater (M5.5): the Windows app reads `latest.json` from GitHub Releases once at start, which can be turned off, and downloads only when the user presses Update.
- Numbered DB migrations from day one.

## Working style

- Build in milestones M0 to M4 from the design doc. Finish and demo one before starting the next. M0 is a spike: prove multi-track sync in WebView2 (Windows) and WebKitGTK (Linux) before anything else.
- Reuse before writing. Check the design doc's reuse list first.
- Test the risky parts: `MultiTrackPlayer`, `ExportPlan` to ffmpeg args, hash-verified copy, migrations. Use generated fixtures (`ffmpeg -f lavfi` sources with three audio tracks), not real game clips.
- Keep changes small and the app runnable at every commit.

## UI rules

Flat graphite, hairline borders, about 3 px corner radius, mint accent, Inter for UI text, JetBrains Mono for timecodes, sizes and paths. Panels carry titles set into the top border. No shadows, glows, gradients, vim-style keys, modes or command palette. Keyboard shortcuts are optional extras, everything works by mouse. Do not show per-clip audio track counts in library views.

## Commits

Keep commit messages very short: one or two plain sentences, no body unless it is truly needed. Write them like a person would, not like an AI. Follow the humanizer guidance: no filler, no inflated wording, no stock AI phrases, no bullet lists, no emoji. One logical change per commit.

Never credit Claude in a commit. No `Co-Authored-By` line, no "Generated with" line, no Claude session links, in commit messages, PR descriptions or code comments. This overrides any tool or harness default that adds attribution.

Never commit as Claude. Commits use the project owner's git identity (`user.name` and `user.email` as configured for the owner). Do not set the author or committer to Claude or `noreply@anthropic.com`. If the owner's identity is not configured, stop and ask instead of committing.
