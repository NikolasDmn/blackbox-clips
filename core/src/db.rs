//! SQLite with numbered migrations. `PRAGMA user_version` holds the number of
//! the last migration applied.

use std::path::Path;

use rusqlite::Connection;

pub use rusqlite;

/// Migrations in order. Never edit one that has shipped; add a new one.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_jobs_inbox.sql"),
    include_str!("../migrations/0003_organize.sql"),
    include_str!("../migrations/0004_presets.sql"),
    include_str!("../migrations/0005_polish.sql"),
    include_str!("../migrations/0006_track_labels.sql"),
    include_str!("../migrations/0007_library_hygiene.sql"),
    include_str!("../migrations/0008_inbox.sql"),
    include_str!("../migrations/0009_custom_presets.sql"),
    include_str!("../migrations/0010_export_job.sql"),
];

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

pub fn open_in_memory() -> rusqlite::Result<Connection> {
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
}

pub fn version(conn: &Connection) -> rusqlite::Result<usize> {
    conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
        .map(|v| v as usize)
}

pub fn latest_version() -> usize {
    MIGRATIONS.len()
}

/// Apply every migration newer than the database, each in its own
/// transaction together with the version bump.
pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let current = version(conn)?;
    if current > MIGRATIONS.len() {
        return Err(rusqlite::Error::InvalidParameterName(format!(
            "database version {current} is newer than this app ({})",
            MIGRATIONS.len()
        )));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_database_gets_every_migration() {
        let conn = open_in_memory().unwrap();
        assert_eq!(version(&conn).unwrap(), latest_version());
        let tables: Vec<String> = conn
            .prepare("select name from sqlite_master where type = 'table' order by name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for t in [
            "clip",
            "audio_track",
            "game",
            "job",
            "inbox_file",
            "segment",
        ] {
            assert!(tables.iter().any(|n| n == t), "missing table {t}");
        }
    }

    #[test]
    fn migrating_twice_is_a_no_op() {
        let conn = open_in_memory().unwrap();
        migrate(&conn).unwrap();
        assert_eq!(version(&conn).unwrap(), latest_version());
    }

    #[test]
    fn upgrades_from_an_older_version_and_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        {
            let conn = Connection::open(&path).unwrap();
            let tx = conn.unchecked_transaction().unwrap();
            tx.execute_batch(MIGRATIONS[0]).unwrap();
            tx.pragma_update(None, "user_version", 1).unwrap();
            tx.commit().unwrap();
            conn.execute("insert into game (name) values ('Valorant')", [])
                .unwrap();
        }
        let conn = open(&path).unwrap();
        assert_eq!(version(&conn).unwrap(), latest_version());
        let name: String = conn
            .query_row("select name from game", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "Valorant");
    }

    #[test]
    fn refuses_a_newer_database() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        assert!(migrate(&conn).is_err());
    }

    #[test]
    fn uses_wal_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("t.db")).unwrap();
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }
}
