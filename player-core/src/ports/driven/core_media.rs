//! Analysis and decoding belong to the adopted media engine. The opaque
//! types keep its cache format and sample buffers out of the control layer.
use std::path::Path;
pub trait CoreMedia {
    type Audio;
    type Analysis;
    type Error;
    fn content_hash(&self, path: &Path) -> Result<String, Self::Error>;
    fn decode_file(&self, path: &Path) -> Result<Self::Audio, Self::Error>;
    fn decode_file_unless(
        &self,
        path: &Path,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<Self::Audio>, Self::Error>;
    fn purge_auto(&self, cache: &Path) -> Result<(), Self::Error>;
    fn fill_missing(
        &self,
        path: &Path,
        cache: &Path,
        audio: &Self::Audio,
    ) -> Result<(Self::Analysis, bool), Self::Error>;
    fn edit_bars(
        &self,
        cache: &Path,
        hash: &str,
        intro: Option<u32>,
        outro: Option<u32>,
        manual: bool,
    ) -> Result<Self::Analysis, Self::Error>;
}
