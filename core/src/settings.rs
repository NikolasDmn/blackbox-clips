//! App settings the user changes in the Settings view, stored as one JSON
//! value in the `setting` table. Missing fields take their defaults, so
//! older stored values keep working.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

const KEY: &str = "app";

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum StorageMode {
    /// Originals and library files are never removed by the app.
    #[default]
    Keep,
    /// Trade the safety net for disk space: delete originals after import
    /// by default and allow Bake.
    Save,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub storage_mode: StorageMode,
    /// Default for the inbox's "delete originals after import" choice.
    pub delete_originals: bool,
    /// Days a baked clip's previous version stays in the library trash.
    pub keep_previous_days: u32,
    /// Folder holding ffmpeg and ffprobe, instead of the bundled ones.
    pub ffmpeg_dir: Option<String>,
    pub size_warnings: bool,
    /// Shift audio against video in the player; positive plays audio later.
    pub av_offset_ms: i32,
    /// Desktop only: open in the background at sign-in.
    pub start_at_login: bool,
    /// Desktop only: look for a newer version when the app starts. It only
    /// tells; nothing is downloaded until the user presses Update.
    pub check_updates: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            storage_mode: StorageMode::Keep,
            delete_originals: false,
            keep_previous_days: 0,
            ffmpeg_dir: None,
            size_warnings: true,
            av_offset_ms: 0,
            start_at_login: false,
            check_updates: true,
        }
    }
}

pub fn load(c: &Connection) -> AppSettings {
    c.query_row("select value from setting where key = ?1", [KEY], |r| {
        r.get::<_, String>(0)
    })
    .optional()
    .ok()
    .flatten()
    .and_then(|v| serde_json::from_str(&v).ok())
    .unwrap_or_default()
}

pub fn save(c: &Connection, s: &AppSettings) -> rusqlite::Result<()> {
    c.execute(
        "insert into setting (key, value) values (?1, ?2)
         on conflict (key) do update set value = excluded.value",
        [KEY, &serde_json::to_string(s).expect("settings serialize")],
    )?;
    Ok(())
}

/// Check values a user typed. Returns a message for the first bad one.
pub fn validate(s: &AppSettings) -> Result<(), String> {
    if s.keep_previous_days > 365 {
        return Err("keep previous versions for at most 365 days".into());
    }
    if !(-500..=500).contains(&s.av_offset_ms) {
        return Err("the audio offset must be between -500 and 500 ms".into());
    }
    if let Some(dir) = &s.ffmpeg_dir {
        if !ffmpeg_in(Path::new(dir)) {
            return Err(format!("no ffmpeg and ffprobe in {dir}"));
        }
    }
    Ok(())
}

fn exe(dir: &Path, name: &str) -> PathBuf {
    dir.join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    })
}

/// True when the folder has both tools.
pub fn ffmpeg_in(dir: &Path) -> bool {
    exe(dir, "ffmpeg").is_file() && exe(dir, "ffprobe").is_file()
}

/// Tools from the override folder, if one is set and usable.
pub fn tools_override(s: &AppSettings) -> Option<crate::media::Tools> {
    let dir = Path::new(s.ffmpeg_dir.as_deref()?);
    ffmpeg_in(dir).then(|| crate::media::Tools {
        ffmpeg: exe(dir, "ffmpeg"),
        ffprobe: exe(dir, "ffprobe"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_load_and_round_trip() {
        let c = crate::db::open_in_memory().unwrap();
        assert_eq!(load(&c), AppSettings::default());
        let s = AppSettings {
            storage_mode: StorageMode::Save,
            delete_originals: true,
            keep_previous_days: 7,
            ..Default::default()
        };
        save(&c, &s).unwrap();
        save(&c, &s).unwrap();
        assert_eq!(load(&c), s);
    }

    #[test]
    fn older_values_fill_in_defaults() {
        let c = crate::db::open_in_memory().unwrap();
        c.execute(
            "insert into setting (key, value) values ('app', '{\"storageMode\":\"save\"}')",
            [],
        )
        .unwrap();
        let s = load(&c);
        assert_eq!(s.storage_mode, StorageMode::Save);
        assert!(s.size_warnings);
    }

    #[test]
    fn bad_values_are_refused() {
        let ok = AppSettings::default();
        assert!(validate(&ok).is_ok());
        assert!(validate(&AppSettings {
            av_offset_ms: 900,
            ..ok.clone()
        })
        .is_err());
        assert!(validate(&AppSettings {
            keep_previous_days: 999,
            ..ok.clone()
        })
        .is_err());
        let dir = tempfile::tempdir().unwrap();
        let s = AppSettings {
            ffmpeg_dir: Some(dir.path().to_string_lossy().into()),
            ..ok
        };
        assert!(validate(&s).is_err());
        std::fs::write(exe(dir.path(), "ffmpeg"), b"").unwrap();
        std::fs::write(exe(dir.path(), "ffprobe"), b"").unwrap();
        assert!(validate(&s).is_ok());
        assert!(tools_override(&s).is_some());
    }
}
