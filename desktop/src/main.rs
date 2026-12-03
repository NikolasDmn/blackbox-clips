//! Desktop shell: starts the core on a random loopback port and opens the UI
//! in a webview. The UI talks to the core over HTTP like it would in a
//! browser; this shell only adds the core address, the token, and a native
//! folder dialog.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{WebviewUrl, WebviewWindowBuilder};

fn arg(name: &str) -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == name {
            return args.next();
        }
    }
    None
}

/// Test clips for the sync spike page: `--fixtures DIR`, else a `fixtures`
/// folder next to the executable if there is one.
fn fixtures_dir() -> Option<PathBuf> {
    if let Some(dir) = arg("--fixtures").or_else(|| arg("--media")) {
        return Some(dir.into());
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("fixtures")))
        .filter(|p| p.is_dir())
}

fn main() {
    let launched_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let library_root = arg("--library")
        .map(PathBuf::from)
        .unwrap_or_else(blackbox_core::library::default_root);
    let library =
        blackbox_core::Library::open(&library_root).expect("cannot create the library folder");
    let picker: blackbox_core::app::FolderPicker = Arc::new(|| {
        rfd::FileDialog::new()
            .set_title("Add a clips folder")
            .pick_folder()
    });
    let core =
        blackbox_core::Core::open(library, blackbox_core::media::Tools::locate(), Some(picker))
            .expect("cannot open the library database");

    let token = blackbox_core::token::generate();
    let listener = blackbox_core::bind_local(0).expect("cannot bind loopback port");
    let addr = listener.local_addr().expect("no local address");

    let mut allowed_origins = vec![
        // Windows (WebView2) and Linux (WebKitGTK) origins of the bundled UI.
        "http://tauri.localhost".to_string(),
        "https://tauri.localhost".to_string(),
        "tauri://localhost".to_string(),
    ];
    if cfg!(debug_assertions) {
        allowed_origins.push("http://localhost:5173".to_string());
    }
    let config = blackbox_core::Config {
        ui_dir: None,
        allowed_origins,
        token: token.clone(),
        fixtures_dir: fixtures_dir(),
    };

    let endpoint = serde_json::json!({
        "base": format!("http://{addr}"),
        "token": token,
        "launchedAtMs": launched_ms,
    });
    let init = format!("window.__BLACKBOX__ = {endpoint};");

    tauri::Builder::default()
        .setup(move |app| {
            tauri::async_runtime::spawn(async move {
                core.start(2);
                if let Err(e) = blackbox_core::serve(listener, core, config).await {
                    eprintln!("core server stopped: {e}");
                }
            });
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Blackbox Clips")
                .inner_size(1440.0, 900.0)
                .min_inner_size(960.0, 600.0)
                .initialization_script(&init)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Blackbox Clips");
}
