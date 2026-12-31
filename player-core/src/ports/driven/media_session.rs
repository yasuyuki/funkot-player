use crate::control_core::Snapshot;
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusEvent {
    InterruptionBegan,
    InterruptionEnded,
    FocusLostPermanently,
    OutputBecameNoisy,
    ObservationStarted,
    ObservationDelayed,
    ObservationFailed,
    ObservationLost,
}
pub trait MediaSession {
    fn publish(&mut self, state: Snapshot);
    fn request_focus(&mut self);
    fn abandon_focus(&mut self);
    fn foreground(&mut self, running: bool);
}
