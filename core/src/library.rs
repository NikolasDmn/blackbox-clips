//! The library folder holds what the user cares about: imported clips,
//! exports and the library trash. The database, the rebuildable playback
//! cache, scratch files and logs live in the app's data folder, one per
//! library, so the library folder stays clean.
//!
//! A library is recognised by a small marker file holding its id; the data
//! folder is named after that id. Moving the library folder keeps the id, so
//! the app finds its data again.

use std::path::{Path, PathBuf};

/// Marks a folder as a library and names its data folder.
pub const MARKER: &str = ".blackbox-library";
/// Where the database lived before it moved to the data folder.
const LEGACY_DB: &str = "blackbox.db";

#[derive(Clone, Debug)]
pub struct Library {
    pub root: PathBuf,
    /// This library's folder in the app data folder.
    pub data: PathBuf,
    /// The small file outside the library that remembers where it is. None
    /// when the location was given on the command line or in
    /// `BLACKBOX_LIBRARY`, which the app cannot change.
    pub pointer: Option<PathBuf>,
}

impl Library {
    /// Open the library at `root`, with its data in the app's data folder.
    pub fn open(root: impl Into<PathBuf>) -> std::io::Result<Self> {
        Self::open_in(root, data_base())
    }

    /// Open the library at `root` with data under `data_base`. Moves a
    /// database and cache left in the library by an older version.
    pub fn open_in(root: impl Into<PathBuf>, data_base: impl AsRef<Path>) -> std::io::Result<Self> {
        let root = root.into();
        std::fs::create_dir_all(&root)?;
        let id = library_id(&root)?;
        let lib = Self {
            data: data_base.as_ref().join("libraries").join(id),
            root,
            pointer: None,
        };
        for dir in [
            lib.clips_dir(),
            lib.exports_dir(),
            lib.cache_root(),
            lib.tmp_dir(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        migrate_legacy(&lib)?;
        Ok(lib)
    }

    pub fn db_path(&self) -> PathBuf {
        self.data.join("blackbox.db")
    }
    pub fn clips_dir(&self) -> PathBuf {
        self.root.join("clips")
    }
    pub fn cache_root(&self) -> PathBuf {
        self.data.join("cache")
    }
    pub fn cache_dir(&self, clip_id: i64) -> PathBuf {
        self.cache_root().join(clip_id.to_string())
    }
    pub fn tmp_dir(&self) -> PathBuf {
        self.data.join("tmp")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.data.join("logs")
    }
    pub fn exports_dir(&self) -> PathBuf {
        self.root.join("exports")
    }

    /// Take the library for this process. Only one app may use a library at
    /// a time: a second one would requeue the first one's running jobs and
    /// clear its temporary files. The lock is released when the returned
    /// value is dropped or the process exits, including on a crash.
    pub fn lock(&self) -> Result<LibraryLock, LockError> {
        let path = self.data.join("blackbox.lock");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(LockError::Io)?;
        match file.try_lock() {
            Ok(()) => Ok(LibraryLock { _file: file }),
            Err(std::fs::TryLockError::WouldBlock) => Err(LockError::InUse),
            Err(std::fs::TryLockError::Error(e)) => Err(LockError::Io(e)),
        }
    }

    /// Absolute path for a path stored relative to the library.
    pub fn resolve(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// Path relative to the library, with forward slashes, for the database.
    pub fn relative(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok()?;
        Some(
            rel.components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
        )
    }
}

/// Held while this process uses a library. See [`Library::lock`].
#[derive(Debug)]
pub struct LibraryLock {
    _file: std::fs::File,
}

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("another Blackbox Clips is already using this library")]
    InUse,
    #[error("cannot lock the library: {0}")]
    Io(std::io::Error),
}

/// Library location: `BLACKBOX_LIBRARY` if set, else the folder chosen in
/// Settings, else "Blackbox Clips" in the user's Videos folder (or home).
pub fn default_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("BLACKBOX_LIBRARY") {
        return dir.into();
    }
    pointer_path()
        .and_then(|p| read_pointer(&p))
        .unwrap_or_else(|| {
            dirs::video_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| PathBuf::from("."))
                .join("Blackbox Clips")
        })
}

/// Open the library at its usual location, which the user can change.
pub fn open_default() -> std::io::Result<Library> {
    open_default_in(data_base())
}

