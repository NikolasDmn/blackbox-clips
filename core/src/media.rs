//! ffprobe and ffmpeg as child processes. Every command is an argument list
//! built from typed values; nothing goes through a shell.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

#[derive(Clone, Debug)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl Tools {
    /// Bundled sidecars next to the executable if present, else from PATH.
    pub fn locate() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf));
        let find = |name: &str| {
            let file = if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_string()
            };
            exe_dir
                .as_ref()
                .map(|d| d.join(&file))
                .filter(|p| p.is_file())
                .unwrap_or_else(|| PathBuf::from(file))
        };
        Self {
            ffmpeg: find("ffmpeg"),
            ffprobe: find("ffprobe"),
        }
    }
}

pub(crate) fn command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    {
        // No console window flashing up for every ffmpeg run.
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// On Windows a hard exit of the app does not drop running futures, so
/// `kill_on_drop` never fires. Each ffmpeg goes into a job object that the
/// system closes when the app's process ends, which ends ffmpeg with it.
/// Only ffmpeg goes in: windows the app opens, such as Explorer, must stay.
#[cfg(windows)]
mod windows_job {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    struct Job(HANDLE);
    // The handle is only passed to thread-safe Win32 calls.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    fn job() -> Option<&'static Job> {
        static JOB: OnceLock<Option<Job>> = OnceLock::new();
        JOB.get_or_init(|| unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            (ok != 0).then_some(Job(h))
        })
        .as_ref()
    }

    pub fn adopt(child: &tokio::process::Child) {
        if let (Some(job), Some(h)) = (job(), child.raw_handle()) {
            // Best effort: on failure the old behaviour stays.
            unsafe { AssignProcessToJobObject(job.0, h as HANDLE) };
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("cannot run {0}: {1}")]
    Spawn(String, std::io::Error),
    #[error("{0} failed: {1}")]
    Failed(String, String),
    #[error("cannot read probe output: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("no video stream")]
    NoVideo,
    #[error("cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AudioInfo {
    /// Audio stream number (the N in `0:a:N`).
    pub idx: usize,
    pub codec: Option<String>,
    pub channels: Option<i64>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProbeInfo {
    pub duration_ms: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub fps: Option<f64>,
    pub container: Option<String>,
    pub video_codec: String,
    pub audio: Vec<AudioInfo>,
    pub creation_time: Option<String>,
}

#[derive(Deserialize)]
struct RawProbe {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
}

#[derive(Deserialize)]
struct RawStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    channels: Option<i64>,
    duration: Option<String>,
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
    #[serde(default)]
    disposition: std::collections::HashMap<String, i64>,
}

#[derive(Deserialize)]
struct RawFormat {
    format_name: Option<String>,
    duration: Option<String>,
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
}

fn rate(s: &Option<String>) -> Option<f64> {
    let (n, d) = s.as_deref()?.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (d > 0.0 && n > 0.0).then(|| n / d)
}

