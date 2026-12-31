use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    App,
    Session,
    Notification,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Start,
    Stop,
    Play,
    Pause,
    Resume,
    Toggle,
    Next,
    Audition,
    AuditionAgain,
    ResumeAutodj,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Accepted,
    Ignored,
    Waiting,
    Sent,
    Discarded,
}
pub trait Transport {
    fn transport(&mut self, action: Action, origin: Origin) -> Result<Outcome, String>;
}
