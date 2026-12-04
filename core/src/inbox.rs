//! Watched source folders and the inbox of files not yet imported.
//!
//! Each direct subfolder of a source is a game; deeper folders flatten into
//! that game, and files in the source root go to "Unsorted". A file is
//! listed only once it has stopped changing, and is matched against the
//! library by content hash, not by name.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use notify::{RecursiveMode, Watcher};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use crate::app::{Core, Event, SourceRow};
use crate::media;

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

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InboxEntry {
    pub path: String,
    pub name: String,
    pub game: String,
    pub size: u64,
    pub mtime_ms: i64,
    pub duration_ms: Option<i64>,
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
            } else if meta.is_file()
                && is_video(&path)
                && !e.file_name().to_string_lossy().starts_with('.')
            {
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

/// True while another program has the file open for writing, as a recorder
/// does until the recording ends. Only Windows can tell; elsewhere the quiet
/// period in `is_stable` is all there is.
pub fn in_use(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Share reads only: this fails while someone else can write.
        const FILE_SHARE_READ: u32 = 1;
        const ERROR_SHARING_VIOLATION: i32 = 32;
        match std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
        {
            Ok(_) => false,
            Err(e) => e.raw_os_error() == Some(ERROR_SHARING_VIOLATION),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

fn is_stable(f: &Found, now_ms: i64) -> bool {
    now_ms - f.mtime_ms >= STABLE_AFTER.as_millis() as i64
}

/// Hash a file again this long after hashing it failed. Recorders and
/// sync tools can hold a finished file locked for a while.
const RETRY_AFTER_MS: i64 = 15_000;

/// What we know about a file whose size and mtime have not changed.
#[derive(Clone)]
struct Cached {
    hash: Option<String>,
    error: Option<String>,
    import_error: Option<String>,
    failed_at_ms: Option<i64>,
    duration_ms: Option<i64>,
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
            "select hash, error, import_error, failed_at_ms, duration_ms from inbox_file
             where path = ?1 and size = ?2 and mtime_ms = ?3",
            params![path, f.size as i64, f.mtime_ms],
            |r| {
                Ok(Cached {
                    hash: r.get(0)?,
                    error: r.get(1)?,
                    import_error: r.get(2)?,
                    failed_at_ms: r.get(3)?,
                    duration_ms: r.get(4)?,
                })
            },
        )
        .optional()
    })
    .ok()
    .flatten()
}

/// What the inbox needs from the database, read in a few queries instead of
/// several per file.
#[derive(Default)]
struct Known {
    /// path to (size, mtime, what we know)
    files: HashMap<String, (i64, i64, Cached)>,
    /// content hash (and pre-bake hash) to whether the library file is gone
    in_library: HashMap<String, bool>,
    dismissed: HashSet<String>,
    importing: HashSet<String>,
}

impl Known {
    fn load(core: &Core) -> Known {
        let mut k = Known {
            importing: crate::jobs::pending_imports(core).into_iter().collect(),
            ..Known::default()
        };
        let _ = core.db(|c| {
            let mut st = c.prepare(
                "select path, size, mtime_ms, hash, error, import_error, failed_at_ms, duration_ms
                 from inbox_file",
            )?;
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    Cached {
                        hash: r.get(3)?,
                        error: r.get(4)?,
                        import_error: r.get(5)?,
                        failed_at_ms: r.get(6)?,
                        duration_ms: r.get(7)?,
                    },
                ))
            })?;
            for (path, size, mtime, c) in rows.flatten() {
                k.files.insert(path, (size, mtime, c));
            }
            let mut st = c.prepare("select content_hash, original_hash, file_missing from clip")?;
            let rows = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            })?;
            for (hash, original, missing) in rows.flatten() {
                k.in_library.insert(hash, missing);
                if let Some(o) = original {
                    k.in_library.entry(o).or_insert(missing);
                }
            }
            let mut st = c.prepare("select hash from dismissed")?;
            k.dismissed = st.query_map([], |r| r.get(0))?.flatten().collect();
            Ok::<_, rusqlite::Error>(())
        });
        k
    }

    fn get(&self, f: &Found) -> Option<&Cached> {
        let (size, mtime, c) = self.files.get(f.path.to_string_lossy().as_ref())?;
        (*size == f.size as i64 && *mtime == f.mtime_ms).then_some(c)
    }

    fn status(&self, f: &Found, now_ms: i64) -> (Status, Option<String>) {
        if self.importing.contains(f.path.to_string_lossy().as_ref()) {
            return (Status::Importing, None);
        }
        if !is_stable(f, now_ms) {
            return (Status::Recording, None);
        }
        match self.get(f) {
            None => (Status::Checking, None),
            Some(Cached {
                hash: None, error, ..
            }) => (Status::Error, error.clone()),
            Some(Cached {
                hash: Some(hash), ..
            }) if self.in_library.contains_key(hash) => {
                if self.in_library[hash] {
                    (Status::Missing, None)
                } else {
                    (Status::Imported, None)
                }
            }
            Some(Cached {
                hash: Some(hash), ..
            }) if self.dismissed.contains(hash) => (Status::Ignored, None),
            Some(Cached {
                import_error: Some(err),
                ..
            }) => (Status::Error, Some(err.clone())),
            Some(_) => (Status::New, None),
        }
    }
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

