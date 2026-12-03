use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use blackbox_core::{router, server::find_fixtures, Config};
use http_body_util::BodyExt;
use tower::ServiceExt;

const TOKEN: &str = "secret";

fn setup() -> (tempfile::TempDir, Config) {
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("clip");
    std::fs::create_dir(&clip).unwrap();
    std::fs::write(clip.join("proxy.mp4"), b"0123456789").unwrap();
    std::fs::write(clip.join("a0.m4a"), b"a").unwrap();
    std::fs::write(clip.join("a1.m4a"), b"b").unwrap();
    std::fs::write(clip.join("a3.m4a"), b"gap, not counted").unwrap();
    std::fs::create_dir(dir.path().join("not-a-clip")).unwrap();
    let config = Config {
        media_dir: dir.path().to_path_buf(),
        ui_dir: None,
        allowed_origins: vec!["http://tauri.localhost".into()],
        token: TOKEN.into(),
    };
    (dir, config)
}

async fn send(config: &Config, req: Request<Body>) -> axum::response::Response {
    router(config.clone()).oneshot(req).await.unwrap()
}

#[tokio::test]
async fn rejects_missing_or_wrong_token() {
    let (_dir, config) = setup();
    for uri in [
        "/api/health",
        "/api/health?t=wrong",
        "/media/clip/proxy.mp4",
    ] {
        let res = send(&config, Request::get(uri).body(Body::empty()).unwrap()).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
}

#[tokio::test]
async fn accepts_token_in_header_or_query() {
    let (_dir, config) = setup();
    let res = send(
        &config,
        Request::get("/api/health?t=secret")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let req = Request::get("/api/health")
        .header("x-blackbox-token", TOKEN)
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&config, req).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn media_supports_range_requests() {
    let (_dir, config) = setup();
    let req = Request::get("/media/clip/proxy.mp4?t=secret")
        .header(header::RANGE, "bytes=2-5")
        .body(Body::empty())
        .unwrap();
    let res = send(&config, req).await;
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], b"2345");
}

#[tokio::test]
async fn cors_allows_only_listed_origins() {
    let (_dir, config) = setup();
    let req = Request::get("/api/health?t=secret")
        .header(header::ORIGIN, "http://tauri.localhost")
        .body(Body::empty())
        .unwrap();
    let res = send(&config, req).await;
    assert_eq!(
        res.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "http://tauri.localhost"
    );

    let req = Request::get("/api/health?t=secret")
        .header(header::ORIGIN, "http://evil.example")
        .body(Body::empty())
        .unwrap();
    let res = send(&config, req).await;
    assert!(res
        .headers()
        .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .is_none());
}

#[tokio::test]
async fn lists_fixtures_with_track_counts() {
    let (dir, config) = setup();
    let found = find_fixtures(dir.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "clip");
    assert_eq!(found[0].tracks, 2);

    let res = send(
        &config,
        Request::get("/api/fixtures?t=secret")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let body = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&body[..], br#"[{"name":"clip","tracks":2}]"#);
}

#[tokio::test]
async fn serves_ui_without_token_and_falls_back_to_index() {
    let (dir, mut config) = setup();
    let ui = dir.path().join("ui");
    std::fs::create_dir(&ui).unwrap();
    std::fs::write(ui.join("index.html"), b"<html>").unwrap();
    config.ui_dir = Some(ui);
    for uri in ["/", "/some/route"] {
        let res = send(&config, Request::get(uri).body(Body::empty()).unwrap()).await;
        assert_eq!(res.status(), StatusCode::OK, "{uri}");
    }
}
