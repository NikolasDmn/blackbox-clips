//! The library folder: database, imported originals, rebuildable cache and
//! exports. Everything lives under one root so the folder can be moved.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Library {
    pub root: PathBuf,
    /// The small file outside the library that remembers where it is. None
    /// when the location was given on the command line or in
    /// `BLACKBOX_LIBRARY`, which the app cannot change.
    pub pointer: Option<PathBuf>,
}

impl Library {
    pub fn open(root: impl Into<PathBuf>) -> std::io::Result<Self> {
        let lib = Self {
            root: root.into(),
            pointer: None,
        };
        for dir in [
            lib.clips_dir(),
            lib.cache_root(),
            lib.tmp_dir(),
            lib.exports_dir(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(lib)
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join("blackbox.db")
    }
    pub fn clips_dir(&self) -> PathBuf {
        self.root.join("clips")
    }
    pub fn cache_root(&self) -> PathBuf {
        self.root.join("cache")
    }
    pub fn cache_dir(&self, clip_id: i64) -> PathBuf {
        self.cache_root().join(clip_id.to_string())
    }
    pub fn tmp_dir(&self) -> PathBuf {
        self.root.join("tmp")
    }
    pub fn exports_dir(&self) -> PathBuf {
        self.root.join("exports")
    }

    /// Take the library for this process. Only one app may use a library at
    /// a time: a second one would requeue the first one's running jobs and
    /// clear its temporary files. The lock is released when the returned
    /// value is dropped or the process exits, including on a crash.
    pub fn lock(&self) -> Result<LibraryLock, LockError> {
        let path = self.root.join("blackbox.lock");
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
    let mut lib = Library::open(default_root())?;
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
    dir.join("blackbox.db").is_file()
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
    fn only_one_lock_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path()).unwrap();
        let held = lib.lock().unwrap();
        assert!(matches!(lib.lock(), Err(LockError::InUse)));
        drop(held);
        assert!(lib.lock().is_ok());
    }

    #[test]
    fn relative_paths_use_forward_slashes() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path()).unwrap();
        let p = lib.clips_dir().join("Valorant").join("1_ace.mp4");
        assert_eq!(lib.relative(&p).unwrap(), "clips/Valorant/1_ace.mp4");
        assert_eq!(lib.resolve("clips/Valorant/1_ace.mp4"), p);
    }
}
