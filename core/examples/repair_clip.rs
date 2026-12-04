//! Run the AV1 index repair on one file: `repair_clip <in.mp4> <out.mp4>`.
use std::path::Path;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let tools = blackbox_core::media::Tools::locate();
    let src = Path::new(&args[1]);
    let info = blackbox_core::media::probe(&tools, src)
        .await
        .expect("probe");
    println!("may help: {}", blackbox_core::repair::may_help(&info));
    blackbox_core::repair::rebuild(&tools, src, &info, Path::new(&args[2]), || false)
        .await
        .expect("rebuild");
}
