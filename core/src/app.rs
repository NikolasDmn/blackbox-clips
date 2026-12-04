//! Shared core state: library, database, ffmpeg tools, job queue and events.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tokio::sync::{broadcast, Notify};

use crate::inbox::InboxEntry;
use crate::library::Library;
use crate::media::Tools;

/// Something the UI should refetch. Sent over server-sent events.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Event {
    Jobs,
    Inbox,
    Library,
    Settings,
    Update,
}

/// Where the check for a newer version stands. Only the desktop shell can
/// check; the core keeps the answer so the UI can read it over HTTP.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Error,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    pub status: UpdateStatus,
    /// The newer version, when one was found.
    pub version: Option<String>,
    /// Release notes of the newer version.
    pub notes: Option<String>,
    /// Download progress from 0 to 1, when the size is known.
    pub progress: Option<f64>,
    pub error: Option<String>,
}

/// Checks for and installs a newer version. Only the desktop shell has one.
/// Both calls return at once; the result arrives through [`Core::set_update`].
pub trait Updater: Send + Sync {
    fn check(&self);
    fn install(&self);
}

/// Native folder dialog with the given title.
pub type FolderPicker = Arc<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;

/// Restarts the app. Only the desktop shell has one.
pub type Restart = Arc<dyn Fn() + Send + Sync>;

/// Turns starting at sign-in on or off. Only the desktop shell has one.
pub type Autostart = Arc<dyn Fn(bool) -> Result<(), String> + Send + Sync>;

pub struct Core {
    pub library: Library,
    db: Mutex<Connection>,
    pub tools: Tools,
    pub events: broadcast::Sender<Event>,
    pub(crate) work: Notify,
    pub(crate) rescan: Notify,
    pub(crate) cancelled: Mutex<HashSet<i64>>,
    pub(crate) inbox: RwLock<Vec<InboxEntry>>,
    /// Native folder dialog, only in the desktop shell.
    pub folder_picker: Option<FolderPicker>,
    /// Set by the desktop shell once its window system is up.
    pub autostart: std::sync::OnceLock<Autostart>,
    pub restart: std::sync::OnceLock<Restart>,
    /// Set once the library was copied or switched to another folder; the
    /// app uses it from the next start.
    pub relocated: Mutex<Option<PathBuf>>,
    /// File manager and clipboard actions, set by the desktop shell.
    pub desktop: std::sync::OnceLock<Arc<dyn Desktop>>,
    /// Set by the desktop shell where updates are supported.
    pub updater: std::sync::OnceLock<Arc<dyn Updater>>,
    pub update: Mutex<UpdateState>,
}

/// Things only a desktop shell can do with files. Paths always come from the
/// library or the database, never from a request.
pub trait Desktop: Send + Sync {
    /// Show a file selected in the system file manager.
    fn reveal(&self, path: &std::path::Path) -> Result<(), String>;
    /// Open a folder in the system file manager.
    fn open_folder(&self, path: &std::path::Path) -> Result<(), String>;
    /// Put a file on the clipboard, ready to paste into a chat or a folder.
    fn copy_file(&self, path: &std::path::Path) -> Result<(), String>;
}

/// Finished jobs are kept this long for the Jobs panel.
const KEEP_JOBS_DAYS: i64 = 30;
/// The timing log is cut back to its newest half past this size.
const MAX_LOG_BYTES: u64 = 1_000_000;

/// Keep the database and logs from growing forever.
fn prune(conn: &Connection, library: &Library) {
    let cutoff = chrono::Utc::now() - chrono::Duration::days(KEEP_JOBS_DAYS);
    let _ = conn.execute(
        "delete from job where state in ('done', 'failed', 'cancelled') and updated_at < ?1",
        [cutoff.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)],
    );
    for name in ["timing.log", "app.log"] {
        let log = library.logs_dir().join(name);
        if std::fs::metadata(&log).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
            if let Ok(text) = std::fs::read_to_string(&log) {
                let half = text.len() / 2;
                let cut = text.as_bytes()[half..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(text.len(), |i| half + i + 1);
                let _ = std::fs::write(&log, &text[cut..]);
            }
        }
    }
}

