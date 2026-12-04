//! Persisted background jobs: import a file, then build its cache bundle.
//! A small pool of workers takes queued jobs one at a time.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::app::{now, Core, Event};
use crate::copy::{verified_copy, CopyError};
use crate::edit::{self, Segment};
use crate::export;
use crate::library::{free_path, safe_name};
use crate::media::{self, MediaError};
use crate::waveform;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobKind {
    /// Copy a file from a source folder into the library. Never touches the
    /// original.
    Import {
        path: String,
        game: String,
        /// Move the original to the recycle bin once the library copy is
        /// verified by size and hash and ffprobe can read it.
        #[serde(default)]
        delete_original: bool,
        /// The file was dropped or picked in the app and staged under the
        /// library's `uploads/` folder; remove that staged copy afterwards.
        #[serde(default)]
        uploaded: bool,
    },
    /// Build proxy video, one audio file per track and a thumbnail.
    BuildCache { clip_id: i64 },
    /// Peak data for the player's track lanes. Part of `BuildCache`; queued
    /// alone for clips whose cache was built before waveforms existed.
    Waveforms { clip_id: i64 },
    /// Render one output file from a clip's segments and saved mix. The
    /// segments are a snapshot from when the export was asked for.
    Export {
        clip_id: i64,
        segments: Vec<Segment>,
        settings: export::Settings,
        /// "(n)" number among separate files.
        part: Option<usize>,
    },
    /// Save storage mode only: render the saved cuts and mix into the
    /// library file itself.
    Bake { clip_id: i64, mode: export::CutMode },
    /// Copy the whole library to a new folder and switch to it on restart.
    MoveLibrary { to: String },
}

