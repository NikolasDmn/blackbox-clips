//! The library trash. Removing a clip moves its file to `trash/clips` and
//! keeps its details here, so Restore brings back the clip with its tags,
//! people, cuts and mix. Empty trash is the only thing that deletes these
//! files, and the UI asks first.

use std::path::Path;

use rusqlite::types::{Value, ValueRef};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use serde_json::{Map, Value as Json};

use crate::app::{now, Core, Event};
use crate::jobs::{self, JobKind};
use crate::library::{free_path, safe_name};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// None for a file in the trash folder that has no details kept, such as
    /// one removed by an older version.
    pub id: Option<i64>,
    pub name: String,
    pub game: String,
    pub file: Option<String>,
    pub size_bytes: Option<i64>,
    pub removed_at: Option<String>,
    pub restorable: bool,
    /// True when no original of this clip is left in a watched folder, so the
    /// trash holds the only copy. False when one is found, None if unknown.
    pub only_copy: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Emptied {
    pub files: usize,
    pub bytes: u64,
}

fn row_json(r: &Row, names: &[String]) -> rusqlite::Result<Map<String, Json>> {
    let mut m = Map::new();
    for (i, n) in names.iter().enumerate() {
        let v = match r.get_ref(i)? {
            ValueRef::Null | ValueRef::Blob(_) => Json::Null,
            ValueRef::Integer(v) => v.into(),
            ValueRef::Real(f) => f.into(),
            ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
        };
        m.insert(n.clone(), v);
    }
    Ok(m)
}

fn rows(c: &Connection, sql: &str, clip_id: i64) -> rusqlite::Result<Vec<Json>> {
    let mut st = c.prepare(sql)?;
    let names: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
    let out = st
        .query_map([clip_id], |r| row_json(r, &names).map(Json::Object))?
        .collect();
    out
}

fn names(c: &Connection, sql: &str, clip_id: i64) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare(sql)?;
    let out = st.query_map([clip_id], |r| r.get(0))?.collect();
    out
}

/// Everything about a clip that Restore needs, as JSON. Columns are kept by
/// name, so a snapshot taken before a later migration still restores.
pub(crate) fn snapshot(c: &Connection, clip_id: i64) -> rusqlite::Result<Json> {
    let clip = rows(c, "select * from clip where id = ?1", clip_id)?
        .into_iter()
        .next()
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    Ok(serde_json::json!({
        "clip": clip,
        "tracks": rows(c, "select * from audio_track where clip_id = ?1", clip_id)?,
        "segments": rows(c, "select * from segment where clip_id = ?1", clip_id)?,
        "tags": names(c, "select t.name from clip_tag ct join tag t on t.id = ct.tag_id where ct.clip_id = ?1", clip_id)?,
        "people": names(c, "select p.name from clip_person cp join person p on p.id = cp.person_id where cp.clip_id = ?1", clip_id)?,
    }))
}

