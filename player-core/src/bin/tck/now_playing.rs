//! Answers one question about the rules of the current-track API.
use funkot_player_core::{
    current_track_api::{classify, listen_address},
    now_playing::{display_metadata, TrackText},
    wire::NowPlayingQuery,
};
use serde_json::{json, Value};
use std::path::Path;

pub fn answer(query: NowPlayingQuery) -> Value {
    match query {
        NowPlayingQuery::Metadata {
            path,
            title,
            artist,
        } => {
            let (title, artist) = display_metadata(Path::new(&path), &TrackText { title, artist });
            json!({"title": title, "artist": artist})
        }
        NowPlayingQuery::Port { setting } => {
            let address = listen_address(setting.as_deref()).ok().flatten();
            json!({"listen": address.map(|address| address.to_string())})
        }
        NowPlayingQuery::Request { port, bytes } => {
            json!({"status": classify(&bytes, port.get()).status()})
        }
    }
}
