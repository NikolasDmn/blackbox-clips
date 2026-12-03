//! Serves the core and the built UI to a normal browser. This is the Docker
//! shell later, and for the M0 spike it is the browser fallback.
//!
//! Usage: blackbox-server [--media DIR] [--ui DIR] [--port N] [--allow-origin URL]...

use std::path::PathBuf;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let mut media = PathBuf::from("fixtures");
    let mut ui = Some(PathBuf::from("ui/dist"));
    let mut port = 0u16;
    let mut origins = Vec::new();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .unwrap_or_else(|| usage(&format!("{arg} needs a value")))
        };
        match arg.as_str() {
            "--media" => media = value().into(),
            "--ui" => ui = Some(value().into()),
            "--no-ui" => ui = None,
            "--port" => port = value().parse().unwrap_or_else(|_| usage("bad --port")),
            "--allow-origin" => origins.push(value()),
            _ => usage(&format!("unknown argument {arg}")),
        }
    }

    let token = blackbox_core::token::generate();
    let listener = blackbox_core::bind_local(port)?;
    let addr = listener.local_addr()?;
    println!("Blackbox Clips core on http://{addr}/?t={token}");

    let config = blackbox_core::Config {
        media_dir: media,
        ui_dir: ui,
        allowed_origins: origins,
        token,
    };
    blackbox_core::serve(listener, config).await
}

fn usage(msg: &str) -> ! {
    eprintln!("{msg}\nusage: blackbox-server [--media DIR] [--ui DIR | --no-ui] [--port N] [--allow-origin URL]...");
    std::process::exit(2)
}