/// A watched folder.
#[derive(Debug, Clone)]
pub struct SourceRow {
    pub id: i64,
    pub path: PathBuf,
    /// Import new files without asking.
    pub auto_import: bool,
}

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl Core {
    pub fn open(
        library: Library,
        tools: Tools,
        folder_picker: Option<FolderPicker>,
    ) -> rusqlite::Result<Arc<Self>> {
        let conn = crate::db::open(&library.db_path())?;
        // Jobs that were running when the app stopped start again. Partial
        // copies in tmp/ are useless now.
        conn.execute(
            "update job set state = 'queued', progress = 0, updated_at = ?1 where state = 'running'",
            [now()],
        )?;
        if let Ok(entries) = std::fs::read_dir(library.tmp_dir()) {
            for e in entries.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
        prune(&conn, &library);
        // A user-chosen ffmpeg folder wins over the bundled tools.
        let tools = crate::settings::tools_override(&crate::settings::load(&conn)).unwrap_or(tools);
        let (events, _) = broadcast::channel(64);
        Ok(Arc::new(Self {
            library,
            db: Mutex::new(conn),
            tools,
            events,
            work: Notify::new(),
            rescan: Notify::new(),
            cancelled: Mutex::new(HashSet::new()),
            inbox: RwLock::new(Vec::new()),
            folder_picker,
            autostart: std::sync::OnceLock::new(),
            restart: std::sync::OnceLock::new(),
            relocated: Mutex::new(None),
            desktop: std::sync::OnceLock::new(),
            updater: std::sync::OnceLock::new(),
            update: Mutex::new(UpdateState::default()),
        }))
    }

    /// Run `f` with the database. Keep it short: it holds a lock.
    pub fn db<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> rusqlite::Result<T> {
        let conn = self.db.lock().unwrap_or_else(|e| e.into_inner());
        f(&conn)
    }

    /// Like [`Core::db`] for callers with their own error type.
    pub fn with_db<T>(&self, f: impl FnOnce(&Connection) -> T) -> T {
        let conn = self.db.lock().unwrap_or_else(|e| e.into_inner());
        f(&conn)
    }

    /// Add a line to `logs/app.log` in the data folder, for when something
    /// goes wrong and someone needs to see why. Never fails.
    pub fn log(&self, msg: &str) {
        use std::io::Write;
        let dir = self.library.logs_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("app.log"))
        {
            let _ = writeln!(f, "{} {}", now(), msg.replace('\n', " "));
        }
    }

    /// Record what the updater found and tell the UI.
    pub fn set_update(&self, state: UpdateState) {
        *self.update.lock().unwrap_or_else(|e| e.into_inner()) = state;
        self.emit(Event::Update);
    }

    pub fn update_state(&self) -> UpdateState {
        self.update
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    /// Start the job workers and the source folder watcher.
    pub fn start(self: &Arc<Self>, workers: usize) {
        crate::jobs::backfill_waveforms(self);
        crate::bake::purge_baked(self);
        crate::upload::purge_orphans(self);
        crate::files::check_missing(self, None);
        crate::jobs::clean_export_leftovers(self);
        for _ in 0..workers.max(1) {
            let core = self.clone();
            tokio::spawn(async move { crate::jobs::worker(core).await });
        }
        let core = self.clone();
        tokio::spawn(async move { crate::inbox::watch(core).await });
    }

    /// Rescan source folders now.
    pub fn rescan(&self) {
        self.rescan.notify_one();
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.db(|c| {
            c.query_row("select value from setting where key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
        })
        .ok()
        .flatten()
    }

    pub fn sources(&self) -> Vec<SourceRow> {
        self.db(|c| {
            c.prepare("select id, path, auto_import from source order by path")?
                .query_map([], |r| {
                    Ok(SourceRow {
                        id: r.get(0)?,
                        path: PathBuf::from(r.get::<_, String>(1)?),
                        auto_import: r.get(2)?,
                    })
                })?
                .collect()
        })
        .unwrap_or_default()
    }

    pub fn source_paths(&self) -> Vec<(i64, PathBuf)> {
        self.db(|c| {
            c.prepare("select id, path from source order by path")?
                .query_map([], |r| {
                    Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?)))
                })?
                .collect()
        })
        .unwrap_or_default()
    }

    pub fn game_id(&self, name: &str) -> rusqlite::Result<i64> {
        self.db(|c| {
            c.execute("insert or ignore into game (name) values (?1)", [name])?;
            c.query_row("select id from game where name = ?1", [name], |r| r.get(0))
        })
    }

    /// Content the user removed or ignored; the inbox hides it.
    pub fn is_dismissed(&self, hash: &str) -> bool {
        self.db(|c| {
            c.query_row(
                "select 1 from dismissed where hash = ?1",
                [hash],
                |_| Ok(()),
            )
            .optional()
        })
        .ok()
        .flatten()
        .is_some()
    }

    pub fn dismiss(&self, hash: &str, name: &str) -> rusqlite::Result<usize> {
        self.db(|c| {
            c.execute(
                "insert or ignore into dismissed (hash, name, dismissed_at) values (?1, ?2, ?3)",
                params![hash, name, now()],
            )
        })
    }

    /// Whether the clip with this content has lost its library file.
    pub fn clip_file_missing(&self, hash: &str) -> bool {
        self.db(|c| {
            c.query_row(
                "select file_missing from clip where content_hash = ?1 or original_hash = ?1",
                params![hash],
                |r| r.get::<_, bool>(0),
            )
            .optional()
        })
        .ok()
        .flatten()
        .unwrap_or(false)
    }

    pub fn clip_with_hash(&self, hash: &str) -> Option<i64> {
        self.db(|c| {
            c.query_row(
                "select id from clip where content_hash = ?1 or original_hash = ?1",
                params![hash],
                |r| r.get(0),
            )
            .optional()
        })
        .ok()
        .flatten()
    }
}
