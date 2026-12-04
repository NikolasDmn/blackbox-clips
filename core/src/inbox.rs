//! Watched source folders and the inbox of files not yet imported.
//!
//! Each direct subfolder of a source is a game; deeper folders flatten into
//! that game, and files in the source root go to "Unsorted". A file is
//! listed only once it has stopped changing, and is matched against the
//! library by content hash, not by name.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use notify::{RecursiveMode, Watcher};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use crate::app::{Core, Event};

pub const UNSORTED: &str = "Unsorted";
pub const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "mov", "webm", "avi", "m4v", "flv", "ts"];
/// A file counts as finished when it has not been modified for this long.
const STABLE_AFTER: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Still being written by the recorder.
    Recording,
    /// Waiting for its hash.
    Checking,
    New,
    Importing,
    Imported,
    /// Removed from the library, or ignored by the user.
    Ignored,
    /// In the library, but the library's copy is gone. Importing it again
    /// puts the file back.
    Missing,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxEntry {
    pub path: String,
    pub name: String,
    pub game: String,
    pub size: u64,
    pub mtime_ms: i64,
    pub status: Status,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub game: String,
    pub size: u64,
    pub mtime_ms: i64,
}

fn is_video(path: &Path) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .is_some_and(|e| VIDEO_EXTS.contains(&e.as_str()))
}

