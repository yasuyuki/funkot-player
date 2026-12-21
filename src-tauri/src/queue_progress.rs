#[derive(Clone, Copy, Debug)]
pub enum Event<I> {
    UserAdd(I),
    AutomaticFill {
        entry: I,
        source_request: bool,
        unreserved_usable: bool,
        admitted: bool,
    },
    UserDelete(I),
    AdmissionDisabled(I),
    PlaybackStarted {
        entry: I,
        accepted: bool,
    },
    // The queue proof exercises events that must leave membership unchanged.
    #[allow(dead_code)]
    Reserve(I),
    Reject(I),
    // The queue proof exercises events that must leave membership unchanged.
    #[allow(dead_code)]
    Reorder,
    // The queue proof exercises events that must leave membership unchanged.
    #[allow(dead_code)]
    Passive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    UserAdd,
    AutomaticFill,
    UserDelete,
    AdmissionDisabled,
    PlaybackStarted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Update {
    pub present: bool,
    pub accepted: Option<Cause>,
}

/// Authorize one event against one occurrence, including idempotent repeats.
/// Callers mutate membership only when `present` changes. A playback start's
/// `accepted` flag must come from a validated claim for an observed engine index.
/// Automatic fill requires an admitted source candidate and no unreserved usable entry.
pub fn transition<I: Copy + Eq>(target: I, present: bool, event: Event<I>) -> Update {
    let accepted = match event {
        Event::UserAdd(entry) if entry == target => Some(Cause::UserAdd),
        Event::AutomaticFill {
            entry,
            source_request: true,
            unreserved_usable: false,
            admitted: true,
        } if entry == target => Some(Cause::AutomaticFill),
        Event::UserDelete(entry) if entry == target => Some(Cause::UserDelete),
        Event::AdmissionDisabled(entry) if entry == target => Some(Cause::AdmissionDisabled),
        Event::PlaybackStarted {
            entry,
            accepted: true,
        } if entry == target => Some(Cause::PlaybackStarted),
        _ => None,
    };
    let present = match accepted {
        Some(Cause::UserAdd | Cause::AutomaticFill) => true,
        Some(Cause::UserDelete | Cause::AdmissionDisabled | Cause::PlaybackStarted) => false,
        None => present,
    };
    Update { present, accepted }
}
