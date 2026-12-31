//! Device lifecycle runs on the owner thread. Dropping the stream joins its callbacks.
pub use crate::audio_power::{OutputStreamState, StreamErrorMark};

pub trait AudioOut: Sized {
    type Config;
    type Error;
    fn open(config: Self::Config) -> Result<Self, Self::Error>;
    fn state(&self) -> OutputStreamState;
    fn play(&mut self) -> Result<(), Self::Error>;
    fn pause(&mut self) -> Result<(), Self::Error>;
    fn close(self) {
        drop(self);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamError {
    Xrun,
    DeviceChanged,
    RealtimeDenied,
    Other,
    StreamInvalidated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FadeSilent {
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallbackProgress(pub u64);