fn millis(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// List video files under a source folder with their game.
pub fn scan_source(root: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, Option<String>)> = vec![(root.to_path_buf(), None)];
    while let Some((dir, game)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let path = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                stack.push((path, Some(game.clone().unwrap_or(name))));
            } else if meta.is_file() && is_video(&path) {
                out.push(Found {
                    path,
                    game: game.clone().unwrap_or_else(|| UNSORTED.into()),
                    size: meta.len(),
                    mtime_ms: meta.modified().map(millis).unwrap_or(0),
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn is_stable(f: &Found, now_ms: i64) -> bool {
    now_ms - f.mtime_ms >= STABLE_AFTER.as_millis() as i64
}

/// Hash a file again this long after hashing it failed. Recorders and
/// sync tools can hold a finished file locked for a while.
const RETRY_AFTER_MS: i64 = 15_000;

/// What we know about a file whose size and mtime have not changed.
struct Cached {
    hash: Option<String>,
    error: Option<String>,
    import_error: Option<String>,
    failed_at_ms: Option<i64>,
}

impl Cached {
    /// A failed hash that is due for another try.
    fn retry_due(&self, now_ms: i64) -> bool {
        self.hash.is_none()
            && self
                .failed_at_ms
                .is_none_or(|t| now_ms - t >= RETRY_AFTER_MS)
    }
}

fn cached(core: &Core, f: &Found) -> Option<Cached> {
    let path = f.path.to_string_lossy();
    core.db(|c| {
        c.query_row(
            "select hash, error, import_error, failed_at_ms from inbox_file
             where path = ?1 and size = ?2 and mtime_ms = ?3",
            params![path, f.size as i64, f.mtime_ms],
            |r| {
                Ok(Cached {
                    hash: r.get(0)?,
                    error: r.get(1)?,
                    import_error: r.get(2)?,
                    failed_at_ms: r.get(3)?,
                })
            },
        )
        .optional()
    })
    .ok()
    .flatten()
}

/// The hash of a source file from the last scan, if the file has not
/// changed since.
pub fn known_hash(core: &Core, path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let f = Found {
        path: path.to_path_buf(),
        game: String::new(),
        size: meta.len(),
        mtime_ms: millis(meta.modified().ok()?),
    };
    cached(core, &f)?.hash
}

/// Scan every source, hash new stable files, and publish the inbox.
pub async fn refresh(core: &Arc<Core>) -> bool {
    let sources = core.source_paths();
    let found: Vec<Found> = {
        let roots: Vec<PathBuf> = sources.into_iter().map(|(_, p)| p).collect();
        tokio::task::spawn_blocking(move || roots.iter().flat_map(|r| scan_source(r)).collect())
            .await
            .unwrap_or_default()
    };
    let now_ms = millis(SystemTime::now());

    // Hash stable files we have not seen, one at a time, publishing as we go
    // so large folders fill in gradually.
    publish(core, &found, now_ms);
    let mut retry_pending = false;
    for f in found.iter().filter(|f| is_stable(f, now_ms)) {
        match cached(core, f) {
            None => {}
            Some(c) if c.hash.is_none() => {
                if !c.retry_due(now_ms) {
                    retry_pending = true;
                    continue;
                }
            }
            Some(_) => continue,
        }
        let path = f.path.clone();
        let res = tokio::task::spawn_blocking(move || crate::copy::hash_file(&path))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
        let (hash, error, failed_at) = match res {
            Ok(h) => (Some(h), None, None),
            Err(e) => {
                retry_pending = true;
                (None, Some(e.to_string()), Some(millis(SystemTime::now())))
            }
        };
        let p = f.path.to_string_lossy().into_owned();
        let _ = core.db(|c| {
            c.execute(
                "insert or replace into inbox_file (path, size, mtime_ms, hash, error, failed_at_ms)
                 values (?1, ?2, ?3, ?4, ?5, ?6)",
                params![p, f.size as i64, f.mtime_ms, hash, error, failed_at],
            )
        });
        publish(core, &found, now_ms);
    }
    retry_pending || found.iter().any(|f| !is_stable(f, now_ms))
}

fn publish(core: &Core, found: &[Found], now_ms: i64) {
    let importing: HashSet<String> = crate::jobs::pending_imports(core).into_iter().collect();
    let entries = found
        .iter()
        .map(|f| {
            let path = f.path.to_string_lossy().into_owned();
            let (status, error) = if importing.contains(&path) {
                (Status::Importing, None)
            } else if !is_stable(f, now_ms) {
                (Status::Recording, None)
            } else {
                match cached(core, f) {
                    None => (Status::Checking, None),
                    Some(Cached {
                        hash: None, error, ..
                    }) => (Status::Error, error),
                    Some(Cached {
                        hash: Some(hash), ..
                    }) if core.clip_with_hash(&hash).is_some() => {
                        if core.clip_file_missing(&hash) {
                            (Status::Missing, None)
                        } else {
                            (Status::Imported, None)
                        }
                    }
                    Some(Cached {
                        hash: Some(hash), ..
                    }) if core.is_dismissed(&hash) => (Status::Ignored, None),
                    Some(Cached {
                        import_error: Some(err),
                        ..
                    }) => (Status::Error, Some(err)),
                    Some(_) => (Status::New, None),
                }
            };
            InboxEntry {
                name: f
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path,
                game: f.game.clone(),
                size: f.size,
                mtime_ms: f.mtime_ms,
                status,
                error,
            }
        })
        .collect();
    *core.inbox.write().unwrap() = entries;
    core.emit(Event::Inbox);
}

/// Hide inbox files from now on, or show them again. Only listed files with
/// a known hash count. Returns how many changed.
pub fn set_ignored(core: &Core, paths: &[String], ignored: bool) -> rusqlite::Result<usize> {
    let mut n = 0;
    for path in paths {
        let row: Option<(String, String)> = core.db(|c| {
            c.query_row(
                "select hash, path from inbox_file where path = ?1 and hash is not null",
                [path],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })?;
        let Some((hash, path)) = row else { continue };
        let name = Path::new(&path)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or(path);
        n += if ignored {
            core.dismiss(&hash, &name)?
        } else {
            core.db(|c| c.execute("delete from dismissed where hash = ?1", [&hash]))?
        };
    }
    core.rescan();
    Ok(n)
}

pub fn entries(core: &Core) -> Vec<InboxEntry> {
    let importing: HashSet<String> = crate::jobs::pending_imports(core).into_iter().collect();
    let mut list = core.inbox.read().unwrap().clone();
    // Import state changes faster than rescans; patch it in.
    for e in &mut list {
        if importing.contains(&e.path) {
            e.status = Status::Importing;
        } else if e.status == Status::Importing {
            e.status = Status::Checking;
        }
    }
    list
}

/// Watch source folders and keep the inbox current. Rescans on file events,
/// often while a file is still being written, and every minute regardless
/// because network and removable drives drop events.
pub async fn watch(core: Arc<Core>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    // Folders being watched now. One that could not be watched, such as a
    // drive that is not plugged in, is tried again on every pass.
    let mut watched: HashSet<PathBuf> = HashSet::new();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if res.is_ok() {
            let _ = tx.send(());
        }
    })
    .ok();

    loop {
        let wanted: HashSet<PathBuf> = core.source_paths().into_iter().map(|(_, p)| p).collect();
        if let Some(w) = watcher.as_mut() {
            watched.retain(|p| {
                if wanted.contains(p) && p.is_dir() {
                    return true;
                }
                let _ = w.unwatch(p);
                false
            });
            for p in &wanted {
                if !watched.contains(p) && w.watch(p, RecursiveMode::Recursive).is_ok() {
                    watched.insert(p.clone());
                }
            }
        }
        let unwatched = wanted.len() > watched.len();

        let busy = refresh(&core).await;
        crate::files::check_missing(&core, None);
        let wait = if busy {
            Duration::from_secs(2)
        } else if unwatched {
            Duration::from_secs(15)
        } else {
            Duration::from_secs(60)
        };
        tokio::select! {
            _ = rx.recv() => {
                // Let a burst of events settle.
                tokio::time::sleep(Duration::from_millis(500)).await;
                while rx.try_recv().is_ok() {}
            }
            _ = core.rescan.notified() => {}
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_come_from_the_first_folder_level() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for p in [
            "Valorant/a.mp4",
            "Valorant/2026/11/b.MKV",
            "Apex Legends/c.mov",
            "loose.webm",
            "notes.txt",
            "Valorant/thumb.jpg",
            ".hidden/d.mp4",
        ] {
            let path = root.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"x").unwrap();
        }
        let found = scan_source(root);
        let got: Vec<(String, String)> = found
            .iter()
            .map(|f| {
                (
                    f.path
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                    f.game.clone(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                ("Apex Legends/c.mov".to_string(), "Apex Legends".to_string()),
                ("Valorant/2026/11/b.MKV".to_string(), "Valorant".to_string()),
                ("Valorant/a.mp4".to_string(), "Valorant".to_string()),
                ("loose.webm".to_string(), UNSORTED.to_string()),
            ]
        );
    }

    #[test]
    fn missing_source_scans_empty() {
        assert!(scan_source(Path::new("/definitely/not/here")).is_empty());
    }

    #[test]
    fn failed_hashes_are_retried_after_a_while() {
        let c = |hash: Option<&str>, failed| Cached {
            hash: hash.map(String::from),
            error: None,
            import_error: None,
            failed_at_ms: failed,
        };
        assert!(!c(None, Some(100_000)).retry_due(100_000 + RETRY_AFTER_MS - 1));
        assert!(c(None, Some(100_000)).retry_due(100_000 + RETRY_AFTER_MS));
        assert!(c(None, None).retry_due(1));
        assert!(!c(Some("h"), None).retry_due(i64::MAX));
    }

    #[test]
    fn recent_files_are_not_stable() {
        let now = 10_000_000;
        let f = |m| Found {
            path: "x".into(),
            game: "g".into(),
            size: 1,
            mtime_ms: m,
        };
        assert!(!is_stable(&f(now - 500), now));
        assert!(is_stable(&f(now - 3_000), now));
    }
}
