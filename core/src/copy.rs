//! Hash-verified copy into the library. The original is only read.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const CHUNK: usize = 1 << 20;

/// BLAKE3 of a whole file, as hex.
pub fn hash_file(path: &Path) -> io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

#[derive(Debug)]
pub struct Copied {
    pub path: PathBuf,
    pub size: u64,
    pub hash: String,
}

#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("copy does not match the original ({0})")]
    Mismatch(&'static str),
    #[error("cancelled")]
    Cancelled,
}

/// True when a rename failed only because the two paths are on different
/// drives (Windows ERROR_NOT_SAME_DEVICE, Unix EXDEV).
fn crosses_devices(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::CrossesDevices
        || (cfg!(windows) && e.raw_os_error() == Some(17))
        || (cfg!(unix) && e.raw_os_error() == Some(18))
}

/// Move a file the app made itself (a temporary or rendered file) to its
/// place. A rename when both are on the same drive; otherwise a copy that is
/// synced and size-checked before the source is removed. Never use this on a
/// user's original.
pub fn move_file(src: &Path, dest: &Path) -> io::Result<()> {
    match std::fs::rename(src, dest) {
        Ok(()) => Ok(()),
        Err(e) if crosses_devices(&e) => {
            let copied = (|| {
                let n = std::fs::copy(src, dest)?;
                // Flushing needs a handle with write access on Windows; a
                // read-only one fails with "Access is denied".
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(dest)?
                    .sync_all()?;
                if n != std::fs::metadata(src)?.len() || n != std::fs::metadata(dest)?.len() {
                    return Err(io::Error::other("the copy came out a different size"));
                }
                Ok(())
            })();
            match copied {
                Ok(()) => std::fs::remove_file(src),
                Err(e) => {
                    let _ = std::fs::remove_file(dest);
                    Err(e)
                }
            }
        }
        Err(e) => Err(e),
    }
}