/// Like [`open_default`] with the app data in `data_base`.
pub fn open_default_in(data_base: impl AsRef<Path>) -> std::io::Result<Library> {
    let mut lib = Library::open_in(default_root(), data_base)?;
    if std::env::var_os("BLACKBOX_LIBRARY").is_none() {
        lib.pointer = pointer_path();
    }
    Ok(lib)
}

/// Where the chosen library location is kept: the app's config folder.
/// The library's own database cannot hold it, since it lives inside.
pub fn pointer_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Blackbox Clips").join("library-location.txt"))
}

pub fn read_pointer(file: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(file).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

pub fn write_pointer(file: &Path, root: &Path) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, format!("{}\n", root.display()))?;
    std::fs::rename(tmp, file)
}

/// True when `dir` holds a Blackbox Clips library.
pub fn is_library(dir: &Path) -> bool {
    dir.join(MARKER).is_file() || dir.join(LEGACY_DB).is_file()
}

/// The app's data folder: `BLACKBOX_DATA` if set, else the per-user local
/// data folder (AppData\Local on Windows, ~/.local/share on Linux).
pub fn data_base() -> PathBuf {
    if let Some(dir) = std::env::var_os("BLACKBOX_DATA") {
        return dir.into();
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Blackbox Clips")
}

/// Read the library's id from its marker, or give a new library one.
fn library_id(root: &Path) -> std::io::Result<String> {
    let marker = root.join(MARKER);
    if let Ok(text) = std::fs::read_to_string(&marker) {
        let id = text.trim();
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Ok(id.to_string());
        }
    }
    let id = crate::token::generate()[..16].to_string();
    std::fs::write(&marker, format!("{id}\n"))?;
    hide(&marker);
    Ok(id)
}

#[cfg(windows)]
fn hide(path: &Path) {
    // FILE_ATTRIBUTE_HIDDEN, through attrib so no extra dependency is needed.
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("attrib")
        .arg("+h")
        .arg(path)
        .creation_flags(0x0800_0000)
        .status();
}

#[cfg(not(windows))]
fn hide(_: &Path) {}

/// Move what older versions kept in the library folder into the data folder:
/// the database, the playback cache and logs. Scratch files are dropped.
fn migrate_legacy(lib: &Library) -> std::io::Result<()> {
    let old_db = lib.root.join(LEGACY_DB);
    if old_db.is_file() {
        if !lib.db_path().exists() {
            // A consistent copy, including anything still in the WAL.
            let conn = rusqlite::Connection::open(&old_db).map_err(std::io::Error::other)?;
            conn.execute("vacuum into ?1", [lib.db_path().to_string_lossy()])
                .map_err(std::io::Error::other)?;
            drop(conn);
        }
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(lib.root.join(format!("{LEGACY_DB}{ext}")));
        }
    }
    move_dir_contents(&lib.root.join("cache"), &lib.cache_root())?;
    move_dir_contents(&lib.root.join("logs"), &lib.logs_dir())?;
    let _ = std::fs::remove_dir_all(lib.root.join("tmp"));
    let _ = std::fs::remove_file(lib.root.join("blackbox.lock"));
    Ok(())
}

