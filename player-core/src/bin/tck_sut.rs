#[path = "tck/control.rs"]
mod control;
#[path = "tck/feedback.rs"]
mod feedback;
#[path = "tck/import.rs"]
mod import;
#[path = "tck/now_playing.rs"]
mod now_playing;
#[path = "tck/persistence.rs"]
mod persistence;
#[path = "tck/progress.rs"]
mod progress;
#[path = "tck/tags.rs"]
mod tags;
use funkot_player_core::audio_power::{FadeSignal, StreamErrorMark};
use funkot_player_core::engine_observation::{EngineObservation, EngineSnapshot};
use funkot_player_core::output_guard;
use funkot_player_core::playback_diagnostics::PlaybackDiagnostics;
use funkot_player_core::render_step::{record_event, RenderSource, RenderStep};
use funkot_player_core::wire::{
    HandshakeResponse, Operation, PullRequest, Request, ShutdownResponse, SPEC_EDITION,
    WIRE_VERSION,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

struct Samples<'a> {
    bits: &'a [u32],
    cursor: usize,
}

impl RenderSource for Samples<'_> {
    type Events = ();
    fn poll_events(&mut self, _: usize) {}
    fn position(&self) -> u64 {
        (self.cursor / 2) as u64
    }
    fn main_snapshot(&self) -> Option<EngineSnapshot> {
        Some(EngineSnapshot {
            current: Some(0),
            finished: false,
        })
    }
    fn render(&mut self, out: &mut [f32]) -> usize {
        for sample in out.iter_mut() {
            *sample = f32::from_bits(self.bits[self.cursor]);
            self.cursor += 1;
        }
        out.len() / 2
    }
}

// One request simulates one fresh stream, preserving both envelopes across pulls.
fn pull(req: PullRequest) -> Value {
    let rate = req.sample_rate.get();
    let source = Mutex::new(Samples {
        bits: &req.samples,
        cursor: 0,
    });
    let diagnostics = Arc::new(PlaybackDiagnostics::new());
    let fade = FadeSignal::new();
    let mut step = RenderStep::new(
        rate,
        &fade,
        Arc::new(AtomicBool::new(req.paused)),
        Arc::new(EngineObservation::new(None, false)),
        Arc::clone(&diagnostics),
    );
    let errors = StreamErrorMark::new();
    let ticks = AtomicU64::new(0);
    let dropped = AtomicU64::new(0);
    let (events, recorded) = mpsc::sync_channel(1);
    let mut callback = output_guard::guarded(rate, |out, _: &()| {
        let tick = RenderStep::begin(&errors, &ticks);
        step.pull(&source, out, |_, _, _| {
            record_event(&events, &dropped, tick)
        });
    });
    let _contention = req.lock_miss.then(|| source.lock().unwrap());
    // Pre-fill with a finite, in-range, non-zero value so a missing silence fill
    // on an early return is NOT masked by output_guard turning NaN into 0.0.
    let mut out = vec![0.25_f32; req.samples.len()];
    for chunk in out.chunks_mut((req.frames.get() as usize).saturating_mul(2)) {
        callback(chunk, &());
        let _ = recorded.try_recv();
    }
    let stats = diagnostics.read().unwrap();
    json!({"type":"res", "id":req.id, "ok":true,
        "samples":out.into_iter().map(f32::to_bits).collect::<Vec<_>>(),
        "render_lock_misses":stats.render_lock_misses,
        "render_lock_missed_frames":stats.render_lock_missed_frames,
        "events_dropped":dropped.load(Ordering::Relaxed)})
}

