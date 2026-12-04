# M5.5: updater

## What is in it

- **Check at start.** About 5 seconds after the Windows app starts, it reads `latest.json` from the newest GitHub release. If that names a newer version, a small notice in the corner says so. Nothing is downloaded yet. Settings > Updates has a box to turn the check off.
- **Update when asked.** Update and restart (in the notice or in Settings > Updates) downloads the installer, checks its signature, and runs it in passive mode. The app closes, updates and opens again. Running jobs start again afterwards, and the notice says so first.
- **Later** hides the notice until the next start.
- **Check now** in Settings > Updates checks by hand.
- Only the Windows app updates itself. The browser build and Linux show a line saying so.

## How it works

The desktop shell does the check and the install with `tauri-plugin-updater`, and writes what it finds into the core. The UI reads it over HTTP like everything else (`GET /api/update`, `POST /api/update/check`, `POST /api/update/install`) and gets an `update` event when it changes.

The release workflow signs the installer with the key in the `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` repository secrets, then uploads `Blackbox-Clips_<version>_x64-setup.exe`, its `.sig` and `latest.json`. The public key is in `desktop/tauri.conf.json`. `requireSignedVersion` is on, so an old signed installer can't be passed off as a newer version.

If the private key is lost, installed copies can't take updates any more; they would need a manual install of a build with a new public key. Keep a copy of the key somewhere safe.

## How to test

1. Install 0.6.0. Publish a 0.6.1 release (or any newer one) with the workflow.
2. Start 0.6.0. Within a few seconds the notice shows 0.6.1 with its notes.
3. Press Later; it goes away. Settings > Updates still offers Update and restart.
4. Press Update and restart. A progress bar runs, the installer runs without questions, and 0.6.1 opens with the library as it was.

## Where updates live

This repository is private, and GitHub answers 404 to anyone not signed in, so the app can't read its releases. The release workflow also publishes the installer, its `.sig` and `latest.json` to the public repository `NikolasDmn/blackbox-clips-releases`, using the `RELEASES_TOKEN` secret (a fine-grained token with Contents: read and write on that repository only). The app's endpoint points there. The quick `signing-key` job also checks that the token can write there.
