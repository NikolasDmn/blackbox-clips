# M7 phase C: library, organize, trash and showcase

## What is in it

- **Search stays.** Picking a game or All clips keeps the search text and keeps applying it, so the box always matches the grid.
- **No stale grids.** A library reload that answers after a newer filter or sort change no longer replaces the newer result.
- **Sort orders.** Date added, newest recorded, oldest recorded, name, longest and largest.
- **Recording time.** Taken from the file name when it holds a date and time (OBS "2026-12-01 21-33-04", ShadowPlay "2026.12.01 - 21.33.04"), then the container, then the file's modified time.
- **Library details.** Open and Export sit at the top of the pane. The footer no longer wraps: the path is cut short and the jobs count, already in the header, is gone. Favourites shows a count.
- **Grid shortcuts.** Ctrl+A picks every clip, Escape clears a multi-selection and Delete asks to remove the selected clip or clips.
- **Remove wording.** The library, the player and bulk remove all say the same thing.
- **Bulk remove tag or person.** Next to Add tag and Add person; it suggests the names on the picked clips.
- **Organize.** Merging people, tags or games asks first and says what changes. Escape in a name field puts the old name back.
- **Trash.** Restore stays in Trash and offers a link to open the clip. Deleting warns when no original is left in a watched folder, so the trash holds the only copy. Deleting the only item is called "Delete for good", not "Empty trash".
- **Showcase.** Person and tag filters, Play all and Shuffle.

## How to test

1. Search for something, then click a game. The text stays and the grid is that game's matches.
2. Try each sort order.
3. Import a file named like "2026-11-02 20-15-00.mp4" and check its Recorded date.
4. Select a clip with the details pane open: Open and Export are at the top. Shrink the window to 800 px; the footer stays on one line.
5. Ctrl+A in the grid, then Escape. Select one clip and press Delete.
6. In Organize pick a "Merge into" target: a confirmation appears.
7. Remove a clip imported with "Delete originals", then delete it from Trash: the confirmation says it is the only copy.
8. In Showcase pick a person and press Play all.
