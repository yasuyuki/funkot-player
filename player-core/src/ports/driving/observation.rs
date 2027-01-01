use crate::{control_core::Snapshot, labeling::LabelingMode, now_playing::NowPlaying};
/// Each method reports one moment and does no I/O.
pub trait Observation {
    fn snapshot(&self) -> Snapshot;
    fn now_playing(&self) -> NowPlaying;
    fn labeling_mode(&self) -> LabelingMode;
}