/// Read a file's length, and catch a damaged file before anyone tries to
/// import it. A length of 0 means unknown.
async fn probe(core: &Core, path: &Path) -> (i64, Option<String>) {
    match media::probe(&core.tools, path).await {
        Ok(info) => (info.duration_ms.unwrap_or(0), None),
        Err(e) => (0, Some(format!("not a playable video: {e}"))),
    }
}

/// Publish the inbox at most this often while hashing a big folder.
const PUBLISH_EVERY: Duration = Duration::from_millis(500);

/// Scan every source, hash new stable files, and publish the inbox.
pub async fn refresh(core: &Arc<Core>) -> bool {
    let sources = core.sources();
    let found: Vec<Found> = {
        let roots: Vec<PathBuf> = sources.iter().map(|s| s.path.clone()).collect();
        tokio::task::spawn_blocking(move || roots.iter().flat_map(|r| scan_source(r)).collect())
            .await
            .unwrap_or_default()
    };
    let now_ms = millis(SystemTime::now());
    let mut known = Known::load(core);

    // Hash stable files we have not seen, one at a time, publishing as we go
    // so large folders fill in gradually.
    publish(core, &found, now_ms, &known);
    let mut published = std::time::Instant::now();
    let mut retry_pending = false;
    for f in found.iter().filter(|f| is_stable(f, now_ms)) {
        match known.get(f) {
            None => {}
            Some(c) if c.hash.is_none() => {
                if !c.retry_due(now_ms) {
                    retry_pending = true;
                    continue;
                }
            }
            // Hashed by an older version that did not read the length.
            Some(c) if c.duration_ms.is_none() && c.import_error.is_none() => {
                let (duration, error) = probe(core, &f.path).await;
                let p = f.path.to_string_lossy().into_owned();
                let _ = core.db(|db| {
                    db.execute(
                        "update inbox_file set duration_ms = ?2, import_error = ?3 where path = ?1",
                        params![p, duration, error],
                    )
                });
                if let Some((_, _, c)) = known.files.get_mut(&p) {
                    c.duration_ms = Some(duration);
                    c.import_error = error;
                }
                continue;
            }
            Some(_) => continue,
        }
        let path = f.path.clone();
        let res = tokio::task::spawn_blocking(move || crate::copy::hash_file(&path))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
        let mut c = Cached {
            hash: None,
            error: None,
            import_error: None,
            failed_at_ms: None,
            duration_ms: None,
        };
        match res {
            Ok(h) => {
                c.hash = Some(h);
                let (duration, error) = probe(core, &f.path).await;
                c.duration_ms = Some(duration);
                c.import_error = error;
            }
            Err(e) => {
                retry_pending = true;
                c.error = Some(e.to_string());
                c.failed_at_ms = Some(millis(SystemTime::now()));
            }
        }
        let p = f.path.to_string_lossy().into_owned();
        let _ = core.db(|db| {
            db.execute(
                "insert or replace into inbox_file
                   (path, size, mtime_ms, hash, error, failed_at_ms, import_error, duration_ms)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    p,
                    f.size as i64,
                    f.mtime_ms,
                    c.hash,
                    c.error,
                    c.failed_at_ms,
                    c.import_error,
                    c.duration_ms
                ],
            )
        });
        known.files.insert(p, (f.size as i64, f.mtime_ms, c));
        if published.elapsed() >= PUBLISH_EVERY {
            publish(core, &found, now_ms, &known);
            published = std::time::Instant::now();
        }
    }
    publish(core, &found, now_ms, &known);
    auto_import(core, &sources, &found, now_ms, &known);
    forget_gone(core, &sources, &found, &known);
    retry_pending || found.iter().any(|f| !is_stable(f, now_ms))
}

