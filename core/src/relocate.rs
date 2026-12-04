//! Change where the library lives. "Move" copies every file to an empty
//! folder, checks each copy by size and hash, snapshots the database there,
//! and points the app at it from the next start. The old folder is left as
//! it was; deleting it is up to the user. "Switch" points the app at a
//! library that already exists elsewhere.

use std::path::{Path, PathBuf};

use rusqlite::params;

use crate::app::{Core, Event};
use crate::copy::{verified_copy, CopyError};
use crate::jobs::{self, JobCtx, JobKind};
use crate::library;

/// Files that are copied separately (the database) or never (scratch).
fn skipped(rel: &Path) -> bool {
    let first = rel
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .unwrap_or_default();
    first == "tmp" || first.starts_with("blackbox.db")
}

fn pointer(core: &Core) -> Result<&Path, String> {
    core.library.pointer.as_deref().ok_or_else(|| {
        "the library location is set when the app starts (--library or BLACKBOX_LIBRARY)".into()
    })
}

fn absolute(path: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(path.trim());
    if !p.is_absolute() {
        return Err("choose a full folder path".into());
    }
    Ok(p)
}

fn same_or_nested(a: &Path, b: &Path) -> bool {
    let a = a.canonicalize().unwrap_or_else(|_| a.to_path_buf());
    let b = b.canonicalize().unwrap_or_else(|_| b.to_path_buf());
    a.starts_with(&b) || b.starts_with(&a)
}

/// Check a folder to move the library into: new or empty, and not inside
/// the current library (or the other way round).
pub fn check_move_target(core: &Core, to: &str) -> Result<PathBuf, String> {
    pointer(core)?;
    let to = absolute(to)?;
    if same_or_nested(&to, &core.library.root) {
        return Err("choose a folder outside the current library".into());
    }
    if to.exists() {
        let empty = std::fs::read_dir(&to)
            .map_err(|e| e.to_string())?
            .next()
            .is_none();
        if !empty {
            return Err("choose an empty folder, or use an existing library instead".into());
        }
    } else if !to.parent().is_some_and(Path::is_dir) {
        return Err("the folder above it does not exist".into());
    }
    Ok(to)
}

/// Queue a move of the whole library.
pub fn start_move(core: &Core, to: &str) -> Result<(), String> {
    let to = check_move_target(core, to)?;
    if core.relocated.lock().unwrap().is_some() {
        return Err("restart the app first to finish the last change".into());
    }
    jobs::enqueue(
        core,
        &JobKind::MoveLibrary {
            to: to.to_string_lossy().into_owned(),
        },
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Use a library that already exists in another folder, from the next start.
pub fn switch(core: &Core, to: &str) -> Result<PathBuf, String> {
    let file = pointer(core)?;
    let to = absolute(to)?;
    if !library::is_library(&to) {
        return Err("there is no Blackbox Clips library in that folder".into());
    }
    library::write_pointer(file, &to).map_err(|e| e.to_string())?;
    *core.relocated.lock().unwrap() = Some(to.clone());
    core.emit(Event::Library);
    Ok(to)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, u64)>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let path = e.path();
        let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        if skipped(&rel) {
            continue;
        }
        let ty = e.file_type()?;
        if ty.is_dir() {
            walk(root, &path, out)?;
        } else if ty.is_file() {
            out.push((rel, e.metadata()?.len()));
        }
    }
    Ok(())
}

/// Copy every library file that is not at `to` yet. Files already there
/// are complete, since each copy is renamed into place only once verified.
fn copy_missing(
    root: &Path,
    to: &Path,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<(), String> {
    let mut files = Vec::new();
    walk(root, root, &mut files).map_err(|e| e.to_string())?;
    let total: u64 = files.iter().map(|f| f.1).sum();
    let tmp = to.join("tmp");
    let mut done = 0u64;
    for (rel, size) in files {
        let dest = to.join(&rel);
        if dest.is_file() {
            done += size;
            continue;
        }
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let base = done;
        match verified_copy(&root.join(&rel), &dest, &tmp, |n, _| {
            progress(base + n, total)
        }) {
            Ok(_) => {}
            // A file removed meanwhile (an emptied cache, a finished upload).
            Err(CopyError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(CopyError::Cancelled) => return Err("cancelled".into()),
            Err(e) => return Err(format!("{}: {e}", rel.display())),
        }
        done += size;
    }
    Ok(())
}

pub(crate) async fn run(ctx: &JobCtx, to: &Path) -> Result<String, String> {
    let core = ctx.core.clone();
    let file = pointer(&core)?.to_path_buf();
    let created = !to.exists();
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let result = copy_all(ctx, to).await;
    if let Err(e) = result {
        // Everything in the folder was written by this job: it was new or
        // empty when the move was asked for.
        if !library::is_library(to) {
            let _ = std::fs::remove_dir_all(to);
            if !created {
                let _ = std::fs::create_dir_all(to);
            }
        }
        return Err(e);
    }
    library::write_pointer(&file, to).map_err(|e| e.to_string())?;
    *core.relocated.lock().unwrap() = Some(to.to_path_buf());
    core.emit(Event::Library);
    Ok(format!(
        "Copied to {}. Restart to use it. The old folder {} is unchanged; delete it when you are happy.",
        to.display(),
        core.library.root.display()
    ))
}

async fn copy_all(ctx: &JobCtx, to: &Path) -> Result<(), String> {
    let core = ctx.core.clone();
    let root = core.library.root.clone();
    let id = ctx.id;
    let dest = to.to_path_buf();
    // Two passes: the second picks up files added while the first ran.
    for pass in 0..2 {
        let (root, dest, core) = (root.clone(), dest.clone(), core.clone());
        tokio::task::spawn_blocking(move || {
            let mut last = std::time::Instant::now();
            copy_missing(&root, &dest, |done, total| {
                if pass == 0 && last.elapsed().as_millis() > 250 {
                    last = std::time::Instant::now();
                    let f = if total == 0 {
                        0.9
                    } else {
                        done as f64 / total as f64 * 0.9
                    };
                    let _ = core.db(|c| {
                        c.execute("update job set progress = ?2 where id = ?1", params![id, f])
                    });
                    core.emit(Event::Jobs);
                }
                !core.cancelled.lock().unwrap().contains(&id)
            })
        })
        .await
        .map_err(|e| e.to_string())??;
    }
    // A consistent snapshot of the database, then mark this job finished in
    // the copy so it does not run again there.
    let db = to.join("blackbox.db");
    core.db(|c| c.execute("vacuum into ?1", [db.to_string_lossy()]))
        .map_err(|e| format!("could not copy the database: {e}"))?;
    let conn = rusqlite::Connection::open(&db).map_err(|e| e.to_string())?;
    conn.execute(
        "update job set state = 'done', progress = 1, updated_at = ?2 where id = ?1",
        params![id, crate::app::now()],
    )
    .map_err(|e| e.to_string())?;
    let _ = std::fs::create_dir_all(to.join("tmp"));
    ctx.progress(1.0);
    Ok(())
}
