//! Tauri, compiled for the platform's web view.
//!
//! Tauri is generic over its web view, so the crate that first names one compiles the event
//! loop and all of Tauri's own commands. That is this crate: it seldom changes, and the app
//! crate, which changes all the time, links the result.

use tauri::{AppHandle, Builder, Context, RunEvent, Wry};

pub fn builder() -> Builder<Wry> {
    Builder::default()
}

/// Runs the app until it exits.
pub fn run(
    builder: Builder<Wry>,
    context: Context<Wry>,
    on_event: Box<dyn FnMut(&AppHandle, RunEvent)>,
) {
    builder
        .build(context)
        .expect("error while running tauri application")
        .run(on_event);
}
