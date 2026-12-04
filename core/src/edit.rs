//! Non-destructive edits: the segments of a clip to keep, and the saved
//! per-track mix. Nothing here touches a media file; export and bake read
//! these rows later.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::organize::{OrgError, OrgResult};

/// Shortest segment the editor accepts.
pub const MIN_SEGMENT_MS: i64 = 500;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackMix {
    pub idx: i64,
    pub gain: f64,
    pub muted: bool,
}

/// Check segments against the rules in the design doc: at least 0.5 s
/// long, inside the clip, and not overlapping. The list order is the
/// playback and join order, so it may differ from time order.
pub fn validate(segments: &[Segment], duration_ms: Option<i64>) -> OrgResult<()> {
    for s in segments {
        if s.start_ms < 0 {
            return Err(OrgError::Invalid("a segment starts before the clip".into()));
        }
        if s.end_ms - s.start_ms < MIN_SEGMENT_MS {
            return Err(OrgError::Invalid(format!(
                "segments must be at least {} seconds long",
                MIN_SEGMENT_MS as f64 / 1000.0
            )));
        }
        if let Some(d) = duration_ms {
            if s.end_ms > d {
                return Err(OrgError::Invalid("a segment ends after the clip".into()));
            }
        }
    }
    let mut sorted = segments.to_vec();
    sorted.sort_by_key(|s| s.start_ms);
    if sorted.windows(2).any(|w| w[1].start_ms < w[0].end_ms) {
        return Err(OrgError::Invalid("segments overlap".into()));
    }
    Ok(())
}

