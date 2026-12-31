use funkot_player_core::{playback_recovery as r, playlist_progress as p, queue_progress as q};
use serde::Deserialize;
use serde_json::{json, Value};

type Claim = ((u8, u64, u8), usize, bool, bool);

#[derive(Deserialize)]
#[serde(tag = "domain", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Playlist {
        target: Option<(u8, u64, u8)>,
        before: (bool, bool),
        claim: Option<Claim>,
        event: Observation,
    },
    Queue {
        target: u64,
        present: bool,
        event: Event,
    },
    Legacy {
        queue: Option<Vec<u8>>,
        catalog: Option<Vec<u8>>,
    },
    Identity {
        normal: bool,
        existing: Option<u8>,
        matching: Option<u8>,
        created: u8,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Observation {
    Started(usize),
    Current(usize),
    Failed(usize, bool),
    Unavailable((u8, u64, u8), bool),
    Passive,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Event {
    Add(u64),
    Fill(u64, bool, bool, bool),
    Delete(u64),
    Disabled(u64),
    PreparationFailed(u64, bool),
    Started(u64, bool),
    Reserve(u64),
    Reject(u64),
    Reorder,
    Passive,
}

fn occurrence((playlist, run, entry): (u8, u64, u8)) -> p::Occurrence<u8> {
    p::Occurrence {
        playlist,
        run,
        entry,
    }
}

pub fn evaluate(value: Value) -> serde_json::Result<Value> {
    Ok(match serde_json::from_value(value)? {
        Input::Playlist {
            target,
            before: (consumed, failed),
            claim,
            event,
        } => {
            let claim = claim.map(|(id, index, live, cancelled)| p::Claim {
                occurrence: occurrence(id),
                index,
                live,
                cancelled,
            });
            let event = match event {
                Observation::Started(i) => p::Observation::Started(i),
                Observation::Current(i) => p::Observation::Current(i),
                Observation::Failed(index, reason_present) => p::Observation::Failed {
                    index,
                    reason_present,
                },
                Observation::Unavailable(id, reason_present) => p::Observation::Unavailable {
                    occurrence: occurrence(id),
                    reason_present,
                },
                Observation::Passive => p::Observation::Passive,
            };
            let update = p::observe(
                target.map(occurrence),
                p::Progress { consumed, failed },
                claim,
                event,
            );
            json!([
                update.progress.consumed,
                update.progress.failed,
                update.accepted.map(|cause| match cause {
                    p::Cause::Started => "started",
                    p::Cause::Failed => "failed",
                })
            ])
        }
        Input::Queue {
            target,
            present,
            event,
        } => {
            let event = match event {
                Event::Add(id) => q::Event::UserAdd(id),
                Event::Fill(entry, source_request, unreserved_usable, admitted) => {
                    q::Event::AutomaticFill {
                        entry,
                        source_request,
                        unreserved_usable,
                        admitted,
                    }
                }
                Event::Delete(id) => q::Event::UserDelete(id),
                Event::Disabled(id) => q::Event::AdmissionDisabled(id),
                Event::PreparationFailed(entry, automatic) => {
                    q::Event::PreparationFailed { entry, automatic }
                }
                Event::Started(entry, accepted) => q::Event::PlaybackStarted { entry, accepted },
                Event::Reserve(id) => q::Event::Reserve(id),
                Event::Reject(id) => q::Event::Reject(id),
                Event::Reorder => q::Event::Reorder,
                Event::Passive => q::Event::Passive,
            };
            let update = q::transition(target, present, event);
            json!([update.present, update.accepted.is_some()])
        }
        Input::Legacy { queue, catalog } => json!(match r::classify_legacy_normal(
            queue.as_deref(),
            catalog.as_deref()
        ) {
            r::LegacyNormalImport::KeepQueue => "queue",
            r::LegacyNormalImport::UseCatalog => "catalog",
            r::LegacyNormalImport::Conflict => "conflict",
        }),
        Input::Identity {
            normal,
            existing,
            matching,
            created,
        } => {
            let mut calls = 0;
            let (action, id) = match r::restore_missing_current_identity(
                normal,
                existing.as_ref(),
                matching,
                || {
                    calls += 1;
                    created
                },
            ) {
                r::IdentityRestoration::Preserve => ("preserve", existing),
                r::IdentityRestoration::Reuse(id) => ("reuse", Some(id)),
                r::IdentityRestoration::Create(id) => ("create", Some(id)),
            };
            json!([action, id, calls])
        }
    })
}
