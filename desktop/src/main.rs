//! Desktop shell: starts the core on a random loopback port and opens the UI
//! in a webview. The UI talks to the core over HTTP like it would in a
//! browser; the only thing this shell adds is the core address and token.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use tauri::{WebviewUrl, WebviewWindowBuilder};

/// Clip bundles for the spike: `--media DIR`, else `BLACKBOX_MEDIA`, else a
/// `fixtures` folder next to the executable.
fn media_dir() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--media" {
            if let Some(dir) = args.next() {
                return dir.into();
            }
        }
    }
    if let Some(dir) = std::env::var_os("BLACKBOX_MEDIA") {
        return dir.into();
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("fixtures")))
        .unwrap_or_else(|| "fixtures".into())
}

fn main() {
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
        media_dir: media_dir(),
        ui_dir: None,
        allowed_origins,
        token: token.clone(),
    };

    let endpoint = serde_json::json!({ "base": format!("http://{addr}"), "token": token });
    let init = format!("window.__BLACKBOX__ = {endpoint};");

    tauri::Builder::default()
        .setup(move |app| {
            tauri::async_runtime::spawn(async move {
                if let Err(e) = blackbox_core::serve(listener, config).await {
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