fn tag(tags: &std::collections::HashMap<String, String>, key: &str) -> Option<String> {
    tags.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub fn parse_probe(json: &str) -> Result<ProbeInfo, MediaError> {
    let raw: RawProbe = serde_json::from_str(json)?;
    let video = raw
        .streams
        .iter()
        .find(|s| {
            s.codec_type.as_deref() == Some("video")
                && s.disposition.get("attached_pic").copied().unwrap_or(0) == 0
        })
        .ok_or(MediaError::NoVideo)?;
    let format = raw.format.as_ref();
    let secs = format
        .and_then(|f| f.duration.as_deref())
        .or(video.duration.as_deref())
        .and_then(|d| d.parse::<f64>().ok());
    let audio = raw
        .streams
        .iter()
        .filter(|s| s.codec_type.as_deref() == Some("audio"))
        .enumerate()
        .map(|(idx, s)| AudioInfo {
            idx,
            codec: s.codec_name.clone(),
            channels: s.channels,
            title: tag(&s.tags, "title").or_else(|| {
                tag(&s.tags, "handler_name").filter(|h| {
                    // Generic handler names say nothing about the track.
                    !matches!(
                        h.as_str(),
                        "SoundHandler" | "SoundHandle" | "Sound Media Handler"
                    )
                })
            }),
        })
        .collect();
    Ok(ProbeInfo {
        duration_ms: secs.map(|s| (s * 1000.0).round() as i64),
        width: video.width,
        height: video.height,
        fps: rate(&video.avg_frame_rate).or_else(|| rate(&video.r_frame_rate)),
        container: format.and_then(|f| f.format_name.clone()),
        video_codec: video.codec_name.clone().unwrap_or_default(),
        audio,
        creation_time: format
            .and_then(|f| tag(&f.tags, "creation_time"))
            .or_else(|| tag(&video.tags, "creation_time")),
    })
}

pub async fn probe(tools: &Tools, file: &Path) -> Result<ProbeInfo, MediaError> {
    let out = command(&tools.ffprobe)
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(file)
        .output()
        .await
        .map_err(|e| MediaError::Spawn("ffprobe".into(), e))?;
    if !out.status.success() {
        return Err(MediaError::Failed(
            "ffprobe".into(),
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }
    parse_probe(&String::from_utf8_lossy(&out.stdout))
}

/// How to turn the source video into a proxy every webview can play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyMode {
    /// A codec the webview plays already: copy the stream into MP4.
    Remux,
    /// Anything else: encode once with a fast preset.
    Transcode,
}

/// H.264 plays everywhere. WebView2 on Windows also plays AV1 itself, with
/// the GPU where it can, which copes with NVIDIA AV1 recordings that
/// software decoders reject, so AV1 is copied there too.
pub fn proxy_mode(info: &ProbeInfo) -> ProxyMode {
    if info.video_codec == "h264" || (cfg!(windows) && info.video_codec == "av1") {
        ProxyMode::Remux
    } else {
        ProxyMode::Transcode
    }
}

/// ffmpeg arguments for each part of a clip's cache bundle.
pub fn proxy_args(src: &Path, out: &Path, mode: ProxyMode) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = vec!["-hide_banner".into(), "-y".into(), "-i".into()];
    a.push(src.into());
    a.extend(["-map", "0:v:0", "-an", "-sn", "-dn"].map(Into::into));
    match mode {
        ProxyMode::Remux => a.extend(["-c:v", "copy"].map(Into::into)),
        ProxyMode::Transcode => a.extend(
            [
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p",
            ]
            .map(Into::into),
        ),
    }
    a.extend(["-movflags", "+faststart", "-progress", "pipe:1", "-nostats"].map(Into::into));
    a.push(out.into());
    a
}

/// Proxy arguments for a clip whose first `start` seconds can't be decoded.
/// Decoding begins at `start`, the gap is filled with black so the proxy
/// keeps the original timeline (audio is cut separately and stays in sync),
/// and stray bad frames later on are skipped instead of failing the job.
pub fn proxy_args_from(src: &Path, out: &Path, start: f64) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = vec!["-hide_banner".into(), "-y".into()];
    a.extend(["-max_error_rate".into(), "1".into()]);
    if start > 0.0 {
        a.extend(["-ss".into(), format!("{start:.3}").into()]);
    }
    a.push("-i".into());
    a.push(src.into());
    a.extend(["-map", "0:v:0", "-an", "-sn", "-dn"].map(Into::into));
    if start > 0.0 {
        a.extend([
            "-vf".into(),
            format!("tpad=start_duration={start:.3}:color=black").into(),
        ]);
    }
    a.extend(
        [
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "20",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            "-progress",
            "pipe:1",
            "-nostats",
        ]
        .map(Into::into),
    );
    a.push(out.into());
    a
}

#[derive(Deserialize)]
struct RawFrames {
    #[serde(default)]
    frames: Vec<RawFrame>,
}

#[derive(Deserialize)]
struct RawFrame {
    key_frame: Option<i64>,
    pts_time: Option<String>,
    best_effort_timestamp_time: Option<String>,
    pix_fmt: Option<String>,
}

/// From ffprobe's frame list, the time of the first key frame after which
/// the video decodes cleanly: it and the next frames have the clip's usual
/// pixel format. Broken data tends to decode as odd formats (`gray10le`).
pub fn first_good_keyframe(json: &str) -> Option<f64> {
    const RUN: usize = 10;
    let raw: RawFrames = serde_json::from_str(json).ok()?;
    let mut counts = std::collections::HashMap::<&str, usize>::new();
    for f in &raw.frames {
        if let Some(p) = f.pix_fmt.as_deref() {
            *counts.entry(p).or_default() += 1;
        }
    }
    let usual = counts.into_iter().max_by_key(|(_, n)| *n)?.0;
    let ok = |f: &RawFrame| f.pix_fmt.as_deref() == Some(usual);
    let time = |f: &RawFrame| {
        f.pts_time
            .as_deref()
            .or(f.best_effort_timestamp_time.as_deref())
            .and_then(|t| t.parse::<f64>().ok())
    };
    let frames = &raw.frames;
    (0..frames.len())
        .find(|&i| {
            frames[i].key_frame == Some(1)
                && time(&frames[i]).is_some()
                && frames[i..(i + RUN).min(frames.len())].iter().all(ok)
        })
        .and_then(|i| time(&frames[i]))
        .map(|t| t.max(0.0))
}

