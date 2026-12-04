//! Clip metadata the user edits: name, game, notes, favourite, people and
//! tags, plus the filters the library grid searches with.
//!
//! People and tags match case-insensitively. A person also matches by alias,
//! so tagging "sammy" on a clip links the existing "Sam" when "sammy" is one
//! of Sam's aliases.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum OrgError {
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
}

pub type OrgResult<T> = Result<T, OrgError>;

const MAX_NAME: usize = 120;

/// Trim and collapse inner whitespace. Empty names are refused.
pub fn clean_name(raw: &str) -> OrgResult<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(OrgError::Invalid("name is empty".into()));
    }
    if name.chars().count() > MAX_NAME {
        return Err(OrgError::Invalid(format!(
            "name is longer than {MAX_NAME} characters"
        )));
    }
    Ok(name)
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Clean a list of names, dropping blanks and case-insensitive duplicates.
fn clean_names(raw: &[String]) -> OrgResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for r in raw {
        if r.trim().is_empty() {
            continue;
        }
        let n = clean_name(r)?;
        if !out.iter().any(|o| same(o, &n)) {
            out.push(n);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- people

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub aliases: Vec<String>,
    pub count: i64,
}

fn parse_aliases(raw: Option<String>) -> Vec<String> {
    raw.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn people(c: &Connection) -> OrgResult<Vec<Person>> {
    let mut people = c
        .prepare(
            "select p.id, p.name, p.aliases, count(cp.clip_id) from person p
             left join clip_person cp on cp.person_id = p.id group by p.id",
        )?
        .query_map([], |r| {
            Ok(Person {
                id: r.get(0)?,
                name: r.get(1)?,
                aliases: parse_aliases(r.get(2)?),
                count: r.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    people.sort_by_key(|p| p.name.to_lowercase());
    Ok(people)
}

fn person(c: &Connection, id: i64) -> OrgResult<Person> {
    people(c)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or(OrgError::NotFound)
}

/// The person whose name or alias matches, ignoring case.
pub fn find_person(c: &Connection, name: &str) -> OrgResult<Option<Person>> {
    let all = people(c)?;
    if let Some(p) = all.iter().find(|p| same(&p.name, name)) {
        return Ok(Some(p.clone()));
    }
    Ok(all
        .into_iter()
        .find(|p| p.aliases.iter().any(|a| same(a, name))))
}

/// Refuse a name or alias that already points at someone else, so a name
/// never matches two people.
fn check_free(c: &Connection, names: &[&str], except: Option<i64>) -> OrgResult<()> {
    for p in people(c)? {
        if Some(p.id) == except {
            continue;
        }
        for n in names {
            if same(&p.name, n) || p.aliases.iter().any(|a| same(a, n)) {
                return Err(OrgError::Conflict(format!(
                    "\"{n}\" is already used by {}",
                    p.name
                )));
            }
        }
    }
    Ok(())
}

fn tidy_aliases(name: &str, aliases: &[String]) -> OrgResult<Vec<String>> {
    Ok(clean_names(aliases)?
        .into_iter()
        .filter(|a| !same(a, name))
        .collect())
}

pub fn create_person(c: &Connection, name: &str, aliases: &[String]) -> OrgResult<Person> {
    let name = clean_name(name)?;
    let aliases = tidy_aliases(&name, aliases)?;
    let mut all: Vec<&str> = vec![&name];
    all.extend(aliases.iter().map(String::as_str));
    check_free(c, &all, None)?;
    c.execute(
        "insert into person (name, aliases) values (?1, ?2)",
        params![name, serde_json::to_string(&aliases).unwrap()],
    )?;
    person(c, c.last_insert_rowid())
}

pub fn update_person(
    c: &Connection,
    id: i64,
    name: Option<&str>,
    aliases: Option<&[String]>,
) -> OrgResult<Person> {
    let current = person(c, id)?;
    let name = match name {
        Some(n) => clean_name(n)?,
        None => current.name,
    };
    let aliases = tidy_aliases(&name, aliases.unwrap_or(&current.aliases))?;
    let mut all: Vec<&str> = vec![&name];
    all.extend(aliases.iter().map(String::as_str));
    check_free(c, &all, Some(id))?;
    c.execute(
        "update person set name = ?1, aliases = ?2 where id = ?3",
        params![name, serde_json::to_string(&aliases).unwrap(), id],
    )?;
    person(c, id)
}

/// Move every clip from `from` to `into`, keep `from`'s name as an alias of
/// `into`, then delete `from`.
pub fn merge_person(c: &Connection, from: i64, into: i64) -> OrgResult<Person> {
    if from == into {
        return Err(OrgError::Invalid(
            "cannot merge a person into themselves".into(),
        ));
    }
    let a = person(c, from)?;
    let b = person(c, into)?;
    let mut aliases = b.aliases.clone();
    aliases.push(a.name.clone());
    aliases.extend(a.aliases.iter().cloned());
    let aliases = tidy_aliases(&b.name, &aliases)?;

    let tx = c.unchecked_transaction()?;
    tx.execute(
        "insert or ignore into clip_person (clip_id, person_id)
         select clip_id, ?2 from clip_person where person_id = ?1",
        [from, into],
    )?;
    tx.execute("delete from clip_person where person_id = ?1", [from])?;
    tx.execute("delete from person where id = ?1", [from])?;
    tx.execute(
        "update person set aliases = ?1 where id = ?2",
        params![serde_json::to_string(&aliases).unwrap(), into],
    )?;
    tx.commit()?;
    person(c, into)
}

pub fn delete_person(c: &Connection, id: i64) -> OrgResult<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute("delete from clip_person where person_id = ?1", [id])?;
    if tx.execute("delete from person where id = ?1", [id])? == 0 {
        return Err(OrgError::NotFound);
    }
    tx.commit()?;
    Ok(())
}

/// Replace the people on a clip. Unknown names become new people.
pub fn set_clip_people(c: &Connection, clip_id: i64, names: &[String]) -> OrgResult<()> {
    clip_exists(c, clip_id)?;
    let names = clean_names(names)?;
    let tx = c.unchecked_transaction()?;
    tx.execute("delete from clip_person where clip_id = ?1", [clip_id])?;
    for n in &names {
        let id = match find_person(&tx, n)? {
            Some(p) => p.id,
            None => create_person(&tx, n, &[])?.id,
        };
        tx.execute(
            "insert or ignore into clip_person (clip_id, person_id) values (?1, ?2)",
            [clip_id, id],
        )?;
    }
    tx.commit()?;
    Ok(())
}

// ------------------------------------------------------------------ tags

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Tag {
    pub id: i64,
    pub name: String,
    pub count: i64,
}

pub fn tags(c: &Connection) -> OrgResult<Vec<Tag>> {
    let mut tags = c
        .prepare(
            "select t.id, t.name, count(ct.clip_id) from tag t
             left join clip_tag ct on ct.tag_id = t.id group by t.id",
        )?
        .query_map([], |r| {
            Ok(Tag {
                id: r.get(0)?,
                name: r.get(1)?,
                count: r.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    tags.sort_by_key(|t| t.name.to_lowercase());
    Ok(tags)
}

fn tag(c: &Connection, id: i64) -> OrgResult<Tag> {
    tags(c)?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or(OrgError::NotFound)
}

fn find_tag(c: &Connection, name: &str) -> OrgResult<Option<i64>> {
    // The tag column is `collate nocase`, which covers ASCII. Compare in Rust
    // as well so "Ärger" and "ärger" are one tag.
    Ok(tags(c)?
        .into_iter()
        .find(|t| same(&t.name, name))
        .map(|t| t.id))
}

pub fn create_tag(c: &Connection, name: &str) -> OrgResult<Tag> {
    let name = clean_name(name)?;
    if find_tag(c, &name)?.is_some() {
        return Err(OrgError::Conflict(format!("tag \"{name}\" already exists")));
    }
    c.execute("insert into tag (name) values (?1)", [&name])?;
    tag(c, c.last_insert_rowid())
}

pub fn rename_tag(c: &Connection, id: i64, name: &str) -> OrgResult<Tag> {
    let name = clean_name(name)?;
    tag(c, id)?;
    if let Some(other) = find_tag(c, &name)? {
        if other != id {
            return Err(OrgError::Conflict(format!(
                "tag \"{name}\" already exists; merge them instead"
            )));
        }
    }
    c.execute("update tag set name = ?1 where id = ?2", params![name, id])?;
    tag(c, id)
}

pub fn merge_tag(c: &Connection, from: i64, into: i64) -> OrgResult<Tag> {
    if from == into {
        return Err(OrgError::Invalid("cannot merge a tag into itself".into()));
    }
    tag(c, from)?;
    tag(c, into)?;
    let tx = c.unchecked_transaction()?;
    tx.execute(
        "insert or ignore into clip_tag (clip_id, tag_id)
         select clip_id, ?2 from clip_tag where tag_id = ?1",
        [from, into],
    )?;
    tx.execute("delete from clip_tag where tag_id = ?1", [from])?;
    tx.execute("delete from tag where id = ?1", [from])?;
    tx.commit()?;
    tag(c, into)
}

fn game_clips(c: &Connection, id: i64) -> OrgResult<Vec<i64>> {
    let ids = c
        .prepare("select id from clip where game_id = ?1")?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

fn game_exists(c: &Connection, id: i64) -> OrgResult<()> {
    c.query_row("select 1 from game where id = ?1", [id], |_| Ok(()))
        .optional()?
        .ok_or(OrgError::NotFound)
}

/// Rename a game. Returns its clips, whose files then move to the folder
/// with the new name.
pub fn rename_game(c: &Connection, id: i64, name: &str) -> OrgResult<Vec<i64>> {
    let name = clean_name(name)?;
    game_exists(c, id)?;
    let other: Option<i64> = c
        .query_row(
            "select id from game where name = ?1 collate nocase and id != ?2",
            params![name, id],
            |r| r.get(0),
        )
        .optional()?;
    if other.is_some() {
        return Err(OrgError::Conflict(format!(
            "game \"{name}\" already exists; merge them instead"
        )));
    }
    c.execute("update game set name = ?1 where id = ?2", params![name, id])?;
    game_clips(c, id)
}

/// Move every clip of one game to another and drop the first. Returns the
/// clips that moved.
pub fn merge_game(c: &Connection, from: i64, into: i64) -> OrgResult<Vec<i64>> {
    if from == into {
        return Err(OrgError::Invalid("cannot merge a game into itself".into()));
    }
    game_exists(c, from)?;
    game_exists(c, into)?;
    let moved = game_clips(c, from)?;
    let tx = c.unchecked_transaction()?;
    tx.execute(
        "update clip set game_id = ?2 where game_id = ?1",
        [from, into],
    )?;
    tx.execute(
        "insert or ignore into game_track_label (game_id, idx, label)
         select ?2, idx, label from game_track_label where game_id = ?1",
        [from, into],
    )?;
    tx.execute("delete from game_track_label where game_id = ?1", [from])?;
    tx.execute("delete from game where id = ?1", [from])?;
    tx.commit()?;
    Ok(moved)
}

pub fn delete_tag(c: &Connection, id: i64) -> OrgResult<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute("delete from clip_tag where tag_id = ?1", [id])?;
    if tx.execute("delete from tag where id = ?1", [id])? == 0 {
        return Err(OrgError::NotFound);
    }
    tx.commit()?;
    Ok(())
}

/// Replace the tags on a clip. Unknown tags are created, and tags this
/// clip dropped that no clip uses any more are removed.
pub fn set_clip_tags(c: &Connection, clip_id: i64, names: &[String]) -> OrgResult<()> {
    clip_exists(c, clip_id)?;
    let names = clean_names(names)?;
    let tx = c.unchecked_transaction()?;
    let before: Vec<i64> = tx
        .prepare("select tag_id from clip_tag where clip_id = ?1")?
        .query_map([clip_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    tx.execute("delete from clip_tag where clip_id = ?1", [clip_id])?;
    for n in &names {
        let id = match find_tag(&tx, n)? {
            Some(id) => id,
            None => create_tag(&tx, n)?.id,
        };
        tx.execute(
            "insert or ignore into clip_tag (clip_id, tag_id) values (?1, ?2)",
            [clip_id, id],
        )?;
    }
    // A tag this clip just let go of and no other clip uses goes, so
    // autocomplete stays clean. Tags made in Organize stay until used.
    for id in before {
        tx.execute(
            "delete from tag where id = ?1 and id not in (select tag_id from clip_tag)",
            [id],
        )?;
    }
    tx.commit()?;
    Ok(())
}

// ------------------------------------------------------------------ bulk

/// One change applied to many clips at once.
#[derive(Deserialize, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Bulk {
    pub add_people: Vec<String>,
    pub add_tags: Vec<String>,
    /// Unlinked from the clips. Unknown names are ignored.
    pub remove_people: Vec<String>,
    pub remove_tags: Vec<String>,
    pub favourite: Option<bool>,
    pub game: Option<String>,
}

pub fn bulk_update(c: &Connection, ids: &[i64], b: &Bulk) -> OrgResult<()> {
    for &id in ids {
        clip_exists(c, id)?;
    }
    let people = clean_names(&b.add_people)?;
    let tags = clean_names(&b.add_tags)?;
    let tx = c.unchecked_transaction()?;
    for n in &people {
        let pid = match find_person(&tx, n)? {
            Some(p) => p.id,
            None => create_person(&tx, n, &[])?.id,
        };
        for &id in ids {
            tx.execute(
                "insert or ignore into clip_person (clip_id, person_id) values (?1, ?2)",
                [id, pid],
            )?;
        }
    }
    for n in &tags {
        let tid = match find_tag(&tx, n)? {
            Some(t) => t,
            None => create_tag(&tx, n)?.id,
        };
        for &id in ids {
            tx.execute(
                "insert or ignore into clip_tag (clip_id, tag_id) values (?1, ?2)",
                [id, tid],
            )?;
        }
    }
    for n in &b.remove_people {
        if let Some(p) = find_person(&tx, n)? {
            for &id in ids {
                tx.execute(
                    "delete from clip_person where clip_id = ?1 and person_id = ?2",
                    [id, p.id],
                )?;
            }
        }
    }
    for n in &b.remove_tags {
        if let Some(t) = find_tag(&tx, n)? {
            for &id in ids {
                tx.execute(
                    "delete from clip_tag where clip_id = ?1 and tag_id = ?2",
                    [id, t],
                )?;
            }
        }
    }
    tx.commit()?;
    // `update_clip` runs its own transaction.
    let patch = ClipPatch {
        favourite: b.favourite,
        game: b.game.clone(),
        ..Default::default()
    };
    if patch.favourite.is_some() || patch.game.is_some() {
        for &id in ids {
            update_clip(c, id, &patch)?;
        }
    }
    Ok(())
}

// ----------------------------------------------------------------- clips

fn clip_exists(c: &Connection, id: i64) -> OrgResult<()> {
    c.query_row("select 1 from clip where id = ?1", [id], |_| Ok(()))
        .optional()?
        .ok_or(OrgError::NotFound)
}

#[derive(Default, Debug)]
pub struct ClipPatch {
    pub name: Option<String>,
    pub notes: Option<String>,
    pub favourite: Option<bool>,
    pub game: Option<String>,
}

/// Change the editable fields of a clip. The file on disk is not touched.
pub fn update_clip(c: &Connection, id: i64, patch: &ClipPatch) -> OrgResult<()> {
    clip_exists(c, id)?;
    let tx = c.unchecked_transaction()?;
    if let Some(name) = &patch.name {
        tx.execute(
            "update clip set name = ?1 where id = ?2",
            params![clean_name(name)?, id],
        )?;
    }
    if let Some(notes) = &patch.notes {
        tx.execute(
            "update clip set notes = ?1 where id = ?2",
            params![notes.trim_end(), id],
        )?;
    }
    if let Some(fav) = patch.favourite {
        tx.execute(
            "update clip set favourite = ?1 where id = ?2",
            params![fav as i64, id],
        )?;
    }
    if let Some(game) = &patch.game {
        let game = clean_name(game)?;
        // Reuse an existing game whose name differs only in case.
        let existing: Option<i64> = tx
            .prepare("select id, name from game")?
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .find(|(_, n)| same(n, &game))
            .map(|(id, _)| id);
        let game_id = match existing {
            Some(g) => g,
            None => {
                tx.execute("insert into game (name) values (?1)", [&game])?;
                tx.last_insert_rowid()
            }
        };
        tx.execute("update clip set game_id = ?1 where id = ?2", [game_id, id])?;
    }
    tx.commit()?;
    Ok(())
}

/// Library grid filters. Every given filter must match.
#[derive(Default, Debug)]
pub struct ClipFilter {
    pub game: Option<i64>,
    pub people: Vec<i64>,
    pub tags: Vec<i64>,
    pub favourite: bool,
    /// Free text. Each word must appear in the clip's name, notes, game,
    /// people (names or aliases) or tags.
    pub text: Option<String>,
}

fn like_pattern(word: &str) -> String {
    let mut p = String::from("%");
    for ch in word.to_lowercase().chars() {
        if matches!(ch, '%' | '_' | '\\') {
            p.push('\\');
        }
        p.push(ch);
    }
    p.push('%');
    p
}

/// A SQL condition on clip `c` and its bound values.
pub fn filter_sql(f: &ClipFilter) -> (String, Vec<rusqlite::types::Value>) {
    use rusqlite::types::Value;
    let mut conds = vec!["1".to_string()];
    let mut vals: Vec<Value> = Vec::new();
    if let Some(g) = f.game {
        vals.push(Value::Integer(g));
        conds.push(format!("c.game_id = ?{}", vals.len()));
    }
    for p in &f.people {
        vals.push(Value::Integer(*p));
        conds.push(format!(
            "exists (select 1 from clip_person x where x.clip_id = c.id and x.person_id = ?{})",
            vals.len()
        ));
    }
    for t in &f.tags {
        vals.push(Value::Integer(*t));
        conds.push(format!(
            "exists (select 1 from clip_tag x where x.clip_id = c.id and x.tag_id = ?{})",
            vals.len()
        ));
    }
    if f.favourite {
        conds.push("c.favourite = 1".into());
    }
    for word in f.text.as_deref().unwrap_or("").split_whitespace() {
        vals.push(Value::Text(like_pattern(word)));
        let n = vals.len();
        conds.push(format!(
            "(lower(c.name) like ?{n} escape '\\'
              or lower(coalesce(c.notes, '')) like ?{n} escape '\\'
              or lower(g.name) like ?{n} escape '\\'
              or exists (select 1 from clip_person x join person p on p.id = x.person_id
                         where x.clip_id = c.id
                           and (lower(p.name) like ?{n} escape '\\'
                                or lower(coalesce(p.aliases, '')) like ?{n} escape '\\'))
              or exists (select 1 from clip_tag x join tag t on t.id = x.tag_id
                         where x.clip_id = c.id and lower(t.name) like ?{n} escape '\\'))"
        ));
    }
    (conds.join(" and "), vals)
}

/// Names of the people and tags on a clip, sorted, for the grid cards.
pub const CLIP_PEOPLE_SQL: &str = "(select json_group_array(name) from (
    select p.name from clip_person x join person p on p.id = x.person_id
    where x.clip_id = c.id order by p.name collate nocase))";
pub const CLIP_TAGS_SQL: &str = "(select json_group_array(name) from (
    select t.name from clip_tag x join tag t on t.id = x.tag_id
    where x.clip_id = c.id order by t.name collate nocase))";

pub fn parse_names(raw: Option<String>) -> Vec<String> {
    raw.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = crate::db::open_in_memory().unwrap();
        c.execute("insert into game (id, name) values (1, 'Apex')", [])
            .unwrap();
        for (id, name) in [(1, "Clutch"), (2, "Funny fail"), (3, "Wipe")] {
            c.execute(
                "insert into clip (id, game_id, name, file_path, content_hash, added_at)
                 values (?1, 1, ?2, 'x', ?1, '2026-01-01')",
                params![id, name],
            )
            .unwrap();
        }
        c
    }

    #[test]
    fn bulk_adds_without_dropping_existing_names() {
        let c = db();
        set_clip_tags(&c, 1, &["ace".into()]).unwrap();
        let b = Bulk {
            add_tags: vec!["Best".into()],
            add_people: vec!["Sam".into()],
            favourite: Some(true),
            game: Some("Valorant".into()),
            ..Default::default()
        };
        bulk_update(&c, &[1, 2], &b).unwrap();
        let tags = |id: i64| -> Vec<String> {
            c.prepare(
                "select t.name from clip_tag x join tag t on t.id = x.tag_id
                 where x.clip_id = ?1 order by t.name",
            )
            .unwrap()
            .query_map([id], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        };
        assert_eq!(tags(1), ["ace", "Best"]);
        assert_eq!(tags(2), ["Best"]);
        assert!(tags(3).is_empty());
        let off = Bulk {
            remove_tags: vec!["best".into(), "never made".into()],
            ..Default::default()
        };
        bulk_update(&c, &[1, 2], &off).unwrap();
        assert_eq!(tags(1), ["ace"]);
        assert!(tags(2).is_empty());
        let (fav, game): (i64, String) = c
            .query_row(
                "select c.favourite, g.name from clip c join game g on g.id = c.game_id where c.id = 2",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((fav, game.as_str()), (1, "Valorant"));
        assert!(matches!(
            bulk_update(&c, &[1, 99], &Bulk::default()),
            Err(OrgError::NotFound)
        ));
    }

    fn ids(c: &Connection, f: &ClipFilter) -> Vec<i64> {
        let (cond, vals) = filter_sql(f);
        let sql = format!(
            "select c.id from clip c join game g on g.id = c.game_id where {cond} order by c.id"
        );
        c.prepare(&sql)
            .unwrap()
            .query_map(rusqlite::params_from_iter(vals), |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn names_are_cleaned_and_blank_ones_refused() {
        assert_eq!(clean_name("  Sam   the  man ").unwrap(), "Sam the man");
        assert!(matches!(clean_name("   "), Err(OrgError::Invalid(_))));
        assert!(clean_name(&"x".repeat(200)).is_err());
    }

    #[test]
    fn people_match_by_name_or_alias_ignoring_case() {
        let c = db();
        let sam = create_person(&c, "Sam", &names(&["Sammy", "sam"])).unwrap();
        assert_eq!(sam.aliases, vec!["Sammy"]);
        set_clip_people(&c, 1, &names(&["sammy", "Riley", "RILEY"])).unwrap();
        let all = people(&c).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].name, "Sam");
        assert_eq!(all[1].count, 1);
        assert_eq!(all[0].name, "Riley");
        // A name or alias can point at only one person.
        assert!(matches!(
            create_person(&c, "SAMMY", &[]),
            Err(OrgError::Conflict(_))
        ));
        assert!(matches!(
            update_person(&c, all[0].id, None, Some(&names(&["Sam"]))),
            Err(OrgError::Conflict(_))
        ));
    }

    #[test]
    fn merging_people_moves_clips_and_keeps_the_old_name_as_alias() {
        let c = db();
        set_clip_people(&c, 1, &names(&["Sam", "Sammy"])).unwrap();
        set_clip_people(&c, 2, &names(&["Sammy"])).unwrap();
        let sam = find_person(&c, "Sam").unwrap().unwrap();
        let sammy = find_person(&c, "Sammy").unwrap().unwrap();
        let merged = merge_person(&c, sammy.id, sam.id).unwrap();
        assert_eq!(merged.aliases, vec!["Sammy"]);
        assert_eq!(merged.count, 2);
        assert_eq!(people(&c).unwrap().len(), 1);
        assert_eq!(find_person(&c, "sammy").unwrap().unwrap().id, sam.id);
    }

    #[test]
    fn deleting_a_person_unlinks_their_clips() {
        let c = db();
        set_clip_people(&c, 1, &names(&["Sam"])).unwrap();
        let sam = find_person(&c, "Sam").unwrap().unwrap();
        delete_person(&c, sam.id).unwrap();
        assert!(people(&c).unwrap().is_empty());
        assert!(matches!(delete_person(&c, sam.id), Err(OrgError::NotFound)));
    }

    #[test]
    fn tags_are_case_insensitive_and_unused_ones_disappear() {
        let c = db();
        set_clip_tags(&c, 1, &names(&["clutch", "Ace"])).unwrap();
        set_clip_tags(&c, 2, &names(&["CLUTCH", "ärger"])).unwrap();
        set_clip_tags(&c, 3, &names(&["Ärger"])).unwrap();
        let t = tags(&c).unwrap();
        assert_eq!(
            t.iter()
                .map(|t| (t.name.as_str(), t.count))
                .collect::<Vec<_>>(),
            vec![("Ace", 1), ("clutch", 2), ("ärger", 2)]
        );
        set_clip_tags(&c, 1, &names(&["clutch"])).unwrap();
        assert!(tags(&c).unwrap().iter().all(|t| t.name != "Ace"));
    }

    #[test]
    fn renaming_a_tag_onto_another_is_refused_and_merge_works() {
        let c = db();
        set_clip_tags(&c, 1, &names(&["clutch", "win"])).unwrap();
        set_clip_tags(&c, 2, &names(&["clutch play"])).unwrap();
        let find = |n: &str| find_tag(&c, n).unwrap().unwrap();
        assert!(matches!(
            rename_tag(&c, find("win"), "Clutch"),
            Err(OrgError::Conflict(_))
        ));
        assert_eq!(rename_tag(&c, find("win"), "Win").unwrap().name, "Win");
        let merged = merge_tag(&c, find("clutch play"), find("clutch")).unwrap();
        assert_eq!(merged.count, 2);
        assert_eq!(tags(&c).unwrap().len(), 2);
    }

    #[test]
    fn clip_patch_changes_fields_and_reuses_games() {
        let c = db();
        update_clip(
            &c,
            1,
            &ClipPatch {
                name: Some(" Big  clutch ".into()),
                notes: Some("1v3 on the roof\n".into()),
                favourite: Some(true),
                game: Some("apex".into()),
            },
        )
        .unwrap();
        let (name, notes, fav, game): (String, String, i64, i64) = c
            .query_row(
                "select name, notes, favourite, game_id from clip where id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(
            (name.as_str(), notes.as_str(), fav, game),
            ("Big clutch", "1v3 on the roof", 1, 1)
        );
        update_clip(
            &c,
            1,
            &ClipPatch {
                game: Some("Valorant".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let games: i64 = c
            .query_row("select count(*) from game", [], |r| r.get(0))
            .unwrap();
        assert_eq!(games, 2);
        assert!(matches!(
            update_clip(&c, 99, &ClipPatch::default()),
            Err(OrgError::NotFound)
        ));
    }

    #[test]
    fn filters_combine_and_text_searches_everything() {
        let c = db();
        create_person(&c, "Sam", &names(&["Sammy"])).unwrap();
        set_clip_people(&c, 1, &names(&["Sam", "Riley"])).unwrap();
        set_clip_people(&c, 2, &names(&["Riley"])).unwrap();
        set_clip_tags(&c, 2, &names(&["lol"])).unwrap();
        update_clip(
            &c,
            3,
            &ClipPatch {
                notes: Some("100% wipe_out".into()),
                favourite: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        let sam = find_person(&c, "Sam").unwrap().unwrap().id;
        let riley = find_person(&c, "Riley").unwrap().unwrap().id;
        let lol = find_tag(&c, "lol").unwrap().unwrap();

        let text = |t: &str| {
            ids(
                &c,
                &ClipFilter {
                    text: Some(t.into()),
                    ..Default::default()
                },
            )
        };
        assert_eq!(text("clutch"), vec![1]);
        assert_eq!(text("SAMMY"), vec![1]);
        assert_eq!(text("riley"), vec![1, 2]);
        assert_eq!(text("riley lol"), vec![2]);
        assert_eq!(text("apex"), vec![1, 2, 3]);
        assert_eq!(text("100%"), vec![3]);
        assert_eq!(text("e_o"), vec![3]);
        assert_eq!(text("0_%"), Vec::<i64>::new());

        assert_eq!(
            ids(
                &c,
                &ClipFilter {
                    people: vec![riley],
                    ..Default::default()
                }
            ),
            vec![1, 2]
        );
        assert_eq!(
            ids(
                &c,
                &ClipFilter {
                    people: vec![riley, sam],
                    ..Default::default()
                }
            ),
            vec![1]
        );
        assert_eq!(
            ids(
                &c,
                &ClipFilter {
                    tags: vec![lol],
                    ..Default::default()
                }
            ),
            vec![2]
        );
        assert_eq!(
            ids(
                &c,
                &ClipFilter {
                    favourite: true,
                    ..Default::default()
                }
            ),
            vec![3]
        );
        assert_eq!(
            ids(
                &c,
                &ClipFilter {
                    game: Some(2),
                    ..Default::default()
                }
            ),
            Vec::<i64>::new()
        );
    }
}
