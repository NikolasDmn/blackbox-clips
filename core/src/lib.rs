//! Blackbox Clips core: owns state and media work, and serves it to the UI over
//! HTTP. The desktop shell and the server binary are thin wrappers around this.

pub mod app;
pub mod bake;
pub mod copy;
pub mod db;
pub mod edit;
pub mod export;
pub mod files;
pub mod inbox;
pub mod jobs;
pub mod library;
pub mod media;
pub mod organize;
pub mod presets;
pub mod recorded;
pub mod relocate;
pub mod repair;
pub mod server;
pub mod settings;
pub mod token;
pub mod trash;
pub mod upload;
pub mod waveform;

pub use app::Core;
pub use library::Library;
pub use server::{bind_local, router, serve, Config};