/// Decode the first `secs` seconds of video to find where it starts to
/// decode cleanly. `None` when no clean key frame turns up.
pub async fn find_good_start(tools: &Tools, file: &Path, secs: u32) -> Option<f64> {
    let out = command(&tools.ffprobe)
        .args(["-v", "quiet", "-select_streams", "v:0", "-read_intervals"])
        .arg(format!("%+{secs}"))
        .args([
            "-show_entries",
            "frame=key_frame,pts_time,best_effort_timestamp_time,pix_fmt",
            "-of",
            "json",
        ])
        .arg(file)
        .output()
        .await
        .ok()?;
    first_good_keyframe(&String::from_utf8_lossy(&out.stdout))
}

pub fn audio_args(src: &Path, track: usize, out: &Path) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = vec!["-hide_banner".into(), "-y".into(), "-i".into()];
    a.push(src.into());
    a.extend(["-map".into(), format!("0:a:{track}").into()]);
    a.extend(
        [
            "-vn",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-progress",
            "pipe:1",
            "-nostats",
        ]
        .map(Into::into),
    );
    a.push(out.into());
    a
}

pub fn thumb_args(src: &Path, at_secs: f64, out: &Path) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = vec!["-hide_banner".into(), "-y".into(), "-ss".into()];
    a.push(format!("{at_secs:.3}").into());
    a.push("-i".into());
    a.push(src.into());
    a.extend(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4"].map(Into::into));
    a.push(out.into());
    a
}

/// Run ffmpeg, reporting progress from `-progress pipe:1` as a fraction of
/// `duration_ms`. `cancelled` is polled; on cancel the process is killed and
/// the partial output removed.
pub async fn run_ffmpeg(
    tools: &Tools,
    args: Vec<std::ffi::OsString>,
    output: &Path,
    duration_ms: Option<i64>,
    mut progress: impl FnMut(f64),
    cancelled: impl Fn() -> bool,
) -> Result<(), MediaError> {
    let mut child = command(&tools.ffmpeg)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| MediaError::Spawn("ffmpeg".into(), e))?;
    #[cfg(windows)]
    windows_job::adopt(&child);
    let stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let err_task = tokio::spawn(async move {
        let mut s = String::new();
        let _ = tokio::io::AsyncReadExt::read_to_string(&mut stderr, &mut s).await;
        s
    });
    let mut lines = BufReader::new(stdout).lines();
    loop {
        tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(l)) => {
                    if let (Some(v), Some(total)) = (l.strip_prefix("out_time_us="), duration_ms) {
                        if let Ok(us) = v.parse::<i64>() {
                            if total > 0 {
                                progress((us as f64 / 1000.0 / total as f64).clamp(0.0, 1.0));
                            }
                        }
                    }
                }
                _ => break,
            },
            _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {}
        }
        if cancelled() {
            let _ = child.kill().await;
            let _ = std::fs::remove_file(output);
            return Err(MediaError::Cancelled);
        }
    }
    let status = child
        .wait()
        .await
        .map_err(|e| MediaError::Spawn("ffmpeg".into(), e))?;
    let stderr = err_task.await.unwrap_or_default();
    if !status.success() {
        let _ = std::fs::remove_file(output);
        return Err(MediaError::Failed("ffmpeg".into(), error_lines(&stderr)));
    }
    Ok(())
}

