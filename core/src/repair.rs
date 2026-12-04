//! Rebuild the video of an AV1 MP4 whose index has the wrong frame sizes.
//!
//! NVIDIA Instant Replay can write an index that assumes a steady frame rate
//! while the game ran slower, so for a stretch of the clip the sample sizes
//! in the index do not match the frames in the file. ffmpeg cuts the data
//! where the index says and every frame comes out as garbage. The bytes
//! themselves are a valid AV1 stream, and each chunk of video still sits
//! between the audio of the same moment. So the video is split again at its
//! own temporal delimiters, each frame gets a time from the chunk it sits in,
//! and the result is muxed with the original audio into a repaired copy in
//! the clip's cache folder. The original is only read.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::app::Core;
use crate::media::{self, ProbeInfo, Tools};

const OBU_SEQUENCE_HEADER: u8 = 1;
const OBU_TEMPORAL_DELIMITER: u8 = 2;
const TIMEBASE: u32 = 90_000;

/// Where the repaired copy of a clip lives.
pub fn repaired_path(core: &Core, clip_id: i64) -> PathBuf {
    core.library.cache_dir(clip_id).join("source.mp4")
}

/// The file ffmpeg should read for a clip: the repaired copy if there is
/// one, else the clip in the library.
pub fn media_source(core: &Core, clip_id: i64, rel: &str) -> PathBuf {
    let fixed = repaired_path(core, clip_id);
    if fixed.is_file() {
        fixed
    } else {
        core.library.resolve(rel)
    }
}

/// Only AV1 in MP4 is known to need this.
pub fn may_help(info: &ProbeInfo) -> bool {
    info.video_codec == "av1"
        && info
            .container
            .as_deref()
            .is_some_and(|c| c.split(',').any(|f| f == "mp4" || f == "mov"))
}

/// A stretch of video samples stored back to back in the file, and the time
/// span the index gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub pos: u64,
    pub len: u64,
    pub start: f64,
    pub end: f64,
    /// The index's samples in this run: offset in the run, size, time.
    pub samples: Vec<(u64, u64, f64)>,
}

/// Group the video packets (`pts_time,size,pos` lines from ffprobe) into
/// runs of adjacent bytes. A run ends where the next one starts in time.
pub fn runs_from_packets(csv: &str) -> Vec<Run> {
    let mut pk: Vec<(f64, u64, u64)> = csv
        .lines()
        .filter_map(|l| {
            let mut f = l.trim().split(',');
            let t = f.next()?.parse().ok()?;
            let size = f.next()?.parse().ok()?;
            let pos = f.next()?.parse().ok()?;
            Some((t, size, pos))
        })
        .collect();
    pk.sort_by_key(|p| p.2);
    let mut runs: Vec<(Run, usize)> = Vec::new();
    for (t, size, pos) in pk {
        match runs.last_mut() {
            Some((r, n)) if r.pos + r.len == pos => {
                r.samples.push((r.len, size, t));
                r.len += size;
                r.start = r.start.min(t);
                r.end = r.end.max(t);
                *n += 1;
            }
            _ => runs.push((
                Run {
                    pos,
                    len: size,
                    start: t,
                    end: t,
                    samples: vec![(0, size, t)],
                },
                1,
            )),
        }
    }
    // `end` holds the last sample time; stretch it to where the next run
    // starts, or by one sample for the last run.
    let starts: Vec<f64> = runs.iter().map(|(r, _)| r.start).collect();
    for (r, count) in runs.iter_mut() {
        let next = starts
            .iter()
            .copied()
            .filter(|&s| s > r.start)
            .fold(f64::MAX, f64::min);
        let step = if *count > 1 {
            (r.end - r.start) / (*count - 1) as f64
        } else {
            1.0 / 30.0
        };
        r.end = if next < f64::MAX && next > r.end {
            next
        } else {
            r.end + step
        };
    }
    runs.into_iter().map(|(r, _)| r).collect()
}

/// One temporal unit (one shown frame) in the video bytes laid end to end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Unit {
    pub start: u64,
    pub end: u64,
    pub key: bool,
}

