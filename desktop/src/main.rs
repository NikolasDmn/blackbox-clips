//! Desktop shell: starts the core on a random loopback port and opens the UI
//! in a webview. The UI talks to the core over HTTP like it would in a
//! browser; this shell only adds the core address, the token, and a native
//! folder dialog.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::WindowEvent;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt;

/// Set once the tray icon exists; closing the window then hides it.
static IN_TRAY: AtomicBool = AtomicBool::new(false);

/// Passed by the sign-in entry: start with the window hidden in the tray.
const BACKGROUND: &str = "--background";

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Blackbox Clips", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut builder = TrayIconBuilder::new()
        .tooltip("Blackbox Clips")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" => show_main(app),
            "quit" if may_quit(&app.state::<Arc<blackbox_core::Core>>()) => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// File manager and clipboard actions for the core.
struct DesktopFiles {
    /// On Linux the clipboard only holds data while its owner lives.
    clipboard: std::sync::Mutex<Option<arboard::Clipboard>>,
}

impl blackbox_core::app::Desktop for DesktopFiles {
    fn reveal(&self, path: &std::path::Path) -> Result<(), String> {
        tauri_plugin_opener::reveal_item_in_dir(path).map_err(|e| e.to_string())
    }

    fn open_folder(&self, path: &std::path::Path) -> Result<(), String> {
        tauri_plugin_opener::open_path(path, None::<&str>).map_err(|e| e.to_string())
    }

    fn copy_file(&self, path: &std::path::Path) -> Result<(), String> {
        let mut slot = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        slot.as_mut()
            .expect("clipboard set above")
            .set()
            .file_list(&[path])
            .map_err(|e| e.to_string())
    }
}

/// Stop with a message the user can see. Release builds have no console, so
/// without this a failed start looks like the app never opened.
fn fail(what: &str, err: impl std::fmt::Display) -> ! {
    eprintln!("{what}: {err}");
    rfd::MessageDialog::new()
        .set_title("Blackbox Clips could not start")
        .set_description(format!("{what}.\n\n{err}"))
        .set_level(rfd::MessageLevel::Error)
        .show();
    std::process::exit(1);
}

/// Ask before quitting while jobs run. True means go ahead.
fn may_quit(core: &blackbox_core::Core) -> bool {
    let n = blackbox_core::jobs::active_count(core);
    if n == 0 {
        return true;
    }
    let jobs = if n == 1 {
        "1 job is".to_string()
    } else {
        format!("{n} jobs are")
    };
    rfd::MessageDialog::new()
        .set_title("Quit Blackbox Clips?")
        .set_description(format!(
            "{jobs} still running, such as imports or exports. Quitting stops them, \
             and they start again from the beginning next time."
        ))
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            "Quit".into(),
            "Keep running".into(),
        ))
        .show()
        == rfd::MessageDialogResult::Custom("Quit".into())
}

