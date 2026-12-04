//! Export presets. The shipped ones are fixed; users can add their own,
//! usually by duplicating one, and change or delete those.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::organize::{clean_name, OrgError, OrgResult};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub video_kbps: Option<u32>,
    pub audio_kbps: Option<u32>,
    pub size_limit_mb: Option<f64>,
    #[serde(default)]
    pub builtin: bool,
}

pub fn list(c: &Connection) -> OrgResult<Vec<Preset>> {
    let out = c
        .prepare(
            "select id, name, height, fps, video_kbps, audio_kbps, size_limit_mb, builtin
             from preset order by builtin desc, id",
        )?
        .query_map([], |r| {
            Ok(Preset {
                id: r.get(0)?,
                name: r.get(1)?,
                height: r.get(2)?,
                fps: r.get(3)?,
                video_kbps: r.get(4)?,
                audio_kbps: r.get(5)?,
                size_limit_mb: r.get(6)?,
                builtin: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(out)
}

fn get(c: &Connection, id: i64) -> OrgResult<Preset> {
    list(c)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or(OrgError::NotFound)
}

fn check(c: &Connection, p: &Preset, id: Option<i64>) -> OrgResult<String> {
    let name = clean_name(&p.name)?;
    let taken: Option<i64> = c
        .query_row(
            "select id from preset where name = ?1 collate nocase and id != ?2",
            params![name, id.unwrap_or(-1)],
            |r| r.get(0),
        )
        .optional()?;
    if taken.is_some() {
        return Err(OrgError::Conflict(format!(
            "a preset called \"{name}\" already exists"
        )));
    }
    let bad = |what: &str| Err(OrgError::Invalid(what.into()));
    if p.height.is_some_and(|h| !(144..=4320).contains(&h)) {
        return bad("resolution must be between 144p and 4320p");
    }
    if p.fps.is_some_and(|f| !(1.0..=240.0).contains(&f)) {
        return bad("frame rate must be between 1 and 240");
    }
    if p.video_kbps.is_some_and(|k| !(100..=200_000).contains(&k)) {
        return bad("video bitrate must be between 100 and 200000 kbps");
    }
    if p.audio_kbps.is_some_and(|k| !(32..=512).contains(&k)) {
        return bad("audio bitrate must be between 32 and 512 kbps");
    }
    if p.size_limit_mb.is_some_and(|m| !(m > 0.0 && m < 100_000.0)) {
        return bad("size limit must be above 0");
    }
    Ok(name)
}

pub fn create(c: &Connection, p: &Preset) -> OrgResult<Preset> {
    let name = check(c, p, None)?;
    c.execute(
        "insert into preset (name, height, fps, codec, video_kbps, audio_kbps, size_limit_mb, builtin)
         values (?1, ?2, ?3, 'h264', ?4, ?5, ?6, 0)",
        params![name, p.height, p.fps, p.video_kbps, p.audio_kbps, p.size_limit_mb],
    )?;
    get(c, c.last_insert_rowid())
}

pub fn update(c: &Connection, id: i64, p: &Preset) -> OrgResult<Preset> {
    if get(c, id)?.builtin {
        return Err(OrgError::Invalid(
            "the presets that come with the app can't be changed; duplicate one instead".into(),
        ));
    }
    let name = check(c, p, Some(id))?;
    c.execute(
        "update preset set name = ?2, height = ?3, fps = ?4, video_kbps = ?5, audio_kbps = ?6,
           size_limit_mb = ?7 where id = ?1",
        params![
            id,
            name,
            p.height,
            p.fps,
            p.video_kbps,
            p.audio_kbps,
            p.size_limit_mb
        ],
    )?;
    get(c, id)
}

pub fn delete(c: &Connection, id: i64) -> OrgResult<()> {
    if get(c, id)?.builtin {
        return Err(OrgError::Invalid(
            "the presets that come with the app can't be deleted".into(),
        ));
    }
    c.execute("delete from preset where id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_presets_can_change_and_shipped_ones_cannot() {
        let c = crate::db::open_in_memory().unwrap();
        let shipped = list(&c).unwrap();
        assert!(shipped.iter().all(|p| p.builtin));
        let discord = shipped.iter().find(|p| p.name == "Discord").unwrap();

        let mut copy = discord.clone();
        copy.name = "discord".into();
        assert!(matches!(create(&c, &copy), Err(OrgError::Conflict(_))));
        copy.name = "Discord 50 MB".into();
        copy.size_limit_mb = Some(50.0);
        let made = create(&c, &copy).unwrap();
        assert!(!made.builtin);
        assert_eq!(made.size_limit_mb, Some(50.0));

        copy.height = Some(100);
        assert!(update(&c, made.id, &copy).is_err());
        copy.height = Some(1080);
        assert_eq!(update(&c, made.id, &copy).unwrap().height, Some(1080));

        assert!(update(&c, discord.id, &copy).is_err());
        assert!(delete(&c, discord.id).is_err());
        delete(&c, made.id).unwrap();
        assert_eq!(list(&c).unwrap().len(), shipped.len());
    }
}