/// Reads OBUs from video bytes fed in pieces and collects temporal units.
/// Bytes that are not a valid OBU are skipped up to the next temporal
/// delimiter.
#[derive(Default)]
pub struct Splitter {
    buf: Vec<u8>,
    base: u64,
    pub units: Vec<Unit>,
    current: Option<Unit>,
}

fn leb128(b: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for (i, &byte) in b.iter().take(8).enumerate() {
        v |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

impl Splitter {
    pub fn feed(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
        let mut i = 0usize;
        loop {
            let rest = &self.buf[i..];
            if rest.len() < 2 {
                break;
            }
            let h = rest[0];
            let kind = (h >> 3) & 0x0f;
            let ext = usize::from((h >> 2) & 1);
            let has_size = (h >> 1) & 1 == 1;
            let valid = h & 0x80 == 0 && has_size && h & 1 == 0 && matches!(kind, 1..=8 | 15);
            if !valid {
                // Skip to the next temporal delimiter (0x12 0x00).
                match rest[1..].windows(2).position(|w| w == [0x12, 0x00]) {
                    Some(p) => {
                        self.current = None;
                        i += 1 + p;
                        continue;
                    }
                    None => {
                        i = self.buf.len() - 1;
                        break;
                    }
                }
            }
            let Some((size, n)) = rest.get(1 + ext..).and_then(leb128) else {
                if rest.len() > 10 {
                    i += 1;
                    continue;
                }
                break;
            };
            let total = 1 + ext + n + size as usize;
            if rest.len() < total {
                if size > 64 << 20 {
                    // No frame is this big: a bad header, not a short read.
                    i += 1;
                    continue;
                }
                break;
            }
            let at = self.base + i as u64;
            let end = at + total as u64;
            if kind == OBU_TEMPORAL_DELIMITER {
                if let Some(u) = self.current.take() {
                    self.units.push(u);
                }
                self.current = Some(Unit {
                    start: at,
                    end,
                    key: false,
                });
            } else if let Some(u) = self.current.as_mut() {
                u.end = end;
                u.key |= kind == OBU_SEQUENCE_HEADER;
            }
            i += total;
        }
        self.buf.drain(..i);
        self.base += i as u64;
    }

    pub fn finish(mut self) -> Vec<Unit> {
        if let Some(u) = self.current.take() {
            self.units.push(u);
        }
        self.units
    }
}

/// Times for each unit: units that start inside a run are spread evenly
/// over its time span. Units before the first key frame are dropped, since
/// nothing can decode them. Returns (unit, time in seconds).
pub fn place(units: &[Unit], runs: &[Run]) -> Vec<(Unit, f64)> {
    // Offset of each run in the bytes laid end to end.
    let mut offsets = Vec::with_capacity(runs.len());
    let mut o = 0u64;
    for r in runs {
        offsets.push(o);
        o += r.len;
    }
    let run_of = |at: u64| offsets.partition_point(|&s| s <= at).saturating_sub(1);
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let k = run_of(units[i].start);
        let mut j = i;
        while j < units.len() && run_of(units[j].start) == k {
            j += 1;
        }
        let r = &runs[k];
        let count = (j - i) as f64;
        for (n, u) in units[i..j].iter().enumerate() {
            // Where the index got this frame right, use its exact time.
            let inside = u.start - offsets[k];
            let exact = r
                .samples
                .binary_search_by_key(&inside, |s| s.0)
                .ok()
                .map(|x| r.samples[x])
                .filter(|s| s.1 == u.end - u.start)
                .map(|s| s.2);
            let spread = r.start + (r.end - r.start) * n as f64 / count;
            out.push((*u, exact.unwrap_or(spread)));
        }
        i = j;
    }
    match out.iter().position(|(u, _)| u.key) {
        Some(first) => out.split_off(first),
        None => Vec::new(),
    }
}

/// Copy `len` bytes at `at` in the runs laid end to end.
fn read_span(
    file: &mut std::fs::File,
    runs: &[Run],
    offsets: &[u64],
    at: u64,
    len: u64,
) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(len as usize);
    let mut k = offsets.partition_point(|&s| s <= at).saturating_sub(1);
    let mut at = at;
    while (out.len() as u64) < len {
        let r = runs
            .get(k)
            .ok_or_else(|| std::io::Error::other("frame runs past the end"))?;
        let inside = at - offsets[k];
        let take = (r.len - inside).min(len - out.len() as u64);
        file.seek(SeekFrom::Start(r.pos + inside))?;
        let start = out.len();
        out.resize(start + take as usize, 0);
        file.read_exact(&mut out[start..])?;
        at += take;
        k += 1;
    }
    Ok(out)
}