/// Move every entry of `from` into `to` and remove `from`. Renames when it
/// can and copies across drives. Entries already in `to` are kept.
fn move_dir_contents(from: &Path, to: &Path) -> std::io::Result<()> {
    let Ok(entries) = std::fs::read_dir(from) else {
        return Ok(());
    };
    std::fs::create_dir_all(to)?;
    for e in entries.flatten() {
        let dest = to.join(e.file_name());
        if dest.exists() {
            continue;
        }
        if std::fs::rename(e.path(), &dest).is_err() {
            copy_tree(&e.path(), &dest)?;
        }
    }
    std::fs::remove_dir_all(from)
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// A file or folder name that is safe on Windows and Linux: keeps letters
/// (any script), digits, spaces, dots, dashes and underscores, and trims it.
pub fn safe_name(name: &str) -> String {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '_' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut out = cleaned.trim().trim_end_matches('.').trim().to_string();
    if out.chars().count() > 80 {
        out = out.chars().take(80).collect::<String>().trim().to_string();
    }
    if out.is_empty() {
        out = "clip".into();
    }
    if RESERVED
        .iter()
        .any(|r| r.eq_ignore_ascii_case(out.split('.').next().unwrap_or("")))
    {
        out.insert(0, '_');
    }
    out
}

/// `dir/stem.ext`, or `dir/stem (2).ext` and so on if that is taken.
pub fn free_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let name = |n: u32| {
        let base = if n == 1 {
            stem.to_string()
        } else {
            format!("{stem} ({n})")
        };
        if ext.is_empty() {
            base
        } else {
            format!("{base}.{ext}")
        }
    };
    (1..)
        .map(|n| dir.join(name(n)))
        .find(|p| !p.exists())
        .expect("unbounded search")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_names() {
        assert_eq!(safe_name("Valorant"), "Valorant");
        assert_eq!(safe_name("Clip: ace / 5k?"), "Clip_ ace _ 5k_");
        assert_eq!(safe_name("  trailing dot. "), "trailing dot");
        assert_eq!(safe_name("CON"), "_CON");
        assert_eq!(safe_name("nul.txt"), "_nul.txt");
        assert_eq!(safe_name("Ålesund örnek 東京"), "Ålesund örnek 東京");
        assert_eq!(safe_name("???"), "___");
        assert_eq!(safe_name(""), "clip");
        assert_eq!(safe_name(&"x".repeat(200)).len(), 80);
    }

    #[test]
    fn free_paths_do_not_collide() {
        let dir = tempfile::tempdir().unwrap();
        let a = free_path(dir.path(), "clip", "mp4");
        assert_eq!(a.file_name().unwrap(), "clip.mp4");
        std::fs::write(&a, b"").unwrap();
        let b = free_path(dir.path(), "clip", "mp4");
        assert_eq!(b.file_name().unwrap(), "clip (2).mp4");
    }

    #[test]
    fn data_lives_outside_the_library_and_follows_it() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let lib = Library::open_in(dir.path().join("lib"), &data).unwrap();
        assert!(lib.data.starts_with(&data));
        assert!(!lib.db_path().starts_with(&lib.root));
        assert!(!lib.cache_root().starts_with(&lib.root));
        assert!(is_library(&lib.root));
        // A moved library keeps its id and so its data.
        std::fs::rename(&lib.root, dir.path().join("moved")).unwrap();
        let again = Library::open_in(dir.path().join("moved"), &data).unwrap();
        assert_eq!(again.data, lib.data);
    }

    #[test]
    fn an_old_library_moves_its_database_and_cache_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("lib");
        std::fs::create_dir_all(root.join("cache/7")).unwrap();
        std::fs::write(root.join("cache/7/thumb.jpg"), b"jpg").unwrap();
        std::fs::create_dir_all(root.join("tmp")).unwrap();
        std::fs::write(root.join("tmp/x.part"), b"x").unwrap();
        {
            let c = crate::db::open(&root.join(LEGACY_DB)).unwrap();
            c.execute("insert into game (name) values ('Valorant')", [])
                .unwrap();
        }
        let lib = Library::open_in(&root, dir.path().join("data")).unwrap();
        assert!(!root.join(LEGACY_DB).exists());
        assert!(!root.join("cache").exists());
        assert!(!root.join("tmp").exists());
        assert_eq!(
            std::fs::read(lib.cache_root().join("7/thumb.jpg")).unwrap(),
            b"jpg"
        );
        let c = crate::db::open(&lib.db_path()).unwrap();
        let game: String = c
            .query_row("select name from game", [], |r| r.get(0))
            .unwrap();
        assert_eq!(game, "Valorant");
    }

    #[test]
    fn only_one_lock_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open_in(dir.path().join("lib"), dir.path().join("data")).unwrap();
        let held = lib.lock().unwrap();
        assert!(matches!(lib.lock(), Err(LockError::InUse)));
        drop(held);
        assert!(lib.lock().is_ok());
    }

    #[test]
    fn relative_paths_use_forward_slashes() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open_in(dir.path().join("lib"), dir.path().join("data")).unwrap();
        let p = lib.clips_dir().join("Valorant").join("1_ace.mp4");
        assert_eq!(lib.relative(&p).unwrap(), "clips/Valorant/1_ace.mp4");
        assert_eq!(lib.resolve("clips/Valorant/1_ace.mp4"), p);
    }
}