fn serve(mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    let mut control = control::Supervisor::default();
    let mut tags = None;
    let mut feedback = None;
    let mut import = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let frame: Value = serde_json::from_slice(&line).unwrap_or(Value::Null);
        let id = frame["id"].as_str().unwrap_or_default();
        let operation = match Request::deserialize(&frame) {
            Ok(Request::Req(op)) if !id.is_empty() => Some(op),
            _ => None,
        };
        let shutdown = matches!(operation, Some(Operation::Shutdown(_)));
        match operation {
            Some(Operation::Handshake(req)) if req.wire_version == WIRE_VERSION => {
                serde_json::to_writer(
                    &mut output,
                    &HandshakeResponse {
                        id: req.id,
                        ok: true,
                        wire_version: WIRE_VERSION,
                        spec_edition: SPEC_EDITION,
                        sut_name: env!("CARGO_BIN_NAME"),
                        capabilities: &[
                            "handshake",
                            "audio",
                            "persistence",
                            "control",
                            "tags",
                            "history",
                            "feedback",
                            "now_playing",
                            "labeling",
                            "import",
                        ],
                    },
                )?;
            }
            Some(Operation::Handshake(req)) => {
                serde_json::to_writer(
                    &mut output,
                    &json!({
                        "type": "res", "id": req.id, "ok": false, "wire_version": WIRE_VERSION,
                        "error": {"code": "unsupported_wire_version", "message": "supported wire_version is 1"}
                    }),
                )?;
            }
            Some(Operation::Control(req)) if !req.run_id.is_empty() => {
                control.request(req, &mut output)?;
            }
            Some(Operation::Progress(req)) => {
                let results = req
                    .inputs
                    .into_iter()
                    .map(progress::evaluate)
                    .collect::<Result<Vec<_>, _>>();
                let reply = match results {
                    Ok(results) => json!({"type":"res","id":req.id,"ok":true,"results":results}),
                    Err(e) => {
                        json!({"type":"res","id":req.id,"ok":false,"error":{"code":"invalid_request","message":e.to_string()}})
                    }
                };
                serde_json::to_writer(&mut output, &reply)?;
            }
            Some(Operation::Persistence(req)) => {
                let reply = match persistence::exercise(&req) {
                    Ok(observed) => json!({"type":"res","id":req.id,"ok":true,"observed":observed}),
                    Err(e) => {
                        json!({"type":"res","id":req.id,"ok":false,"error":{"code":"invalid_request","message":e.to_string()}})
                    }
                };
                serde_json::to_writer(&mut output, &reply)?;
            }
            Some(Operation::Feedback(req)) => {
                let reply = match feedback::step(&mut feedback, req.command) {
                    Ok(mut reply) => {
                        reply["type"] = json!("res");
                        reply["id"] = json!(req.id);
                        reply["ok"] = json!(true);
                        reply
                    }
                    Err(e) => {
                        json!({"type":"res","id":req.id,"ok":false,"error":{"code":"invalid_request","message":e.to_string()}})
                    }
                };
                serde_json::to_writer(&mut output, &reply)?;
            }
            Some(Operation::Import(req)) => {
                let reply = match import::step(&mut import, req.command) {
                    Ok(mut reply) => {
                        reply["type"] = json!("res");
                        reply["id"] = json!(req.id);
                        reply["ok"] = json!(true);
                        reply
                    }
                    Err(e) => {
                        json!({"type":"res","id":req.id,"ok":false,"error":{"code":"invalid_request","message":e.to_string()}})
                    }
                };
                serde_json::to_writer(&mut output, &reply)?;
            }
            Some(Operation::Tags(req)) => {
                let reply = match tags::step(&mut tags, req.command) {
                    Ok(mut reply) => {
                        reply["type"] = json!("res");
                        reply["id"] = json!(req.id);
                        reply["ok"] = json!(true);
                        reply
                    }
                    Err(e) => {
                        json!({"type":"res","id":req.id,"ok":false,"error":{"code":"invalid_request","message":e.to_string()}})
                    }
                };
                serde_json::to_writer(&mut output, &reply)?;
            }
            Some(Operation::NowPlaying(req)) => {
                serde_json::to_writer(
                    &mut output,
                    &json!({"type":"res","id":req.id,"ok":true,"result":now_playing::answer(req.query)}),
                )?;
            }
            Some(Operation::Seal(req)) => {
                let samples: Vec<_> = req
                    .samples
                    .into_iter()
                    .map(|bits| output_guard::seal(f32::from_bits(bits)).to_bits())
                    .collect();
                serde_json::to_writer(
                    &mut output,
                    &json!({"type":"res", "id":req.id, "ok":true, "samples":samples}),
                )?;
            }
            Some(Operation::Pull(req)) if req.samples.len().is_multiple_of(2) => {
                serde_json::to_writer(&mut output, &pull(req))?;
            }
            Some(Operation::Shutdown(req)) => {
                serde_json::to_writer(
                    &mut output,
                    &ShutdownResponse {
                        id: req.id,
                        ok: true,
                    },
                )?;
            }
            None | Some(Operation::Control(_)) | Some(Operation::Pull(_)) => {
                serde_json::to_writer(
                    &mut output,
                    &json!({
                        "type": "res", "id": id, "ok": false,
                        "error": {"code": "invalid_request", "message": "invalid operation or request fields"}
                    }),
                )?;
            }
        }
        output.write_all(b"\n")?;
        output.flush()?;
        if shutdown {
            return Ok(());
        }
    }
}

fn main() -> io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--control-worker") {
        return control::worker();
    }
    if std::env::args().nth(1).as_deref() == Some("--hold-history-lock") {
        let dir = std::env::args().nth(2).ok_or(io::ErrorKind::NotFound)?;
        control::hold_history_lock(dir.into());
        return Ok(());
    }
    if let Some(scenario) = std::env::args()
        .nth(1)
        .filter(|arg| arg == "--crash-at")
        .and_then(|_| std::env::args().nth(2))
    {
        persistence::crash_child(&scenario);
    }
    serve(io::stdin().lock(), io::stdout().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_do_not_terminate_the_stream_and_shutdown_stops_it() {
        let input = r#"bad json
{"type":"req","id":"u","op":"unknown"}
{"type":"res","id":"r","op":"shutdown"}
{"type":"req","id":"","op":"shutdown"}
{"type":"req","id":"extra","op":"shutdown","wire_version":1}
{"type":"req","id":"v","op":"handshake","wire_version":2}
{"type":"req","id":"接続","op":"handshake","wire_version":1}
{"type":"req","id":"s","op":"shutdown"}
{"type":"req","id":"ignored","op":"shutdown"}
"#;
        let mut output = Vec::new();
        serve(input.as_bytes(), &mut output).unwrap();
        let replies: Vec<Value> = output
            .as_slice()
            .lines()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect();
        assert_eq!(replies.len(), 8);
        for (reply, id) in replies.iter().zip(["", "u", "r", "", "extra"]) {
            assert_eq!(reply["id"], id);
            assert_eq!(reply["ok"], false);
            assert_eq!(reply["error"]["code"], "invalid_request");
        }
        assert_eq!(
            replies[5],
            json!({
                "type":"res","id":"v","ok":false,"wire_version":1,
                "error":{"code":"unsupported_wire_version","message":"supported wire_version is 1"}
            })
        );
        assert_eq!(
            replies[6],
            json!({
                "type":"res","id":"接続","ok":true,"wire_version":1,"spec_edition":"1.1.0",
                "sut_name":"funkot-player-tck-sut","capabilities":["handshake","audio","persistence","control","tags","history","feedback","now_playing","labeling","import"]
            })
        );
        assert_eq!(replies[7], json!({"type":"res","id":"s","ok":true}));
    }
}
