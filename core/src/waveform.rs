//! Peak data for the track lanes in the player. Each audio track is decoded
//! to low-rate mono PCM with ffmpeg, then reduced to one peak per bucket.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Sample rate of the PCM that peaks are computed from.
pub const PCM_RATE: u32 = 4000;
/// Upper bound on peaks per track, so long clips stay small on disk.
pub const MAX_PEAKS: usize = 20_000;
/// Peaks per second for short clips.
pub const MAX_PER_SECOND: f64 = 50.0;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Waveforms {
    pub peaks_per_second: f64,
    /// One list per audio track, each peak 0 to 255.
    pub tracks: Vec<Vec<u8>>,
}

/// Peaks per second to use for a clip of this length.
pub fn peak_rate(duration_s: f64) -> f64 {
    if duration_s <= 0.0 {
        return MAX_PER_SECOND;
    }
    (MAX_PEAKS as f64 / duration_s).min(MAX_PER_SECOND)
}

/// Reduce signed 16-bit little-endian mono PCM to peaks, scaled to 0..=255.
pub fn peaks(pcm: &[u8], sample_rate: u32, per_second: f64) -> Vec<u8> {
    let per_bucket = ((sample_rate as f64 / per_second).round() as usize).max(1);
    let (samples, _) = pcm.as_chunks::<2>();
    samples
        .iter()
        .map(|b| i16::from_le_bytes(*b).unsigned_abs())
        .collect::<Vec<u16>>()
        .chunks(per_bucket)
        .map(|c| {
            let max = c.iter().copied().max().unwrap_or(0) as u32;
            ((max * 255 + 16_383) / 32_768).min(255) as u8
        })
        .collect()
}

/// ffmpeg arguments that decode one audio file to raw PCM for [`peaks`].
pub fn pcm_args(src: &Path, out: &Path) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = vec!["-hide_banner".into(), "-y".into(), "-i".into()];
    a.push(src.into());
    a.extend(
        [
            "-vn",
            "-ac",
            "1",
            "-ar",
            &PCM_RATE.to_string(),
            "-f",
            "s16le",
            "-progress",
            "pipe:1",
            "-nostats",
        ]
        .map(Into::into),
    );
    a.push(out.into());
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    #[test]
    fn peaks_take_the_loudest_sample_per_bucket() {
        let data = pcm(&[0, 100, -32768, 5, 16384, 0, 0, 0, 1]);
        // 4 samples per bucket.
        assert_eq!(peaks(&data, 8, 2.0), vec![255, 127, 0]);
    }

    #[test]
    fn silence_is_zero_and_odd_bytes_are_ignored() {
        let mut data = pcm(&[0; 10]);
        data.push(7);
        assert_eq!(peaks(&data, 10, 5.0), vec![0; 5]);
    }

    #[test]
    fn long_clips_get_fewer_peaks_per_second() {
        assert_eq!(peak_rate(60.0), 50.0);
        assert_eq!(peak_rate(3600.0), MAX_PEAKS as f64 / 3600.0);
        assert_eq!(peak_rate(0.0), 50.0);
    }

    #[test]
    fn pcm_args_are_typed_not_a_shell_string() {
        let a = pcm_args(Path::new("/a b/a0.m4a"), Path::new("/c/w0.pcm"));
        assert_eq!(a[3], "/a b/a0.m4a");
        assert!(a.iter().any(|x| x == "s16le"));
        assert_eq!(a.last().unwrap(), "/c/w0.pcm");
    }
}
