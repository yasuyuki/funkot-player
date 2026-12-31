use crate::control_core::Snapshot;
pub trait Observation {
    fn snapshot(&self) -> Snapshot;
}