/// Queue new files from folders set to import on their own. Originals are
/// never deleted this way.
fn auto_import(core: &Core, sources: &[SourceRow], found: &[Found], now_ms: i64, known: &Known) {
    let auto: Vec<&Path> = sources
        .iter()
        .filter(|s| s.auto_import)
        .map(|s| s.path.as_path())
        .collect();
    if auto.is_empty() {
        return;
    }
    let mut queued = false;
    for f in found {
        if !auto.iter().any(|root| f.path.starts_with(root)) {
            continue;
        }
        if known.status(f, now_ms).0 != Status::New || in_use(&f.path) {
            continue;
        }
        let path = f.path.to_string_lossy().into_owned();
        let job = crate::jobs::JobKind::Import {
            path,
            game: f.game.clone(),
            delete_original: false,
            uploaded: false,
        };
        queued |= crate::jobs::enqueue(core, &job).is_ok();
    }
    if queued {
        core.emit(Event::Inbox);
    }
}

/// Drop remembered files that are gone from a folder that is still there.
/// Folders on an unplugged drive keep theirs, so plugging it back in does not
/// hash everything again.
fn forget_gone(core: &Core, sources: &[SourceRow], found: &[Found], known: &Known) {
    let seen: HashSet<String> = found
        .iter()
        .map(|f| f.path.to_string_lossy().into_owned())
        .collect();
    let gone: Vec<&String> = known
        .files
        .keys()
        .filter(|p| !seen.contains(*p))
        .filter(|p| {
            let p = Path::new(p);
            match sources.iter().find(|s| p.starts_with(&s.path)) {
                Some(s) => s.path.is_dir(),
                // No longer under any watched folder.
                None => true,
            }
        })
        .collect();
    if gone.is_empty() {
        return;
    }
    let _ = core.db(|c| {
        let tx = c.unchecked_transaction()?;
        for p in gone {
            tx.execute("delete from inbox_file where path = ?1", [p])?;
        }
        tx.commit()
    });
}

fn publish(core: &Core, found: &[Found], now_ms: i64, known: &Known) {
    let entries = found
        .iter()
        .map(|f| {
            let (status, error) = known.status(f, now_ms);
            InboxEntry {
                name: f
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: f.path.to_string_lossy().into_owned(),
                game: f.game.clone(),
                size: f.size,
                mtime_ms: f.mtime_ms,
                duration_ms: known.get(f).and_then(|c| c.duration_ms).filter(|&d| d > 0),
                status,
                error,
            }
        })
        .collect::<Vec<_>>();
    // A rescan that finds nothing new must stay quiet, or every open view
    // refetches the inbox for nothing.
    let mut inbox = core.inbox.write().unwrap();
    if *inbox == entries {
        return;
    }
    *inbox = entries;
    drop(inbox);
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
        // Reads are not changes. On Linux the scan itself opens every folder,
        // and waking on that would rescan forever.
        if res.is_ok_and(|e| !matches!(e.kind, notify::EventKind::Access(_))) {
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
            "Valorant/._a.mp4",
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
            duration_ms: None,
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

#[cfg(all(test, windows))]
mod windows_tests {
    use super::in_use;

    #[test]
    fn in_use_while_a_recorder_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recording.mp4");
        let writer = std::fs::File::create(&path).unwrap();
        assert!(in_use(&path));
        drop(writer);
        assert!(!in_use(&path));
        // Someone only reading it doesn't count.
        let _reader = std::fs::File::open(&path).unwrap();
        assert!(!in_use(&path));
    }
}
