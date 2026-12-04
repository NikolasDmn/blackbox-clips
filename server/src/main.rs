//! Serves the core and the built UI to a normal browser. This is the Docker
//! shell later, and the browser fallback now.
//!
//! Usage: blackbox-server [--library DIR] [--data DIR] [--ui DIR | --no-ui] [--fixtures DIR]
//!                        [--port N] [--allow-origin URL]...

use std::path::PathBuf;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let mut library: Option<PathBuf> = None;
    let mut data = blackbox_core::library::data_base();
    let mut ui = Some(PathBuf::from("ui/dist"));
    let mut fixtures = None;
    let mut port = 0u16;
    let mut origins = Vec::new();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .unwrap_or_else(|| usage(&format!("{arg} needs a value")))
        };
        match arg.as_str() {
            "--library" => library = Some(value().into()),
            "--data" => data = value().into(),
            "--ui" => ui = Some(value().into()),
            "--no-ui" => ui = None,
            "--fixtures" | "--media" => fixtures = Some(PathBuf::from(value())),
            "--port" => port = value().parse().unwrap_or_else(|_| usage("bad --port")),
            "--allow-origin" => origins.push(value()),
            _ => usage(&format!("unknown argument {arg}")),
        }
    }

    let library = match library {
        Some(dir) => blackbox_core::Library::open_in(dir, &data)?,
        None => blackbox_core::library::open_default_in(&data)?,
    };
    let _lock = library.lock().unwrap_or_else(|e| {
        eprintln!("{e}: {}", library.root.display());
        std::process::exit(1)
    });
    let core = blackbox_core::Core::open(library, blackbox_core::media::Tools::locate(), None)
        .map_err(std::io::Error::other)?;
    core.start(2);

    let token = blackbox_core::token::generate();
    let listener = blackbox_core::bind_local(port)?;
    let addr = listener.local_addr()?;
    println!("Library: {}", core.library.root.display());
    println!("Data: {}", core.library.data.display());
    println!("Blackbox Clips core on http://{addr}/?t={token}");

    let config = blackbox_core::Config {
        ui_dir: ui,
        allowed_origins: origins,
        token,
        fixtures_dir: fixtures,
    };
    blackbox_core::serve(listener, core, config).await
}

fn usage(msg: &str) -> ! {
    eprintln!(
        "{msg}\nusage: blackbox-server [--library DIR] [--data DIR] [--ui DIR | --no-ui] [--fixtures DIR] [--port N] [--allow-origin URL]..."
    );
    std::process::exit(2)
}