/// The lines of ffmpeg's stderr that say what went wrong. Its last line is
/// usually just "Conversion failed!", so keep the few lines before it too.
pub fn error_lines(stderr: &str) -> String {
    const GENERIC: [&str; 2] = ["Conversion failed!", "Exiting normally"];
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !GENERIC.iter().any(|g| l.starts_with(g)))
        .collect();
    let start = lines.len().saturating_sub(3);
    let tail = lines[start..].join(" / ");
    if tail.is_empty() {
        "Conversion failed!".to_string()
    } else {
        tail
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_where_a_broken_start_ends() {
        let frame = |k: i64, t: f64, p: &str| {
            format!(r#"{{"key_frame":{k},"pts_time":"{t:.6}","pix_fmt":"{p}"}}"#)
        };
        let mut frames = vec![
            frame(1, 0.0, "gray10le"),
            frame(0, 0.033, "yuv420p"),
            frame(0, 0.066, "gray"),
        ];
        // A key frame at 0.1 s with a bad frame right after it is not clean yet.
        frames.push(frame(1, 0.1, "yuv420p"));
        frames.push(frame(0, 0.133, "gray10le"));
        for i in 0..40 {
            let t = 2.0 + i as f64 / 30.0;
            frames.push(frame((i % 30 == 0) as i64, t, "yuv420p"));
        }
        let json = format!(r#"{{"frames":[{}]}}"#, frames.join(","));
        assert_eq!(first_good_keyframe(&json), Some(2.0));
        assert_eq!(first_good_keyframe(r#"{"frames":[]}"#), None);
    }

    #[test]
    fn pads_a_proxy_that_starts_late() {
        let a: Vec<String> = proxy_args_from(Path::new("in.mp4"), Path::new("out.mp4"), 2.5)
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let at = |x: &str| a.iter().position(|v| v == x).unwrap();
        assert!(at("-ss") < at("-i"), "{a:?}");
        assert_eq!(a[at("-ss") + 1], "2.500");
        assert_eq!(a[at("-vf") + 1], "tpad=start_duration=2.500:color=black");
        assert_eq!(a[at("-max_error_rate") + 1], "1");
    }

    #[test]
    fn keeps_the_lines_before_conversion_failed() {
        let err = "Input #0, mov\n  Stream #0:0: Video: h264\n[aac @ 0x1] Could not open encoder before EOF\n\
                   [out#0/ipod @ 0x2] Nothing was written into output file\nConversion failed!\n";
        let msg = error_lines(err);
        assert!(msg.contains("Could not open encoder before EOF"), "{msg}");
        assert!(!msg.contains("Conversion failed!"), "{msg}");
        assert_eq!(error_lines("Conversion failed!\n"), "Conversion failed!");
    }

    #[test]
    fn parses_a_three_track_mkv() {
        let info = parse_probe(include_str!("../tests/data/probe-mkv-3-tracks.json")).unwrap();
        assert_eq!(info.video_codec, "h264");
        assert_eq!((info.width, info.height), (Some(1280), Some(720)));
        assert_eq!(info.fps, Some(30.0));
        assert_eq!(info.duration_ms, Some(4021));
        assert_eq!(info.container.as_deref(), Some("matroska,webm"));
        assert_eq!(info.audio.len(), 3);
        assert_eq!(info.audio[2].idx, 2);
        assert_eq!(info.audio[0].title.as_deref(), Some("Track 1"));
        assert_eq!(info.audio[0].channels, Some(2));
        assert_eq!(proxy_mode(&info), ProxyMode::Remux);
    }

    #[test]
    fn parses_minimal_and_odd_output() {
        let json = r#"{"streams":[
            {"codec_type":"video","codec_name":"mjpeg","disposition":{"attached_pic":1}},
            {"codec_type":"video","codec_name":"hevc","width":1920,"height":1080,"avg_frame_rate":"0/0","r_frame_rate":"60000/1001"},
            {"codec_type":"audio","codec_name":"opus","tags":{"HANDLER_NAME":"SoundHandler"}},
            {"codec_type":"audio","codec_name":"aac","tags":{"TITLE":"Discord"}}
        ],"format":{"format_name":"mov,mp4","tags":{"creation_time":"2026-11-18T21:42:00Z"}}}"#;
        let info = parse_probe(json).unwrap();
        assert_eq!(info.video_codec, "hevc");
        assert!((info.fps.unwrap() - 59.94).abs() < 0.01);
        assert_eq!(info.duration_ms, None);
        assert_eq!(info.audio[0].title, None);
        assert_eq!(info.audio[1].title.as_deref(), Some("Discord"));
        assert_eq!(info.creation_time.as_deref(), Some("2026-11-18T21:42:00Z"));
        assert_eq!(proxy_mode(&info), ProxyMode::Transcode);
    }

    #[test]
    fn copies_av1_on_windows_only() {
        let json = r#"{"streams":[{"codec_type":"video","codec_name":"av1"}],"format":{}}"#;
        let info = parse_probe(json).unwrap();
        let want = if cfg!(windows) {
            ProxyMode::Remux
        } else {
            ProxyMode::Transcode
        };
        assert_eq!(proxy_mode(&info), want);
    }

    #[test]
    fn audio_only_file_is_rejected() {
        let json = r#"{"streams":[{"codec_type":"audio","codec_name":"aac"}]}"#;
        assert!(matches!(parse_probe(json), Err(MediaError::NoVideo)));
    }

    #[test]
    fn args_keep_paths_as_single_arguments() {
        let src = Path::new("/clips/My Game/a; rm -rf ~.mkv");
        let args = proxy_args(src, Path::new("/lib/cache/1/proxy.mp4"), ProxyMode::Remux);
        assert!(args.iter().any(|a| a == src.as_os_str()));
        let s: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(s.windows(2).any(|w| w == ["-c:v", "copy"]));
        let a = audio_args(src, 2, Path::new("a2.m4a"));
        let s: Vec<String> = a.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(s.windows(2).any(|w| w == ["-map", "0:a:2"]));
        let t = thumb_args(src, 1.5, Path::new("t.jpg"));
        assert_eq!(t[3], "1.500");
    }
}
