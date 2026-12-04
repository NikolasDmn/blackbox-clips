# M7 phase A: high-priority fixes

M7 works through the second polish audit (`audits/polish-audit-2.md` in the project files). Phase A covers the seven high items.

## What is in it

- **Player request loop.** The player's details refresh read the clip it then wrote, so it asked the core for the clip and its exports hundreds of times a second for as long as a clip was open. It now refreshes only when the library changes.
- **Export estimate.** The export dialog restarted its estimate timer whenever the mix array was rebuilt, so in the player it never asked and Export stayed disabled. It now ignores a rebuilt mix with the same values.
- **Typing in Details.** The clip editor copied the saved values into every field whenever the clip refreshed, which wiped notes, names and games while they were being typed. Fields the user has edited are now kept until saved; a different clip still resets them.
- **Player at small sizes.** The track lanes scroll inside their panel and the segment bar stays pinned at the bottom, so every track and the cuts can be reached at 800x520. Clips with more than three tracks get shorter lanes.
- **Inbox watcher on Linux.** Read events from the folder scan woke the watcher again, so it rescanned and sent inbox events several times a second while idle. Read events are ignored now, and a rescan that finds no change sends nothing.
- **Startup errors.** If the library folder, the database or the local connection can't be opened, the desktop app shows a message with the reason instead of closing silently.
- **Quitting with jobs running.** Closing the window (when the tray is off) or Quit in the tray asks first while imports, exports or a library move are queued or running.

## How to test

1. Open a clip and leave it for a minute. The jobs dot and CPU should stay quiet, and the core log should show no request flood.
2. In the player press Export. The Result column fills in within a moment and Export is enabled.
3. In the player's Details type a long note slowly. Nothing you type disappears.
4. Make the window as small as it goes. In the player, scroll the tracks panel to reach every track; the Segments bar stays visible.
5. On Linux, leave the app idle with a watched folder. The inbox should not refresh on its own.
6. Start an import of several clips and close the window. A dialog asks whether to quit.
