//! Blackbox Clips core: owns state and media work, and serves it to the UI over
//! HTTP. The desktop shell and the server binary are thin wrappers around this.

pub mod server;
pub mod token;

pub use server::{bind_local, router, serve, Config};
