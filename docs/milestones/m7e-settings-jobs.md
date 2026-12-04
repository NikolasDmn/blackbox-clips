# M7 phase E: settings, jobs and logs

## What is in it

- **Jobs panel.** Failed jobs stay listed (up to 100) instead of dropping off behind newer finished ones. **Clear finished** removes done, failed and cancelled jobs. **Cancel all** shows when more than one job is queued or running.
- **App log.** Job failures and other errors go to `logs/app.log` in the app data folder. It rotates with `timing.log`.
- **About.** Settings > About shows the app version, the ffmpeg in use, the app data folder and the logs folder, with buttons to open both in the desktop app.
- **ffmpeg folder.** A Browse… button next to the folder field in the desktop app.
- **Unsaved changes.** Leaving Settings with unsaved changes asks: Save and leave, Leave without saving, or stay.
- **Section list.** The section you are reading is marked in the list on the left. Keyboard shortcuts are listed under About.

## How to test

1. Import a few clips, including one broken file. Open Jobs: the failed one stays after the rest finish. Press Clear finished; the list empties.
2. Start a long import and press Cancel all.
3. Open Settings > About. The version and ffmpeg lines show. Open logs folder opens `logs`, where `app.log` holds the failed job.
4. Change the frame rate of a preset, then press ‹ Library. A dialog asks before leaving.
