//! Import single files the user drops on the app or picks with "Add files".
//! The UI sends the file over HTTP, so this works the same in the desktop
//! app and in a browser. The file is staged under `uploads/` in the library
//! and then goes through the normal import job. The desktop app imports
//! dropped files by path instead (`queue_local`), with no extra copy.

use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use axum::body::Body;
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

use crate::app::Core;
use crate::inbox::VIDEO_EXTS;
use crate::jobs::{self, JobKind};
use crate::library::safe_name;

/// Staged uploads live with the app's data, not in the library folder,
/// which holds clips only.
pub fn uploads_dir(core: &Core) -> PathBuf {
    core.library.data.join("uploads")
}

/// Where older versions staged uploads, inside the library.
fn old_uploads_dir(core: &Core) -> PathBuf {
    core.library.root.join("uploads")
}

/// Queue files on this computer for import by path, as the desktop app does
/// for dropped files. The files are copied and checked like inbox files and
/// never changed or deleted. Returns how many were queued.
pub fn queue_local(core: &Core, paths: &[String], game: &str) -> Result<usize, String> {
    let game = game.trim();
    if game.is_empty() || game.chars().count() > 100 {
        return Err("choose a game for the clip".into());
    }
    for p in paths {
        check_name(p)?;
        if !Path::new(p).is_file() {
            return Err(format!("{p} is not a file"));
        }
    }
    for p in paths {
        jobs::enqueue(
            core,
            &JobKind::Import {
                path: p.clone(),
                game: game.to_string(),
                delete_original: false,
                uploaded: false,
            },
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(paths.len())
}

/// Check a dropped file's name before reading it. Returns (stem, extension).
pub fn check_name(name: &str) -> Result<(String, String), String> {
    let file = Path::new(name)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let p = Path::new(&file);
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !VIDEO_EXTS.contains(&ext.as_str()) {
        return Err(format!(
            "{file} is not a video file this app imports ({})",
            VIDEO_EXTS.join(", ")
        ));
    }
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = safe_name(&stem);
    Ok((if stem.is_empty() { "clip".into() } else { stem }, ext))
}

/// Stream the request body into a staged file and queue its import.
pub async fn receive(
    core: &Core,
    name: &str,
    game: &str,
    modified_ms: Option<i64>,
    body: Body,
) -> Result<PathBuf, String> {
    let game = game.trim();
    if game.is_empty() || game.chars().count() > 100 {
        return Err("choose a game for the clip".into());
    }
    let (stem, ext) = check_name(name)?;
    let dir = uploads_dir(core).join(&crate::token::generate()[..12]);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    let path = dir.join(format!("{stem}.{ext}"));
    let written = write_body(&path, body).await;
    if let Err(e) = written {
        let _ = tokio::fs::remove_dir_all(&dir).await;
        return Err(e);
    }
    // Keep the file's own date, so "recorded" sorts the way it should.
    if let Some(ms) = modified_ms.filter(|ms| *ms > 0) {
        let t = UNIX_EPOCH + Duration::from_millis(ms as u64);
        if let Ok(f) = std::fs::File::options().write(true).open(&path) {
            let _ = f.set_modified(t);
        }
    }
    let job = JobKind::Import {
        path: path.to_string_lossy().into_owned(),
        game: game.to_string(),
        delete_original: false,
        uploaded: true,
    };
    if let Err(e) = jobs::enqueue(core, &job) {
        let _ = tokio::fs::remove_dir_all(&dir).await;
        return Err(e.to_string());
    }
    Ok(path)
}

async fn write_body(path: &Path, body: Body) -> Result<(), String> {
    let mut file = tokio::fs::File::create(path)
        .await
        .map_err(|e| e.to_string())?;
    let mut stream = body.into_data_stream();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("the upload was interrupted: {e}"))?;
        total += chunk.len() as u64;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    file.flush().await.map_err(|e| e.to_string())?;
    if total == 0 {
        return Err("the file is empty".into());
    }
    Ok(())
}

/// Remove a staged upload and its folder once its import is over. Only
/// touches paths inside `uploads/`.
pub(crate) fn remove_staged(core: &Core, path: &Path) {
    let Some(dir) = path.parent() else { return };
    for root in [uploads_dir(core), old_uploads_dir(core)] {
        if dir.parent() == Some(root.as_path()) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// At start: drop staged uploads whose import was cancelled before it ran.
pub fn purge_orphans(core: &Core) {
    let pending = jobs::pending_imports(core);
    for root in [uploads_dir(core), old_uploads_dir(core)] {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for e in entries.flatten() {
            let dir = e.path();
            let used = pending
                .iter()
                .any(|p| Path::new(p).parent() == Some(dir.as_path()));
            if !used {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    // The old folder goes once nothing in it is waiting.
    let _ = std::fs::remove_dir(old_uploads_dir(core));
}
