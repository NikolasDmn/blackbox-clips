//! Export: turn a clip's saved segments and mix into ffmpeg arguments.
//!
//! Every command is built from the typed [`ExportPlan`], never from a shell
//! string, so names and paths with quotes or spaces are just arguments.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::edit::Segment;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    /// One file per segment.
    #[default]
    Separate,
    /// All segments back to back in one file.
    Joined,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CutMode {
    /// Copy the video where possible. Starts snap to a keyframe.
    #[default]
    Fast,
    /// Re-encode so cuts land on the exact frame.
    Accurate,
}

fn default_audio_kbps() -> u32 {
    160
}

/// What the user picked in the Export dialog.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub output: Output,
    #[serde(default)]
    pub mode: CutMode,
    /// Mix every kept track into one.
    #[serde(default)]
    pub mixdown: bool,
    /// Keep muted tracks as silent tracks instead of dropping them.
    #[serde(default)]
    pub keep_muted: bool,
    /// Output height; the width follows. Never scales up.
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub size_limit_mb: Option<f64>,
    /// Fixed video bitrate. Ignored when a size limit is set.
    pub video_kbps: Option<u32>,
    #[serde(default = "default_audio_kbps")]
    pub audio_kbps: u32,
    /// The player's mix as it is now (volume, mute, solo applied), used
    /// instead of the saved mix. Tracks not listed keep their saved values.
    #[serde(default)]
    pub mix: Option<Vec<crate::edit::TrackMix>>,
    /// File name for the export, without extension. Empty uses the clip name.
    #[serde(default)]
    pub name: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            output: Output::default(),
            mode: CutMode::default(),
            mixdown: false,
            keep_muted: false,
            height: None,
            fps: None,
            size_limit_mb: None,
            video_kbps: None,
            audio_kbps: default_audio_kbps(),
            mix: None,
            name: None,
        }
    }
}