impl JobKind {
    fn name(&self) -> &'static str {
        match self {
            JobKind::Import { .. } => "import",
            JobKind::BuildCache { .. } => "build_cache",
            JobKind::Waveforms { .. } => "waveforms",
            JobKind::Export { .. } => "export",
            JobKind::Bake { .. } => "bake",
            JobKind::MoveLibrary { .. } => "move_library",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub id: i64,
    pub kind: String,
    pub label: String,
    /// The clip a job works on, if any.
    pub clip_id: Option<i64>,
    pub state: String,
    pub progress: f64,
    pub error: Option<String>,
    pub updated_at: String,
    /// The file a finished export made, so the jobs list can show it.
    pub export_id: Option<i64>,
}

pub fn enqueue(core: &Core, job: &JobKind) -> rusqlite::Result<i64> {
    let payload = serde_json::to_string(job).expect("job serializes");
    let id = core.db(|c| {
        let t = now();
        c.execute(
            "insert into job (kind, payload, created_at, updated_at) values (?1, ?2, ?3, ?3)",
            params![job.name(), payload, t],
        )?;
        Ok(c.last_insert_rowid())
    })?;
    core.work.notify_waiters();
    core.work.notify_one();
    core.emit(Event::Jobs);
    Ok(id)
}

/// Paths with an import queued or running, so the inbox can show them.
pub fn pending_imports(core: &Core) -> Vec<String> {
    core.db(|c| {
        c.prepare(
            "select payload from job where kind = 'import' and state in ('queued', 'running')",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()
    })
    .unwrap_or_default()
    .into_iter()
    .filter_map(|p| match serde_json::from_str(&p) {
        Ok(JobKind::Import { path, .. }) => Some(path),
        _ => None,
    })
    .collect()
}

/// Active jobs plus the most recent finished ones.
pub fn list(core: &Core) -> Vec<JobView> {
    core.db(|c| {
        c.prepare(
            "select * from (
               select id, payload, state, progress, error, updated_at from job
               where state in ('queued', 'running')
               union all
               select * from (select id, payload, state, progress, error, updated_at from job
                 where state = 'failed' order by updated_at desc limit 100)
               union all
               select * from (select id, payload, state, progress, error, updated_at from job
                 where state in ('done', 'cancelled') order by updated_at desc limit 20)
             ) order by id desc",
        )?
        .query_map([], |r| {
            let payload: String = r.get(1)?;
            let parsed = serde_json::from_str::<JobKind>(&payload);
            let clip_id = match &parsed {
                Ok(
                    JobKind::BuildCache { clip_id }
                    | JobKind::Waveforms { clip_id }
                    | JobKind::Export { clip_id, .. }
                    | JobKind::Bake { clip_id, .. },
                ) => Some(*clip_id),
                _ => None,
            };
            let (kind, label) = match parsed {
                Ok(JobKind::Import { path, .. }) => (
                    "import".to_string(),
                    Path::new(&path)
                        .file_name()
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or(path),
                ),
                Ok(
                    job @ (JobKind::BuildCache { clip_id }
                    | JobKind::Waveforms { clip_id }
                    | JobKind::Bake { clip_id, .. }),
                ) => (
                    job.name().to_string(),
                    c.query_row("select name from clip where id = ?1", [clip_id], |r| {
                        r.get(0)
                    })
                    .unwrap_or_else(|_| format!("clip {clip_id}")),
                ),
                Ok(JobKind::Export {
                    clip_id,
                    part,
                    settings,
                    ..
                }) => {
                    let chosen = settings
                        .name
                        .as_deref()
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                        .map(str::to_owned);
                    let name: String = match chosen {
                        Some(n) => n,
                        None => c
                            .query_row("select name from clip where id = ?1", [clip_id], |r| {
                                r.get(0)
                            })
                            .unwrap_or_else(|_| format!("clip {clip_id}")),
                    };
                    ("export".to_string(), export::output_stem(&name, part))
                }
                Ok(JobKind::MoveLibrary { to }) => ("move_library".to_string(), to),
                Err(_) => ("unknown".to_string(), String::new()),
            };
            let id: i64 = r.get(0)?;
            let export_id = if kind == "export" {
                c.query_row("select id from export where job_id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()?
            } else {
                None
            };
            Ok(JobView {
                id,
                export_id,
                kind,
                label,
                clip_id,
                state: r.get(2)?,
                progress: r.get(3)?,
                error: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?
        .collect()
    })
    .unwrap_or_default()
}

/// How many jobs are queued or running, for a warning before the app quits.
pub fn active_count(core: &Core) -> usize {
    core.db(|c| {
        c.query_row(
            "select count(*) from job where state in ('queued', 'running')",
            [],
            |r| r.get::<_, i64>(0),
        )
    })
    .map(|n| n as usize)
    .unwrap_or(0)
}

/// Remove finished, failed and cancelled jobs from the list.
pub fn clear_finished(core: &Core) -> usize {
    let n = core
        .db(|c| {
            c.execute(
                "delete from job where state in ('done', 'failed', 'cancelled')",
                [],
            )
        })
        .unwrap_or(0);
    core.emit(Event::Jobs);
    n
}

/// Cancel every queued and running job.
pub fn cancel_all(core: &Core) -> usize {
    let ids: Vec<i64> = core
        .db(|c| {
            c.prepare("select id from job where state in ('queued', 'running')")?
                .query_map([], |r| r.get(0))?
                .collect()
        })
        .unwrap_or_default();
    ids.iter().filter(|&&id| cancel(core, id)).count()
}

/// Cancel a queued job, or ask a running one to stop.
pub fn cancel(core: &Core, id: i64) -> bool {
    let state: Option<String> = core
        .db(|c| {
            c.query_row("select state from job where id = ?1", [id], |r| r.get(0))
                .optional()
        })
        .ok()
        .flatten();
    match state.as_deref() {
        Some("queued") => {
            let _ = core.db(|c| {
                c.execute(
                    "update job set state = 'cancelled', updated_at = ?2 where id = ?1 and state = 'queued'",
                    params![id, now()],
                )
            });
            core.emit(Event::Jobs);
            core.emit(Event::Inbox);
            true
        }
        Some("running") => {
            core.cancelled.lock().unwrap().insert(id);
            true
        }
        _ => false,
    }
}

fn claim(core: &Core) -> Option<(i64, JobKind)> {
    core.db(|c| {
        let tx = c.unchecked_transaction()?;
        let next: Option<(i64, String)> = tx
            .query_row(
                // Playback prep first so a clip plays soon after its import,
                // even behind a long queue of imports.
                "select id, payload from job where state = 'queued'
                 order by case kind
                   when 'build_cache' then 0
                   when 'export' then 1
                   when 'bake' then 1
                   when 'waveforms' then 3
                   else 2 end, id
                 limit 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((id, _)) = &next {
            tx.execute(
                "update job set state = 'running', updated_at = ?2 where id = ?1",
                params![id, now()],
            )?;
        }
        tx.commit()?;
        Ok(next)
    })
    .ok()
    .flatten()
    .and_then(|(id, payload)| match serde_json::from_str(&payload) {
        Ok(kind) => Some((id, kind)),
        Err(e) => {
            finish(core, id, Err(format!("unreadable job: {e}")));
            None
        }
    })
}

fn finish(core: &Core, id: i64, result: Result<(), String>) {
    let was_cancelled = core.cancelled.lock().unwrap().remove(&id);
    let (state, error) = match result {
        Ok(()) => ("done", None),
        Err(_) if was_cancelled => ("cancelled", None),
        Err(e) => {
            core.log(&format!("job {id} failed: {e}"));
            ("failed", Some(e))
        }
    };
    let _ = core.db(|c| {
        c.execute(
            "update job set state = ?2, error = ?3, progress = case when ?2 = 'done' then 1 else progress end,
             updated_at = ?4 where id = ?1",
            params![id, state, error, now()],
        )
    });
    core.emit(Event::Jobs);
}

pub async fn worker(core: Arc<Core>) {
    loop {
        let notified = core.work.notified();
        match claim(&core) {
            Some((id, kind)) => {
                core.emit(Event::Jobs);
                let ctx = JobCtx {
                    core: core.clone(),
                    id,
                    last: std::sync::Mutex::new(Instant::now()),
                };
                // A job can succeed with a note for the jobs list, such as an
                // original that could not be deleted.
                let result: Result<Option<String>, String> = match &kind {
                    JobKind::Import {
                        path,
                        game,
                        delete_original,
                        uploaded,
                    } => {
                        let r = import(&ctx, Path::new(path), game, *delete_original).await;
                        if *uploaded {
                            crate::upload::remove_staged(&core, Path::new(path));
                        }
                        r
                    }
                    JobKind::BuildCache { clip_id } => {
                        let r = build_cache(&ctx, *clip_id).await;
                        record_prep(&core, *clip_id, &r, ctx.cancelled());
                        r.map(|_| None)
                    }
                    JobKind::Waveforms { clip_id } => {
                        build_waveforms(&ctx, *clip_id, |_| {}).await.map(|_| None)
                    }
                    JobKind::Export {
                        clip_id,
                        segments,
                        settings,
                        part,
                    } => run_export(&ctx, *clip_id, segments, settings, *part).await,
                    JobKind::Bake { clip_id, mode } => {
                        crate::bake::run(&ctx, *clip_id, *mode).await.map(|_| None)
                    }
                    JobKind::MoveLibrary { to } => {
                        crate::relocate::run(&ctx, Path::new(to)).await.map(Some)
                    }
                };
                if let JobKind::Import { path, .. } = &kind {
                    record_import(&core, path, &result, ctx.cancelled());
                    // Republish so the row leaves "importing" right away.
                    core.rescan();
                    core.emit(Event::Inbox);
                }
                let note = result.as_ref().ok().cloned().flatten();
                finish(&core, id, result.map(|_| ()));
                if let Some(n) = note {
                    let _ = core.db(|c| {
                        c.execute("update job set error = ?2 where id = ?1", params![id, n])
                    });
                    core.emit(Event::Jobs);
                }
            }
            None => {
                // Wake on new work, or every few seconds as a safety net.
                let _ = tokio::time::timeout(Duration::from_secs(5), notified).await;
            }
        }
    }
}

/// Keep why a clip's playback files failed, so the UI can say so instead of
/// showing "preparing" forever. A cancel counts as a failure for the same
/// reason.
fn record_prep(core: &Core, clip_id: i64, result: &Result<(), String>, cancelled: bool) {
    let error = match result {
        Ok(()) => None,
        Err(_) if cancelled => Some("cancelled".to_string()),
        Err(e) => Some(e.clone()),
    };
    let _ = core.db(|c| {
        c.execute(
            "update clip set prep_error = ?2 where id = ?1",
            params![clip_id, error],
        )
    });
    core.emit(Event::Library);
}

/// Keep why an import failed, for the inbox row.
pub(crate) fn record_import(
    core: &Core,
    path: &str,
    result: &Result<Option<String>, String>,
    cancelled: bool,
) {
    let error = match result {
        Err(e) if !cancelled => Some(e.clone()),
        _ => None,
    };
    let _ = core.db(|c| {
        c.execute(
            "update inbox_file set import_error = ?2 where path = ?1",
            params![path, error],
        )
    });
}

/// Build a clip's playback files again after a failure.
pub fn retry_prep(core: &Core, clip_id: i64) -> rusqlite::Result<bool> {
    let exists: bool = core.db(|c| {
        c.query_row("select count(*) from clip where id = ?1", [clip_id], |r| {
            r.get::<_, i64>(0)
        })
        .map(|n| n > 0)
    })?;
    if !exists {
        return Ok(false);
    }
    let busy: i64 = core.db(|c| {
        c.query_row(
            "select count(*) from job where kind = 'build_cache' and state in ('queued', 'running')
             and json_extract(payload, '$.clip_id') = ?1",
            [clip_id],
            |r| r.get(0),
        )
    })?;
    core.db(|c| c.execute("update clip set prep_error = null where id = ?1", [clip_id]))?;
    if busy == 0 {
        enqueue(core, &JobKind::BuildCache { clip_id })?;
    }
    core.emit(Event::Library);
    Ok(true)
}

/// Queue a failed or cancelled job again with the same work.
pub fn retry(core: &Core, id: i64) -> rusqlite::Result<Option<i64>> {
    let row: Option<(String, String)> = core.db(|c| {
        c.query_row("select payload, state from job where id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()
    })?;
    let Some((payload, state)) = row else {
        return Ok(None);
    };
    if state != "failed" && state != "cancelled" {
        return Ok(None);
    }
    let Ok(kind) = serde_json::from_str::<JobKind>(&payload) else {
        return Ok(None);
    };
    if let JobKind::BuildCache { clip_id } = kind {
        retry_prep(core, clip_id)?;
        return Ok(Some(id));
    }
    if let JobKind::Import { path, .. } = &kind {
        record_import(core, path, &Ok(None), false);
        core.emit(Event::Inbox);
    }
    enqueue(core, &kind).map(Some)
}

pub(crate) struct JobCtx {
    pub(crate) core: Arc<Core>,
    pub(crate) id: i64,
    last: std::sync::Mutex<Instant>,
}

impl JobCtx {
    pub(crate) fn cancelled(&self) -> bool {
        self.core.cancelled.lock().unwrap().contains(&self.id)
    }

    /// Store progress at most a few times a second.
    pub(crate) fn progress(&self, fraction: f64) {
        let mut last = self.last.lock().unwrap();
        if last.elapsed() < Duration::from_millis(250) && fraction < 1.0 {
            return;
        }
        *last = Instant::now();
        let _ = self.core.db(|c| {
            c.execute(
                "update job set progress = ?2 where id = ?1",
                params![self.id, fraction],
            )
        });
        self.core.emit(Event::Jobs);
    }
}

fn mtime_iso(path: &Path) -> Option<String> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    let dt: chrono::DateTime<chrono::Utc> = t.into();
    Some(dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

async fn import(
    ctx: &JobCtx,
    src: &Path,
    game: &str,
    delete_original: bool,
) -> Result<Option<String>, String> {
    let core = &ctx.core;
    if crate::inbox::in_use(src) {
        return Err(
            "the file is still being written. Try again when the recording has ended".into(),
        );
    }
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "clip".into());
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // The inbox may already know this file is in the library. Then there is
    // nothing to copy, unless the library's copy went missing.
    if let Some(hash) = crate::inbox::known_hash(core, src) {
        if core.clip_with_hash(&hash).is_some() && !core.clip_file_missing(&hash) {
            core.emit(Event::Inbox);
            return Ok(if delete_original {
                delete_verified_original(core, src, &hash).await
            } else {
                None
            });
        }
    }

    let dir = core.library.clips_dir().join(safe_name(game));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = free_path(&dir, &safe_name(&stem), &safe_name(&ext));

    let copied = {
        let src = src.to_path_buf();
        let dest = dest.clone();
        let tmp = core.library.tmp_dir();
        let core2 = core.clone();
        let id = ctx.id;
        tokio::task::spawn_blocking(move || {
            let mut last = Instant::now();
            verified_copy(&src, &dest, &tmp, |done, total| {
                if last.elapsed() > Duration::from_millis(250) {
                    last = Instant::now();
                    let f = if total == 0 {
                        1.0
                    } else {
                        done as f64 / total as f64 * 0.9
                    };
                    let _ = core2.db(|c| {
                        c.execute("update job set progress = ?2 where id = ?1", params![id, f])
                    });
                    core2.emit(Event::Jobs);
                }
                !core2.cancelled.lock().unwrap().contains(&id)
            })
        })
        .await
        .map_err(|e| e.to_string())?
    };
    let copied = match copied {
        Ok(c) => c,
        Err(CopyError::Cancelled) => return Err("cancelled".into()),
        Err(e) => return Err(e.to_string()),
    };

    // A clip that lost its library file gets this copy in its place. The
    // copy can land on the clip's old path, and a missing-file check may
    // clear the flag before this runs; that clip is relinked too, or the
    // copy would be taken for a duplicate below and deleted.
    let relinked = core
        .db(|c| {
            let rel = core.library.relative(&copied.path).unwrap_or_default();
            c.query_row(
                "update clip set file_path = ?2, file_missing = 0
                 where content_hash = ?1 and (file_missing = 1 or file_path = ?2)
                 returning id, cache_ready",
                params![copied.hash, rel],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)),
            )
            .optional()
        })
        .map_err(|e| e.to_string())?;
    if let Some((clip_id, cache_ready)) = relinked {
        if !cache_ready {
            enqueue(core, &JobKind::BuildCache { clip_id }).map_err(|e| e.to_string())?;
        }
        core.emit(Event::Library);
        core.emit(Event::Inbox);
        return Ok(if delete_original {
            delete_verified_original(core, src, &copied.hash).await
        } else {
            None
        });
    }

    // Our own fresh copy can go if the content is already in the library.
    if core.clip_with_hash(&copied.hash).is_some() {
        let _ = std::fs::remove_file(&copied.path);
        core.emit(Event::Inbox);
        return Ok(if delete_original {
            delete_verified_original(core, src, &copied.hash).await
        } else {
            None
        });
    }

    let info = match media::probe(&core.tools, &copied.path).await {
        Ok(i) => i,
        Err(e) => {
            let _ = std::fs::remove_file(&copied.path);
            return Err(format!("not a playable video: {e}"));
        }
    };
    ctx.progress(0.95);

    let game_id = core.game_id(game).map_err(|e| e.to_string())?;
    let rel = core.library.relative(&copied.path).ok_or("library path")?;
    // A time in the file name is what the recorder meant; container and
    // file times can be reset by remuxing or copying.
    let recorded = crate::recorded::from_name(src)
        .or_else(|| info.creation_time.clone())
        .or_else(|| mtime_iso(src));
    let src_str = src.to_string_lossy().into_owned();
    let clip_id = core
        .db(|c| {
            let tx = c.unchecked_transaction()?;
            // Another worker may have imported the same content meanwhile.
            let inserted = tx.execute(
                "insert into clip (game_id, name, file_path, content_hash, recorded_at, added_at,
                   duration_ms, width, height, fps, container, video_codec, size_bytes, source_path)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 on conflict (content_hash) do nothing",
                params![
                    game_id, stem, rel, copied.hash, recorded, now(), info.duration_ms, info.width,
                    info.height, info.fps, info.container, info.video_codec, copied.size as i64, src_str
                ],
            )?;
            if inserted == 0 {
                return Ok(None);
            }
            let clip_id = tx.last_insert_rowid();
            // Importing on purpose undoes an earlier remove or ignore.
            tx.execute("delete from dismissed where hash = ?1", [&copied.hash])?;
            for a in &info.audio {
                // A name the user set for this game wins over the file's.
                let chosen: Option<String> = tx
                    .query_row(
                        "select label from game_track_label where game_id = ?1 and idx = ?2",
                        params![game_id, a.idx as i64],
                        |r| r.get(0),
                    )
                    .optional()?;
                tx.execute(
                    "insert into audio_track (clip_id, idx, label, codec, channels) values (?1, ?2, ?3, ?4, ?5)",
                    params![
                        clip_id,
                        a.idx as i64,
                        chosen
                            .or_else(|| a.title.clone())
                            .unwrap_or_else(|| format!("Track {}", a.idx + 1)),
                        a.codec,
                        a.channels
                    ],
                )?;
            }
            tx.commit()?;
            Ok(Some(clip_id))
        })
        .map_err(|e| {
            let _ = std::fs::remove_file(&copied.path);
            e.to_string()
        })?;
    let Some(clip_id) = clip_id else {
        let _ = std::fs::remove_file(&copied.path);
        core.emit(Event::Inbox);
        return Ok(if delete_original {
            delete_verified_original(core, src, &copied.hash).await
        } else {
            None
        });
    };

    enqueue(core, &JobKind::BuildCache { clip_id }).map_err(|e| e.to_string())?;
    core.emit(Event::Library);
    core.emit(Event::Inbox);
    Ok(if delete_original {
        delete_verified_original(core, src, &copied.hash).await
    } else {
        None
    })
}

/// Move an imported original to the recycle bin, but only when a library
/// file with exactly the same content exists and the original still hashes
/// to that content. Returns a note when the original stays.
async fn delete_verified_original(core: &Core, src: &Path, hash: &str) -> Option<String> {
    let lib_file: Option<String> = core
        .db(|c| {
            c.query_row(
                "select file_path from clip where content_hash = ?1",
                [hash],
                |r| r.get(0),
            )
            .optional()
        })
        .ok()
        .flatten();
    let Some(lib_file) = lib_file else {
        return Some("original kept: the library copy was changed by a bake".into());
    };
    let lib_path = core.library.resolve(&lib_file);
    // The source need not be read a third time if the inbox hashed it and
    // its size and mtime have not changed since. The library copy is always
    // hashed again.
    let src_known = crate::inbox::known_hash(core, src).is_some_and(|h| h == hash);
    let (a, b, want) = (src.to_path_buf(), lib_path.clone(), hash.to_string());
    let same = tokio::task::spawn_blocking(move || {
        let sa = std::fs::metadata(&a).ok()?.len();
        let sb = std::fs::metadata(&b).ok()?.len();
        let src_hash = if src_known {
            want.clone()
        } else {
            crate::copy::hash_file(&a).ok()?
        };
        Some(sa == sb && src_hash == want && crate::copy::hash_file(&b).ok()? == want)
    })
    .await
    .ok()
    .flatten();
    if same != Some(true) {
        return Some("original kept: it no longer matches the library copy".into());
    }
    match trash::delete(src) {
        Ok(()) => None,
        Err(e) => Some(format!(
            "original kept: could not move it to the recycle bin ({e})"
        )),
    }
}

async fn build_cache(ctx: &JobCtx, clip_id: i64) -> Result<(), String> {
    let core = &ctx.core;
    let row: Option<(String, Option<i64>, i64)> = core
        .db(|c| {
            c.query_row(
                "select file_path, duration_ms, (select count(*) from audio_track where clip_id = clip.id)
                 from clip where id = ?1",
                [clip_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
        })
        .map_err(|e| e.to_string())?;
    let Some((file, duration_ms, tracks)) = row else {
        return Ok(()); // Clip was removed.
    };
    let mut src = crate::repair::media_source(core, clip_id, &file);
    let mut repaired = src != core.library.resolve(&file);
    let info = media::probe(&core.tools, &src)
        .await
        .map_err(|e| e.to_string())?;
    let dir = core.library.cache_dir(clip_id);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dur = duration_ms.or(info.duration_ms);
    let cancelled = || ctx.cancelled();
    let map = |e: MediaError| e.to_string();

    // Thumbnail first, so the grid has a poster quickly.
    let at = dur
        .map(|d| (d as f64 / 1000.0 * 0.1).min(5.0))
        .unwrap_or(0.0);
    let thumb = dir.join("thumb.jpg");
    // Some recordings start with video that can't be decoded (an NVIDIA
    // Instant Replay save can begin mid-stream). Found lazily, only once a
    // step has failed, and shared by the retries below.
    let mut good_start: Option<Option<f64>> = None;
    let first = media::run_ffmpeg(
        &core.tools,
        media::thumb_args(&src, at, &thumb),
        &thumb,
        None,
        |_| {},
        cancelled,
    )
    .await;
    let first = match first {
        Err(e)
            if !matches!(e, MediaError::Cancelled)
                && !repaired
                && crate::repair::may_help(&info) =>
        {
            // The usual cause for AV1 from NVIDIA: an index whose frame
            // sizes are wrong. Rebuild the video and try again with that.
            core.log(&format!(
                "clip {clip_id}: video doesn't decode ({e}), rebuilding it from its frames"
            ));
            let fixed = crate::repair::repaired_path(core, clip_id);
            crate::repair::rebuild(&core.tools, &src, &info, &fixed, cancelled)
                .await
                .map_err(|e| format!("repairing the video: {e}"))?;
            src = fixed;
            repaired = true;
            media::run_ffmpeg(
                &core.tools,
                media::thumb_args(&src, at, &thumb),
                &thumb,
                None,
                |_| {},
                cancelled,
            )
            .await
        }
        r => r,
    };
    match first {
        Ok(()) => {}
        Err(MediaError::Cancelled) => return Err(map(MediaError::Cancelled)),
        Err(e) => {
            let start = media::find_good_start(&core.tools, &src, 120).await;
            good_start = Some(start);
            let Some(start) = start else {
                return Err(format!("thumbnail: {}", map(e)));
            };
            media::run_ffmpeg(
                &core.tools,
                media::thumb_args(&src, start.max(at), &thumb),
                &thumb,
                None,
                |_| {},
                cancelled,
            )
            .await
            .map_err(|e| format!("thumbnail: {}", map(e)))?;
        }
    }
    core.emit(Event::Library);
    ctx.progress(0.05);

    let proxy = dir.join("proxy.mp4");
    let part = dir.join("proxy.part.mp4");
    // A repaired clip is re-encoded at a steady frame rate: its video may
    // start after its audio, and a straight copy would keep that gap as an
    // edit list, which webviews handle unevenly.
    let mode = if repaired {
        media::ProxyMode::Transcode
    } else {
        media::proxy_mode(&info)
    };
    let weight = if mode == media::ProxyMode::Remux {
        0.3
    } else {
        0.8
    };
    let mut args = media::proxy_args(&src, &part, mode);
    if repaired {
        let fps = info.fps.filter(|f| *f > 1.0 && *f <= 240.0).unwrap_or(30.0);
        let out = args.pop().expect("output path");
        args.extend(["-r".into(), format!("{fps:.3}").into(), out]);
    }
    let first = media::run_ffmpeg(
        &core.tools,
        args,
        &part,
        dur,
        |f| ctx.progress(0.05 + f * weight),
        cancelled,
    )
    .await;
    match first {
        Ok(()) => {}
        Err(MediaError::Cancelled) => return Err(map(MediaError::Cancelled)),
        Err(e) => {
            let start = match good_start {
                Some(s) => s,
                None => media::find_good_start(&core.tools, &src, 120).await,
            };
            let Some(start) = start else {
                return Err(format!("playback video: {}", map(e)));
            };
            core.log(&format!(
                "clip {clip_id}: video can't be decoded before {start:.2}s ({e}), filling it with black"
            ));
            media::run_ffmpeg(
                &core.tools,
                media::proxy_args_from(&src, &part, start),
                &part,
                dur,
                |f| ctx.progress(0.05 + f * weight),
                cancelled,
            )
            .await
            .map_err(|e| format!("playback video: {}", map(e)))?;
        }
    }
    std::fs::rename(&part, &proxy).map_err(|e| e.to_string())?;

    let n = tracks.max(0) as usize;
    let per = (0.95 - 0.05 - weight) / n.max(1) as f64;
    for t in 0..n {
        let out = dir.join(format!("a{t}.m4a"));
        let part = dir.join(format!("a{t}.part.m4a"));
        let base = 0.05 + weight + per * t as f64;
        media::run_ffmpeg(
            &core.tools,
            media::audio_args(&src, t, &part),
            &part,
            dur,
            |f| ctx.progress(base + f * per),
            cancelled,
        )
        .await
        .map_err(|e| format!("audio track {}: {}", t + 1, map(e)))?;
        std::fs::rename(&part, &out).map_err(|e| e.to_string())?;
    }

    core.db(|c| c.execute("update clip set cache_ready = 1 where id = ?1", [clip_id]))
        .map_err(|e| e.to_string())?;
    core.emit(Event::Library);

    // The clip can play now; lanes fill in when the peaks are ready.
    build_waveforms(ctx, clip_id, |f| ctx.progress(0.95 + f * 0.05)).await
}

/// Write `waveforms.json` from the per-track audio files in the cache.
async fn build_waveforms(ctx: &JobCtx, clip_id: i64, progress: impl Fn(f64)) -> Result<(), String> {
    let core = &ctx.core;
    let row: Option<(Option<i64>, i64)> = core
        .db(|c| {
            c.query_row(
                "select duration_ms, (select count(*) from audio_track where clip_id = clip.id)
                 from clip where id = ?1",
                [clip_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })
        .map_err(|e| e.to_string())?;
    let Some((duration_ms, tracks)) = row else {
        return Ok(());
    };
    let dir = core.library.cache_dir(clip_id);
    let rate = waveform::peak_rate(duration_ms.unwrap_or(0) as f64 / 1000.0);
    let n = tracks.max(0) as usize;
    let mut out = waveform::Waveforms {
        peaks_per_second: rate,
        tracks: Vec::with_capacity(n),
    };
    for t in 0..n {
        let audio = dir.join(format!("a{t}.m4a"));
        let pcm = core
            .library
            .tmp_dir()
            .join(format!("wave-{clip_id}-{t}.pcm"));
        media::run_ffmpeg(
            &core.tools,
            waveform::pcm_args(&audio, &pcm),
            &pcm,
            duration_ms,
            |f| progress((t as f64 + f) / n as f64),
            || ctx.cancelled(),
        )
        .await
        .map_err(|e| e.to_string())?;
        let data = std::fs::read(&pcm).map_err(|e| e.to_string());
        let _ = std::fs::remove_file(&pcm);
        out.tracks
            .push(waveform::peaks(&data?, waveform::PCM_RATE, rate));
    }
    let json = serde_json::to_vec(&out).map_err(|e| e.to_string())?;
    let part = dir.join("waveforms.part.json");
    std::fs::write(&part, json).map_err(|e| e.to_string())?;
    std::fs::rename(&part, dir.join("waveforms.json")).map_err(|e| e.to_string())?;
    core.emit(Event::Library);
    Ok(())
}

/// Queue waveforms for prepared clips that do not have them yet.
pub fn backfill_waveforms(core: &Core) {
    let ids: Vec<i64> = core
        .db(|c| {
            c.prepare("select id from clip where cache_ready = 1")?
                .query_map([], |r| r.get(0))?
                .collect()
        })
        .unwrap_or_default();
    let pending: Vec<String> = core
        .db(|c| {
            c.prepare("select payload from job where kind = 'waveforms' and state in ('queued', 'running')")?
                .query_map([], |r| r.get(0))?
                .collect()
        })
        .unwrap_or_default();
    for id in ids {
        let job = JobKind::Waveforms { clip_id: id };
        let queued = pending.contains(&serde_json::to_string(&job).unwrap());
        if !queued && !core.library.cache_dir(id).join("waveforms.json").exists() {
            let _ = enqueue(core, &job);
        }
    }
}

/// Files in a cache bundle, for tests and the media route.
pub fn cache_files(dir: &Path, tracks: usize) -> Vec<PathBuf> {
    let mut v = vec![dir.join("thumb.jpg"), dir.join("proxy.mp4")];
    v.extend((0..tracks).map(|t| dir.join(format!("a{t}.m4a"))));
    v
}

/// Everything the export planner needs about a clip, from the database.
pub fn export_info(core: &Core, clip_id: i64) -> rusqlite::Result<Option<export::ClipInfo>> {
    core.db(|c| {
        let row = c
            .query_row(
                "select c.name, g.name, c.file_path, c.duration_ms, c.height, c.fps, c.size_bytes
                 from clip c join game g on g.id = c.game_id where c.id = ?1",
                [clip_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                        r.get::<_, Option<i64>>(4)?,
                        r.get::<_, Option<f64>>(5)?,
                        r.get::<_, Option<i64>>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((name, game, file, dur, height, fps, size)) = row else {
            return Ok(None);
        };
        let duration_ms = dur.unwrap_or(0);
        let mut segments = edit::segments(c, clip_id)?;
        if segments.is_empty() {
            segments.push(Segment {
                start_ms: 0,
                end_ms: duration_ms,
            });
        }
        let tracks = c
            .prepare(
                "select idx, label, gain, muted from audio_track where clip_id = ?1 order by idx",
            )?
            .query_map([clip_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0))
            })?
            .collect::<Result<_, _>>()?;
        Ok(Some(export::ClipInfo {
            name,
            game,
            src: crate::repair::media_source(core, clip_id, &file),
            duration_ms,
            height: height.map(|h| h as u32),
            fps,
            size_bytes: size,
            segments,
            tracks,
        }))
    })
}

/// Pick a free output name and create it empty, so two exports running at
/// once never pick the same one.
/// Name of an export being rendered: `.export-<job>.part.mp4`.
pub(crate) const PARTIAL_PREFIX: &str = ".export-";
pub(crate) const PARTIAL_SUFFIX: &str = ".part.mp4";

/// Remove what an interrupted export left in the exports folder: partial
/// files, the empty placeholder older versions reserved next to them, and
/// game folders left empty. Runs before the job workers start.
pub fn clean_export_leftovers(core: &Core) {
    let Ok(games) = std::fs::read_dir(core.library.exports_dir()) else {
        return;
    };
    for g in games.flatten() {
        let dir = g.path();
        if !dir.is_dir() {
            continue;
        }
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(PARTIAL_SUFFIX) else {
                continue;
            };
            let _ = std::fs::remove_file(f.path());
            // Before this version the final name was reserved up front.
            let placeholder = dir.join(format!("{stem}.mp4"));
            if std::fs::metadata(&placeholder).is_ok_and(|m| m.len() == 0) {
                let _ = std::fs::remove_file(placeholder);
            }
        }
        let _ = std::fs::remove_dir(&dir);
    }
}

fn reserve(dir: &Path, stem: &str) -> std::io::Result<PathBuf> {
    loop {
        let path = free_path(dir, stem, "mp4");
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

fn remove_passlogs(tmp: &Path, prefix: &Path) {
    let Some(name) = prefix.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return;
    };
    if let Ok(entries) = std::fs::read_dir(tmp) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(&name) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Render one export. Returns a note for the jobs list when the file came
/// out over its size limit even after one retry.
async fn run_export(
    ctx: &JobCtx,
    clip_id: i64,
    segments: &[Segment],
    settings: &export::Settings,
    part: Option<usize>,
) -> Result<Option<String>, String> {
    let core = &ctx.core;
    let info = export_info(core, clip_id)
        .map_err(|e| e.to_string())?
        .ok_or("the clip was removed")?;
    crate::files::require_file(core, clip_id, &info.src)?;
    let dir = core.library.exports_dir().join(safe_name(&info.game));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = core.library.tmp_dir();
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    // The partial file sits next to the export so the final rename stays on
    // one drive. Its name marks it for cleanup after a crash, and the real
    // name is only taken once the render worked.
    let partial = dir.join(format!("{}{}{PARTIAL_SUFFIX}", PARTIAL_PREFIX, ctx.id));
    let list = tmp.join(format!("concat-{}.txt", ctx.id));
    let log = export::passlog(&tmp, ctx.id);

    let result = render(ctx, &info, settings, segments, &partial, &list, &log).await;
    let _ = std::fs::remove_file(&list);
    remove_passlogs(&tmp, &log);
    let note = match result {
        Ok(note) => note,
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            // Only goes if nothing else is in it.
            let _ = std::fs::remove_dir(&dir);
            return Err(e);
        }
    };
    let base = settings
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(&info.name);
    let out =
        reserve(&dir, &safe_name(&export::output_stem(base, part))).map_err(|e| e.to_string())?;
    if let Err(e) = crate::copy::move_file(&partial, &out) {
        let _ = std::fs::remove_file(&partial);
        let _ = std::fs::remove_file(&out);
        return Err(e.to_string());
    }
    let settings_json = serde_json::to_string(settings).unwrap_or_default();
    let mode = match settings.mode {
        export::CutMode::Fast => "fast",
        export::CutMode::Accurate => "accurate",
    };
    core.db(|c| {
        c.execute(
            "insert into export (clip_id, file_path, created_at, mode, settings_json, job_id)
             values (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                clip_id,
                out.to_string_lossy(),
                now(),
                mode,
                settings_json,
                ctx.id
            ],
        )
    })
    .map_err(|e| e.to_string())?;
    core.emit(Event::Library);
    Ok(note)
}

pub(crate) async fn render(
    ctx: &JobCtx,
    info: &export::ClipInfo,
    settings: &export::Settings,
    segments: &[Segment],
    partial: &Path,
    list: &Path,
    log: &Path,
) -> Result<Option<String>, String> {
    let core = &ctx.core;
    let mut plan = export::plan(
        info,
        settings,
        segments.to_vec(),
        partial.to_path_buf(),
        None,
    );
    if plan.segments.len() > 1 && plan.video == export::Video::Copy {
        std::fs::write(list, plan.concat_list()).map_err(|e| e.to_string())?;
        plan.concat_list = Some(list.to_path_buf());
    }
    let kept = plan.kept_ms();
    let limit = settings.size_limit_mb.map(|mb| mb * 1_000_000.0);
    for attempt in 0..2 {
        let two_pass = matches!(plan.video, export::Video::X264 { two_pass: true, .. });
        let passes: Vec<export::Pass> = if two_pass {
            vec![
                export::Pass::First(log.to_path_buf()),
                export::Pass::Second(log.to_path_buf()),
            ]
        } else {
            vec![export::Pass::Only]
        };
        let n = passes.len() as f64;
        // With a size limit, keep half the bar for a possible retry.
        let (base, span) = match limit {
            Some(_) => (attempt as f64 * 0.5, 0.5),
            None => (0.0, 1.0),
        };
        for (i, pass) in passes.iter().enumerate() {
            // `run_ffmpeg` deletes this path on failure, so it must never be
            // the null device the first pass writes to.
            media::run_ffmpeg(
                &core.tools,
                plan.args(pass),
                partial,
                Some(kept),
                |f| ctx.progress(base + span * (i as f64 + f) / n),
                || ctx.cancelled(),
            )
            .await
            .map_err(|e| e.to_string())?;
        }
        let Some(limit) = limit else {
            return Ok(None);
        };
        let size = std::fs::metadata(partial).map_err(|e| e.to_string())?.len() as f64;
        if size <= limit {
            return Ok(None);
        }
        if attempt == 1 {
            return Ok(Some(format!(
                "{:.1} MB, over the {:.1} MB limit",
                size / 1_000_000.0,
                limit / 1_000_000.0
            )));
        }
        // Over the limit: once more at 5 percent less.
        if let export::Video::X264 { kbps: Some(k), .. } = &mut plan.video {
            *k = (*k as f64 * 0.95) as u32;
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_leftovers_are_cleaned_up() {
        let dir = tempfile::tempdir().unwrap();
        let lib = crate::Library::open_in(dir.path().join("lib"), dir.path().join("data")).unwrap();
        let core = Core::open(lib, media::Tools::locate(), None).unwrap();
        let ex = core.library.exports_dir();
        let apex = ex.join("Apex");
        let empty = ex.join("Unsorted");
        std::fs::create_dir_all(&apex).unwrap();
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::write(apex.join("done.mp4"), b"video").unwrap();
        std::fs::write(apex.join("blank.mp4"), b"").unwrap();
        // Older versions: a reserved empty name and its partial.
        std::fs::write(apex.join("ace.mp4"), b"").unwrap();
        std::fs::write(apex.join("ace.part.mp4"), b"half").unwrap();
        std::fs::write(apex.join(".export-12.part.mp4"), b"half").unwrap();
        clean_export_leftovers(&core);
        let mut left: Vec<String> = std::fs::read_dir(&apex)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["blank.mp4", "done.mp4"]);
        assert!(!empty.exists());
    }

    #[test]
    fn playback_prep_runs_before_queued_imports() {
        let dir = tempfile::tempdir().unwrap();
        let lib = crate::Library::open_in(dir.path().join("lib"), dir.path().join("data")).unwrap();
        let core = Core::open(lib, media::Tools::locate(), None).unwrap();
        for i in 0..3 {
            enqueue(
                &core,
                &JobKind::Import {
                    path: format!("/x/{i}.mp4"),
                    game: "g".into(),
                    delete_original: false,
                    uploaded: false,
                },
            )
            .unwrap();
        }
        enqueue(&core, &JobKind::Waveforms { clip_id: 9 }).unwrap();
        enqueue(&core, &JobKind::BuildCache { clip_id: 7 }).unwrap();
        let kinds: Vec<&str> = std::iter::from_fn(|| claim(&core))
            .map(|(_, k)| k.name())
            .collect();
        assert_eq!(
            kinds,
            ["build_cache", "import", "import", "import", "waveforms"]
        );
    }
}
