//! Save storage mode: bake a clip's saved cuts and mix into its library file,
//! and delete clips. These are the only places that remove or rewrite a file
//! in the library, so each step checks before it destroys anything.

use std::path::{Path, PathBuf};

use rusqlite::params;

use crate::app::{now, Core, Event};
use crate::export::{self, CutMode, Output};
use crate::jobs::{self, JobCtx, JobKind};
use crate::library::{free_path, safe_name};
use crate::media;
use crate::settings::{self, StorageMode};

/// What a bake would change, for the confirmation dialog.
#[derive(serde::Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BakePreview {
    pub current_bytes: Option<i64>,
    pub expected_bytes: Option<f64>,
    pub kept_ms: i64,
    pub duration_ms: i64,
    pub tracks_before: usize,
    pub tracks_after: usize,
    /// Days the old file stays in the library trash; 0 means deleted.
    pub keep_previous_days: u32,
    /// False when the saved cuts and mix change nothing.
    pub changes: bool,
}

fn bake_settings(mode: CutMode) -> export::Settings {
    export::Settings {
        output: Output::Joined,
        mode,
        audio_kbps: 192,
        ..Default::default()
    }
}

pub fn preview(core: &Core, clip_id: i64, mode: CutMode) -> Result<Option<BakePreview>, String> {
    let Some(info) = jobs::export_info(core, clip_id).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let s = bake_settings(mode);
    let est = export::estimate(&info, &s);
    let kept: i64 = info.segments.iter().map(|x| x.end_ms - x.start_ms).sum();
    let whole = info.segments.len() == 1 && kept == info.duration_ms;
    let mix_default = info.tracks.iter().all(|t| !t.3 && (t.2 - 1.0).abs() < 1e-6);
    let keep_days = core.with_db(settings::load).keep_previous_days;
    Ok(Some(BakePreview {
        current_bytes: info.size_bytes,
        expected_bytes: est.estimated_bytes,
        kept_ms: kept,
        duration_ms: info.duration_ms,
        tracks_before: info.tracks.len(),
        tracks_after: export::tracks_out(&info, &s).len(),
        keep_previous_days: keep_days,
        changes: !(whole && mix_default),
    }))
}