/// Keep a removed clip's details. `file` is the trash file, relative to the
/// library root.
pub(crate) fn record(
    c: &Connection,
    clip_id: i64,
    file: &str,
    size: Option<i64>,
) -> rusqlite::Result<()> {
    let (name, game): (String, String) = c.query_row(
        "select c.name, g.name from clip c join game g on g.id = c.game_id where c.id = ?1",
        [clip_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let data = snapshot(c, clip_id)?;
    c.execute(
        "insert into trashed (name, game, file, size_bytes, removed_at, data)
         values (?1, ?2, ?3, ?4, ?5, ?6)",
        params![name, game, file, size, now(), data.to_string()],
    )?;
    Ok(())
}

fn trash_clips(core: &Core) -> std::path::PathBuf {
    core.library.root.join("trash").join("clips")
}

/// How many originals of a trashed clip are still on disk in watched folders,
/// matched by the hashes kept with it. None when no hash was kept.
fn originals_left(c: &rusqlite::Connection, data: &str) -> Option<usize> {
    let data: Json = serde_json::from_str(data).ok()?;
    let clip = data["clip"].as_object()?;
    let hashes: Vec<&str> = ["content_hash", "original_hash"]
        .iter()
        .filter_map(|k| clip.get(*k).and_then(Json::as_str))
        .collect();
    if hashes.is_empty() {
        return None;
    }
    let mut found = 0;
    for h in hashes {
        let paths: Vec<String> = c
            .prepare("select path from inbox_file where hash = ?1")
            .and_then(|mut st| {
                st.query_map([h], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()
            })
            .unwrap_or_default();
        found += paths
            .iter()
            .filter(|p| std::path::Path::new(p).is_file())
            .count();
    }
    Some(found)
}

pub fn list(core: &Core) -> rusqlite::Result<Vec<Item>> {
    let mut items: Vec<Item> = core.db(|c| {
        c.prepare(
            "select id, name, game, file, size_bytes, removed_at, data from trashed
             order by removed_at desc",
        )?
        .query_map([], |r| {
            let data: String = r.get(6)?;
            Ok(Item {
                id: Some(r.get(0)?),
                name: r.get(1)?,
                game: r.get(2)?,
                file: r.get(3)?,
                size_bytes: r.get(4)?,
                removed_at: r.get(5)?,
                restorable: false,
                only_copy: originals_left(c, &data).map(|n| n == 0),
            })
        })?
        .collect()
    })?;
    for it in &mut items {
        it.restorable = it
            .file
            .as_deref()
            .is_some_and(|f| core.library.resolve(f).is_file());
    }
    // Files from before details were kept, or put there by hand.
    if let Ok(entries) = std::fs::read_dir(trash_clips(core)) {
        let known: std::collections::HashSet<String> =
            items.iter().filter_map(|i| i.file.clone()).collect();
        for e in entries.flatten() {
            let path = e.path();
            if !path.is_file() {
                continue;
            }
            let Some(rel) = core.library.relative(&path) else {
                continue;
            };
            if known.contains(&rel) {
                continue;
            }
            items.push(Item {
                id: None,
                name: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                game: String::new(),
                file: Some(rel),
                size_bytes: e.metadata().ok().map(|m| m.len() as i64),
                removed_at: None,
                restorable: false,
                only_copy: None,
            });
        }
    }
    Ok(items)
}

fn to_value(j: &Json) -> Value {
    match j {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Integer(*b as i64),
        Json::Number(n) => n
            .as_i64()
            .map(Value::Integer)
            .or_else(|| n.as_f64().map(Value::Real))
            .unwrap_or(Value::Null),
        Json::String(s) => Value::Text(s.clone()),
        other => Value::Text(other.to_string()),
    }
}

/// Insert a row from a snapshot, keeping only columns the table still has.
fn insert_row(
    c: &Connection,
    table: &str,
    row: &Map<String, Json>,
    overrides: &[(&str, Value)],
) -> rusqlite::Result<()> {
    let have: Vec<String> = c
        .prepare(&format!("select name from pragma_table_info('{table}')"))?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut cols = Vec::new();
    let mut vals = Vec::new();
    for col in &have {
        if col == "id" {
            continue;
        }
        if let Some((_, v)) = overrides.iter().find(|(k, _)| k == col) {
            cols.push(col.clone());
            vals.push(v.clone());
        } else if let Some(v) = row.get(col) {
            cols.push(col.clone());
            vals.push(to_value(v));
        }
    }
    let marks: Vec<String> = (1..=cols.len()).map(|i| format!("?{i}")).collect();
    c.execute(
        &format!(
            "insert into {table} ({}) values ({})",
            cols.join(", "),
            marks.join(", ")
        ),
        rusqlite::params_from_iter(vals),
    )?;
    Ok(())
}

fn id_for(c: &Connection, table: &str, name: &str) -> rusqlite::Result<i64> {
    c.execute(
        &format!("insert or ignore into {table} (name) values (?1)"),
        [name],
    )?;
    c.query_row(
        &format!("select id from {table} where name = ?1"),
        [name],
        |r| r.get(0),
    )
}

/// Put a removed clip back in the library. Returns its new id.
pub fn restore(core: &Core, id: i64) -> Result<i64, String> {
    let row: Option<(String, String, Option<String>, String)> = core
        .db(|c| {
            c.query_row(
                "select name, game, file, data from trashed where id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
        })
        .map_err(|e| e.to_string())?;
    let (name, game, file, data) = row.ok_or("that item is no longer in the trash")?;
    let src = file
        .map(|f| core.library.resolve(&f))
        .filter(|p| p.is_file())
        .ok_or("the file is no longer in the trash folder")?;
    let data: Json = serde_json::from_str(&data).map_err(|e| e.to_string())?;
    let clip = data["clip"]
        .as_object()
        .ok_or("no details were kept for this clip")?;
    let hash = clip
        .get("content_hash")
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string();
    if core.clip_with_hash(&hash).is_some() {
        return Err("this clip is already in the library".into());
    }

    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = core.library.clips_dir().join(safe_name(&game));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = free_path(&dir, &safe_name(&name), &ext);
    std::fs::rename(&src, &dest).map_err(|e| e.to_string())?;
    let rel = core.library.relative(&dest).ok_or("library path")?;

    let inserted = core.db(|c| {
        let tx = c.unchecked_transaction()?;
        let game_id = id_for(&tx, "game", &game)?;
        insert_row(
            &tx,
            "clip",
            clip,
            &[
                ("game_id", Value::Integer(game_id)),
                ("file_path", Value::Text(rel.clone())),
                ("cache_ready", Value::Integer(0)),
                ("prep_error", Value::Null),
                ("file_missing", Value::Integer(0)),
            ],
        )?;
        let clip_id = tx.last_insert_rowid();
        for (table, key) in [("audio_track", "tracks"), ("segment", "segments")] {
            for r in data[key].as_array().into_iter().flatten() {
                if let Some(r) = r.as_object() {
                    insert_row(&tx, table, r, &[("clip_id", Value::Integer(clip_id))])?;
                }
            }
        }
        for (table, link, col, key) in [
            ("tag", "clip_tag", "tag_id", "tags"),
            ("person", "clip_person", "person_id", "people"),
        ] {
            for n in data[key].as_array().into_iter().flatten() {
                if let Some(n) = n.as_str() {
                    let other = id_for(&tx, table, n)?;
                    tx.execute(
                        &format!("insert or ignore into {link} (clip_id, {col}) values (?1, ?2)"),
                        params![clip_id, other],
                    )?;
                }
            }
        }
        let original = clip.get("original_hash").and_then(Json::as_str);
        tx.execute(
            "delete from dismissed where hash = ?1 or hash = ?2",
            params![hash, original],
        )?;
        tx.execute("delete from trashed where id = ?1", [id])?;
        tx.commit()?;
        Ok(clip_id)
    });
    let clip_id = match inserted {
        Ok(id) => id,
        Err(e) => {
            let _ = std::fs::rename(&dest, &src);
            return Err(e.to_string());
        }
    };
    jobs::enqueue(core, &JobKind::BuildCache { clip_id }).map_err(|e| e.to_string())?;
    core.emit(Event::Library);
    core.emit(Event::Inbox);
    Ok(clip_id)
}

fn remove(path: &Path) -> std::io::Result<u64> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    match std::fs::remove_file(path) {
        Ok(()) => Ok(size),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(e),
    }
}

/// Delete trashed clips for good: the given ones, or everything in
/// `trash/clips` when `ids` is None.
pub fn empty(core: &Core, ids: Option<&[i64]>) -> Result<Emptied, String> {
    let rows: Vec<(i64, Option<String>)> = core
        .db(|c| {
            c.prepare("select id, file from trashed")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(|e| e.to_string())?;
    let mut out = Emptied { files: 0, bytes: 0 };
    for (id, file) in rows {
        if ids.is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        if let Some(f) = file {
            let bytes = remove(&core.library.resolve(&f)).map_err(|e| e.to_string())?;
            out.bytes += bytes;
            out.files += 1;
        }
        core.db(|c| c.execute("delete from trashed where id = ?1", [id]))
            .map_err(|e| e.to_string())?;
    }
    if ids.is_none() {
        if let Ok(entries) = std::fs::read_dir(trash_clips(core)) {
            for e in entries.flatten() {
                if e.path().is_file() {
                    out.bytes += remove(&e.path()).map_err(|e| e.to_string())?;
                    out.files += 1;
                }
            }
        }
    }
    core.emit(Event::Library);
    Ok(out)
}