/// Write the units as an IVF file, which carries a time for every frame.
pub fn write_ivf(
    src: &Path,
    runs: &[Run],
    placed: &[(Unit, f64)],
    size: (u16, u16),
    out: &Path,
) -> std::io::Result<()> {
    let mut offsets = Vec::with_capacity(runs.len());
    let mut o = 0u64;
    for r in runs {
        offsets.push(o);
        o += r.len;
    }
    let mut file = std::fs::File::open(src)?;
    let mut w = std::io::BufWriter::new(std::fs::File::create(out)?);
    w.write_all(b"DKIF")?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&32u16.to_le_bytes())?;
    w.write_all(b"AV01")?;
    w.write_all(&size.0.to_le_bytes())?;
    w.write_all(&size.1.to_le_bytes())?;
    w.write_all(&TIMEBASE.to_le_bytes())?;
    w.write_all(&1u32.to_le_bytes())?;
    w.write_all(&(placed.len() as u32).to_le_bytes())?;
    w.write_all(&0u32.to_le_bytes())?;
    let mut last: Option<u64> = None;
    for (u, t) in placed {
        let mut pts = (t.max(0.0) * f64::from(TIMEBASE)).round() as u64;
        if let Some(l) = last {
            pts = pts.max(l + 1);
        }
        last = Some(pts);
        let data = read_span(&mut file, runs, &offsets, u.start, u.end - u.start)?;
        w.write_all(&(data.len() as u32).to_le_bytes())?;
        w.write_all(&pts.to_le_bytes())?;
        w.write_all(&data)?;
    }
    w.flush()
}