/// One audio track as it goes into the output.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackOut {
    /// Index among the source's audio streams (`0:a:<idx>`).
    pub idx: i64,
    pub gain: f64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Video {
    Copy,
    X264 {
        /// Constant quality when no bitrate is set.
        crf: u8,
        kbps: Option<u32>,
        height: Option<u32>,
        fps: Option<f64>,
        two_pass: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pass {
    Only,
    /// First of two passes: video only, written to the null device.
    First(PathBuf),
    Second(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportPlan {
    pub src: PathBuf,
    pub out: PathBuf,
    /// At least one. More than one is a joined export.
    pub segments: Vec<Segment>,
    pub tracks: Vec<TrackOut>,
    pub mixdown: bool,
    pub video: Video,
    pub audio_kbps: u32,
    /// For a joined stream copy: the concat list the caller writes with
    /// [`ExportPlan::concat_list`].
    pub concat_list: Option<PathBuf>,
}

fn secs(ms: i64) -> String {
    format!("{:.3}", ms as f64 / 1000.0)
}

fn gain(g: f64) -> String {
    format!("{:.3}", g.clamp(0.0, 2.0))
}

/// Length of each audio fade at a join, so cuts do not click.
const FADE_S: f64 = 0.01;

impl ExportPlan {
    pub fn kept_ms(&self) -> i64 {
        self.segments.iter().map(|s| s.end_ms - s.start_ms).sum()
    }

    fn joined(&self) -> bool {
        self.segments.len() > 1
    }

    /// Lines for ffmpeg's concat demuxer, one entry per segment.
    pub fn concat_list(&self) -> String {
        let path = self.src.to_string_lossy().replace('\'', "'\\''");
        self.segments
            .iter()
            .map(|s| {
                format!(
                    "file '{path}'\ninpoint {}\noutpoint {}\n",
                    secs(s.start_ms),
                    secs(s.end_ms)
                )
            })
            .collect()
    }

    /// Number of audio streams in the output.
    pub fn audio_streams(&self) -> usize {
        match (self.tracks.len(), self.mixdown) {
            (0, _) => 0,
            (_, true) => 1,
            (n, false) => n,
        }
    }

    pub fn args(&self, pass: &Pass) -> Vec<OsString> {
        let with_audio = !matches!(pass, Pass::First(_));
        let mut a: Vec<OsString> = vec!["-hide_banner".into(), "-y".into()];
        let mut graph: Vec<String> = Vec::new();
        let mut maps: Vec<String> = Vec::new();

        // Inputs.
        let accurate_join = self.joined() && self.video != Video::Copy;
        if self.joined() && !accurate_join {
            let list = self
                .concat_list
                .as_ref()
                .expect("a joined stream copy needs a concat list");
            a.extend(["-f", "concat", "-safe", "0", "-i"].map(OsString::from));
            a.push(list.into());
        } else if !self.joined() {
            let s = self.segments[0];
            a.extend(["-ss".into(), secs(s.start_ms).into()]);
            a.extend(["-t".into(), secs(s.end_ms - s.start_ms).into()]);
            a.push("-i".into());
            a.push(self.src.clone().into());
        } else {
            a.push("-i".into());
            a.push(self.src.clone().into());
        }

        let tracks: &[TrackOut] = if with_audio { &self.tracks } else { &[] };
        let mut video_label = "0:v:0".to_string();
        let mut audio_labels: Vec<String> = Vec::new();

        if accurate_join {
            let mut concat_in = String::new();
            for (k, s) in self.segments.iter().enumerate() {
                let (start, end) = (secs(s.start_ms), secs(s.end_ms));
                let len = (s.end_ms - s.start_ms) as f64 / 1000.0;
                graph.push(format!(
                    "[0:v:0]trim=start={start}:end={end},setpts=PTS-STARTPTS[v{k}]"
                ));
                concat_in.push_str(&format!("[v{k}]"));
                for (i, t) in tracks.iter().enumerate() {
                    graph.push(format!(
                        "[0:a:{}]atrim=start={start}:end={end},asetpts=PTS-STARTPTS,\
                         afade=t=in:d={FADE_S},afade=t=out:st={:.3}:d={FADE_S},volume={}[s{k}t{i}]",
                        t.idx,
                        (len - FADE_S).max(0.0),
                        gain(t.gain)
                    ));
                    concat_in.push_str(&format!("[s{k}t{i}]"));
                }
            }
            let outs: String = std::iter::once("[vj]".to_string())
                .chain((0..tracks.len()).map(|i| format!("[j{i}]")))
                .collect();
            graph.push(format!(
                "{concat_in}concat=n={}:v=1:a={}{outs}",
                self.segments.len(),
                tracks.len()
            ));
            video_label = "[vj]".into();
            audio_labels = (0..tracks.len()).map(|i| format!("[j{i}]")).collect();
        } else {
            for (i, t) in tracks.iter().enumerate() {
                graph.push(format!("[0:a:{}]volume={}[a{i}]", t.idx, gain(t.gain)));
                audio_labels.push(format!("[a{i}]"));
            }
        }

        // Scale and frame rate.
        if let Video::X264 { height, fps, .. } = &self.video {
            let mut f: Vec<String> = Vec::new();
            if let Some(h) = height {
                f.push(format!("scale=-2:{h}"));
            }
            if let Some(r) = fps {
                f.push(format!("fps={r}"));
            }
            if !f.is_empty() {
                let input = if video_label.starts_with('[') {
                    video_label.clone()
                } else {
                    format!("[{video_label}]")
                };
                graph.push(format!("{input}{}[vo]", f.join(",")));
                video_label = "[vo]".into();
            }
        }

        if self.mixdown && audio_labels.len() > 1 {
            graph.push(format!(
                "{}amix=inputs={}:normalize=0[mix]",
                audio_labels.concat(),
                audio_labels.len()
            ));
            audio_labels = vec!["[mix]".into()];
        }

        if !graph.is_empty() {
            a.push("-filter_complex".into());
            a.push(graph.join(";").into());
        }
        maps.push(video_label);
        maps.extend(audio_labels.iter().cloned());
        for m in &maps {
            a.push("-map".into());
            a.push(m.into());
        }

        match &self.video {
            Video::Copy => a.extend(["-c:v", "copy"].map(OsString::from)),
            Video::X264 {
                crf,
                kbps,
                two_pass,
                ..
            } => {
                a.extend(
                    [
                        "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p",
                    ]
                    .map(OsString::from),
                );
                match kbps {
                    Some(k) => {
                        a.extend(["-b:v".into(), format!("{k}k").into()]);
                        if !two_pass {
                            a.extend(["-maxrate".into(), format!("{}k", k * 3 / 2).into()]);
                            a.extend(["-bufsize".into(), format!("{}k", k * 2).into()]);
                        }
                    }
                    None => a.extend(["-crf".into(), crf.to_string().into()]),
                }
                match pass {
                    Pass::Only => {}
                    Pass::First(log) | Pass::Second(log) => {
                        // Both passes must see the same frames. The null and
                        // MP4 muxers differ in frame timing by default, which
                        // breaks the second pass ("Incomplete MB-tree stats").
                        a.extend(["-fps_mode", "passthrough"].map(OsString::from));
                        let n = if matches!(pass, Pass::First(_)) {
                            "1"
                        } else {
                            "2"
                        };
                        a.extend(["-pass".into(), n.into(), "-passlogfile".into()]);
                        a.push(log.into());
                    }
                }
            }
        }

        if with_audio && !audio_labels.is_empty() {
            a.extend(["-c:a".into(), "aac".into()]);
            a.extend(["-b:a".into(), format!("{}k", self.audio_kbps).into()]);
            // MP4 keeps a track's name as its handler name; set the title too
            // for players that read that.
            let names: Vec<&str> = if self.mixdown && self.tracks.len() > 1 {
                vec!["Mix"]
            } else {
                self.tracks.iter().map(|t| t.label.as_str()).collect()
            };
            for (j, name) in names.iter().enumerate() {
                for key in ["title", "handler_name"] {
                    a.push(format!("-metadata:s:a:{j}").into());
                    a.push(format!("{key}={name}").into());
                }
            }
        }

        a.extend(["-progress", "pipe:1", "-nostats"].map(OsString::from));
        if let Pass::First(_) = pass {
            a.extend(["-an", "-f", "null"].map(OsString::from));
            a.push(null_device().into());
        } else {
            a.extend(["-movflags", "+faststart"].map(OsString::from));
            a.push(self.out.clone().into());
        }
        a
    }
}

pub fn null_device() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

// ------------------------------------------------------------ size targets

/// Share of a size limit left for the media after container overhead.
const MARGIN: f64 = 0.97;

/// Video bitrate that fits `limit_mb` over `duration_s`, given the total
/// audio bitrate. Can be negative when audio alone does not fit.
pub fn target_video_kbps(limit_mb: f64, duration_s: f64, audio_kbps: f64) -> f64 {
    if duration_s <= 0.0 {
        return 0.0;
    }
    limit_mb * 8000.0 * MARGIN / duration_s - audio_kbps
}

/// Lowest H.264 video bitrate that still looks acceptable, from the design
/// doc's rough defaults: 6.0 Mbps at 1080p60, 4.0 at 1080p30, 2.5 at 720p30,
/// 1.0 at 480p30.
pub fn floor_kbps(height: u32, fps: f64) -> f64 {
    let base = match height {
        h if h >= 1080 => 4000.0,
        h if h >= 720 => 2500.0,
        h if h >= 480 => 1000.0,
        _ => 600.0,
    };
    if fps > 40.0 {
        base * 1.5
    } else {
        base
    }
}

/// Resolutions offered when stepping down.
pub const HEIGHTS: [u32; 4] = [1080, 720, 480, 360];

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QualityWarning {
    pub floor_kbps: f64,
    /// Longest kept length that meets the floor at this limit.
    pub max_duration_s: f64,
    /// Largest resolution whose floor fits, if any.
    pub step_down_height: Option<u32>,
    /// Limit the clip needs to meet the floor at this length.
    pub needed_mb: f64,
}

pub fn quality_warning(
    limit_mb: f64,
    duration_s: f64,
    height: u32,
    fps: f64,
    audio_kbps: f64,
) -> Option<QualityWarning> {
    let video = target_video_kbps(limit_mb, duration_s, audio_kbps);
    let floor = floor_kbps(height, fps);
    if video >= floor {
        return None;
    }
    Some(QualityWarning {
        floor_kbps: floor,
        max_duration_s: limit_mb * 8000.0 * MARGIN / (floor + audio_kbps),
        step_down_height: HEIGHTS
            .into_iter()
            .find(|&h| h < height && floor_kbps(h, fps) <= video),
        needed_mb: (floor + audio_kbps) * duration_s / (8000.0 * MARGIN),
    })
}

/// Safe name for an export: the clip name, plus "(n)" for one of several
/// separate files.
pub fn output_stem(clip_name: &str, part: Option<usize>) -> String {
    match part {
        Some(n) => format!("{clip_name} ({n})"),
        None => clip_name.to_string(),
    }
}

/// Where the two-pass log goes for a job.
pub fn passlog(tmp: &Path, job: i64) -> PathBuf {
    tmp.join(format!("pass-{job}"))
}

// ------------------------------------------------------------ planning

/// What the planner needs to know about a clip.
#[derive(Debug, Clone)]
pub struct ClipInfo {
    pub name: String,
    pub game: String,
    pub src: PathBuf,
    pub duration_ms: i64,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub size_bytes: Option<i64>,
    /// Kept segments in play order; never empty.
    pub segments: Vec<Segment>,
    /// (index, label, gain, muted) from the saved mix.
    pub tracks: Vec<(i64, String, f64, bool)>,
}

/// One output file: its segments and its "(n)" number among separate files.
pub fn outputs(segments: &[Segment], output: Output) -> Vec<(Vec<Segment>, Option<usize>)> {
    if output == Output::Separate && segments.len() > 1 {
        segments
            .iter()
            .enumerate()
            .map(|(i, s)| (vec![*s], Some(i + 1)))
            .collect()
    } else {
        vec![(segments.to_vec(), None)]
    }
}

/// Tracks for the output. Muted ones are dropped unless kept as silent.
pub fn tracks_out(info: &ClipInfo, settings: &Settings) -> Vec<TrackOut> {
    info.tracks
        .iter()
        .map(|(idx, label, gain, muted)| {
            let live = settings
                .mix
                .as_ref()
                .and_then(|m| m.iter().find(|t| t.idx == *idx));
            match live {
                Some(t) => (*idx, label, t.gain, t.muted),
                None => (*idx, label, *gain, *muted),
            }
        })
        .filter(|t| !t.3 || settings.keep_muted)
        .map(|(idx, label, gain, muted)| TrackOut {
            idx,
            gain: if muted { 0.0 } else { gain },
            label: label.clone(),
        })
        .collect()
}

fn audio_streams(tracks: usize, mixdown: bool) -> usize {
    match (tracks, mixdown) {
        (0, _) => 0,
        (_, true) => 1,
        (n, false) => n,
    }
}

/// Lowest video bitrate a size target will ask for.
const MIN_VIDEO_KBPS: f64 = 100.0;

/// Pick copy or an H.264 encode for one output of `kept_ms`.
pub fn choose_video(info: &ClipInfo, settings: &Settings, kept_ms: i64) -> Video {
    let height = settings
        .height
        .filter(|h| info.height.is_none_or(|src| *h < src));
    let fps = settings
        .fps
        .filter(|f| info.fps.is_none_or(|src| *f < src - 0.5));
    let streams = audio_streams(tracks_out(info, settings).len(), settings.mixdown);
    let audio = (settings.audio_kbps as usize * streams) as f64;
    if let Some(limit) = settings.size_limit_mb {
        let kbps = target_video_kbps(limit, kept_ms as f64 / 1000.0, audio).max(MIN_VIDEO_KBPS);
        return Video::X264 {
            crf: 18,
            kbps: Some(kbps.floor() as u32),
            height,
            fps,
            two_pass: true,
        };
    }
    if let Some(k) = settings.video_kbps {
        return Video::X264 {
            crf: 18,
            kbps: Some(k),
            height,
            fps,
            two_pass: false,
        };
    }
    if settings.mode == CutMode::Fast && height.is_none() && fps.is_none() {
        return Video::Copy;
    }
    Video::X264 {
        crf: 18,
        kbps: None,
        height,
        fps,
        two_pass: false,
    }
}

/// Build the plan for one output file.
pub fn plan(
    info: &ClipInfo,
    settings: &Settings,
    segments: Vec<Segment>,
    out: PathBuf,
    concat_list: Option<PathBuf>,
) -> ExportPlan {
    let kept: i64 = segments.iter().map(|s| s.end_ms - s.start_ms).sum();
    ExportPlan {
        src: info.src.clone(),
        out,
        video: choose_video(info, settings, kept),
        segments,
        tracks: tracks_out(info, settings),
        mixdown: settings.mixdown,
        audio_kbps: settings.audio_kbps,
        concat_list,
    }
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub files: usize,
    /// Length of the longest output file.
    pub duration_ms: i64,
    /// "copy" or "h264".
    pub video: String,
    pub video_kbps: Option<f64>,
    pub audio_kbps: f64,
    pub audio_tracks: usize,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    /// Size of the largest output file, when it can be known up front.
    pub estimated_bytes: Option<f64>,
    /// Fast copy starts each part at the keyframe before it.
    pub snaps_to_keyframe: bool,
    pub warning: Option<QualityWarning>,
}

pub fn estimate(info: &ClipInfo, settings: &Settings) -> Estimate {
    let outs = outputs(&info.segments, settings.output);
    let longest = outs
        .iter()
        .map(|(segs, _)| segs.iter().map(|s| s.end_ms - s.start_ms).sum::<i64>())
        .max()
        .unwrap_or(0);
    let p = plan(info, settings, outs[0].0.clone(), PathBuf::new(), None);
    let video = choose_video(info, settings, longest);
    let streams = p.audio_streams();
    let audio = (settings.audio_kbps as usize * streams) as f64;
    let secs = longest as f64 / 1000.0;
    let (name, kbps, height, fps) = match &video {
        Video::Copy => ("copy", None, info.height, info.fps),
        Video::X264 {
            kbps, height, fps, ..
        } => (
            "h264",
            kbps.map(f64::from),
            height.or(info.height),
            fps.or(info.fps),
        ),
    };
    let estimated_bytes = match (&video, kbps) {
        (Video::Copy, _) => info
            .size_bytes
            .filter(|_| info.duration_ms > 0)
            .map(|b| b as f64 * longest as f64 / info.duration_ms as f64),
        (_, Some(k)) => Some((k + audio) * secs * 1000.0 / 8.0),
        _ => None,
    };
    let warning = settings.size_limit_mb.and_then(|limit| {
        quality_warning(
            limit,
            secs,
            height.unwrap_or(1080),
            fps.unwrap_or(30.0),
            audio,
        )
    });
    Estimate {
        files: outs.len(),
        duration_ms: longest,
        video: name.into(),
        video_kbps: kbps,
        audio_kbps: audio,
        audio_tracks: streams,
        height,
        fps,
        estimated_bytes,
        snaps_to_keyframe: video == Video::Copy,
        warning,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: i64, b: i64) -> Segment {
        Segment {
            start_ms: a,
            end_ms: b,
        }
    }

    fn tracks() -> Vec<TrackOut> {
        vec![
            TrackOut {
                idx: 0,
                gain: 1.0,
                label: "Game".into(),
            },
            TrackOut {
                idx: 2,
                gain: 0.4,
                label: "Mic 'n' friends".into(),
            },
        ]
    }

    fn plan(segments: Vec<Segment>, video: Video) -> ExportPlan {
        ExportPlan {
            src: "/lib/clips/Apex/my clip.mkv".into(),
            out: "/lib/exports/Apex/my clip.mp4".into(),
            segments,
            tracks: tracks(),
            mixdown: false,
            video,
            audio_kbps: 192,
            concat_list: None,
        }
    }

    fn strs(a: &[OsString]) -> Vec<String> {
        a.iter().map(|x| x.to_string_lossy().into_owned()).collect()
    }

    fn value(a: &[String], flag: &str) -> String {
        let i = a
            .iter()
            .position(|x| x == flag)
            .unwrap_or_else(|| panic!("no {flag}"));
        a[i + 1].clone()
    }

    fn x264() -> Video {
        Video::X264 {
            crf: 18,
            kbps: None,
            height: None,
            fps: None,
            two_pass: false,
        }
    }

    #[test]
    fn fast_cut_copies_video_and_keeps_tracks_separate() {
        let a = strs(&plan(vec![s(12000, 31500)], Video::Copy).args(&Pass::Only));
        assert_eq!(
            &a[2..8],
            [
                "-ss",
                "12.000",
                "-t",
                "19.500",
                "-i",
                "/lib/clips/Apex/my clip.mkv"
            ]
        );
        assert_eq!(
            value(&a, "-filter_complex"),
            "[0:a:0]volume=1.000[a0];[0:a:2]volume=0.400[a1]"
        );
        let maps: Vec<_> = a
            .windows(2)
            .filter(|w| w[0] == "-map")
            .map(|w| w[1].clone())
            .collect();
        assert_eq!(maps, ["0:v:0", "[a0]", "[a1]"]);
        assert_eq!(value(&a, "-c:v"), "copy");
        assert_eq!(value(&a, "-b:a"), "192k");
        assert_eq!(value(&a, "-metadata:s:a:1"), "title=Mic 'n' friends");
        assert_eq!(a.last().unwrap(), "/lib/exports/Apex/my clip.mp4");
    }

    #[test]
    fn accurate_cut_encodes_and_scales() {
        let mut p = plan(vec![s(0, 5000)], x264());
        if let Video::X264 { height, fps, .. } = &mut p.video {
            *height = Some(720);
            *fps = Some(30.0);
        }
        let a = strs(&p.args(&Pass::Only));
        assert_eq!(value(&a, "-c:v"), "libx264");
        assert_eq!(value(&a, "-crf"), "18");
        assert!(value(&a, "-filter_complex").ends_with(";[0:v:0]scale=-2:720,fps=30[vo]"));
        assert!(a.windows(2).any(|w| w[0] == "-map" && w[1] == "[vo]"));
    }

    #[test]
    fn mixdown_makes_one_track() {
        let mut p = plan(vec![s(0, 5000)], Video::Copy);
        p.mixdown = true;
        let a = strs(&p.args(&Pass::Only));
        assert!(value(&a, "-filter_complex").ends_with(";[a0][a1]amix=inputs=2:normalize=0[mix]"));
        let maps: Vec<_> = a
            .windows(2)
            .filter(|w| w[0] == "-map")
            .map(|w| w[1].clone())
            .collect();
        assert_eq!(maps, ["0:v:0", "[mix]"]);
        assert_eq!(value(&a, "-metadata:s:a:0"), "title=Mix");
        assert_eq!(p.audio_streams(), 1);
    }

    #[test]
    fn joined_accurate_uses_trim_and_concat_with_fades() {
        let a = strs(&plan(vec![s(490000, 570000), s(630000, 685000)], x264()).args(&Pass::Only));
        let g = value(&a, "-filter_complex");
        assert!(g.starts_with("[0:v:0]trim=start=490.000:end=570.000,setpts=PTS-STARTPTS[v0];"));
        assert!(g.contains(
            "[0:a:2]atrim=start=630.000:end=685.000,asetpts=PTS-STARTPTS,\
             afade=t=in:d=0.01,afade=t=out:st=54.990:d=0.01,volume=0.400[s1t1]"
        ));
        assert!(g.ends_with("[v0][s0t0][s0t1][v1][s1t0][s1t1]concat=n=2:v=1:a=2[vj][j0][j1]"));
        assert_eq!(a[2..4], ["-i", "/lib/clips/Apex/my clip.mkv"]);
        assert!(!a.contains(&"-ss".to_string()));
    }

    #[test]
    fn joined_copy_reads_a_concat_list() {
        let mut p = plan(vec![s(1000, 2000), s(5000, 6500)], Video::Copy);
        p.src = "/it's/a.mkv".into();
        p.concat_list = Some("/lib/tmp/list.txt".into());
        let a = strs(&p.args(&Pass::Only));
        assert_eq!(
            &a[2..9],
            [
                "-f",
                "concat",
                "-safe",
                "0",
                "-i",
                "/lib/tmp/list.txt",
                "-filter_complex"
            ]
        );
        assert_eq!(
            p.concat_list(),
            "file '/it'\\''s/a.mkv'\ninpoint 1.000\noutpoint 2.000\n\
             file '/it'\\''s/a.mkv'\ninpoint 5.000\noutpoint 6.500\n"
        );
    }

    #[test]
    fn two_pass_first_pass_has_no_audio() {
        let mut p = plan(vec![s(0, 60000)], x264());
        if let Video::X264 { kbps, two_pass, .. } = &mut p.video {
            *kbps = Some(1200);
            *two_pass = true;
        }
        let a = strs(&p.args(&Pass::First("/tmp/pass-7".into())));
        assert!(!a.contains(&"-filter_complex".to_string()));
        assert_eq!(value(&a, "-pass"), "1");
        assert_eq!(value(&a, "-fps_mode"), "passthrough");
        assert_eq!(value(&a, "-b:v"), "1200k");
        assert!(!a.contains(&"-maxrate".to_string()));
        assert!(!a.contains(&"-c:a".to_string()));
        assert_eq!(a[a.len() - 4..], ["-an", "-f", "null", null_device()]);
        let b = strs(&p.args(&Pass::Second("/tmp/pass-7".into())));
        assert_eq!(value(&b, "-pass"), "2");
        assert_eq!(value(&b, "-passlogfile"), "/tmp/pass-7");
        assert_eq!(value(&b, "-c:a"), "aac");
    }

    #[test]
    fn single_pass_bitrate_caps_the_rate() {
        let mut p = plan(vec![s(0, 1000)], x264());
        if let Video::X264 { kbps, .. } = &mut p.video {
            *kbps = Some(12000);
        }
        let a = strs(&p.args(&Pass::Only));
        assert_eq!(value(&a, "-maxrate"), "18000k");
        assert_eq!(value(&a, "-bufsize"), "24000k");
    }

    #[test]
    fn no_audio_tracks_means_no_filter() {
        let mut p = plan(vec![s(0, 1000)], Video::Copy);
        p.tracks.clear();
        let a = strs(&p.args(&Pass::Only));
        assert!(!a.contains(&"-filter_complex".to_string()));
        assert!(!a.contains(&"-c:a".to_string()));
        assert_eq!(p.audio_streams(), 0);
    }

    #[test]
    fn size_targets_match_the_design_doc() {
        // 20 MB over 60 s with 96 kbps audio.
        let v = target_video_kbps(20.0, 60.0, 96.0);
        assert!((v - 2490.67).abs() < 0.01, "{v}");
        assert_eq!(floor_kbps(1080, 60.0), 6000.0);
        assert_eq!(floor_kbps(1080, 30.0), 4000.0);
        assert_eq!(floor_kbps(720, 30.0), 2500.0);
        assert_eq!(floor_kbps(480, 30.0), 1000.0);
    }

    #[test]
    fn quality_warning_offers_three_fixes() {
        // A 20 MB limit at 720p30: about 59 s fits (design doc example).
        assert!(quality_warning(20.0, 55.0, 720, 30.0, 96.0).is_none());
        let w = quality_warning(20.0, 120.0, 720, 30.0, 96.0).unwrap();
        assert_eq!(w.floor_kbps, 2500.0);
        assert!(
            (w.max_duration_s - 59.78).abs() < 0.01,
            "{}",
            w.max_duration_s
        );
        assert_eq!(w.step_down_height, Some(480));
        assert!((w.needed_mb - 40.14).abs() < 0.01, "{}", w.needed_mb);
        // Nothing fits at all.
        let w = quality_warning(1.0, 600.0, 1080, 60.0, 96.0).unwrap();
        assert_eq!(w.step_down_height, None);
    }

    fn info() -> ClipInfo {
        ClipInfo {
            name: "Ace".into(),
            game: "Apex".into(),
            src: "/lib/a.mkv".into(),
            duration_ms: 120_000,
            height: Some(1080),
            fps: Some(60.0),
            size_bytes: Some(120_000_000),
            segments: vec![s(0, 30_000), s(60_000, 120_000)],
            tracks: vec![
                (0, "Game".into(), 1.0, false),
                (1, "Mic".into(), 0.5, true),
                (2, "Discord".into(), 1.2, false),
            ],
        }
    }

    #[test]
    fn separate_outputs_are_numbered_and_joined_is_one() {
        let segs = info().segments;
        let sep = outputs(&segs, Output::Separate);
        assert_eq!(sep.len(), 2);
        assert_eq!(sep[1], (vec![s(60_000, 120_000)], Some(2)));
        assert_eq!(outputs(&segs, Output::Joined), vec![(segs.clone(), None)]);
        assert_eq!(
            outputs(&segs[..1], Output::Separate),
            vec![(segs[..1].to_vec(), None)]
        );
    }

    #[test]
    fn the_live_mix_overrides_the_saved_one() {
        let i = info();
        let live = |idx, gain, muted| crate::edit::TrackMix { idx, gain, muted };
        // Unmute track 1 at 150 percent, solo-style mute track 2, leave 0.
        let s = Settings {
            mix: Some(vec![live(1, 1.5, false), live(2, 1.0, true)]),
            ..Default::default()
        };
        let t = tracks_out(&i, &s);
        assert_eq!(
            t.iter().map(|t| (t.idx, t.gain)).collect::<Vec<_>>(),
            [(0, 1.0), (1, 1.5)]
        );
    }

    #[test]
    fn muted_tracks_are_dropped_unless_kept_silent() {
        let i = info();
        let t = tracks_out(&i, &Settings::default());
        assert_eq!(t.iter().map(|t| t.idx).collect::<Vec<_>>(), [0, 2]);
        let t = tracks_out(
            &i,
            &Settings {
                keep_muted: true,
                ..Default::default()
            },
        );
        assert_eq!(t[1].gain, 0.0);
        assert_eq!(t.len(), 3);
    }

    #[test]
    fn video_is_copied_only_when_nothing_needs_an_encode() {
        let i = info();
        assert_eq!(choose_video(&i, &Settings::default(), 30_000), Video::Copy);
        // Asking for the source size or more is not a change.
        let same = Settings {
            height: Some(1080),
            fps: Some(60.0),
            ..Default::default()
        };
        assert_eq!(choose_video(&i, &same, 30_000), Video::Copy);
        let small = Settings {
            height: Some(720),
            ..Default::default()
        };
        assert!(matches!(
            choose_video(&i, &small, 30_000),
            Video::X264 {
                height: Some(720),
                kbps: None,
                ..
            }
        ));
        let acc = Settings {
            mode: CutMode::Accurate,
            ..Default::default()
        };
        assert!(matches!(
            choose_video(&i, &acc, 30_000),
            Video::X264 {
                crf: 18,
                kbps: None,
                ..
            }
        ));
    }

    #[test]
    fn a_size_limit_becomes_a_two_pass_bitrate() {
        let i = info();
        let d = Settings {
            height: Some(720),
            fps: Some(30.0),
            size_limit_mb: Some(20.0),
            audio_kbps: 128,
            ..Default::default()
        };
        // Two audio tracks at 128k over 30 s.
        match choose_video(&i, &d, 30_000) {
            Video::X264 {
                kbps: Some(k),
                two_pass: true,
                height: Some(720),
                fps: Some(30.0),
                ..
            } => {
                assert_eq!(k, (20.0 * 8000.0 * 0.97 / 30.0 - 256.0f64).floor() as u32)
            }
            v => panic!("{v:?}"),
        }
    }

    #[test]
    fn estimate_reports_size_and_warns() {
        let i = info();
        let e = estimate(&i, &Settings::default());
        assert_eq!(
            (e.files, e.duration_ms, e.video.as_str()),
            (2, 60_000, "copy")
        );
        assert_eq!(e.estimated_bytes, Some(60_000_000.0));
        assert!(e.snaps_to_keyframe);
        assert!(e.warning.is_none());

        let d = Settings {
            output: Output::Joined,
            height: Some(720),
            fps: Some(30.0),
            size_limit_mb: Some(20.0),
            audio_kbps: 128,
            mixdown: true,
            ..Default::default()
        };
        let e = estimate(&i, &d);
        assert_eq!((e.files, e.duration_ms, e.audio_tracks), (1, 90_000, 1));
        let w = e.warning.expect("90 s at 720p30 does not fit 20 MB");
        assert_eq!(w.step_down_height, Some(480));
        assert!(e.estimated_bytes.unwrap() <= 20.0 * 1_000_000.0);
    }
}