/// Tell the page about files dragged over the window. It shows the drop
/// overlay and, on drop, the import dialog with the files' paths.
fn to_page(window: &tauri::Window, event: &tauri::DragDropEvent) {
    let js = match event {
        tauri::DragDropEvent::Enter { .. } => "window.__blackboxDrag?.(true)".to_string(),
        tauri::DragDropEvent::Leave => "window.__blackboxDrag?.(false)".to_string(),
        tauri::DragDropEvent::Drop { paths, .. } => {
            let paths: Vec<String> = paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            format!(
                "window.__blackboxDrop?.({})",
                serde_json::to_string(&paths).unwrap_or_else(|_| "[]".into())
            )
        }
        _ => return,
    };
    if let Some(w) = window.app_handle().get_webview_window("main") {
        let _ = w.eval(js);
    }
}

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
    let library = match arg("--library") {
        Some(dir) => blackbox_core::Library::open(PathBuf::from(dir)),
        None => blackbox_core::library::open_default(),
    }
    .unwrap_or_else(|e| fail("The library folder could not be opened", e));
    // Take the library before the core touches it. If another copy of the
    // app has it, hand over to that one: the single-instance plugin shows its
    // window and ends this process.
    let lock = match library.lock() {
        Ok(lock) => lock,
        Err(e) => {
            let _ = tauri::Builder::default()
                .plugin(tauri_plugin_single_instance::init(|app, _, _| {
                    show_main(app)
                }))
                .run(tauri::generate_context!());
            rfd::MessageDialog::new()
                .set_title("Blackbox Clips")
                .set_description(e.to_string())
                .set_level(rfd::MessageLevel::Error)
                .show();
            std::process::exit(1);
        }
    };
    let picker: blackbox_core::app::FolderPicker =
        Arc::new(|title: &str| rfd::FileDialog::new().set_title(title).pick_folder());
    let core =
        blackbox_core::Core::open(library, blackbox_core::media::Tools::locate(), Some(picker))
            .unwrap_or_else(|e| fail("The library database could not be opened", e));

    let token = blackbox_core::token::generate();
    let listener = blackbox_core::bind_local(0)
        .unwrap_or_else(|e| fail("The app could not open its local connection", e));
    let addr = listener
        .local_addr()
        .unwrap_or_else(|e| fail("The app could not open its local connection", e));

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

    let background = std::env::args().any(|a| a == BACKGROUND);
    tauri::Builder::default()
        // Must come first: a second launch shows this window and exits.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_main(app)
        }))
        // Reopen at the size and place the window was closed at. Visibility
        // is left alone so a sign-in start stays in the tray.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        - tauri_plugin_window_state::StateFlags::VISIBLE,
                )
                .build(),
        )
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg(BACKGROUND)
                .build(),
        )
        .setup(move |app| {
            // Held for the life of the app.
            app.manage(lock);
            app.manage(core.clone());
            // Start at sign-in is a setting in the core; the shell carries it
            // out. Re-apply it on every start so the entry follows the app if
            // it was moved or reinstalled.
            let handle = app.handle().clone();
            let wanted = core.with_db(blackbox_core::settings::load).start_at_login;
            let launcher = app.autolaunch();
            let synced = if wanted {
                launcher.enable()
            } else if launcher.is_enabled().unwrap_or(false) {
                launcher.disable()
            } else {
                Ok(())
            };
            if let Err(e) = synced {
                eprintln!("cannot update start at sign-in: {e}");
            }
            let restart_handle = app.handle().clone();
            let _ = core.restart.set(Arc::new(move || restart_handle.restart()));
            let _ = core.desktop.set(Arc::new(DesktopFiles {
                clipboard: std::sync::Mutex::new(None),
            }));
            let _ = core.autostart.set(Arc::new(move |on| {
                let l = handle.autolaunch();
                if on { l.enable() } else { l.disable() }.map_err(|e| e.to_string())
            }));

            tauri::async_runtime::spawn(async move {
                core.start(2);
                if let Err(e) = blackbox_core::serve(listener, core, config).await {
                    eprintln!("core server stopped: {e}");
                }
            });
            // First start: fit the screen. 1440x900 is larger than a 1080p
            // screen at 150 percent scaling.
            let (w, h) = app
                .primary_monitor()
                .ok()
                .flatten()
                .map(|m| {
                    let area = m.work_area().size.to_logical::<f64>(m.scale_factor());
                    (
                        (area.width * 0.9).clamp(800.0, 1440.0),
                        (area.height * 0.9).clamp(520.0, 900.0),
                    )
                })
                .unwrap_or((1440.0, 900.0));
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Blackbox Clips")
                .inner_size(w, h)
                .min_inner_size(800.0, 520.0)
                .center()
                .initialization_script(&init)
                .visible(!background)
                // Dropped files come in as paths (see on_window_event), so
                // they are imported from where they are, with no upload.
                .build()?;
            // With start at sign-in on, the app lives in the tray however it
            // was started, and closing the window keeps it there. Off, there
            // is no tray and closing quits. A tray that can't be made (some
            // Linux desktops) means closing quits too.
            if wanted || background {
                match tray(app) {
                    Ok(()) => IN_TRAY.store(true, Ordering::Relaxed),
                    Err(e) => {
                        eprintln!("no tray icon: {e}");
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                        }
                    }
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(drop) = event {
                to_page(window, drop);
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() != "main" {
                    return;
                }
                if IN_TRAY.load(Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                } else if !may_quit(&window.state::<Arc<blackbox_core::Core>>()) {
                    api.prevent_close();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Blackbox Clips");
}
