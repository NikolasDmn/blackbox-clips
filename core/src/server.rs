use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::{
    extract::{Path as UrlPath, Query, Request, State},
    http::{header, HeaderName, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event as SseEvent, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use futures_util::{Stream, StreamExt};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use tokio_stream::wrappers::BroadcastStream;
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    services::{ServeDir, ServeFile},
};

use crate::app::{Core, Event};
use crate::edit;
use crate::organize::{self, ClipFilter, ClipPatch, OrgError};
use crate::{bake, inbox, jobs, settings, token};

pub const TOKEN_HEADER: &str = "x-blackbox-token";

#[derive(Clone)]
pub struct Config {
    /// Built UI to serve at `/`. The desktop shell leaves this empty because
    /// the webview loads the UI itself.
    pub ui_dir: Option<PathBuf>,
    /// Origins other than our own that may call the API, such as the Tauri
    /// webview or the Vite dev server.
    pub allowed_origins: Vec<String>,
    pub token: String,
    /// Test clips for the M0 sync spike page, served at `/media/fixtures`.
    pub fixtures_dir: Option<PathBuf>,
}

/// Bind to a free port on loopback only.
pub fn bind_local(port: u16) -> std::io::Result<std::net::TcpListener> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

pub async fn serve(
    listener: std::net::TcpListener,
    core: Arc<Core>,
    config: Config,
) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::from_std(listener)?;
    axum::serve(listener, router(core, config)).await
}

type AppState = Arc<Core>;