fn duration(c: &Connection, clip_id: i64) -> OrgResult<Option<i64>> {
    c.query_row(
        "select duration_ms from clip where id = ?1",
        [clip_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(OrgError::NotFound)
}

/// Segments in playback order. Empty means the whole clip is kept.
pub fn segments(c: &Connection, clip_id: i64) -> rusqlite::Result<Vec<Segment>> {
    c.prepare("select start_ms, end_ms from segment where clip_id = ?1 order by position")?
        .query_map([clip_id], |r| {
            Ok(Segment {
                start_ms: r.get(0)?,
                end_ms: r.get(1)?,
            })
        })?
        .collect()
}

pub fn set_segments(c: &Connection, clip_id: i64, segments: &[Segment]) -> OrgResult<()> {
    let dur = duration(c, clip_id)?;
    validate(segments, dur)?;
    // One segment covering the whole clip is the same as no segments.
    let whole = matches!(segments, [s] if s.start_ms == 0 && Some(s.end_ms) == dur);
    let tx = c.unchecked_transaction()?;
    tx.execute("delete from segment where clip_id = ?1", [clip_id])?;
    if !whole {
        for (i, s) in segments.iter().enumerate() {
            tx.execute(
                "insert into segment (clip_id, position, start_ms, end_ms) values (?1, ?2, ?3, ?4)",
                params![clip_id, i as i64, s.start_ms, s.end_ms],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Save the default mix. Gain is 0 to 2 (0 to 200 percent).
pub fn set_mix(c: &Connection, clip_id: i64, tracks: &[TrackMix]) -> OrgResult<()> {
    duration(c, clip_id)?;
    for t in tracks {
        if !(0.0..=2.0).contains(&t.gain) || t.gain.is_nan() {
            return Err(OrgError::Invalid(
                "gain must be between 0 and 200 percent".into(),
            ));
        }
    }
    let tx = c.unchecked_transaction()?;
    for t in tracks {
        let n = tx.execute(
            "update audio_track set gain = ?1, muted = ?2 where clip_id = ?3 and idx = ?4",
            params![t.gain, t.muted as i64, clip_id, t.idx],
        )?;
        if n == 0 {
            return Err(OrgError::Invalid(format!(
                "clip has no audio track {}",
                t.idx
            )));
        }
    }
    tx.commit()?;
    Ok(())
}

/// Rename one audio track. With `whole_game` the name also goes to the same
/// track of every other clip of that game, and to clips of it imported later.
/// Returns how many clips changed.
pub fn rename_track(
    c: &Connection,
    clip_id: i64,
    idx: i64,
    label: &str,
    whole_game: bool,
) -> OrgResult<usize> {
    let label = label.trim();
    if label.is_empty() {
        return Err(OrgError::Invalid("track name can't be empty".into()));
    }
    if label.chars().count() > 40 {
        return Err(OrgError::Invalid("track name is too long".into()));
    }
    let game: Option<i64> = c
        .query_row("select game_id from clip where id = ?1", [clip_id], |r| {
            r.get(0)
        })
        .optional()?
        .ok_or(OrgError::NotFound)?;
    let tx = c.unchecked_transaction()?;
    let n = tx.execute(
        "update audio_track set label = ?1 where clip_id = ?2 and idx = ?3",
        params![label, clip_id, idx],
    )?;
    if n == 0 {
        return Err(OrgError::Invalid(format!("clip has no audio track {idx}")));
    }
    let mut changed = 1;
    if let (true, Some(g)) = (whole_game, game) {
        changed += tx.execute(
            "update audio_track set label = ?1
             where idx = ?2 and clip_id != ?3
               and clip_id in (select id from clip where game_id = ?4)",
            params![label, idx, clip_id, g],
        )?;
        tx.execute(
            "insert into game_track_label (game_id, idx, label) values (?1, ?2, ?3)
             on conflict (game_id, idx) do update set label = excluded.label",
            params![g, idx, label],
        )?;
    }
    tx.commit()?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: i64, b: i64) -> Segment {
        Segment {
            start_ms: a,
            end_ms: b,
        }
    }

    fn db() -> Connection {
        let c = crate::db::open_in_memory().unwrap();
        c.execute_batch(
            "insert into game (id, name) values (1, 'Apex');
             insert into clip (id, game_id, name, file_path, content_hash, added_at, duration_ms)
               values (1, 1, 'a', 'x', 'h', '2026-01-01', 60000);
             insert into audio_track (clip_id, idx, label) values (1, 0, 'Game'), (1, 1, 'Mic');",
        )
        .unwrap();
        c
    }

    #[test]
    fn segment_rules() {
        assert!(validate(&[seg(0, 500), seg(1000, 60000)], Some(60000)).is_ok());
        // Order is free; only time overlap matters.
        assert!(validate(&[seg(30000, 40000), seg(0, 10000)], Some(60000)).is_ok());
        assert!(validate(&[seg(0, 499)], Some(60000)).is_err());
        assert!(validate(&[seg(-1, 1000)], Some(60000)).is_err());
        assert!(validate(&[seg(59000, 60001)], Some(60000)).is_err());
        assert!(validate(&[seg(0, 10000), seg(9999, 20000)], Some(60000)).is_err());
        assert!(validate(&[seg(0, 10000), seg(10000, 20000)], Some(60000)).is_ok());
        assert!(validate(&[seg(0, 90000)], None).is_ok());
    }

    #[test]
    fn segments_keep_their_order_and_whole_clip_is_stored_as_none() {
        let c = db();
        set_segments(&c, 1, &[seg(30000, 40000), seg(0, 10000)]).unwrap();
        assert_eq!(
            segments(&c, 1).unwrap(),
            vec![seg(30000, 40000), seg(0, 10000)]
        );
        set_segments(&c, 1, &[seg(0, 60000)]).unwrap();
        assert!(segments(&c, 1).unwrap().is_empty());
        assert!(matches!(set_segments(&c, 2, &[]), Err(OrgError::NotFound)));
        assert!(set_segments(&c, 1, &[seg(0, 100)]).is_err());
    }

    #[test]
    fn mix_is_saved_and_checked() {
        let c = db();
        set_mix(
            &c,
            1,
            &[
                TrackMix {
                    idx: 0,
                    gain: 1.5,
                    muted: false,
                },
                TrackMix {
                    idx: 1,
                    gain: 0.0,
                    muted: true,
                },
            ],
        )
        .unwrap();
        let rows: Vec<(f64, i64)> = c
            .prepare("select gain, muted from audio_track order by idx")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows, vec![(1.5, 0), (0.0, 1)]);
        assert!(set_mix(
            &c,
            1,
            &[TrackMix {
                idx: 0,
                gain: 2.5,
                muted: false
            }]
        )
        .is_err());
        assert!(set_mix(
            &c,
            1,
            &[TrackMix {
                idx: 5,
                gain: 1.0,
                muted: false
            }]
        )
        .is_err());
        // A failed save changes nothing.
        let g: f64 = c
            .query_row("select gain from audio_track where idx = 0", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(g, 1.5);
    }

    #[test]
    fn rename_track_for_game() {
        let c = db();
        c.execute_batch(
            "insert into clip (id, game_id, name, file_path, content_hash, added_at)
               values (2, 1, 'b', 'y', 'h2', '2026-01-01');
             insert into audio_track (clip_id, idx, label) values (2, 0, 'Track 1'), (2, 1, 'Track 2');",
        )
        .unwrap();
        assert!(rename_track(&c, 1, 1, "  ", false).is_err());
        assert!(rename_track(&c, 1, 5, "Discord", false).is_err());
        assert_eq!(rename_track(&c, 1, 1, "Discord", false).unwrap(), 1);
        let other: String = c
            .query_row(
                "select label from audio_track where clip_id = 2 and idx = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(other, "Track 2");
        assert_eq!(rename_track(&c, 1, 1, " Discord ", true).unwrap(), 2);
        let (other, saved): (String, String) = c
            .query_row(
                "select a.label, g.label from audio_track a, game_track_label g
                 where a.clip_id = 2 and a.idx = 1 and g.game_id = 1 and g.idx = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((other.as_str(), saved.as_str()), ("Discord", "Discord"));
    }
}
