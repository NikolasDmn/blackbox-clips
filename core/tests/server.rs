use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use blackbox_core::{media::Tools, router, server::find_fixtures, Config, Core, Library};
use http_body_util::BodyExt;
use tower::ServiceExt;

const TOKEN: &str = "secret";

struct Setup {
    dir: tempfile::TempDir,
    core: Arc<Core>,
    config: Config,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let fixtures = dir.path().join("fixtures");
    let clip = fixtures.join("clip");
    std::fs::create_dir_all(&clip).unwrap();
    std::fs::write(clip.join("proxy.mp4"), b"0123456789").unwrap();
    std::fs::write(clip.join("a0.m4a"), b"a").unwrap();
    std::fs::write(clip.join("a1.m4a"), b"b").unwrap();
    std::fs::write(clip.join("a3.m4a"), b"gap, not counted").unwrap();
    std::fs::create_dir(fixtures.join("not-a-clip")).unwrap();
    let library = Library::open_in(dir.path().join("library"), dir.path().join("data")).unwrap();
    let core = Core::open(library, Tools::locate(), None).unwrap();
    let config = Config {
        ui_dir: None,
        allowed_origins: vec!["http://tauri.localhost".into()],
        token: TOKEN.into(),
        fixtures_dir: Some(fixtures),
    };
    Setup { dir, core, config }
}

async fn send(s: &Setup, req: Request<Body>) -> axum::response::Response {
    router(s.core.clone(), s.config.clone())
        .oneshot(req)
        .await
        .unwrap()
}

fn get(uri: &str) -> Request<Body> {
    Request::get(uri)
        .header("x-blackbox-token", TOKEN)
        .body(Body::empty())
        .unwrap()
}

fn post(uri: &str, json: serde_json::Value) -> Request<Body> {
    Request::post(uri)
        .header("x-blackbox-token", TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json.to_string()))
        .unwrap()
}

