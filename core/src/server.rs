use std::path::{Path, PathBuf};

use axum::{
    extract::{Request, State},
    http::{header, HeaderName, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::Serialize;
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    services::{ServeDir, ServeFile},
};

use crate::token;

pub const TOKEN_HEADER: &str = "x-blackbox-token";

#[derive(Clone, Debug)]
pub struct Config {
    /// Folder of clip cache bundles (one subfolder per clip).
    pub media_dir: PathBuf,
    /// Built UI to serve at `/`. The desktop shell leaves this empty because
    /// the webview loads the UI itself.
    pub ui_dir: Option<PathBuf>,
    /// Origins other than our own that may call the API, such as the Tauri
    /// webview or the Vite dev server.
    pub allowed_origins: Vec<String>,
    pub token: String,
}

/// Bind to a random free port on loopback only.
pub fn bind_local(port: u16) -> std::io::Result<std::net::TcpListener> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

pub async fn serve(listener: std::net::TcpListener, config: Config) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::from_std(listener)?;
    axum::serve(listener, router(config)).await
}

pub fn router(config: Config) -> Router {
    let protected = Router::new()
        .route("/api/health", get(|| async { "ok" }))
        .route("/api/fixtures", get(list_fixtures))
        .nest_service("/media", ServeDir::new(&config.media_dir))
        .layer(middleware::from_fn_with_state(
            config.token.clone(),
            require_token,
        ))
        .with_state(config.clone());

    let origins: Vec<HeaderValue> = config
        .allowed_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([
            Method::GET,
            Method::HEAD,
            Method::POST,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([
            HeaderName::from_static(TOKEN_HEADER),
            header::CONTENT_TYPE,
            header::RANGE,
        ])
        .expose_headers([
            header::CONTENT_RANGE,
            header::ACCEPT_RANGES,
            header::CONTENT_LENGTH,
        ]);

    let app = match &config.ui_dir {
        Some(ui) => protected
            .fallback_service(ServeDir::new(ui).fallback(ServeFile::new(ui.join("index.html")))),
        None => protected,
    };
    app.layer(cors)
}

/// Reject API and media requests without the per-launch token. Media elements
/// cannot set headers, so the token may also come as a `t` query parameter.
async fn require_token(State(expected): State<String>, req: Request, next: Next) -> Response {
    // CORS preflights carry no token; the CORS layer answers them.
    if req.method() == Method::OPTIONS {
        return next.run(req).await;
    }
    let from_header = req
        .headers()
        .get(TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let from_query = req.uri().query().and_then(|q| {
        q.split('&')
            .find_map(|kv| kv.strip_prefix("t="))
            .map(str::to_owned)
    });
    match from_header.or(from_query) {
        Some(t) if token::matches(&expected, &t) => next.run(req).await,
        _ => StatusCode::UNAUTHORIZED.into_response(),
    }
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Fixture {
    pub name: String,
    pub tracks: usize,
}

async fn list_fixtures(State(config): State<Config>) -> Json<Vec<Fixture>> {
    Json(find_fixtures(&config.media_dir))
}

/// Cache bundles in `dir`: subfolders holding `proxy.mp4` and `a0.m4a`,
/// `a1.m4a` and so on.
pub fn find_fixtures(dir: &Path) -> Vec<Fixture> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Fixture> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().join("proxy.mp4").is_file())
        .map(|e| {
            let path = e.path();
            let tracks = (0..)
                .take_while(|n| path.join(format!("a{n}.m4a")).is_file())
                .count();
            Fixture {
                name: e.file_name().to_string_lossy().into_owned(),
                tracks,
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}