/// Copy `src` to `dest` through a temporary file in `tmp_dir`, then read the
/// result back and check its size and hash against the source.
///
/// `progress` gets bytes copied so far and returns false to cancel. On any
/// failure the partial file is removed and `src` is left untouched.
pub fn verified_copy(
    src: &Path,
    dest: &Path,
    tmp_dir: &Path,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<Copied, CopyError> {
    let total = std::fs::metadata(src)?.len();
    std::fs::create_dir_all(tmp_dir)?;
    let tmp = tmp_dir.join(format!(
        "import-{}-{}.part",
        std::process::id(),
        crate::token::generate().get(..12).unwrap_or("x")
    ));
    let mut renamed = false;
    let result = (|| {
        let mut hasher = blake3::Hasher::new();
        let mut input = File::open(src)?;
        let mut output = File::create(&tmp)?;
        let mut buf = vec![0u8; CHUNK];
        let mut done = 0u64;
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            output.write_all(&buf[..n])?;
            done += n as u64;
            if !progress(done, total) {
                return Err(CopyError::Cancelled);
            }
        }
        output.sync_all()?;
        drop(output);
        let hash = hasher.finalize().to_hex().to_string();
        if done != total {
            return Err(CopyError::Mismatch("source changed size while copying"));
        }

        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // The temporary file is in the app data folder, which can be on
        // another drive than the library.
        move_file(&tmp, dest)?;
        renamed = true;

        let size = std::fs::metadata(dest)?.len();
        if size != total {
            return Err(CopyError::Mismatch("size"));
        }
        if hash_file(dest)? != hash {
            return Err(CopyError::Mismatch("hash"));
        }
        Ok(Copied {
            path: dest.to_path_buf(),
            size,
            hash,
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
        // Never leave a copy that failed verification in the library.
        if renamed {
            let _ = std::fs::remove_file(dest);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, bytes: &[u8]) {
        std::fs::write(path, bytes).unwrap();
    }

    /// A folder on another drive than the system temp folder, if this
    /// machine has one (Linux CI: /dev/shm is a separate tmpfs).
    fn other_drive(than: &Path) -> Option<tempfile::TempDir> {
        // GitHub's Windows runners check out on D: and keep %TEMP% on C:.
        #[cfg(windows)]
        {
            let drive = |p: &Path| {
                p.components()
                    .next()
                    .map(|c| c.as_os_str().to_ascii_uppercase())
            };
            let temp = std::env::temp_dir();
            if drive(&temp) != drive(than) {
                return tempfile::tempdir_in(temp).ok();
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let shm = Path::new("/dev/shm");
            let a = std::fs::metadata(shm).ok()?.dev();
            let b = std::fs::metadata(than).ok()?.dev();
            if a != b {
                return tempfile::tempdir_in(shm).ok();
            }
        }
        let _ = than;
        None
    }

    /// A folder next to the crate, which on CI is on another drive than the
    /// system temp folder (Windows) or than /dev/shm (Linux).
    fn library_dir() -> tempfile::TempDir {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/test-tmp");
        std::fs::create_dir_all(&base).unwrap();
        tempfile::tempdir_in(base).unwrap()
    }

    #[test]
    fn copies_across_drives() {
        let dir = library_dir();
        let Some(other) = other_drive(dir.path()) else {
            // CI must really cross drives, or this test proves nothing.
            assert!(std::env::var_os("CI").is_none(), "no second drive on CI");
            eprintln!("no second drive here; skipped");
            return;
        };
        let src = dir.path().join("in.mkv");
        let data: Vec<u8> = (0..500_000u32).map(|i| (i % 249) as u8).collect();
        write(&src, &data);
        // Temporary file on one drive, library on the other, as with a
        // library on D: and app data on C:.
        let dest = dir.path().join("lib").join("clip.mkv");
        let copied = verified_copy(&src, &dest, other.path(), |_, _| true).unwrap();
        assert_eq!(copied.size, data.len() as u64);
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
        assert!(src.exists(), "the original stays");

        // And the plain move, the other way round.
        let moved = other.path().join("moved.mkv");
        move_file(&dest, &moved).unwrap();
        assert!(!dest.exists());
        assert_eq!(std::fs::read(&moved).unwrap(), data);
    }

    /// A recorder or the NVIDIA overlay can keep a finished clip open for
    /// reading; the import still has to work.
    #[test]
    fn copies_while_another_program_reads_the_file() {
        let dir = library_dir();
        let src = dir.path().join("held.mp4");
        write(&src, b"held open by someone else");
        let _held = File::open(&src).unwrap();
        let tmp = other_drive(dir.path());
        let tmp_path = tmp
            .as_ref()
            .map_or(dir.path().join("tmp"), |t| t.path().to_path_buf());
        let dest = dir.path().join("lib/clip.mp4");
        verified_copy(&src, &dest, &tmp_path, |_, _| true).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"held open by someone else");
    }

    #[test]
    fn copies_and_verifies() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("in.mkv");
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        write(&src, &data);
        let dest = dir.path().join("lib/clips/Game/1.mkv");
        let mut calls = 0;
        let out = verified_copy(&src, &dest, &dir.path().join("lib/tmp"), |_, _| {
            calls += 1;
            true
        })
        .unwrap();
        assert_eq!(out.size, data.len() as u64);
        assert_eq!(out.hash, hash_file(&src).unwrap());
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(calls >= 3);
        // The original is untouched.
        assert_eq!(std::fs::read(&src).unwrap(), data);
        assert_eq!(
            std::fs::read_dir(dir.path().join("lib/tmp"))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn cancel_removes_the_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("in.mkv");
        write(&src, &vec![7u8; 3 * CHUNK]);
        let dest = dir.path().join("out.mkv");
        let tmp = dir.path().join("tmp");
        let err = verified_copy(&src, &dest, &tmp, |done, _| done < CHUNK as u64).unwrap_err();
        assert!(matches!(err, CopyError::Cancelled));
        assert!(!dest.exists());
        assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
        assert!(src.exists());
    }

    #[test]
    fn missing_source_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = verified_copy(
            &dir.path().join("nope"),
            &dir.path().join("out"),
            &dir.path().join("tmp"),
            |_, _| true,
        )
        .unwrap_err();
        assert!(matches!(err, CopyError::Io(_)));
    }

    #[test]
    fn hash_is_blake3() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        write(&p, b"abc");
        assert_eq!(
            hash_file(&p).unwrap(),
            blake3::hash(b"abc").to_hex().to_string()
        );
    }
}
