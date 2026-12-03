# M2: organize

Goal: name clips and add people, tags, notes and favourites, then find clips again by game, person, tag or text.

## What is in it

- **Clip details.** The details pane edits the name, game, people, tags, notes and favourite star. Each field saves when it loses focus or changes. Changing the game only changes the record; the file in `clips/` stays where it is.
- **People.** A reusable list. Typing a name suggests known people. Matching ignores case and also checks aliases, so "sammy" links Sam if "sammy" is one of Sam's aliases. A name or alias can belong to only one person.
- **Tags.** Free-form and case-insensitive. A tag no clip uses any more disappears.
- **Manage people and tags.** "Manage" in the sidebar opens a page to rename, set aliases, merge and delete. Merging a person keeps the old name as an alias. Deleting only removes the person or tag from clips; no clip or file is touched.
- **Find clips.** The sidebar has All clips, Favourites, games, people and tags. People and tags toggle as filters, and a clip must match all selected ones. The search box (Ctrl+F) matches every word against name, notes, game, people, aliases and tags. Sorting works as before.
- **Database.** Migration 0003 adds indexes for the people, tag and game filters.

## How to test

Use the M2 test bundle from CI the same way as the M1 one.

1. Open a clip, give it a name, two people and a tag, write a note and star it.
2. On a second clip, start typing one of the same people and pick the suggestion.
3. Click a person in the sidebar, then a second person, and check that only clips with both remain. Clear the filters.
4. Search for a word from a note, a person's name and a tag.
5. Open Manage, add an alias, then merge one person into another and check the clip counts.
6. Restart the app and check that everything is still there.

## Results here

- Core tests cover name cleanup, alias matching, merge and delete of people and tags, clip edits, and every filter including search text with `%` and `_`.
- An API test runs the same flow over HTTP, including conflict, not-found and bad-input responses.
- Browser run in headless Chromium against the server: editing, autocomplete, search, person filters, favourites and merging all worked.
