//! Player logic shared by the application and the headless TCK.

pub mod audio_power;
pub mod control_core;
pub mod current_track_api;
pub mod engine_observation;
pub mod history_core;
pub mod import_core;
pub mod labeling;
pub mod library_core;
pub mod now_playing;
pub mod output_guard;
pub mod playback_diagnostics;
pub mod playback_recovery;
pub mod playback_state;
pub mod playlist_progress;
pub mod playlists;
pub mod queue;
pub mod queue_progress;
pub mod render_step;
pub mod store;
pub mod supply_queue;
pub mod tag_core;
pub mod transport_fade;

pub mod ports {
    pub mod driving {
        pub mod library;
        pub mod observation;
        pub mod source_order;
        pub mod transport;
    }

    pub mod driven {
        pub mod audio_out;
        pub mod core_engine;
        pub mod core_media;
        pub mod execution;
        pub mod history;
        pub mod media_files;
        pub mod media_session;
        pub mod persistence;
        pub mod tag_store;
        pub mod time;
    }
}

pub mod wire {
    use serde::{Deserialize, Serialize};
    use serde_json::{Map, Value};

    pub const WIRE_VERSION: u64 = 1;
    pub const SPEC_EDITION: &str = "1.1.0";

    #[derive(Debug, Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Request {
        Req(Operation),
    }

    #[derive(Debug, Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case")]
    pub enum Operation {
        Handshake(HandshakeRequest),
        Progress(ProgressRequest),
        Persistence(PersistenceRequest),
        Seal(SealRequest),
        Pull(PullRequest),
        Control(ControlRequest),
        Tags(TagsRequest),
        Feedback(FeedbackRequest),
        NowPlaying(NowPlayingRequest),
        Import(ImportRequest),
        Shutdown(ShutdownRequest),
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct ProgressRequest {
        pub id: String,
        pub inputs: Vec<Value>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct PersistenceRequest {
        pub id: String,
        pub scenario: String,
        pub files: std::collections::BTreeMap<String, String>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct HandshakeRequest {
        pub id: String,
        pub wire_version: u64,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct SealRequest {
        pub id: String,
        pub samples: Vec<u32>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct PullRequest {
        pub id: String,
        pub sample_rate: std::num::NonZeroU32,
        pub frames: std::num::NonZeroU32,
        pub lock_miss: bool,
        pub paused: bool,
        pub samples: Vec<u32>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct TagsRequest {
        pub id: String,
        pub command: TagsCommand,
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct FeedbackRequest {
        pub id: String,
        pub command: FeedbackCommand,
    }
    #[derive(Debug, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
    pub enum FeedbackCommand {
        Install {
            files: std::collections::BTreeMap<String, String>,
        },
        Export {},
        Fault {
            step: Option<FeedbackFault>,
        },
        Observe {},
    }
    #[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    pub enum FeedbackFault {
        Write,
    }
    #[derive(Debug, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
    pub enum TagsCommand {
        Open {},
        Observe {},
        Clock { year: u16 },
        Publish { tracks: Vec<TagsTrack> },
        Write { file: String, text: Option<String> },
        Replace { path: String, text: Option<String> },
        Fault { step: Option<TagsFault> },
        Edit(crate::tag_core::UpdateRequest),
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct TagsTrack {
        pub path: String,
        pub hash: Option<String>,
        pub metadata: TagsMetadata,
        pub genres: Vec<String>,
        pub years: Vec<TagsYear>,
    }
    #[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    pub enum TagsMetadata {
        Ready,
        Pending,
        Error,
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct TagsYear {
        pub semantic: crate::tag_core::year::YearSemantic,
        pub value: String,
    }
    #[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    pub enum TagsFault {
        Lock,
        Read,
        Backup,
        Write,
        Replace,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct NowPlayingRequest {
        pub id: String,
        pub query: NowPlayingQuery,
    }
    #[derive(Debug, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
    pub enum NowPlayingQuery {
        Metadata {
            path: String,
            title: Option<String>,
            artist: Option<String>,
        },
        Port {
            setting: Option<String>,
        },
        Request {
            port: std::num::NonZeroU16,
            bytes: Vec<u8>,
        },
    }

    #[derive(Debug, Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    pub struct ControlRequest {
        pub id: String,
        pub run_id: String,
        pub command: Command,
    }
    #[derive(Debug, Deserialize, Serialize)]
    #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
    pub enum Command {
        Library {
            action: LibraryAction,
        },
        History(HistoryCommand),
        Transport {
            action: crate::ports::driving::transport::Action,
            origin: crate::ports::driving::transport::Origin,
        },
        SwitchSource {
            source: u64,
        },
        LabelingMode {
            enabled: bool,
        },
        Advance {
            ms: u64,
        },
        AudioPull {
            frames: std::num::NonZeroU32,
        },
        AudioError {
            error: crate::ports::driven::audio_out::StreamError,
        },
        AudioSleep {},
        EngineEvent {
            event: EngineEvent,
        },
        MediaSession {
            event: crate::ports::driven::media_session::FocusEvent,
        },
        Fault {
            port: Fault,
            enabled: bool,
        },
        Observe {},
        CrashRestart {},
    }
    #[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    pub enum LibraryAction {
        ScanBegin,
        ScanPublish,
        ScanEmpty,
        ScanPartial,
        Label,
        FolderLabel,
        UndoLabel,
        Bars,
        ResetAnalysis,
        Startup,
        AnalysisClaim,
        AnalysisFail,
        AnalysisDone,
    }
    #[derive(Debug, Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    pub struct HistoryCommand {
        pub action: HistoryAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hash: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub at_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub port: Option<HistoryFault>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub enabled: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bytes: Option<String>,
    }
    #[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    pub enum HistoryAction {
        Observe,
        ClearLog,
        ClearCounts,
        ClearTrack,
        Remove,
        Compact,
        Fault,
        SeedLog,
        SeedHistory,
        Contend,
        Saturate,
        MarkArrival,
    }
    #[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    pub enum HistoryFault {
        LogAppend,
        HistorySave,
        LogRead,
        HistoryRead,
        Lock,
    }
    #[derive(Debug, Deserialize, Serialize, Clone, Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum EngineEvent {
        Transition,
        TransitionEnded,
        Ended,
    }
    #[derive(Debug, Deserialize, Serialize, Clone, Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum Fault {
        RenderLockMiss,
        Open,
        Persistence,
        MediaFiles,
        Execution,
        Overflow,
        Stall,
        AuditionPrepare,
        ResumeFailed,
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct ImportRequest {
        pub id: String,
        pub command: ImportCommand,
    }
    #[derive(Debug, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
    pub enum ImportCommand {
        Open {},
        Observe {},
        Seed {
            name: String,
            text: String,
        },
        Stage {
            id: String,
            name: String,
            text: String,
        },
        StagePart {
            id: String,
            name: String,
            text: String,
        },
        StageLegacy {
            name: String,
            text: String,
        },
        FinishPart {
            id: String,
        },
        InFlight {
            enabled: bool,
        },
        Fault {
            step: Option<ImportFault>,
        },
        Take {},
        Crash {},
    }
    #[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    pub enum ImportFault {
        ReadDir,
        Copy,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct ShutdownRequest {
        pub id: String,
    }

    #[derive(Debug, Serialize)]
    #[serde(tag = "type", rename = "res")]
    pub struct HandshakeResponse {
        pub id: String,
        pub ok: bool,
        pub wire_version: u64,
        pub spec_edition: &'static str,
        pub sut_name: &'static str,
        pub capabilities: &'static [&'static str],
    }

    #[derive(Debug, Serialize)]
    #[serde(tag = "type", rename = "res")]
    pub struct ShutdownResponse {
        pub id: String,
        pub ok: bool,
    }

    #[derive(Debug, Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    pub struct TraceEnvelope {
        pub v: u64,
        pub seq: u64,
        pub run_id: String,
        pub actor: String,
        pub ev: String,
        pub op: String,
        pub data: Map<String, Value>,
    }
}

#[cfg(test)]
mod tests {
    use super::wire::*;
    use serde_json::json;

    #[test]
    fn trace_preserves_the_envelope_and_event_data() {
        let event = json!({
            "v": WIRE_VERSION, "seq": 1, "run_id": "run-1", "actor": "control",
            "ev": "accepted", "op": "play", "data": {"source": "app"}
        });
        let trace: TraceEnvelope = serde_json::from_value(event.clone()).unwrap();
        assert_eq!(serde_json::to_value(trace).unwrap(), event);
    }
}
