//! When a clip was recorded, read from its file name. Recorders such as OBS
//! ("2026-12-01 21-33-04.mp4") and ShadowPlay ("Game 2026.12.01 -
//! 21.33.04.02.mp4") put the local start time in the name, which survives
//! copies that reset the file's modified time.

use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use std::path::Path;

/// The time in a file name as UTC RFC 3339, if there is one.
pub fn from_name(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let naive = parse(&stem)?;
    let local = Local.from_local_datetime(&naive).earliest()?;
    Some(
        local
            .with_timezone(&Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    )
}

/// Find "YYYY?MM?DD" followed by "HH?MM?SS", with any non-digit separators.
fn parse(s: &str) -> Option<NaiveDateTime> {
    let b = s.as_bytes();
    for start in 0..b.len() {
        if start > 0 && b[start - 1].is_ascii_digit() {
            continue;
        }
        let mut nums = Vec::with_capacity(6);
        let mut i = start;
        let widths = [4, 2, 2, 2, 2, 2];
        for (k, w) in widths.iter().enumerate() {
            if k > 0 {
                // One to three separators between parts.
                let sep_start = i;
                while i < b.len() && !b[i].is_ascii_digit() && i - sep_start < 3 {
                    i += 1;
                }
                if i == sep_start {
                    break;
                }
            }
            if i + w > b.len() || !b[i..i + w].iter().all(u8::is_ascii_digit) {
                break;
            }
            nums.push(s[i..i + w].parse::<u32>().ok()?);
            i += w;
        }
        if nums.len() == 6 && (2000..2100).contains(&nums[0]) {
            let date = NaiveDate::from_ymd_opt(nums[0] as i32, nums[1], nums[2])?;
            if let Some(t) = date.and_hms_opt(nums[3], nums[4], nums[5]) {
                return Some(t);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Option<String> {
        parse(s).map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string())
    }

    #[test]
    fn reads_common_recorder_names() {
        assert_eq!(
            at("2026-12-01 21-33-04").as_deref(),
            Some("2026-12-01 21:33:04")
        );
        assert_eq!(
            at("Replay 2026-12-01_21-33-04").as_deref(),
            Some("2026-12-01 21:33:04")
        );
        assert_eq!(
            at("Valorant 2026.12.01 - 21.33.04.02.DVR").as_deref(),
            Some("2026-12-01 21:33:04")
        );
        assert_eq!(at("20261201_213304"), None);
        assert_eq!(at("ace round"), None);
        assert_eq!(at("clip 2026-13-01 21-33-04"), None);
        assert_eq!(at("12026-12-01 21-33-04"), None);
    }
}