async fn json(res: axum::response::Response) -> serde_json::Value {
    let body = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn rejects_missing_or_wrong_token() {
    let s = setup();
    for uri in [
        "/api/health",
        "/api/health?t=wrong",
        "/media/fixtures/clip/proxy.mp4",
        "/api/clips",
    ] {
        let res = send(&s, Request::get(uri).body(Body::empty()).unwrap()).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
}

#[tokio::test]
async fn accepts_token_in_header_or_query() {
    let s = setup();
    let res = send(
        &s,
        Request::get("/api/health?t=secret")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(send(&s, get("/api/health")).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn media_supports_range_requests() {
    let s = setup();
    let req = Request::get("/media/fixtures/clip/proxy.mp4?t=secret")
        .header(header::RANGE, "bytes=2-5")
        .body(Body::empty())
        .unwrap();
    let res = send(&s, req).await;
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], b"2345");
}

#[tokio::test]
async fn cors_allows_only_listed_origins() {
    let s = setup();
    let req = Request::get("/api/health?t=secret")
        .header(header::ORIGIN, "http://tauri.localhost")
        .body(Body::empty())
        .unwrap();
    let res = send(&s, req).await;
    assert_eq!(
        res.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "http://tauri.localhost"
    );

    let req = Request::get("/api/health?t=secret")
        .header(header::ORIGIN, "http://evil.example")
        .body(Body::empty())
        .unwrap();
    let res = send(&s, req).await;
    assert!(res
        .headers()
        .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .is_none());
}

#[tokio::test]
async fn lists_fixtures_with_track_counts() {
    let s = setup();
    let found = find_fixtures(&s.dir.path().join("fixtures"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].tracks, 2);
    let body = json(send(&s, get("/api/fixtures")).await).await;
    assert_eq!(body, serde_json::json!([{ "name": "clip", "tracks": 2 }]));
}

#[tokio::test]
async fn serves_ui_without_token_and_falls_back_to_index() {
    let mut s = setup();
    let ui = s.dir.path().join("ui");
    std::fs::create_dir(&ui).unwrap();
    std::fs::write(ui.join("index.html"), b"<html>").unwrap();
    s.config.ui_dir = Some(ui);
    for uri in ["/", "/some/route"] {
        let res = send(&s, Request::get(uri).body(Body::empty()).unwrap()).await;
        assert_eq!(res.status(), StatusCode::OK, "{uri}");
    }
}

#[tokio::test]
async fn source_folders_are_validated() {
    let s = setup();
    let res = send(
        &s,
        post(
            "/api/sources",
            serde_json::json!({ "path": "relative/path" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let inside = s.core.library.root.join("clips");
    let res = send(
        &s,
        post("/api/sources", serde_json::json!({ "path": inside })),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let ok = s.dir.path().join("Clips");
    std::fs::create_dir(&ok).unwrap();
    let res = send(&s, post("/api/sources", serde_json::json!({ "path": ok }))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = json(send(&s, get("/api/sources")).await).await;
    assert_eq!(list[0]["path"], ok.to_string_lossy().as_ref());
    // No native dialog outside the desktop shell.
    let res = send(&s, post("/api/sources/pick", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test]
async fn import_refuses_paths_not_in_the_inbox() {
    let s = setup();
    let res = send(
        &s,
        post(
            "/api/import",
            serde_json::json!({ "paths": ["/etc/passwd"] }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

fn have_ffmpeg() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn make_clip(path: &Path) {
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30:duration=2",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:d=2",
            "-f",
            "lavfi",
            "-i",
            "sine=f=660:d=2",
        ])
        .args(["-f", "lavfi", "-i", "sine=f=880:d=2"])
        .args(["-map", "0:v", "-map", "1:a", "-map", "2:a", "-map", "3:a"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"])
        .args(["-metadata:s:a:1", "title=Mic"])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
    // Look finished to the inbox's stability check.
    let old = SystemTime::now() - Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(old)
        .unwrap();
}

async fn wait_for(what: &str, mut f: impl AsyncFnMut() -> bool) {
    for _ in 0..200 {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

#[tokio::test(flavor = "multi_thread")]
async fn imports_a_clip_end_to_end() {
    if !have_ffmpeg() {
        eprintln!("skipping: ffmpeg not found");
        return;
    }
    let s = setup();
    s.core.start(2);
    let source = s.dir.path().join("Clips");
    let game_dir = source.join("Valorant");
    std::fs::create_dir_all(&game_dir).unwrap();
    let original = game_dir.join("ace round.mkv");
    make_clip(&original);
    let original_bytes = std::fs::read(&original).unwrap();

    let res = send(
        &s,
        post("/api/sources", serde_json::json!({ "path": source })),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    wait_for("inbox to list the clip as new", async || {
        let inbox = json(send(&s, get("/api/inbox")).await).await;
        inbox
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["status"] == "new")
    })
    .await;
    let inbox = json(send(&s, get("/api/inbox")).await).await;
    assert_eq!(inbox[0]["game"], "Valorant");
    let path = inbox[0]["path"].as_str().unwrap().to_string();

    let res = json(
        send(
            &s,
            post("/api/import", serde_json::json!({ "paths": [path] })),
        )
        .await,
    )
    .await;
    assert_eq!(res["queued"], 1);

    wait_for("clip with a ready cache", async || {
        let clips = json(send(&s, get("/api/clips")).await).await;
        clips
            .as_array()
            .unwrap()
            .first()
            .is_some_and(|c| c["cacheReady"] == true)
    })
    .await;

    let clips = json(send(&s, get("/api/clips")).await).await;
    let clip = &clips[0];
    assert_eq!(clip["name"], "ace round");
    assert_eq!(clip["game"], "Valorant");
    assert_eq!(clip["width"], 320);
    let id = clip["id"].as_i64().unwrap();

    let detail = json(send(&s, get(&format!("/api/clips/{id}"))).await).await;
    let labels: Vec<&str> = detail["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Track 1", "Mic", "Track 3"]);
    let copy = s.core.library.resolve(detail["filePath"].as_str().unwrap());
    assert_eq!(std::fs::read(&copy).unwrap(), original_bytes);

    for f in blackbox_core::jobs::cache_files(&s.core.library.cache_dir(id), 3) {
        assert!(f.is_file(), "missing {}", f.display());
    }
    let res = send(&s, get(&format!("/media/cache/{id}/a2.m4a"))).await;
    assert_eq!(res.status(), StatusCode::OK);

    let waves = s.core.library.cache_dir(id).join("waveforms.json");
    wait_for("waveforms", async || waves.is_file()).await;
    let w: serde_json::Value = serde_json::from_slice(&std::fs::read(&waves).unwrap()).unwrap();
    let tracks = w["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 3);
    let dur_s = clip["durationMs"].as_f64().unwrap() / 1000.0;
    let expect = (dur_s * w["peaksPerSecond"].as_f64().unwrap()).round() as i64;
    for t in tracks {
        let peaks = t.as_array().unwrap();
        assert!(
            (peaks.len() as i64 - expect).abs() <= 2,
            "{} peaks, expected {expect}",
            peaks.len()
        );
        assert!(
            peaks.iter().any(|p| p.as_u64().unwrap() > 20),
            "track has sound"
        );
    }

    // The original is untouched and now shows as imported.
    assert_eq!(std::fs::read(&original).unwrap(), original_bytes);
    s.core.rescan();
    wait_for("inbox to show the clip as imported", async || {
        let inbox = json(send(&s, get("/api/inbox")).await).await;
        inbox[0]["status"] == "imported"
    })
    .await;

    // Importing it again is a no-op.
    let res = json(
        send(
            &s,
            post(
                "/api/import",
                serde_json::json!({ "paths": [inbox[0]["path"]] }),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(res["queued"], 0);

    // A library file deleted by hand is noticed, and importing the original
    // again puts it back.
    let copy_rel = detail["filePath"].as_str().unwrap().to_string();
    std::fs::remove_file(s.core.library.resolve(&copy_rel)).unwrap();
    let detail = json(send(&s, get(&format!("/api/clips/{id}"))).await).await;
    assert_eq!(detail["fileMissing"], true);
    let res = send(
        &s,
        post(
            &format!("/api/clips/{id}/export/estimate"),
            serde_json::json!({ "output": "joined", "mode": "fast" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json(res).await["error"], blackbox_core::files::MISSING);
    s.core.rescan();
    wait_for("inbox to show the clip's file as missing", async || {
        let inbox = json(send(&s, get("/api/inbox")).await).await;
        inbox[0]["status"] == "missing"
    })
    .await;
    let res = json(
        send(
            &s,
            post(
                "/api/import",
                serde_json::json!({ "paths": [inbox[0]["path"]] }),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(res["queued"], 1);
    wait_for("the file to be back", async || {
        let d = json(send(&s, get(&format!("/api/clips/{id}"))).await).await;
        d["fileMissing"] == false
    })
    .await;
    let detail = json(send(&s, get(&format!("/api/clips/{id}"))).await).await;
    let back = s.core.library.resolve(detail["filePath"].as_str().unwrap());
    assert_eq!(std::fs::read(&back).unwrap(), original_bytes);
    let clips = json(send(&s, get("/api/clips")).await).await;
    assert_eq!(clips.as_array().unwrap().len(), 1);

    let games = json(send(&s, get("/api/games")).await).await;
    assert_eq!(
        games,
        serde_json::json!([{ "id": 1, "name": "Valorant", "count": 1 }])
    );

    // Renaming the clip renames its file, and a new game moves it.
    wait_for("jobs to finish", async || {
        let jobs = json(send(&s, get("/api/jobs")).await).await;
        jobs.as_array()
            .unwrap()
            .iter()
            .all(|j| j["state"] == "done")
    })
    .await;
    let res = json(
        send(
            &s,
            request(
                "PATCH",
                "/api/clips/1",
                serde_json::json!({ "name": "Ace: final", "game": "Apex" }),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(res["fileNote"], serde_json::Value::Null);
    let detail = json(send(&s, get("/api/clips/1")).await).await;
    assert_eq!(detail["filePath"], "clips/Apex/Ace_ final.mkv");
    let moved = s.core.library.resolve("clips/Apex/Ace_ final.mkv");
    assert_eq!(std::fs::read(&moved).unwrap(), original_bytes);
    assert!(!s.core.library.clips_dir().join("Valorant").exists());

    // Removing the clip does not bring the original back as new.
    let res = send(&s, request("DELETE", "/api/clips/1", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::OK);
    s.core.rescan();
    wait_for("inbox to show the original as ignored", async || {
        let inbox = json(send(&s, get("/api/inbox")).await).await;
        inbox[0]["status"] == "ignored"
    })
    .await;
    // Until the user asks for it again.
    let path = inbox[0]["path"].clone();
    let res = json(
        send(
            &s,
            post(
                "/api/inbox/ignore",
                serde_json::json!({ "paths": [path], "ignored": false }),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(res["changed"], 1);
    wait_for("inbox to show the original as new", async || {
        let inbox = json(send(&s, get("/api/inbox")).await).await;
        inbox[0]["status"] == "new"
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_corrupt_file_fails_without_a_clip_record() {
    let s = setup();
    s.core.start(1);
    let source = s.dir.path().join("Clips");
    std::fs::create_dir_all(source.join("Game")).unwrap();
    let bad = source.join("Game").join("broken.mp4");
    std::fs::write(&bad, b"not a video at all").unwrap();
    let old = SystemTime::now() - Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&bad)
        .unwrap()
        .set_modified(old)
        .unwrap();
    send(
        &s,
        post("/api/sources", serde_json::json!({ "path": source })),
    )
    .await;
    // The scan already reads the file and says it is damaged.
    wait_for("inbox to flag the file", async || {
        let inbox = json(send(&s, get("/api/inbox")).await).await;
        inbox.as_array().unwrap().iter().any(|e| {
            e["status"] == "error"
                && e["error"]
                    .as_str()
                    .is_some_and(|m| m.contains("not a playable video"))
        })
    })
    .await;
    // Importing it anyway fails cleanly.
    let res = json(
        send(
            &s,
            post("/api/import", serde_json::json!({ "paths": [bad] })),
        )
        .await,
    )
    .await;
    assert_eq!(res["queued"], 1);
    wait_for("job to fail", async || {
        let jobs = json(send(&s, get("/api/jobs")).await).await;
        jobs.as_array()
            .unwrap()
            .iter()
            .any(|j| j["state"] == "failed")
    })
    .await;
    let clips = json(send(&s, get("/api/clips")).await).await;
    assert_eq!(clips, serde_json::json!([]));
    // No stray copy left in the library.
    let leftovers = std::fs::read_dir(s.core.library.clips_dir().join("Game"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(leftovers, 0);
    assert!(bad.exists());

    // The inbox says why, and the job can be tried again.
    wait_for("inbox to show the error", async || {
        let inbox = json(send(&s, get("/api/inbox")).await).await;
        inbox.as_array().unwrap().iter().any(|e| {
            e["status"] == "error"
                && e["error"]
                    .as_str()
                    .is_some_and(|m| m.contains("not a playable video"))
        })
    })
    .await;
    let jobs = json(send(&s, get("/api/jobs")).await).await;
    let failed = jobs.as_array().unwrap()[0]["id"].as_i64().unwrap();
    let res = send(
        &s,
        post(&format!("/api/jobs/{failed}/retry"), serde_json::json!({})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn identical_files_imported_together_become_one_clip() {
    if !have_ffmpeg() {
        eprintln!("skipping: ffmpeg not found");
        return;
    }
    let s = setup();
    s.core.start(2);
    let source = s.dir.path().join("Clips");
    std::fs::create_dir_all(source.join("A")).unwrap();
    std::fs::create_dir_all(source.join("B")).unwrap();
    make_clip(&source.join("A").join("one.mkv"));
    std::fs::copy(
        source.join("A").join("one.mkv"),
        source.join("B").join("copy.mkv"),
    )
    .unwrap();
    let old = SystemTime::now() - Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(source.join("B").join("copy.mkv"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    send(
        &s,
        post("/api/sources", serde_json::json!({ "path": source })),
    )
    .await;
    wait_for("both files listed as new", async || {
        let inbox = json(send(&s, get("/api/inbox")).await).await;
        inbox
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["status"] == "new")
            .count()
            == 2
    })
    .await;
    let inbox = json(send(&s, get("/api/inbox")).await).await;
    let paths: Vec<_> = inbox
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].clone())
        .collect();
    send(
        &s,
        post("/api/import", serde_json::json!({ "paths": paths })),
    )
    .await;
    wait_for("imports to finish", async || {
        let jobs = json(send(&s, get("/api/jobs")).await).await;
        let imports: Vec<_> = jobs
            .as_array()
            .unwrap()
            .iter()
            .filter(|j| j["kind"] == "import")
            .collect();
        imports.len() == 2 && imports.iter().all(|j| j["state"] == "done")
    })
    .await;
    let clips = json(send(&s, get("/api/clips")).await).await;
    assert_eq!(clips.as_array().unwrap().len(), 1);
    let files: usize = ["A", "B"]
        .iter()
        .map(|g| {
            std::fs::read_dir(s.core.library.clips_dir().join(g))
                .map(|d| d.count())
                .unwrap_or(0)
        })
        .sum();
    assert_eq!(files, 1, "the duplicate copy is removed");
}

fn request(method: &str, uri: &str, json: serde_json::Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("x-blackbox-token", TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json.to_string()))
        .unwrap()
}

#[tokio::test]
async fn organizes_and_searches_clips() {
    let s = setup();
    s.core
        .db(|c| {
            c.execute("insert into game (id, name) values (1, 'Apex')", [])?;
            for (id, name) in [(1, "Clutch"), (2, "Wipe")] {
                c.execute(
                    "insert into clip (id, game_id, name, file_path, content_hash, added_at)
                     values (?1, 1, ?2, 'x', ?1, '2026-01-01')",
                    rusqlite::params![id, name],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let mut events = s.core.events.subscribe();

    let res = send(
        &s,
        request(
            "PATCH",
            "/api/clips/1",
            serde_json::json!({ "notes": "roof 1v3", "favourite": true, "game": "Valorant" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(events.try_recv().is_ok(), "edits notify the UI");
    let res = send(
        &s,
        request(
            "PUT",
            "/api/clips/1/people",
            serde_json::json!({ "names": ["Sam", " riley "] }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    send(
        &s,
        request(
            "PUT",
            "/api/clips/2/tags",
            serde_json::json!({ "names": ["lol"] }),
        ),
    )
    .await;
    send(
        &s,
        request(
            "PUT",
            "/api/clips/2/people",
            serde_json::json!({ "names": ["SAM"] }),
        ),
    )
    .await;

    let people = json(send(&s, get("/api/people")).await).await;
    assert_eq!(people[0]["name"], "riley");
    assert_eq!(people[1]["name"], "Sam");
    assert_eq!(people[1]["count"], 2);
    let sam = people[1]["id"].as_i64().unwrap();
    let riley = people[0]["id"].as_i64().unwrap();

    let ids = |v: serde_json::Value| -> Vec<i64> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_i64().unwrap())
            .collect()
    };
    let mut both = ids(json(send(&s, get(&format!("/api/clips?people={sam}"))).await).await);
    both.sort();
    assert_eq!(both, vec![1, 2]);
    assert_eq!(
        ids(json(send(&s, get(&format!("/api/clips?people={sam},{riley}"))).await).await),
        vec![1]
    );
    assert_eq!(
        ids(json(send(&s, get("/api/clips?q=roof")).await).await),
        vec![1]
    );
    assert_eq!(
        ids(json(send(&s, get("/api/clips?q=lol")).await).await),
        vec![2]
    );
    assert_eq!(
        ids(json(send(&s, get("/api/clips?favourite=true")).await).await),
        vec![1]
    );

    let clip = json(send(&s, get("/api/clips/1")).await).await;
    assert_eq!(clip["game"], "Valorant");
    assert_eq!(clip["notes"], "roof 1v3");
    assert_eq!(clip["people"], serde_json::json!(["riley", "Sam"]));

    // Renaming riley onto Sam conflicts; merging works.
    let res = send(
        &s,
        request(
            "PATCH",
            &format!("/api/people/{riley}"),
            serde_json::json!({ "name": "sam" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let merged = json(
        send(
            &s,
            post(
                &format!("/api/people/{riley}/merge"),
                serde_json::json!({ "into": sam }),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(merged["aliases"], serde_json::json!(["riley"]));
    let res = send(
        &s,
        request("PATCH", "/api/clips/99", serde_json::json!({ "name": "x" })),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = send(
        &s,
        request("PATCH", "/api/clips/1", serde_json::json!({ "name": "  " })),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = send(&s, get("/api/clips?people=abc")).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn saves_segments_and_mix() {
    let s = setup();
    s.core
        .db(|c| {
            c.execute_batch(
                "insert into game (id, name) values (1, 'Apex');
                 insert into clip (id, game_id, name, file_path, content_hash, added_at, duration_ms)
                   values (1, 1, 'a', 'x', 'h', '2026-01-01', 60000);
                 insert into audio_track (clip_id, idx, label) values (1, 0, 'Game'), (1, 1, 'Mic');",
            )
        })
        .unwrap();
    let segs =
        serde_json::json!([{ "startMs": 30000, "endMs": 40000 }, { "startMs": 0, "endMs": 5000 }]);
    let res = send(
        &s,
        request(
            "PUT",
            "/api/clips/1/segments",
            serde_json::json!({ "segments": segs }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = send(
        &s,
        request(
            "PUT",
            "/api/clips/1/mix",
            serde_json::json!({ "tracks": [{ "idx": 1, "gain": 0.5, "muted": true }] }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let clip = json(send(&s, get("/api/clips/1")).await).await;
    assert_eq!(clip["segments"], segs);
    assert_eq!(clip["tracks"][1]["gain"], 0.5);
    assert_eq!(clip["tracks"][1]["muted"], true);
    assert_eq!(clip["tracks"][0]["muted"], false);

    let res = send(
        &s,
        request(
            "PUT",
            "/api/clips/1/tracks/1",
            serde_json::json!({ "label": "Discord", "wholeGame": true }),
        ),
    )
    .await;
    assert_eq!(json(res).await["changed"], 1);
    let clip = json(send(&s, get("/api/clips/1")).await).await;
    assert_eq!(clip["tracks"][1]["label"], "Discord");

    let overlap =
        serde_json::json!([{ "startMs": 0, "endMs": 5000 }, { "startMs": 4000, "endMs": 9000 }]);
    let res = send(
        &s,
        request(
            "PUT",
            "/api/clips/1/segments",
            serde_json::json!({ "segments": overlap }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json(res).await["error"], "segments overlap");
}

fn probe(path: &Path) -> serde_json::Value {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_format",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

fn streams(p: &serde_json::Value, kind: &str) -> usize {
    p["streams"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["codec_type"] == kind)
        .count()
}

fn seconds(p: &serde_json::Value) -> f64 {
    p["format"]["duration"].as_str().unwrap().parse().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn exports_separate_and_joined_files() {
    if !have_ffmpeg() {
        eprintln!("skipping: ffmpeg not found");
        return;
    }
    let s = setup();
    let file = s
        .core
        .library
        .clips_dir()
        .join("Apex")
        .join("it's a clip.mkv");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    make_clip(&file);
    let rel = s.core.library.relative(&file);
    s.core
        .db(|c| {
            c.execute("insert into game (id, name) values (1, 'Apex')", [])?;
            c.execute(
                "insert into clip (id, game_id, name, file_path, content_hash, added_at, duration_ms, width, height, fps)
                 values (1, 1, 'Big \"clutch\"', ?1, 'h', '2026-01-01', 2000, 320, 180, 30)",
                [rel],
            )?;
            c.execute_batch(
                "insert into audio_track (clip_id, idx, label) values (1, 0, 'Game'), (1, 1, 'Mic'), (1, 2, 'Discord');",
            )
        })
        .unwrap();
    s.core.start(1);

    let segs =
        serde_json::json!([{ "startMs": 1200, "endMs": 2000 }, { "startMs": 0, "endMs": 800 }]);
    send(
        &s,
        request(
            "PUT",
            "/api/clips/1/segments",
            serde_json::json!({ "segments": segs }),
        ),
    )
    .await;
    send(
        &s,
        request(
            "PUT",
            "/api/clips/1/mix",
            serde_json::json!({ "tracks": [{ "idx": 1, "gain": 1.0, "muted": true }] }),
        ),
    )
    .await;

    let est = json(
        send(
            &s,
            post("/api/clips/1/export/estimate", serde_json::json!({})),
        )
        .await,
    )
    .await;
    assert_eq!(est["files"], 2);
    assert_eq!(est["video"], "copy");
    assert_eq!(est["audioTracks"], 2);

    // Separate, fast: two files, muted track dropped.
    let res = json(send(&s, post("/api/clips/1/export", serde_json::json!({}))).await).await;
    assert_eq!(res["queued"], 2);
    // Joined, frame-accurate, mixed down, with a size limit (two passes).
    let res = json(
        send(
            &s,
            post(
                "/api/clips/1/export",
                serde_json::json!({ "output": "joined", "mode": "accurate", "mixdown": true, "sizeLimitMb": 1.0, "audioKbps": 64, "name": "for discord" }),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(res["queued"], 1);

    wait_for("three exports", async || {
        let jobs = json(send(&s, get("/api/jobs")).await).await;
        let exports: Vec<_> = jobs
            .as_array()
            .unwrap()
            .iter()
            .filter(|j| j["kind"] == "export")
            .collect();
        assert!(
            exports.iter().all(|j| j["state"] != "failed"),
            "{exports:?}"
        );
        exports.len() == 3
            && exports
                .iter()
                .all(|j| j["state"] == "done" && j["exportId"].is_i64())
    })
    .await;

    let dir = s.core.library.exports_dir().join("Apex");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Big _clutch_ (1).mp4",
            "Big _clutch_ (2).mp4",
            "for discord.mp4"
        ],
        "no partial files left"
    );

    let first = probe(&dir.join("Big _clutch_ (1).mp4"));
    assert_eq!((streams(&first, "video"), streams(&first, "audio")), (1, 2));
    assert!((seconds(&first) - 0.8).abs() < 0.15, "{}", seconds(&first));
    let titles: Vec<_> = first["streams"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .filter_map(|s| s["tags"]["handler_name"].as_str())
        .collect();
    assert_eq!(titles, ["Game", "Discord"]);

    let joined = probe(&dir.join("for discord.mp4"));
    assert_eq!(
        (streams(&joined, "video"), streams(&joined, "audio")),
        (1, 1)
    );
    assert!((seconds(&joined) - 1.6).abs() < 0.1, "{}", seconds(&joined));
    assert!(
        std::fs::metadata(dir.join("for discord.mp4"))
            .unwrap()
            .len()
            < 1_000_000
    );

    let rows = json(send(&s, get("/api/clips/1/exports")).await).await;
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert!(
        std::fs::read_dir(s.core.library.tmp_dir())
            .unwrap()
            .next()
            .is_none(),
        "tmp is clean"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_round_trip_and_are_validated() {
    let s = setup();
    let cur = json(send(&s, get("/api/settings")).await).await;
    assert_eq!(cur["storageMode"], "keep");
    assert_eq!(cur["deleteOriginals"], false);

    let mut next = cur.clone();
    next["storageMode"] = "save".into();
    next["keepPreviousDays"] = 3.into();
    let res = send(&s, request("PUT", "/api/settings", next.clone())).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json(send(&s, get("/api/settings")).await).await, next);

    let mut wrong = next.clone();
    wrong["avOffsetMs"] = 5000.into();
    let res = send(&s, request("PUT", "/api/settings", wrong)).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Only a shell that can register itself may turn on start at sign-in.
    let mut login = next.clone();
    login["startAtLogin"] = true.into();
    let res = send(&s, request("PUT", "/api/settings", login.clone())).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = calls.clone();
    let _ = s.core.autostart.set(Arc::new(move |on| {
        seen.lock().unwrap().push(on);
        Ok(())
    }));
    let res = send(&s, request("PUT", "/api/settings", login)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(*calls.lock().unwrap(), [true]);
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_the_original_only_after_a_verified_import() {
    if !have_ffmpeg() {
        eprintln!("skipping: ffmpeg not found");
        return;
    }
    let s = setup();
    s.core.start(2);
    let source = s.dir.path().join("Clips");
    let game_dir = source.join("Apex");
    std::fs::create_dir_all(&game_dir).unwrap();
    let original = game_dir.join("gone soon.mkv");
    make_clip(&original);
    let bytes = std::fs::read(&original).unwrap();
    send(
        &s,
        post("/api/sources", serde_json::json!({ "path": source })),
    )
    .await;
    wait_for("inbox entry", async || {
        let inbox = json(send(&s, get("/api/inbox")).await).await;
        inbox[0]["status"] == "new"
    })
    .await;
    let inbox = json(send(&s, get("/api/inbox")).await).await;
    send(
        &s,
        post(
            "/api/import",
            serde_json::json!({ "paths": [inbox[0]["path"]], "deleteOriginals": true }),
        ),
    )
    .await;
    wait_for("import job", async || {
        let jobs = json(send(&s, get("/api/jobs")).await).await;
        jobs.as_array()
            .unwrap()
            .iter()
            .any(|j| j["kind"] == "import" && j["state"] == "done")
    })
    .await;
    assert!(!original.exists(), "original moved to the trash");
    let clips = json(send(&s, get("/api/clips")).await).await;
    let detail = json(send(&s, get(&format!("/api/clips/{}", clips[0]["id"]))).await).await;
    let copy = s.core.library.resolve(detail["filePath"].as_str().unwrap());
    assert_eq!(std::fs::read(copy).unwrap(), bytes);
}

#[tokio::test(flavor = "multi_thread")]
async fn bakes_cuts_in_save_mode_and_deletes_clips_to_trash() {
    if !have_ffmpeg() {
        eprintln!("skipping: ffmpeg not found");
        return;
    }
    let s = setup();
    let file = s.core.library.clips_dir().join("Apex").join("bake me.mkv");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    make_clip(&file);
    let old_bytes = std::fs::read(&file).unwrap();
    let rel = s.core.library.relative(&file);
    s.core
        .db(|c| {
            c.execute("insert into game (id, name) values (1, 'Apex')", [])?;
            c.execute(
                "insert into clip (id, game_id, name, file_path, content_hash, added_at, duration_ms, width, height, fps)
                 values (1, 1, 'bake me', ?1, 'h', '2026-01-01', 2000, 320, 180, 30)",
                [rel],
            )?;
            c.execute_batch(
                "insert into audio_track (clip_id, idx, label) values (1, 0, 'Game'), (1, 1, 'Mic'), (1, 2, 'Discord');",
            )
        })
        .unwrap();
    s.core.start(1);

    // Nothing to bake yet, and Keep mode refuses anyway.
    let p = json(
        send(
            &s,
            post(
                "/api/clips/1/bake/preview",
                serde_json::json!({ "mode": "accurate" }),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(p["changes"], false);
    send(
        &s,
        request(
            "PUT",
            "/api/clips/1/segments",
            serde_json::json!({ "segments": [{ "startMs": 500, "endMs": 1500 }] }),
        ),
    )
    .await;
    send(
        &s,
        request(
            "PUT",
            "/api/clips/1/mix",
            serde_json::json!({ "tracks": [{ "idx": 1, "gain": 1.0, "muted": true }] }),
        ),
    )
    .await;
    let res = send(
        &s,
        post(
            "/api/clips/1/bake",
            serde_json::json!({ "mode": "accurate" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST, "Keep mode refuses");

    let mut set = json(send(&s, get("/api/settings")).await).await;
    set["storageMode"] = "save".into();
    set["keepPreviousDays"] = 7.into();
    send(&s, request("PUT", "/api/settings", set)).await;
    let p = json(
        send(
            &s,
            post(
                "/api/clips/1/bake/preview",
                serde_json::json!({ "mode": "accurate" }),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(
        (p["changes"].clone(), p["tracksAfter"].clone()),
        (true.into(), 2.into())
    );
    let res = send(
        &s,
        post(
            "/api/clips/1/bake",
            serde_json::json!({ "mode": "accurate" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    wait_for("bake", async || {
        let jobs = json(send(&s, get("/api/jobs")).await).await;
        let bake: Vec<_> = jobs
            .as_array()
            .unwrap()
            .iter()
            .filter(|j| j["kind"] == "bake")
            .collect();
        assert!(bake.iter().all(|j| j["state"] != "failed"), "{bake:?}");
        bake.first().is_some_and(|j| j["state"] == "done")
    })
    .await;

    let detail = json(send(&s, get("/api/clips/1")).await).await;
    assert_eq!(detail["segments"], serde_json::json!([]));
    let labels: Vec<_> = detail["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["label"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(labels, ["Game", "Discord"]);
    let baked = s.core.library.resolve(detail["filePath"].as_str().unwrap());
    assert!(baked.to_string_lossy().ends_with("bake me.mp4"));
    assert!(!file.exists());
    let p = probe(&baked);
    assert_eq!((streams(&p, "video"), streams(&p, "audio")), (1, 2));
    assert!((seconds(&p) - 1.0).abs() < 0.1, "{}", seconds(&p));
    let trash = s.core.library.root.join("trash").join("baked");
    let kept: Vec<_> = std::fs::read_dir(&trash).unwrap().collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        std::fs::read(kept[0].as_ref().unwrap().path()).unwrap(),
        old_bytes
    );

    // Delete waits for the rebuilt cache, then moves the file to the trash.
    wait_for("cache rebuilt", async || {
        let d = json(send(&s, get("/api/clips/1")).await).await;
        let jobs = json(send(&s, get("/api/jobs")).await).await;
        d["cacheReady"] == true
            && jobs
                .as_array()
                .unwrap()
                .iter()
                .all(|j| j["state"] != "queued" && j["state"] != "running")
    })
    .await;
    let res = send(&s, request("DELETE", "/api/clips/1", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!baked.exists());
    let clips = json(send(&s, get("/api/clips")).await).await;
    assert_eq!(clips, serde_json::json!([]));
    let gone: Vec<_> = std::fs::read_dir(s.core.library.root.join("trash").join("clips"))
        .unwrap()
        .collect();
    assert_eq!(gone.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn imports_a_dropped_file() {
    if !have_ffmpeg() {
        eprintln!("skipping: ffmpeg not found");
        return;
    }
    let s = setup();
    s.core.start(1);
    let file = s.dir.path().join("loose.mp4");
    make_clip(&file);
    let bytes = std::fs::read(&file).unwrap();

    let bad_name = Request::post("/api/import/file?name=notes.txt&game=Apex")
        .header("x-blackbox-token", TOKEN)
        .body(Body::from("x"))
        .unwrap();
    assert_eq!(send(&s, bad_name).await.status(), StatusCode::BAD_REQUEST);

    let req = Request::post(
        "/api/import/file?name=..%2F..%2Fmy%20clip.mp4&game=Apex&modifiedMs=1700000000000",
    )
    .header("x-blackbox-token", TOKEN)
    .body(Body::from(bytes.clone()))
    .unwrap();
    let res = send(&s, req).await;
    assert_eq!(res.status(), StatusCode::OK);

    wait_for("dropped clip imported", async || {
        let clips = json(send(&s, get("/api/clips")).await).await;
        clips.as_array().unwrap().len() == 1
    })
    .await;
    let clips = json(send(&s, get("/api/clips")).await).await;
    assert_eq!(clips[0]["name"], "my clip");
    assert_eq!(clips[0]["game"], "Apex");
    assert!(clips[0]["recordedAt"]
        .as_str()
        .unwrap()
        .starts_with("2023-11-14"));
    let detail = json(send(&s, get(&format!("/api/clips/{}", clips[0]["id"]))).await).await;
    let copy = s.core.library.resolve(detail["filePath"].as_str().unwrap());
    assert_eq!(std::fs::read(copy).unwrap(), bytes);
    let uploads = s.core.library.root.join("uploads");
    wait_for("staged copy removed", async || {
        std::fs::read_dir(&uploads).map_or(true, |mut d| d.next().is_none())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn moves_the_library_and_switches_back() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let mut library = Library::open_in(dir.path().join("old"), &data).unwrap();
    let pointer = dir.path().join("config").join("library-location.txt");
    library.pointer = Some(pointer.clone());
    std::fs::create_dir_all(library.clips_dir().join("Apex")).unwrap();
    std::fs::write(library.clips_dir().join("Apex").join("a.mp4"), b"clip data").unwrap();
    std::fs::write(library.tmp_dir().join("scratch.part"), b"skip me").unwrap();
    let core = Core::open(library, Tools::locate(), None).unwrap();
    core.db(|c| c.execute("insert into game (id, name) values (1, 'Apex')", []))
        .unwrap();
    let s = Setup {
        dir,
        core: core.clone(),
        config: Config {
            ui_dir: None,
            allowed_origins: vec![],
            token: TOKEN.into(),
            fixtures_dir: None,
        },
    };
    s.core.start(1);
    let info = json(send(&s, get("/api/library")).await).await;
    assert_eq!(info["canChangeLocation"], true);

    let inside = s.dir.path().join("old").join("sub");
    let res = send(
        &s,
        post(
            "/api/library/location",
            serde_json::json!({ "path": inside, "mode": "move" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST, "not inside itself");

    let new = s.dir.path().join("new");
    let res = send(
        &s,
        post(
            "/api/library/location",
            serde_json::json!({ "path": new, "mode": "move" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    wait_for("move job", async || {
        let jobs = json(send(&s, get("/api/jobs")).await).await;
        let j = &jobs[0];
        assert_ne!(j["state"], "failed", "{j:?}");
        j["kind"] == "move_library" && j["state"] == "done"
    })
    .await;
    assert_eq!(
        std::fs::read(new.join("clips").join("Apex").join("a.mp4")).unwrap(),
        b"clip data"
    );
    assert!(!new.join("tmp").join("scratch.part").exists());
    assert!(
        s.dir
            .path()
            .join("old")
            .join("clips")
            .join("Apex")
            .join("a.mp4")
            .exists(),
        "old library untouched"
    );
    assert_eq!(blackbox_core::library::read_pointer(&pointer).unwrap(), new);
    let info = json(send(&s, get("/api/library")).await).await;
    assert_eq!(info["pendingLocation"], new.to_string_lossy().as_ref());

    // The copy opens as a library with the game, and the move job is done there.
    let moved_lib = Library::open_in(&new, s.dir.path().join("data")).unwrap();
    assert_eq!(
        moved_lib.data, s.core.library.data,
        "the copy finds the same data"
    );
    let moved = Core::open(moved_lib, Tools::locate(), None).unwrap();
    let games: i64 = moved
        .db(|c| c.query_row("select count(*) from game", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(games, 1);
    let open_jobs: i64 = moved
        .db(|c| {
            c.query_row(
                "select count(*) from job where state in ('queued', 'running')",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(open_jobs, 0);

    // Switching needs a folder that holds a library.
    let res = send(
        &s,
        post(
            "/api/library/location",
            serde_json::json!({ "path": s.dir.path().join("config"), "mode": "switch" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let old = s.dir.path().join("old");
    let res = send(
        &s,
        post(
            "/api/library/location",
            serde_json::json!({ "path": old, "mode": "switch" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(blackbox_core::library::read_pointer(&pointer).unwrap(), old);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clip_that_cannot_be_prepared_says_why_and_can_retry() {
    let s = setup();
    s.core.start(1);
    s.core
        .db(|c| {
            c.execute("insert into game (id, name) values (1, 'Game')", [])?;
            c.execute(
                "insert into clip (id, game_id, name, file_path, content_hash, added_at)
                 values (5, 1, 'gone', 'clips/Game/gone.mp4', 'h', '2026-12-04T00:00:00Z')",
                [],
            )
        })
        .unwrap();
    let prep_error = async || {
        let clips = json(send(&s, get("/api/clips")).await).await;
        clips[0]["prepError"].as_str().map(str::to_string)
    };
    assert_eq!(prep_error().await, None);
    let res = send(&s, post("/api/clips/5/prepare", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::OK);
    wait_for("the prep error", async || prep_error().await.is_some()).await;
    let res = send(&s, post("/api/clips/6/prepare", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[derive(Default)]
struct FakeDesktop(std::sync::Mutex<Vec<String>>);

impl blackbox_core::app::Desktop for FakeDesktop {
    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .push(format!("reveal {}", path.display()));
        Ok(())
    }
    fn open_folder(&self, path: &Path) -> Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .push(format!("open {}", path.display()));
        Ok(())
    }
    fn copy_file(&self, path: &Path) -> Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .push(format!("copy {}", path.display()));
        Ok(())
    }
}

#[tokio::test]
async fn file_actions_need_the_desktop_and_known_files() {
    let s = setup();
    let target = serde_json::json!({ "target": "exports" });
    let res = send(&s, post("/api/files/reveal", target.clone())).await;
    assert_eq!(res.status(), StatusCode::NOT_IMPLEMENTED);

    let fake = Arc::new(FakeDesktop::default());
    let _ = s.core.desktop.set(fake.clone());
    let info = json(send(&s, get("/api/library")).await).await;
    assert_eq!(info["canReveal"], true);
    let res = send(&s, post("/api/files/reveal", target)).await;
    assert_eq!(res.status(), StatusCode::OK);

    let file = s.core.library.exports_dir().join("a.mp4");
    std::fs::write(&file, b"x").unwrap();
    s.core
        .db(|c| {
            c.execute("insert into game (id, name) values (1, 'Game')", [])?;
            c.execute(
                "insert into clip (id, game_id, name, file_path, content_hash, added_at)
                 values (1, 1, 'c', 'clips/Game/c.mp4', 'h', 'now')",
                [],
            )?;
            c.execute(
                "insert into export (id, clip_id, file_path, created_at) values (3, 1, ?1, 'now')",
                [file.to_string_lossy()],
            )
        })
        .unwrap();
    let res = send(
        &s,
        post(
            "/api/files/copy",
            serde_json::json!({ "target": "export", "id": 3 }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = send(
        &s,
        post(
            "/api/files/copy",
            serde_json::json!({ "target": "export", "id": 4 }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let calls = fake.0.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].starts_with("open "));
    assert_eq!(calls[1], format!("copy {}", file.display()));
}

#[tokio::test]
async fn removed_clips_wait_in_the_trash_and_come_back_whole() {
    let s = setup();
    let file = s.core.library.clips_dir().join("Apex").join("ace.mp4");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"not really a video").unwrap();
    s.core
        .db(|c| {
            c.execute_batch(
                "insert into game (id, name) values (1, 'Apex');
                 insert into clip (id, game_id, name, file_path, content_hash, added_at, duration_ms, favourite, notes)
                   values (1, 1, 'ace', 'clips/Apex/ace.mp4', 'h1', '2026-01-01', 60000, 1, 'clutch');
                 insert into audio_track (clip_id, idx, label, gain, muted) values (1, 0, 'Game', 0.5, 0), (1, 1, 'Mic', 1.0, 1);
                 insert into segment (clip_id, position, start_ms, end_ms) values (1, 0, 1000, 9000);
                 insert into tag (id, name) values (1, 'win');
                 insert into clip_tag (clip_id, tag_id) values (1, 1);
                 insert into person (id, name) values (1, 'Sam');
                 insert into clip_person (clip_id, person_id) values (1, 1);",
            )
        })
        .unwrap();
    let res = send(&s, request("DELETE", "/api/clips/1", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!file.exists());

    let items = json(send(&s, get("/api/trash")).await).await;
    assert_eq!(items.as_array().unwrap().len(), 1);
    assert_eq!(items[0]["name"], "ace");
    assert_eq!(items[0]["game"], "Apex");
    assert_eq!(items[0]["restorable"], true);
    let tid = items[0]["id"].as_i64().unwrap();

    // A file from an older version, with no details kept.
    let trash = s.core.library.root.join("trash").join("clips");
    std::fs::write(trash.join("old.mp4"), b"old").unwrap();
    let items = json(send(&s, get("/api/trash")).await).await;
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_eq!(items[1]["restorable"], false);

    let res = send(
        &s,
        request(
            "POST",
            &format!("/api/trash/{tid}/restore"),
            serde_json::json!({}),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let id = json(res).await["id"].as_i64().unwrap();
    assert!(file.exists(), "the file is back in its game folder");
    let clip = json(send(&s, get(&format!("/api/clips/{id}"))).await).await;
    assert_eq!(clip["name"], "ace");
    assert_eq!(clip["favourite"], true);
    assert_eq!(clip["notes"], "clutch");
    assert_eq!(clip["tags"], serde_json::json!(["win"]));
    assert_eq!(clip["people"], serde_json::json!(["Sam"]));
    assert_eq!(clip["segments"][0]["startMs"], 1000);
    assert_eq!(clip["tracks"][0]["gain"], 0.5);
    assert_eq!(clip["tracks"][1]["muted"], true);
    let hidden: i64 = s
        .core
        .db(|c| c.query_row("select count(*) from dismissed", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(hidden, 0, "the original shows in the inbox again");

    let res = send(
        &s,
        request("POST", "/api/trash/empty", serde_json::json!({})),
    )
    .await;
    assert_eq!(json(res).await["files"], 1);
    assert!(std::fs::read_dir(&trash).unwrap().next().is_none());
    assert_eq!(
        json(send(&s, get("/api/trash")).await).await,
        serde_json::json!([])
    );
}

#[tokio::test]
async fn games_can_be_renamed_and_merged_with_their_files() {
    let s = setup();
    for (dir, name) in [("Apex", "a"), ("apex legends", "b")] {
        let f = s
            .core
            .library
            .clips_dir()
            .join(dir)
            .join(format!("{name}.mp4"));
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, name).unwrap();
    }
    s.core
        .db(|c| {
            c.execute_batch(
                "insert into game (id, name) values (1, 'Apex'), (2, 'apex legends');
                 insert into clip (id, game_id, name, file_path, content_hash, added_at)
                   values (1, 1, 'a', 'clips/Apex/a.mp4', 'h1', '2026-01-01'),
                          (2, 2, 'b', 'clips/apex legends/b.mp4', 'h2', '2026-01-01');",
            )
        })
        .unwrap();
    let res = send(
        &s,
        request(
            "PATCH",
            "/api/games/2",
            serde_json::json!({ "name": "APEX" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let res = send(
        &s,
        request(
            "PATCH",
            "/api/games/2",
            serde_json::json!({ "name": "Apex Legends" }),
        ),
    )
    .await;
    assert_eq!(json(res).await["clips"], 1);
    assert!(s.core.library.resolve("clips/Apex Legends/b.mp4").is_file());

    let res = send(
        &s,
        post("/api/games/1/merge", serde_json::json!({ "into": 2 })),
    )
    .await;
    assert_eq!(json(res).await["clips"], 1);
    let games = json(send(&s, get("/api/games")).await).await;
    assert_eq!(
        games,
        serde_json::json!([{ "id": 2, "name": "Apex Legends", "count": 2 }])
    );
    assert!(s.core.library.resolve("clips/Apex Legends/a.mp4").is_file());
    assert!(!s.core.library.clips_dir().join("Apex").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_can_import_new_clips_on_its_own() {
    if !have_ffmpeg() {
        eprintln!("skipping: ffmpeg not found");
        return;
    }
    let s = setup();
    s.core.start(2);
    let source = s.dir.path().join("Clips");
    std::fs::create_dir_all(source.join("Apex")).unwrap();
    let res = send(
        &s,
        post("/api/sources", serde_json::json!({ "path": source })),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let sources = json(send(&s, get("/api/sources")).await).await;
    assert_eq!(sources[0]["autoImport"], false);
    let id = sources[0]["id"].as_i64().unwrap();
    let res = send(
        &s,
        request(
            "PATCH",
            &format!("/api/sources/{id}"),
            serde_json::json!({ "autoImport": true }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let clip = source.join("Apex").join("win.mkv");
    make_clip(&clip);
    s.core.rescan();
    wait_for("the clip to import by itself", async || {
        let clips = json(send(&s, get("/api/clips")).await).await;
        clips.as_array().unwrap().len() == 1
    })
    .await;
    let inbox = json(send(&s, get("/api/inbox")).await).await;
    assert!(inbox[0]["durationMs"].as_i64().unwrap() > 0);
    assert!(clip.exists(), "auto import never deletes the original");
}

#[tokio::test]
async fn inbox_previews_and_local_imports_are_limited() {
    let s = setup();
    // Only files the inbox lists can be played for a preview.
    let res = send(&s, get("/media/inbox?path=%2Fetc%2Fpasswd")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // Import by path is for the desktop app only.
    let res = send(
        &s,
        post(
            "/api/import/local",
            serde_json::json!({ "paths": ["/tmp/x.mp4"], "game": "Apex" }),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_IMPLEMENTED);
}

/// Stands in for the desktop updater: it answers a check at once.
struct FakeUpdater(std::sync::Weak<Core>);

impl blackbox_core::app::Updater for FakeUpdater {
    fn check(&self) {
        if let Some(core) = self.0.upgrade() {
            core.set_update(blackbox_core::app::UpdateState {
                status: blackbox_core::app::UpdateStatus::Available,
                version: Some("9.9.9".into()),
                notes: Some("New things.".into()),
                ..Default::default()
            });
        }
    }
    fn install(&self) {
        if let Some(core) = self.0.upgrade() {
            core.set_update(blackbox_core::app::UpdateState {
                status: blackbox_core::app::UpdateStatus::Downloading,
                progress: Some(0.0),
                ..Default::default()
            });
        }
    }
}

#[tokio::test]
async fn updates_only_where_the_shell_supports_them() {
    let s = setup();
    let v = json(send(&s, get("/api/update")).await).await;
    assert_eq!(v["supported"], false);
    assert_eq!(v["status"], "idle");
    assert_eq!(v["current"], env!("CARGO_PKG_VERSION"));
    let res = send(&s, post("/api/update/check", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::NOT_IMPLEMENTED);

    let _ = s
        .core
        .updater
        .set(std::sync::Arc::new(FakeUpdater(std::sync::Arc::downgrade(
            &s.core,
        ))));
    // Nothing to install before a check found something.
    let res = send(&s, post("/api/update/install", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = send(&s, post("/api/update/check", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = json(send(&s, get("/api/update")).await).await;
    assert_eq!(v["supported"], true);
    assert_eq!(v["status"], "available");
    assert_eq!(v["version"], "9.9.9");
    let res = send(&s, post("/api/update/install", serde_json::json!({}))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = json(send(&s, get("/api/update")).await).await;
    assert_eq!(v["status"], "downloading");
    // The check at start can be turned off.
    let v = json(send(&s, get("/api/settings")).await).await;
    assert_eq!(v["checkUpdates"], true);
}
