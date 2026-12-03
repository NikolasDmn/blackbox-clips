# M0 spike: multi-track sync

Goal: prove that a muted proxy `<video>` plus one WebAudio `GainNode` per audio track stays in sync in WebView2 on Windows. Gate: every track stays within about 40 ms of the video through seeks, or we pick a fallback.

## What is in the build

- `blackbox-clips.exe`: the Tauri shell. It starts the Rust core on a random `127.0.0.1` port with a per-launch token and opens the spike page in WebView2. Media is served over HTTP with range support, the same path the real app will use.
- `fixtures/`: test clips, each a cache bundle (`proxy.mp4` plus `a0.m4a`, `a1.m4a`, ...). Every whole second the video flashes white and every track beeps at once, each at its own pitch (440, 660, 880 Hz and up).
  - `1 track`, `2 tracks`, `3 tracks`: 60 s, 720p30, the usual cases.
  - `6 tracks`: 60 s, 720p30, edge case.
  - `3 tracks 5 min 1080p60`: the quality-bar clip.

The page has two audio backends:

- **AudioBuffer** decodes each track fully, then plays it with sample-exact starts.
- **Media element** streams each track through an `<audio>` element into WebAudio.

## How to test on Windows

1. Download `blackbox-clips-m0-windows` from the CI run, unzip it, and run `blackbox-clips.exe`. It is unsigned, so SmartScreen may warn: choose More info, then Run anyway.
2. Pick a clip and an audio mode at the top. It loads as soon as you pick. Check that the Sync panel names the clip and mode you expect, and note the "audio load" time.
3. Press Play and listen with headphones. On each flash all tracks should sound as one click. Two clicks close together (a flam) mean the tracks drifted apart.
4. Try mute (M), solo (S) and the volume sliders on each track. Seek with the bar and change the rate.
5. If the beep sounds early or late against the flash, try values in "A/V offset" and note the one that looks right.
6. Run the stress test (60 s of random seeks, pauses and rate changes), then press Copy report and paste the result in the thread.

Do this for `3 tracks` and `3 tracks 5 min 1080p60` in both modes, plus `6 tracks` in one mode. That is five reports.

## How to test on Linux

The Linux build (`blackbox-clips-m0-linux`, a tarball so file modes survive) holds the desktop shell, the browser server, the UI and the clips. It needs WebKitGTK 4.1 and GStreamer codecs. On Ubuntu or Debian:

```
sudo apt install libwebkit2gtk-4.1-0 gstreamer1.0-libav gstreamer1.0-plugins-good gstreamer1.0-plugins-bad
```

On Arch:

```
sudo pacman -S --needed webkit2gtk-4.1 gst-libav gst-plugins-good gst-plugins-bad
```

If the desktop window stays blank, start it with `WEBKIT_DISABLE_DMABUF_RENDERER=1`.

Then, from the unpacked folder:

- `./blackbox-clips` runs the desktop shell in WebKitGTK.
- `./blackbox-server --media fixtures --ui ui` prints a URL. Open it in Chrome or Chromium, which runs the same engine as WebView2 and is the best stand-in for Windows.

Follow the same steps as on Windows. Please say which one each report came from.

## Results so far (headless Chromium on Linux, software video)

Playwright's Chromium uses the same engine as WebView2, so these numbers are a fair preview, but they are not the gate. Each row is a 20 to 30 s stress test. Drift is audio position minus video position as the player measures it.

| Clip | Mode | Audio load | Max drift | p95 drift | Resyncs |
| --- | --- | --- | --- | --- | --- |
| 3 tracks | AudioBuffer | 760 ms | 8.0 ms | 5.4 ms | 0 |
| 3 tracks | Media element | 50 ms | 27.7 ms | 14.0 ms | 0 |
| 6 tracks | AudioBuffer | 1479 ms | 10.2 ms | 7.2 ms | 0 |
| 3 tracks 5 min 1080p60 | AudioBuffer | 3335 ms | 11.7 ms | 7.5 ms | 0 |
| 3 tracks 5 min 1080p60 | Media element | 84 ms | 45.9 ms | 23.9 ms | 3 |

The desktop shell was also launched under WebKitGTK on Linux. The core, token and CORS worked and the clips loaded and decoded there. Linux sync was not measured, since Linux is deferred.

## Findings

1. **AudioBuffer is tight but slow to open long clips.** Sync stayed under 12 ms with no resyncs through seeks, pauses and rate changes. Decoding a 5 minute clip with 3 tracks took 3.3 s, and it holds about 23 MB per stereo minute per track in memory (about 345 MB for that clip). That breaks the "click to playing under 0.5 s" budget.
2. **Media element opens instantly but is looser.** It loaded in under 0.2 s at any length, but p95 drift was 14 to 24 ms and the long clip needed a few resyncs, each of which is an audible skip. At 2x it trailed the video by a steady 38 ms, just under the threshold.
3. **AudioBuffer changes pitch at other rates.** Media elements keep pitch. This only matters for 0.5x and 2x preview.

## Proposal (needs Nick's call after the Windows numbers)

Use a hybrid backend in M3: start every track on a media element so playback begins at once, decode the AudioBuffers in the background, and switch each track to its buffer at the next pause or seek once it is ready. That keeps time-to-clip under budget and gives buffer-level sync after a few seconds. The design doc already allows media elements "for long clips", so this is a refinement, not a change of direction. If WebView2 numbers show media elements alone stay under 40 ms, the simpler option is media elements only, with a small playback-rate nudge instead of hard resyncs.

The browser fallback from the design doc also works today: `cargo run -p blackbox-server -- --media fixtures --ui ui/dist` prints a URL to open in Edge or Chrome.

## Running it from source

```
scripts/make-fixtures.sh                        # needs ffmpeg, writes fixtures/
(cd ui && npm ci && npm run build)
cargo run -p blackbox-desktop --features custom-protocol -- --media fixtures
```

Tests: `cargo test` for the core, `npm test` in `ui/` for `MultiTrackPlayer`.