pub fn router(core: Arc<Core>, config: Config) -> Router {
    let mut media =
        Router::new().nest_service("/media/cache", ServeDir::new(core.library.cache_root()));
    if let Some(dir) = &config.fixtures_dir {
        media = media.nest_service("/media/fixtures", ServeDir::new(dir));
    }

    let protected = Router::new()
        .route("/api/health", get(|| async { "ok" }))
        .route("/api/fixtures", get(list_fixtures))
        .route("/api/library", get(library_info))
        .route("/api/games", get(games))
        .route("/api/games/{id}", patch(rename_game))
        .route("/api/games/{id}/merge", post(merge_game))
        .route("/api/clips", get(clips))
        .route(
            "/api/clips/{id}",
            get(clip).patch(update_clip).delete(delete_clip),
        )
        .route("/api/clips/{id}/bake/preview", post(bake_preview))
        .route("/api/clips/{id}/bake", post(start_bake))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/clips/bulk", post(bulk_update))
        .route("/api/clips/bulk/remove", post(bulk_remove))
        .route("/api/trash", get(trash_list))
        .route("/api/trash/{id}/restore", post(trash_restore))
        .route("/api/trash/empty", post(trash_empty))
        .route("/api/clips/{id}/people", put(set_clip_people))
        .route("/api/clips/{id}/tags", put(set_clip_tags))
        .route("/api/clips/{id}/segments", put(set_segments))
        .route("/api/clips/{id}/mix", put(set_mix))
        .route("/api/clips/{id}/tracks/{idx}", put(rename_track))
        .route("/api/clips/{id}/export", post(start_export))
        .route("/api/clips/{id}/export/estimate", post(estimate_export))
        .route("/api/clips/{id}/exports", get(list_exports))
        .route("/api/presets", get(presets).post(create_preset))
        .route(
            "/api/presets/{id}",
            patch(update_preset).delete(delete_preset),
        )
        .route("/api/people", get(people).post(create_person))
        .route(
            "/api/people/{id}",
            patch(update_person).delete(delete_person),
        )
        .route("/api/people/{id}/merge", post(merge_person))
        .route("/api/tags", get(tags).post(create_tag))
        .route("/api/tags/{id}", patch(rename_tag).delete(delete_tag))
        .route("/api/tags/{id}/merge", post(merge_tag))
        .route("/api/sources", get(sources).post(add_source))
        .route("/api/sources/pick", post(pick_source))
        .route(
            "/api/sources/{id}",
            delete(remove_source).patch(update_source),
        )
        .route("/api/inbox", get(inbox_list))
        .route("/api/inbox/rescan", post(rescan))
        .route("/api/inbox/ignore", post(ignore_files))
        .route("/api/import", post(import))
        .route("/api/import/local", post(import_local))
        .route("/media/inbox", get(inbox_media))
        .route(
            "/api/import/file",
            post(import_file).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/api/library/location", post(change_location))
        .route("/api/restart", post(restart))
        .route("/api/pick-folder", post(pick_folder))
        .route("/api/jobs", get(job_list))
        .route("/api/jobs/clear", post(jobs_clear))
        .route("/api/jobs/cancel-all", post(jobs_cancel_all))
        .route("/api/about", get(about))
        .route("/api/update", get(update_state))
        .route("/api/update/check", post(update_check))
        .route("/api/update/install", post(update_install))
        .route("/api/jobs/{id}/cancel", post(cancel_job))
        .route("/api/jobs/{id}/retry", post(retry_job))
        .route("/api/clips/{id}/prepare", post(retry_prep))
        .route("/api/events", get(events))
        .route("/api/timing", post(timing))
        .route("/api/files/reveal", post(reveal))
        .route("/api/files/copy", post(copy_file))
        .with_state(core.clone())
        .merge(media)
        .layer(middleware::from_fn_with_state(
            config.token.clone(),
            require_token,
        ))
        .layer(axum::Extension(config.fixtures_dir.clone()));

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
            Method::PUT,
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
/// and EventSource cannot set headers, so the token may also come as a `t`
/// query parameter.
async fn require_token(State(expected): State<String>, req: Request, next: Next) -> Response {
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

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    }
}

impl From<OrgError> for ApiError {
    fn from(e: OrgError) -> Self {
        let status = match e {
            OrgError::NotFound => StatusCode::NOT_FOUND,
            OrgError::Invalid(_) => StatusCode::BAD_REQUEST,
            OrgError::Conflict(_) => StatusCode::CONFLICT,
            OrgError::Db(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        ApiError(status, e.to_string())
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Fixture {
    pub name: String,
    pub tracks: usize,
}

async fn list_fixtures(
    axum::Extension(dir): axum::Extension<Option<PathBuf>>,
) -> Json<Vec<Fixture>> {
    Json(dir.map(|d| find_fixtures(&d)).unwrap_or_default())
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryInfo {
    root: String,
    clip_count: i64,
    favourite_count: i64,
    size_bytes: i64,
    can_pick_folders: bool,
    can_start_at_login: bool,
    /// False when `--library` or `BLACKBOX_LIBRARY` fixes the location.
    can_change_location: bool,
    can_restart: bool,
    /// Where the library will be after a restart, once it was changed.
    pending_location: Option<String>,
    /// Show in folder and copy file work here.
    can_reveal: bool,
}

async fn library_info(State(core): State<AppState>) -> ApiResult<LibraryInfo> {
    let (clip_count, favourite_count, size_bytes) = core.db(|c| {
        c.query_row(
            "select count(*), coalesce(sum(favourite), 0), coalesce(sum(size_bytes), 0) from clip",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
    })?;
    Ok(Json(LibraryInfo {
        root: core.library.root.to_string_lossy().into_owned(),
        clip_count,
        favourite_count,
        size_bytes,
        can_pick_folders: core.folder_picker.is_some(),
        can_start_at_login: core.autostart.get().is_some(),
        can_change_location: core.library.pointer.is_some(),
        can_restart: core.restart.get().is_some(),
        pending_location: core
            .relocated
            .lock()
            .unwrap()
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        can_reveal: core.desktop.get().is_some(),
    }))
}

#[derive(Serialize)]
struct Game {
    id: i64,
    name: String,
    count: i64,
}

async fn games(State(core): State<AppState>) -> ApiResult<Vec<Game>> {
    Ok(Json(core.db(|c| {
        c.prepare(
            "select g.id, g.name, count(c.id) from game g join clip c on c.game_id = g.id
             group by g.id order by g.name collate nocase",
        )?
        .query_map([], |r| {
            Ok(Game {
                id: r.get(0)?,
                name: r.get(1)?,
                count: r.get(2)?,
            })
        })?
        .collect()
    })?))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSummary {
    id: i64,
    name: String,
    game_id: i64,
    game: String,
    duration_ms: Option<i64>,
    width: Option<i64>,
    height: Option<i64>,
    fps: Option<f64>,
    video_codec: Option<String>,
    recorded_at: Option<String>,
    added_at: String,
    favourite: bool,
    size_bytes: Option<i64>,
    cache_ready: bool,
    /// Why the playback files could not be built, until a retry works.
    prep_error: Option<String>,
    /// The library file is gone.
    file_missing: bool,
    people: Vec<String>,
    tags: Vec<String>,
}

/// How many columns `clip_columns` selects; extra columns follow it.
const CLIP_COLUMNS: usize = 18;

fn clip_columns() -> String {
    format!(
        "c.id, c.name, c.game_id, g.name, c.duration_ms, c.width, c.height, c.fps,
        c.video_codec, c.recorded_at, c.added_at, c.favourite, c.size_bytes, c.cache_ready,
        {}, {}, c.prep_error, c.file_missing",
        organize::CLIP_PEOPLE_SQL,
        organize::CLIP_TAGS_SQL
    )
}

fn clip_row(r: &rusqlite::Row) -> rusqlite::Result<ClipSummary> {
    Ok(ClipSummary {
        id: r.get(0)?,
        name: r.get(1)?,
        game_id: r.get(2)?,
        game: r.get(3)?,
        duration_ms: r.get(4)?,
        width: r.get(5)?,
        height: r.get(6)?,
        fps: r.get(7)?,
        video_codec: r.get(8)?,
        recorded_at: r.get(9)?,
        added_at: r.get(10)?,
        favourite: r.get::<_, i64>(11)? != 0,
        size_bytes: r.get(12)?,
        cache_ready: r.get::<_, i64>(13)? != 0,
        people: organize::parse_names(r.get(14)?),
        tags: organize::parse_names(r.get(15)?),
        prep_error: r.get(16)?,
        file_missing: r.get(17)?,
    })
}

#[derive(Deserialize)]
struct ClipQuery {
    game: Option<i64>,
    sort: Option<String>,
    /// Free-text search.
    q: Option<String>,
    /// Comma-separated person ids; a clip must have all of them.
    people: Option<String>,
    /// Comma-separated tag ids; a clip must have all of them.
    tags: Option<String>,
    favourite: Option<bool>,
}

fn id_list(raw: Option<&str>) -> Result<Vec<i64>, ApiError> {
    raw.unwrap_or("")
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().parse().map_err(|_| bad(format!("bad id {s:?}"))))
        .collect()
}

async fn clips(
    State(core): State<AppState>,
    Query(q): Query<ClipQuery>,
) -> ApiResult<Vec<ClipSummary>> {
    let order = match q.sort.as_deref() {
        Some("recorded") => "coalesce(c.recorded_at, c.added_at) desc, c.id desc",
        Some("oldest") => "coalesce(c.recorded_at, c.added_at), c.id",
        Some("name") => "c.name collate nocase",
        Some("length") => "c.duration_ms desc, c.id desc",
        Some("size") => "c.size_bytes desc, c.id desc",
        _ => "c.added_at desc, c.id desc",
    };
    let filter = ClipFilter {
        game: q.game,
        people: id_list(q.people.as_deref())?,
        tags: id_list(q.tags.as_deref())?,
        favourite: q.favourite.unwrap_or(false),
        text: q.q,
    };
    let (cond, vals) = organize::filter_sql(&filter);
    let sql = format!(
        "select {} from clip c join game g on g.id = c.game_id where {cond} order by {order}",
        clip_columns()
    );
    Ok(Json(core.db(|c| {
        c.prepare(&sql)?
            .query_map(rusqlite::params_from_iter(vals), clip_row)?
            .collect()
    })?))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    idx: i64,
    label: String,
    codec: Option<String>,
    channels: Option<i64>,
    gain: f64,
    muted: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClipDetail {
    #[serde(flatten)]
    summary: ClipSummary,
    notes: String,
    container: Option<String>,
    file_path: String,
    tracks: Vec<Track>,
    /// Parts to keep, in playback order. Empty means the whole clip.
    segments: Vec<edit::Segment>,
}

async fn clip(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> Result<Json<ClipDetail>, ApiError> {
    // Opening a clip is a good moment to notice its file went away.
    crate::files::check_missing(&core, Some(id));
    let detail = core.db(|c| {
        let sql = format!(
            "select {}, c.notes, c.container, c.file_path from clip c
             join game g on g.id = c.game_id where c.id = ?1",
            clip_columns()
        );
        let Some((summary, notes, container, file_path)) = c
            .query_row(&sql, [id], |r| Ok((clip_row(r)?, r.get::<_, Option<String>>(CLIP_COLUMNS)?, r.get::<_, Option<String>>(CLIP_COLUMNS + 1)?, r.get::<_, String>(CLIP_COLUMNS + 2)?)))
            .optional()?
        else {
            return Ok(None);
        };
        let tracks = c
            .prepare("select idx, label, codec, channels, gain, muted from audio_track where clip_id = ?1 order by idx")?
            .query_map([id], |r| {
                Ok(Track {
                    idx: r.get(0)?,
                    label: r.get(1)?,
                    codec: r.get(2)?,
                    channels: r.get(3)?,
                    gain: r.get(4)?,
                    muted: r.get::<_, i64>(5)? != 0,
                })
            })?
            .collect::<Result<_, _>>()?;
        let segments = edit::segments(c, id)?;
        Ok(Some(ClipDetail {
            segments,
            summary,
            notes: notes.unwrap_or_default(),
            container,
            file_path,
            tracks,
        }))
    })?;
    detail
        .map(Json)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such clip".into()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClipPatchBody {
    name: Option<String>,
    notes: Option<String>,
    favourite: Option<bool>,
    game: Option<String>,
}

/// Run an edit, then tell the UI the library changed.
fn change<T>(
    core: &Core,
    f: impl FnOnce(&rusqlite::Connection) -> organize::OrgResult<T>,
) -> Result<T, ApiError> {
    let out = core.with_db(f)?;
    core.emit(Event::Library);
    Ok(out)
}

async fn update_clip(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<ClipPatchBody>,
) -> ApiResult<serde_json::Value> {
    let moves_file = b.name.is_some() || b.game.is_some();
    let patch = ClipPatch {
        name: b.name,
        notes: b.notes,
        favourite: b.favourite,
        game: b.game,
    };
    change(&core, |c| organize::update_clip(c, id, &patch))?;
    // The file on disk follows the clip's name and game.
    let note = match moves_file {
        true => match crate::files::sync_file_name(&core, id)? {
            crate::files::Synced::Kept(why) => Some(why),
            _ => None,
        },
        false => None,
    };
    Ok(Json(serde_json::json!({ "ok": true, "fileNote": note })))
}

#[derive(Deserialize)]
struct Names {
    names: Vec<String>,
}

#[derive(Deserialize)]
struct BulkBody {
    ids: Vec<i64>,
    #[serde(flatten)]
    change: organize::Bulk,
}

async fn bulk_update(
    State(core): State<AppState>,
    Json(b): Json<BulkBody>,
) -> ApiResult<serde_json::Value> {
    change(&core, |c| organize::bulk_update(c, &b.ids, &b.change))?;
    // Files follow a new game.
    let mut kept = 0;
    if b.change.game.is_some() {
        for &id in &b.ids {
            if let crate::files::Synced::Kept(_) = crate::files::sync_file_name(&core, id)? {
                kept += 1;
            }
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "filesKept": kept })))
}

#[derive(Deserialize)]
struct Ids {
    ids: Vec<i64>,
}

/// Remove several clips. Each one is handled like a single remove; clips
/// with running jobs stay and are reported.
async fn bulk_remove(
    State(core): State<AppState>,
    Json(b): Json<Ids>,
) -> ApiResult<serde_json::Value> {
    let mut removed = 0;
    let mut kept = Vec::new();
    for id in b.ids {
        match bake::delete_clip(&core, id) {
            Ok(_) => removed += 1,
            Err(e) => kept.push(serde_json::json!({ "id": id, "error": e })),
        }
    }
    Ok(Json(
        serde_json::json!({ "removed": removed, "kept": kept }),
    ))
}

async fn trash_list(State(core): State<AppState>) -> ApiResult<Vec<crate::trash::Item>> {
    Ok(Json(crate::trash::list(&core)?))
}

async fn trash_restore(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<serde_json::Value> {
    let clip = crate::trash::restore(&core, id).map_err(bad)?;
    Ok(Json(serde_json::json!({ "id": clip })))
}

#[derive(Deserialize)]
struct EmptyBody {
    ids: Option<Vec<i64>>,
}

async fn trash_empty(
    State(core): State<AppState>,
    Json(b): Json<EmptyBody>,
) -> ApiResult<crate::trash::Emptied> {
    Ok(Json(
        crate::trash::empty(&core, b.ids.as_deref()).map_err(bad)?,
    ))
}

async fn set_clip_people(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<Names>,
) -> ApiResult<serde_json::Value> {
    change(&core, |c| organize::set_clip_people(c, id, &b.names))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn set_clip_tags(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<Names>,
) -> ApiResult<serde_json::Value> {
    change(&core, |c| organize::set_clip_tags(c, id, &b.names))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
struct SegmentsBody {
    segments: Vec<edit::Segment>,
}

async fn set_segments(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<SegmentsBody>,
) -> ApiResult<serde_json::Value> {
    change(&core, |c| edit::set_segments(c, id, &b.segments))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
struct MixBody {
    tracks: Vec<edit::TrackMix>,
}

async fn set_mix(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<MixBody>,
) -> ApiResult<serde_json::Value> {
    change(&core, |c| edit::set_mix(c, id, &b.tracks))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackNameBody {
    label: String,
    #[serde(default)]
    whole_game: bool,
}

async fn rename_track(
    State(core): State<AppState>,
    UrlPath((id, idx)): UrlPath<(i64, i64)>,
    Json(b): Json<TrackNameBody>,
) -> ApiResult<serde_json::Value> {
    let changed = change(&core, |c| {
        edit::rename_track(c, id, idx, &b.label, b.whole_game)
    })?;
    Ok(Json(serde_json::json!({ "changed": changed })))
}

async fn presets(State(core): State<AppState>) -> ApiResult<Vec<crate::presets::Preset>> {
    Ok(Json(core.with_db(crate::presets::list)?))
}

async fn create_preset(
    State(core): State<AppState>,
    Json(p): Json<crate::presets::Preset>,
) -> ApiResult<crate::presets::Preset> {
    Ok(Json(core.with_db(|c| crate::presets::create(c, &p))?))
}

async fn update_preset(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(p): Json<crate::presets::Preset>,
) -> ApiResult<crate::presets::Preset> {
    Ok(Json(core.with_db(|c| crate::presets::update(c, id, &p))?))
}

async fn delete_preset(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<serde_json::Value> {
    core.with_db(|c| crate::presets::delete(c, id))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

fn export_info(core: &Core, id: i64) -> Result<crate::export::ClipInfo, ApiError> {
    let info = jobs::export_info(core, id)?
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such clip".into()))?;
    crate::files::require_file(core, id, &info.src).map_err(bad)?;
    Ok(info)
}

fn check_settings(s: &crate::export::Settings) -> Result<(), ApiError> {
    if s.size_limit_mb.is_some_and(|l| !(l > 0.0 && l < 100_000.0)) {
        return Err(bad("size limit must be above 0"));
    }
    if s.height.is_some_and(|h| !(144..=4320).contains(&h)) {
        return Err(bad("height must be between 144 and 4320"));
    }
    if s.fps.is_some_and(|f| !(f > 1.0 && f <= 240.0)) {
        return Err(bad("frame rate must be between 1 and 240"));
    }
    if s.video_kbps.is_some_and(|k| !(100..=200_000).contains(&k)) {
        return Err(bad("video bitrate must be between 100 and 200000 kbps"));
    }
    if !(32..=512).contains(&s.audio_kbps) {
        return Err(bad("audio bitrate must be between 32 and 512 kbps"));
    }
    if s.mix
        .iter()
        .flatten()
        .any(|t| !(0.0..=2.0).contains(&t.gain))
    {
        return Err(bad("track volume must be between 0 and 200 percent"));
    }
    Ok(())
}

async fn estimate_export(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(settings): Json<crate::export::Settings>,
) -> ApiResult<crate::export::Estimate> {
    check_settings(&settings)?;
    let info = export_info(&core, id)?;
    Ok(Json(crate::export::estimate(&info, &settings)))
}

async fn start_export(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(settings): Json<crate::export::Settings>,
) -> ApiResult<serde_json::Value> {
    check_settings(&settings)?;
    let info = export_info(&core, id)?;
    let outputs = crate::export::outputs(&info.segments, settings.output);
    for (segments, part) in &outputs {
        jobs::enqueue(
            &core,
            &jobs::JobKind::Export {
                clip_id: id,
                segments: segments.clone(),
                settings: settings.clone(),
                part: *part,
            },
        )?;
    }
    Ok(Json(serde_json::json!({ "queued": outputs.len() })))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportRow {
    id: i64,
    file_path: String,
    created_at: String,
    exists: bool,
}

async fn list_exports(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<Vec<ExportRow>> {
    Ok(Json(core.db(|c| {
        c.prepare(
            "select id, file_path, created_at from export where clip_id = ?1 order by id desc limit 20",
        )?
        .query_map([id], |r| {
            let path: String = r.get(1)?;
            Ok(ExportRow {
                id: r.get(0)?,
                exists: Path::new(&path).is_file(),
                file_path: path,
                created_at: r.get(2)?,
            })
        })?
        .collect()
    })?))
}

async fn people(State(core): State<AppState>) -> ApiResult<Vec<organize::Person>> {
    Ok(Json(core.with_db(organize::people)?))
}

#[derive(Deserialize)]
struct PersonBody {
    name: Option<String>,
    aliases: Option<Vec<String>>,
}

async fn create_person(
    State(core): State<AppState>,
    Json(b): Json<PersonBody>,
) -> ApiResult<organize::Person> {
    let name = b.name.ok_or_else(|| bad("name is required"))?;
    let aliases = b.aliases.unwrap_or_default();
    Ok(Json(change(&core, |c| {
        organize::create_person(c, &name, &aliases)
    })?))
}

async fn update_person(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<PersonBody>,
) -> ApiResult<organize::Person> {
    Ok(Json(change(&core, |c| {
        organize::update_person(c, id, b.name.as_deref(), b.aliases.as_deref())
    })?))
}

async fn delete_person(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<serde_json::Value> {
    change(&core, |c| organize::delete_person(c, id))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
struct MergeBody {
    into: i64,
}

async fn merge_person(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<MergeBody>,
) -> ApiResult<organize::Person> {
    Ok(Json(change(&core, |c| {
        organize::merge_person(c, id, b.into)
    })?))
}

async fn tags(State(core): State<AppState>) -> ApiResult<Vec<organize::Tag>> {
    Ok(Json(core.with_db(organize::tags)?))
}

#[derive(Deserialize)]
struct TagBody {
    name: String,
}

async fn create_tag(
    State(core): State<AppState>,
    Json(b): Json<TagBody>,
) -> ApiResult<organize::Tag> {
    Ok(Json(change(&core, |c| organize::create_tag(c, &b.name))?))
}

async fn rename_tag(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<TagBody>,
) -> ApiResult<organize::Tag> {
    Ok(Json(change(&core, |c| {
        organize::rename_tag(c, id, &b.name)
    })?))
}

async fn delete_tag(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<serde_json::Value> {
    change(&core, |c| organize::delete_tag(c, id))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Move the files of clips whose game changed. Returns how many kept their
/// old place because a job was using them.
fn sync_files(core: &Core, ids: &[i64]) -> usize {
    ids.iter()
        .filter(|&&id| {
            matches!(
                crate::files::sync_file_name(core, id),
                Ok(crate::files::Synced::Kept(_)) | Err(_)
            )
        })
        .count()
}

async fn rename_game(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<TagBody>,
) -> ApiResult<serde_json::Value> {
    let ids = change(&core, |c| organize::rename_game(c, id, &b.name))?;
    let kept = sync_files(&core, &ids);
    Ok(Json(
        serde_json::json!({ "clips": ids.len(), "filesKept": kept }),
    ))
}

async fn merge_game(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<MergeBody>,
) -> ApiResult<serde_json::Value> {
    let ids = change(&core, |c| organize::merge_game(c, id, b.into))?;
    let kept = sync_files(&core, &ids);
    Ok(Json(
        serde_json::json!({ "clips": ids.len(), "filesKept": kept }),
    ))
}

async fn merge_tag(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<MergeBody>,
) -> ApiResult<organize::Tag> {
    Ok(Json(change(&core, |c| organize::merge_tag(c, id, b.into))?))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    id: i64,
    path: String,
    exists: bool,
    auto_import: bool,
}

async fn sources(State(core): State<AppState>) -> ApiResult<Vec<Source>> {
    Ok(Json(
        core.sources()
            .into_iter()
            .map(|s| Source {
                id: s.id,
                exists: s.path.is_dir(),
                path: s.path.to_string_lossy().into_owned(),
                auto_import: s.auto_import,
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
struct NewSource {
    path: String,
}

fn add_source_path(core: &Core, path: &Path) -> Result<(), ApiError> {
    if !path.is_absolute() {
        return Err(bad("use a full folder path"));
    }
    if !path.is_dir() {
        return Err(bad("folder not found"));
    }
    let lib = std::fs::canonicalize(&core.library.root).unwrap_or(core.library.root.clone());
    let canon = std::fs::canonicalize(path).unwrap_or(path.to_path_buf());
    if canon.starts_with(&lib) || lib.starts_with(&canon) {
        return Err(bad(
            "a source folder cannot contain or be inside the library",
        ));
    }
    let p = path.to_string_lossy().into_owned();
    core.db(|c| c.execute("insert or ignore into source (path) values (?1)", [p]))?;
    core.rescan.notify_one();
    core.emit(Event::Inbox);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourcePatch {
    auto_import: bool,
}

async fn update_source(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<SourcePatch>,
) -> ApiResult<serde_json::Value> {
    let n = core.db(|c| {
        c.execute(
            "update source set auto_import = ?2 where id = ?1",
            rusqlite::params![id, b.auto_import],
        )
    })?;
    if n == 0 {
        return Err(ApiError(StatusCode::NOT_FOUND, "no such folder".into()));
    }
    core.rescan();
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn add_source(
    State(core): State<AppState>,
    Json(body): Json<NewSource>,
) -> ApiResult<serde_json::Value> {
    add_source_path(&core, Path::new(body.path.trim()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn pick_source(State(core): State<AppState>) -> ApiResult<serde_json::Value> {
    let Some(picker) = core.folder_picker.clone() else {
        return Err(ApiError(
            StatusCode::NOT_IMPLEMENTED,
            "no folder dialog here".into(),
        ));
    };
    let picked = tokio::task::spawn_blocking(move || picker("Add a clips folder"))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if let Some(p) = &picked {
        add_source_path(&core, p)?;
    }
    Ok(Json(serde_json::json!({ "added": picked.is_some() })))
}

#[derive(Deserialize)]
struct PickRequest {
    title: String,
}

/// Native folder dialog for any folder choice, such as the library location.
async fn pick_folder(
    State(core): State<AppState>,
    Json(req): Json<PickRequest>,
) -> ApiResult<serde_json::Value> {
    let Some(picker) = core.folder_picker.clone() else {
        return Err(ApiError(
            StatusCode::NOT_IMPLEMENTED,
            "no folder dialog here".into(),
        ));
    };
    let picked = tokio::task::spawn_blocking(move || picker(&req.title))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({
        "path": picked.map(|p| p.to_string_lossy().into_owned())
    })))
}

async fn remove_source(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<serde_json::Value> {
    core.db(|c| c.execute("delete from source where id = ?1", [id]))?;
    core.rescan.notify_one();
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn inbox_list(State(core): State<AppState>) -> Json<Vec<inbox::InboxEntry>> {
    Json(inbox::entries(&core))
}

async fn rescan(State(core): State<AppState>) -> Json<serde_json::Value> {
    core.rescan.notify_one();
    Json(serde_json::json!({ "ok": true }))
}

#[derive(Deserialize)]
struct IgnoreRequest {
    paths: Vec<String>,
    /// False shows the files again.
    ignored: bool,
}

async fn ignore_files(
    State(core): State<AppState>,
    Json(req): Json<IgnoreRequest>,
) -> ApiResult<serde_json::Value> {
    let n = inbox::set_ignored(&core, &req.paths, req.ignored)?;
    Ok(Json(serde_json::json!({ "changed": n })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportRequest {
    paths: Vec<String>,
    /// Move each original to the system trash once its copy is verified.
    #[serde(default)]
    delete_originals: bool,
    /// Import into this game instead of the one the folder names.
    game: Option<String>,
}

/// Queue imports for inbox files. Only paths currently listed as new are
/// accepted, so the API cannot be used to copy arbitrary files.
async fn import(
    State(core): State<AppState>,
    Json(req): Json<ImportRequest>,
) -> ApiResult<serde_json::Value> {
    let listed = inbox::entries(&core);
    let game = match req.game.as_deref() {
        Some(g) => Some(organize::clean_name(g).map_err(|e| bad(e.to_string()))?),
        None => None,
    };
    let mut queued = 0;
    for path in &req.paths {
        let Some(entry) = listed.iter().find(|e| &e.path == path) else {
            return Err(bad(format!("not in the inbox: {path}")));
        };
        if !matches!(
            entry.status,
            inbox::Status::New | inbox::Status::Error | inbox::Status::Missing
        ) {
            continue;
        }
        jobs::record_import(&core, &entry.path, &Ok(None), false);
        jobs::enqueue(
            &core,
            &jobs::JobKind::Import {
                path: entry.path.clone(),
                game: game.clone().unwrap_or_else(|| entry.game.clone()),
                delete_original: req.delete_originals,
                uploaded: false,
            },
        )?;
        queued += 1;
    }
    core.emit(Event::Inbox);
    Ok(Json(serde_json::json!({ "queued": queued })))
}

#[derive(Deserialize)]
struct LocalImport {
    paths: Vec<String>,
    game: String,
}

/// Files dropped on the desktop app, imported by path. Only the desktop
/// shell offers this; a browser can't name files on the server's disk.
async fn import_local(
    State(core): State<AppState>,
    Json(req): Json<LocalImport>,
) -> ApiResult<serde_json::Value> {
    desktop(&core)?;
    let queued = crate::upload::queue_local(&core, &req.paths, &req.game).map_err(bad)?;
    Ok(Json(serde_json::json!({ "queued": queued })))
}

#[derive(Deserialize)]
struct PathQuery {
    path: String,
}

/// Play an inbox file for a preview. Only files the inbox lists are served.
async fn inbox_media(
    State(core): State<AppState>,
    Query(q): Query<PathQuery>,
    req: Request,
) -> Response {
    let listed = core.inbox.read().unwrap().iter().any(|e| e.path == q.path);
    if !listed {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tower::ServiceExt::oneshot(ServeFile::new(&q.path), req).await {
        Ok(r) => r.into_response(),
        Err(e) => match e {},
    }
}

async fn get_settings(State(core): State<AppState>) -> Json<settings::AppSettings> {
    Json(core.with_db(settings::load))
}

async fn put_settings(
    State(core): State<AppState>,
    Json(s): Json<settings::AppSettings>,
) -> ApiResult<settings::AppSettings> {
    settings::validate(&s).map_err(bad)?;
    let old = core.with_db(settings::load);
    if s.start_at_login != old.start_at_login {
        match core.autostart.get() {
            Some(set) => set(s.start_at_login).map_err(bad)?,
            None if s.start_at_login => {
                return Err(bad(
                    "starting at sign-in is only available in the desktop app",
                ))
            }
            None => {}
        }
    }
    core.db(|c| settings::save(c, &s))
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    core.emit(Event::Settings);
    Ok(Json(s))
}

#[derive(Deserialize)]
struct BakeRequest {
    mode: crate::export::CutMode,
}

async fn bake_preview(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(req): Json<BakeRequest>,
) -> ApiResult<bake::BakePreview> {
    bake::preview(&core, id, req.mode)
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e))?
        .map(Json)
        .ok_or(ApiError(StatusCode::NOT_FOUND, "no such clip".into()))
}

async fn start_bake(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    Json(req): Json<BakeRequest>,
) -> ApiResult<serde_json::Value> {
    bake::start(&core, id, req.mode).map_err(bad)?;
    Ok(Json(serde_json::json!({ "queued": 1 })))
}

async fn delete_clip(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<serde_json::Value> {
    let moved = bake::delete_clip(&core, id).map_err(bad)?;
    Ok(Json(serde_json::json!({
        "movedTo": moved.map(|p| p.to_string_lossy().into_owned())
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileQuery {
    name: String,
    game: String,
    modified_ms: Option<i64>,
}

/// One video file sent as the request body, from drag and drop or the file
/// picker. It is staged in the library and imported like an inbox file.
async fn import_file(
    State(core): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<FileQuery>,
    body: axum::body::Body,
) -> ApiResult<serde_json::Value> {
    crate::upload::receive(&core, &q.name, &q.game, q.modified_ms, body)
        .await
        .map_err(bad)?;
    Ok(Json(serde_json::json!({ "queued": 1 })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum LocationMode {
    Move,
    Switch,
}

#[derive(Deserialize)]
struct LocationRequest {
    path: String,
    mode: LocationMode,
}

async fn change_location(
    State(core): State<AppState>,
    Json(req): Json<LocationRequest>,
) -> ApiResult<serde_json::Value> {
    match req.mode {
        LocationMode::Move => crate::relocate::start_move(&core, &req.path).map_err(bad)?,
        LocationMode::Switch => {
            crate::relocate::switch(&core, &req.path).map_err(bad)?;
        }
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn restart(State(core): State<AppState>) -> ApiResult<serde_json::Value> {
    let Some(restart) = core.restart.get().cloned() else {
        return Err(bad("restart the server to apply this"));
    };
    // Answer first; the shell restarts a moment later.
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        restart();
    });
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn job_list(State(core): State<AppState>) -> Json<Vec<jobs::JobView>> {
    Json(jobs::list(&core))
}

async fn jobs_clear(State(core): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "cleared": jobs::clear_finished(&core) }))
}

async fn jobs_cancel_all(State(core): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "cancelled": jobs::cancel_all(&core) }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct About {
    version: &'static str,
    /// First line of `ffmpeg -version`, or why it could not run.
    ffmpeg: String,
    ffmpeg_path: String,
    data_dir: String,
    logs_dir: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateView {
    /// False where this shell can't update itself (browser, Linux for now).
    supported: bool,
    current: &'static str,
    #[serde(flatten)]
    state: crate::app::UpdateState,
}

async fn update_state(State(core): State<AppState>) -> Json<UpdateView> {
    Json(UpdateView {
        supported: core.updater.get().is_some(),
        current: env!("CARGO_PKG_VERSION"),
        state: core.update_state(),
    })
}

fn updater(core: &Core) -> Result<Arc<dyn crate::app::Updater>, ApiError> {
    core.updater.get().cloned().ok_or_else(|| {
        ApiError(
            StatusCode::NOT_IMPLEMENTED,
            "updates are only available in the Windows app".into(),
        )
    })
}

async fn update_check(State(core): State<AppState>) -> ApiResult<serde_json::Value> {
    updater(&core)?.check();
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn update_install(State(core): State<AppState>) -> ApiResult<serde_json::Value> {
    if core.update_state().status != crate::app::UpdateStatus::Available {
        return Err(bad("no update is ready to install"));
    }
    updater(&core)?.install();
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn about(State(core): State<AppState>) -> Json<About> {
    let run = crate::media::command(&core.tools.ffmpeg)
        .arg("-version")
        .output();
    let ffmpeg = match tokio::time::timeout(std::time::Duration::from_secs(5), run).await {
        Ok(Ok(out)) => String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("unknown version")
            .to_string(),
        Ok(Err(e)) => format!("not found: {e}"),
        Err(_) => "did not answer".into(),
    };
    Json(About {
        version: env!("CARGO_PKG_VERSION"),
        ffmpeg,
        ffmpeg_path: core.tools.ffmpeg.to_string_lossy().into_owned(),
        data_dir: core.library.data.to_string_lossy().into_owned(),
        logs_dir: core.library.logs_dir().to_string_lossy().into_owned(),
    })
}

async fn cancel_job(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<serde_json::Value> {
    Ok(Json(serde_json::json!({ "ok": jobs::cancel(&core, id) })))
}

async fn retry_job(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<serde_json::Value> {
    match jobs::retry(&core, id)? {
        Some(job) => Ok(Json(serde_json::json!({ "job": job }))),
        None => Err(bad("only a failed or cancelled job can be retried")),
    }
}

async fn retry_prep(
    State(core): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> ApiResult<serde_json::Value> {
    if !jobs::retry_prep(&core, id)? {
        return Err(ApiError(StatusCode::NOT_FOUND, "no such clip".into()));
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn events(
    State(core): State<AppState>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let stream = BroadcastStream::new(core.events.subscribe()).filter_map(|e| async move {
        // A lagged receiver missed events; tell the UI to refetch everything.
        let name = match e {
            Ok(Event::Jobs) => "jobs",
            Ok(Event::Inbox) => "inbox",
            Ok(Event::Library) => "library",
            Ok(Event::Settings) => "settings",
            Ok(Event::Update) => "update",
            Err(_) => "all",
        };
        // Browsers drop events with no data, so send the name as data too.
        Some(Ok(SseEvent::default().event(name).data(name)))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// A file or folder the UI wants shown or copied, by what it is rather than
/// by path.
#[derive(Deserialize)]
#[serde(tag = "target", rename_all = "camelCase")]
enum FileTarget {
    Clip {
        id: i64,
    },
    Export {
        id: i64,
    },
    Exports,
    Library,
    /// The app's data folder: database, playback cache, logs.
    Data,
    Logs,
}

fn target_path(core: &Core, t: &FileTarget) -> Result<(PathBuf, bool), ApiError> {
    let missing = || ApiError(StatusCode::NOT_FOUND, "the file is gone".into());
    let (path, is_file) = match t {
        FileTarget::Clip { id } => {
            let rel: Option<String> = core.db(|c| {
                c.query_row("select file_path from clip where id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()
            })?;
            (core.library.resolve(&rel.ok_or_else(missing)?), true)
        }
        FileTarget::Export { id } => {
            let p: Option<String> = core.db(|c| {
                c.query_row("select file_path from export where id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()
            })?;
            (PathBuf::from(p.ok_or_else(missing)?), true)
        }
        FileTarget::Exports => (core.library.exports_dir(), false),
        FileTarget::Library => (core.library.root.clone(), false),
        FileTarget::Data => (core.library.data.clone(), false),
        FileTarget::Logs => {
            let dir = core.library.logs_dir();
            let _ = std::fs::create_dir_all(&dir);
            (dir, false)
        }
    };
    if (is_file && !path.is_file()) || (!is_file && !path.is_dir()) {
        return Err(missing());
    }
    Ok((path, is_file))
}

fn desktop(core: &Core) -> Result<Arc<dyn crate::app::Desktop>, ApiError> {
    core.desktop.get().cloned().ok_or(ApiError(
        StatusCode::NOT_IMPLEMENTED,
        "only the desktop app can do this".into(),
    ))
}

async fn reveal(
    State(core): State<AppState>,
    Json(t): Json<FileTarget>,
) -> ApiResult<serde_json::Value> {
    let d = desktop(&core)?;
    let (path, is_file) = target_path(&core, &t)?;
    let res = tokio::task::spawn_blocking(move || {
        if is_file {
            d.reveal(&path)
        } else {
            d.open_folder(&path)
        }
    })
    .await
    .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    res.map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn copy_file(
    State(core): State<AppState>,
    Json(t): Json<FileTarget>,
) -> ApiResult<serde_json::Value> {
    let d = desktop(&core)?;
    let (path, is_file) = target_path(&core, &t)?;
    if !is_file {
        return Err(bad("only a file can be copied"));
    }
    tokio::task::spawn_blocking(move || d.copy_file(&path))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
struct Timing {
    name: String,
    ms: f64,
}

/// The UI reports how long things took; we keep a plain log in the library.
async fn timing(State(core): State<AppState>, Json(t): Json<Timing>) -> Json<serde_json::Value> {
    let name: String = t
        .name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(40)
        .collect();
    let line = format!("{} {} {:.0}ms\n", crate::app::now(), name, t.ms);
    eprint!("timing: {line}");
    let path = core.library.logs_dir().join("timing.log");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = f.write_all(line.as_bytes());
    }
    Json(serde_json::json!({ "ok": true }))
}
