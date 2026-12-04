//! Keep a library file's name and folder in step with the clip's name and
//! game, so the library folder stays readable outside the app.

use std::path::Path;

use rusqlite::{params, OptionalExtension};

use crate::app::{Core, Event};
use crate::library::{free_path, safe_name};

/// Jobs that read the clip's library file.
pub(crate) fn file_busy(core: &Core, clip_id: i64) -> rusqlite::Result<bool> {
    core.db(|c| {
        c.query_row(
            "select count(*) from job where state in ('queued', 'running')
             and kind in ('build_cache', 'waveforms', 'export', 'bake')
             and json_extract(payload, '$.clip_id') = ?1",
            [clip_id],
            |r| r.get::<_, i64>(0),
        )
    })
    .map(|n| n > 0)
}

#[derive(Debug, PartialEq)]
pub enum Synced {
    /// Already named right.
    Unchanged,
    Renamed,
    /// The file is in use or could not be moved; it keeps its old name.
    Kept(String),
}

/// Move the clip's file to `clips/<game>/<name>.<ext>` if it is not there.
pub fn sync_file_name(core: &Core, clip_id: i64) -> rusqlite::Result<Synced> {
    let row: Option<(String, String, String)> = core.db(|c| {
        c.query_row(
            "select c.file_path, c.name, g.name from clip c join game g on g.id = c.game_id
             where c.id = ?1",
            [clip_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
    })?;
    let Some((rel, name, game)) = row else {
        return Ok(Synced::Unchanged);
    };
    let old = core.library.resolve(&rel);
    let ext = Path::new(&rel)
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = core.library.clips_dir().join(safe_name(&game));
    let stem = safe_name(&name);
    let wanted = if ext.is_empty() {
        dir.join(&stem)
    } else {
        dir.join(format!("{stem}.{ext}"))
    };
    if wanted == old {
        return Ok(Synced::Unchanged);
    }
    if file_busy(core, clip_id)? {
        return Ok(Synced::Kept(
            "the file is in use by a job, so it keeps its old name".into(),
        ));
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return Ok(Synced::Kept(e.to_string()));
    }
    let new = free_path(&dir, &stem, &ext);
    if let Err(e) = std::fs::rename(&old, &new) {
        return Ok(Synced::Kept(format!("the file could not be renamed ({e})")));
    }
    let Some(new_rel) = core.library.relative(&new) else {
        return Ok(Synced::Kept("library path".into()));
    };
    if let Err(e) = core.db(|c| {
        c.execute(
            "update clip set file_path = ?2 where id = ?1",
            params![clip_id, new_rel],
        )
    }) {
        // Put it back so the database stays right.
        let _ = std::fs::rename(&new, &old);
        return Err(e);
    }
    // Leave no empty game folder behind.
    if let Some(parent) = old.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    core.emit(Event::Library);
    Ok(Synced::Renamed)
}

/// Mark clips whose library file is gone, and clear the mark once it is
/// back. Checks one clip, or all of them. Returns how many are missing.
pub fn check_missing(core: &Core, clip_id: Option<i64>) -> usize {
    let rows: Vec<(i64, String, bool)> = core
        .db(|c| {
            c.prepare("select id, file_path, file_missing from clip where ?1 is null or id = ?1")?
                .query_map([clip_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
        })
        .unwrap_or_default();
    let mut missing = 0;
    let mut changed = false;
    for (id, rel, was) in rows {
        let gone = !core.library.resolve(&rel).is_file();
        missing += gone as usize;
        if gone != was {
            changed = true;
            let _ = core.db(|c| {
                c.execute(
                    "update clip set file_missing = ?2 where id = ?1",
                    params![id, gone],
                )
            });
        }
    }
    if changed {
        core.emit(Event::Library);
        core.emit(Event::Inbox);
    }
    missing
}

/// What an export or bake says when the clip's library file is gone.
pub const MISSING: &str = "the clip's file is missing from the library folder";

/// Fail with [`MISSING`], and mark the clip, if its file is gone.
pub fn require_file(core: &Core, clip_id: i64, file: &Path) -> Result<(), String> {
    if file.is_file() {
        return Ok(());
    }
    check_missing(core, Some(clip_id));
    Err(MISSING.into())
}