/// Queue a bake. Refused outside Save storage mode or when nothing changes.
pub fn start(core: &Core, clip_id: i64, mode: CutMode) -> Result<(), String> {
    if core.with_db(settings::load).storage_mode != StorageMode::Save {
        return Err("Bake is only available in Save storage mode".into());
    }
    let p = preview(core, clip_id, mode)?.ok_or("no such clip")?;
    if !p.changes {
        return Err("there are no cuts or mix changes to bake".into());
    }
    jobs::enqueue(core, &JobKind::Bake { clip_id, mode })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn trash_dir(core: &Core, kind: &str) -> PathBuf {
    core.library.root.join("trash").join(kind)
}

/// Move a file into the library trash under a name that never collides.
fn to_trash(core: &Core, kind: &str, file: &Path) -> std::io::Result<PathBuf> {
    let dir = trash_dir(core, kind);
    std::fs::create_dir_all(&dir)?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let ext = file.extension().unwrap_or_default().to_string_lossy();
    let dest = free_path(&dir, &safe_name(&stem), &ext);
    std::fs::rename(file, &dest)?;
    Ok(dest)
}

pub(crate) async fn run(ctx: &JobCtx, clip_id: i64, mode: CutMode) -> Result<(), String> {
    let core = &ctx.core;
    let app = core.with_db(settings::load);
    if app.storage_mode != StorageMode::Save {
        return Err("Bake is only available in Save storage mode".into());
    }
    let info = jobs::export_info(core, clip_id)
        .map_err(|e| e.to_string())?
        .ok_or("the clip was removed")?;
    crate::files::require_file(core, clip_id, &info.src)?;
    let (old_rel, old_hash): (String, String) = core
        .db(|c| {
            c.query_row(
                "select file_path, content_hash from clip where id = ?1",
                [clip_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
        .map_err(|e| e.to_string())?;
    let old = core.library.resolve(&old_rel);
    let s = bake_settings(mode);
    let expect_tracks = export::tracks_out(&info, &s);
    let kept: i64 = info.segments.iter().map(|x| x.end_ms - x.start_ms).sum();

    // 1. Render into the app's tmp folder (in the data folder, which may be
    //    on another drive than the library).
    let tmp = core.library.tmp_dir();
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let rendered = tmp.join(format!("bake-{}.mp4", ctx.id));
    let list = tmp.join(format!("concat-{}.txt", ctx.id));
    let log = export::passlog(&tmp, ctx.id);
    let result = jobs::render(ctx, &info, &s, &info.segments, &rendered, &list, &log).await;
    let _ = std::fs::remove_file(&list);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&rendered);
        return Err(e);
    }

    // 2. Check the result before touching the library file.
    let fail = |msg: String| {
        let _ = std::fs::remove_file(&rendered);
        Err(msg)
    };
    let probed = match media::probe(&core.tools, &rendered).await {
        Ok(p) => p,
        Err(e) => return fail(format!("the baked file does not open: {e}")),
    };
    let dur = probed.duration_ms.unwrap_or(0);
    if (dur - kept).abs() > 1000 {
        return fail(format!(
            "the baked file is {:.1} s long, expected {:.1} s",
            dur as f64 / 1000.0,
            kept as f64 / 1000.0
        ));
    }
    if probed.audio.len() != expect_tracks.len() {
        return fail(format!(
            "the baked file has {} audio tracks, expected {}",
            probed.audio.len(),
            expect_tracks.len()
        ));
    }
    let new_hash = match crate::copy::hash_file(&rendered) {
        Ok(h) => h,
        Err(e) => return fail(e.to_string()),
    };
    let size = std::fs::metadata(&rendered).map(|m| m.len()).unwrap_or(0);
    ctx.progress(0.97);

    // 3. Replace the library file. Keep the old one in the trash first when
    //    the user asked for a safety window.
    let dir = old.parent().ok_or("library path")?.to_path_buf();
    let stem = old
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let same_name = old
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
    let final_path = if same_name {
        old.clone()
    } else {
        free_path(&dir, &stem, "mp4")
    };
    let kept_copy = if app.keep_previous_days > 0 {
        match to_trash(core, "baked", &old) {
            Ok(p) => Some(p),
            Err(e) => return fail(format!("could not keep the previous version: {e}")),
        }
    } else {
        None
    };
    if let Err(e) = crate::copy::move_file(&rendered, &final_path) {
        // Put the previous version back where it was.
        if let Some(p) = &kept_copy {
            let _ = std::fs::rename(p, &old);
        }
        return fail(e.to_string());
    }
    if final_path != old && old.exists() {
        let _ = std::fs::remove_file(&old);
    }

    // 4. Update the record: new file, new hash, cuts and mix applied.
    let rel = core.library.relative(&final_path).ok_or("library path")?;
    core.db(|c| {
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "update clip set file_path = ?2, content_hash = ?3,
               original_hash = coalesce(original_hash, ?4), baked_at = ?5,
               duration_ms = ?6, width = ?7, height = ?8, fps = ?9, container = ?10,
               video_codec = ?11, size_bytes = ?12, cache_ready = 0
             where id = ?1",
            params![
                clip_id, rel, new_hash, old_hash, now(), probed.duration_ms, probed.width,
                probed.height, probed.fps, probed.container, probed.video_codec, size as i64
            ],
        )?;
        tx.execute("delete from segment where clip_id = ?1", [clip_id])?;
        tx.execute("delete from audio_track where clip_id = ?1", [clip_id])?;
        for (i, (t, a)) in expect_tracks.iter().zip(&probed.audio).enumerate() {
            tx.execute(
                "insert into audio_track (clip_id, idx, label, codec, channels) values (?1, ?2, ?3, ?4, ?5)",
                params![clip_id, i as i64, t.label, a.codec, a.channels],
            )?;
        }
        tx.commit()
    })
    .map_err(|e| e.to_string())?;

    // 5. The old cache no longer matches; rebuild it.
    let _ = std::fs::remove_dir_all(core.library.cache_dir(clip_id));
    jobs::enqueue(core, &JobKind::BuildCache { clip_id }).map_err(|e| e.to_string())?;
    core.emit(Event::Library);
    Ok(())
}

/// Remove a clip from the library. Its file moves to the library's
/// `trash/clips` folder with its details kept for Restore, and is never
/// deleted here.
pub fn delete_clip(core: &Core, clip_id: i64) -> Result<Option<PathBuf>, String> {
    let rel: Option<String> = core
        .db(|c| {
            rusqlite::OptionalExtension::optional(c.query_row(
                "select file_path from clip where id = ?1",
                [clip_id],
                |r| r.get(0),
            ))
        })
        .map_err(|e| e.to_string())?;
    let Some(rel) = rel else {
        return Err("no such clip".into());
    };
    let busy: i64 = core
        .db(|c| {
            c.query_row(
                "select count(*) from job where state in ('queued', 'running')
                 and kind in ('build_cache', 'waveforms', 'export', 'bake')
                 and json_extract(payload, '$.clip_id') = ?1",
                [clip_id],
                |r| r.get(0),
            )
        })
        .map_err(|e| e.to_string())?;
    if busy > 0 {
        return Err("this clip has jobs running; wait for them or cancel them first".into());
    }
    // Keep it from coming back as new in the inbox.
    let hashes: Vec<(Option<String>, String)> = core
        .db(|c| {
            c.query_row(
                "select content_hash, original_hash, name from clip where id = ?1",
                [clip_id],
                |r| {
                    Ok(vec![
                        (r.get::<_, Option<String>>(0)?, r.get::<_, String>(2)?),
                        (r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?),
                    ])
                },
            )
        })
        .map_err(|e| e.to_string())?;
    for (hash, name) in hashes {
        if let Some(h) = hash {
            core.dismiss(&h, &name).map_err(|e| e.to_string())?;
        }
    }
    let file = core.library.resolve(&rel);
    let moved = if file.exists() {
        Some(to_trash(core, "clips", &file).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let size = moved
        .as_deref()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.len() as i64);
    let trash_rel = moved.as_deref().and_then(|p| core.library.relative(p));
    core.db(|c| {
        if let Some(rel) = &trash_rel {
            crate::trash::record(c, clip_id, rel, size)?;
        }
        c.execute("delete from clip_person where clip_id = ?1", [clip_id])?;
        c.execute("delete from clip_tag where clip_id = ?1", [clip_id])?;
        c.execute("delete from clip where id = ?1", [clip_id])
    })
    .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(core.library.cache_dir(clip_id));
    core.emit(Event::Library);
    core.emit(Event::Inbox);
    Ok(moved)
}

/// Drop previous versions of baked clips older than the safety window.
pub fn purge_baked(core: &Core) {
    let days = core.with_db(settings::load).keep_previous_days as u64;
    let Ok(entries) = std::fs::read_dir(trash_dir(core, "baked")) else {
        return;
    };
    let max = std::time::Duration::from_secs(days * 24 * 3600);
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > max);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}