/// Build the repaired copy of `src` at `out`. Slow for long clips: it reads
/// the whole video twice and writes it once more.
pub async fn rebuild(
    tools: &Tools,
    src: &Path,
    info: &ProbeInfo,
    out: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<(), String> {
    let packets = media::command(&tools.ffprobe)
        .args([
            "-v",
            "quiet",
            "-select_streams",
            "v:0",
            "-show_entries",
            "packet=pts_time,size,pos",
            "-of",
            "csv=p=0",
        ])
        .arg(src)
        .output()
        .await
        .map_err(|e| format!("cannot run ffprobe: {e}"))?;
    let runs = runs_from_packets(&String::from_utf8_lossy(&packets.stdout));
    if runs.is_empty() {
        return Err("the video has no frames listed".into());
    }
    if cancelled() {
        return Err("cancelled".into());
    }

    let src_owned = src.to_path_buf();
    let runs_for_scan = runs.clone();
    let units = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<Unit>> {
        let mut file = std::fs::File::open(&src_owned)?;
        let mut s = Splitter::default();
        let mut chunk = vec![0u8; 1 << 20];
        for r in &runs_for_scan {
            file.seek(SeekFrom::Start(r.pos))?;
            let mut left = r.len;
            while left > 0 {
                let n = (left as usize).min(chunk.len());
                file.read_exact(&mut chunk[..n])?;
                s.feed(&chunk[..n]);
                left -= n as u64;
            }
        }
        Ok(s.finish())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let placed = place(&units, &runs);
    if placed.is_empty() {
        return Err("no whole frames found in the video".into());
    }
    if cancelled() {
        return Err("cancelled".into());
    }

    let dir = out.parent().unwrap_or(Path::new("."));
    let ivf = dir.join("video.part.ivf");
    let size = (
        info.width.unwrap_or(1920).clamp(1, 65535) as u16,
        info.height.unwrap_or(1080).clamp(1, 65535) as u16,
    );
    {
        let (src, ivf, runs) = (src.to_path_buf(), ivf.clone(), runs.clone());
        tokio::task::spawn_blocking(move || write_ivf(&src, &runs, &placed, size, &ivf))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
    }

    let part = dir.join("source.part.mp4");
    let mut args: Vec<std::ffi::OsString> = ["-hide_banner", "-y", "-copyts", "-i"]
        .map(Into::into)
        .to_vec();
    args.push(ivf.clone().into());
    args.push("-i".into());
    args.push(src.into());
    args.extend(
        [
            "-map",
            "0:v:0",
            "-map",
            "1:a?",
            "-c",
            "copy",
            "-movflags",
            "+faststart",
            "-progress",
            "pipe:1",
            "-nostats",
        ]
        .map(Into::into),
    );
    args.push(part.clone().into());
    let r = media::run_ffmpeg(tools, args, &part, None, |_| {}, &cancelled).await;
    let _ = std::fs::remove_file(&ivf);
    r.map_err(|e| e.to_string())?;
    std::fs::rename(&part, out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obu(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![(kind << 3) | 0b10, payload.len() as u8];
        v.extend_from_slice(payload);
        v
    }

    fn unit(key: bool, frame: usize) -> Vec<u8> {
        let mut v = obu(OBU_TEMPORAL_DELIMITER, &[]);
        if key {
            v.extend(obu(OBU_SEQUENCE_HEADER, &[1, 2, 3]));
        }
        v.extend(obu(6, &vec![0x55; frame]));
        v
    }

    #[test]
    fn splits_frames_fed_in_odd_pieces() {
        let mut bytes = vec![0xff, 0x80, 0x01]; // junk before the first unit
        let first = bytes.len() as u64;
        bytes.extend(unit(true, 40));
        bytes.extend(unit(false, 90));
        bytes.extend(unit(false, 7));
        let mut s = Splitter::default();
        for piece in bytes.chunks(5) {
            s.feed(piece);
        }
        let units = s.finish();
        assert_eq!(units.len(), 3, "{units:?}");
        assert_eq!(units[0].start, first);
        assert!(units[0].key && !units[1].key);
        assert_eq!(units[2].end, bytes.len() as u64);
    }

    #[test]
    fn runs_take_their_time_from_the_index() {
        // Two video runs with an audio chunk between them (pos gap).
        let csv = "0.0,10,100\n0.5,10,110\n1.0,10,500\n1.5,10,510\n";
        let runs = runs_from_packets(csv);
        assert_eq!(runs.len(), 2);
        assert_eq!((runs[0].pos, runs[0].len), (100, 20));
        assert_eq!((runs[0].start, runs[0].end), (0.0, 1.0));
        assert_eq!((runs[1].start, runs[1].end), (1.0, 2.0));
        assert_eq!(runs[1].samples, vec![(0, 10, 1.0), (10, 10, 1.5)]);
    }

    #[test]
    fn spreads_units_over_their_run_and_drops_ones_before_a_key_frame() {
        let runs = vec![
            Run {
                pos: 0,
                len: 100,
                start: 0.0,
                end: 1.0,
                samples: vec![],
            },
            Run {
                pos: 500,
                len: 100,
                start: 1.0,
                end: 2.0,
                samples: vec![(50, 10, 1.6), (60, 5, 1.8)],
            },
        ];
        let u = |start, key| Unit {
            start,
            end: start + 10,
            key,
        };
        let units = [
            u(0, false),
            u(20, true),
            u(40, false),
            u(60, false),
            u(120, false),
            u(150, false),
        ];
        let placed = place(&units, &runs);
        let times: Vec<f64> = placed.iter().map(|p| p.1).collect();
        assert_eq!(times, vec![0.25, 0.5, 0.75, 1.0, 1.6]);
        assert!(placed[0].0.key);
    }
}
