use crate::{
    library_core::{FolderLabelUndo, Scan},
    ports::driven::persistence::Persistence,
    store,
};
use std::path::Path;
pub trait Library {
    fn scan(&mut self) -> Scan;
    fn reset_analysis(&self, store: &impl Persistence, data: &Path) -> Result<(), String>;
    fn set_bars(
        &mut self,
        data_dir: &Path,
        hash: &str,
        intro_bars: Option<u32>,
        outro_structure_bars: Option<u32>,
        mark_manual: bool,
        apply: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<store::Overrides, String>;
    fn label(
        &mut self,
        data_dir: &Path,
        hash: &str,
        verdict: Option<bool>,
        labeled_at_ms: u64,
    ) -> Result<(store::Labels, store::Overrides), String>;
    fn folder_label(
        &mut self,
        data_dir: &Path,
        hashes: Vec<String>,
        verdict: bool,
        labeled_at_ms: u64,
    ) -> Result<(usize, Vec<FolderLabelUndo>), String>;
    fn undo_folder_label(
        &mut self,
        data_dir: &Path,
        entries: &[FolderLabelUndo],
    ) -> Result<usize, String>;
    fn clear_labels(&mut self, data_dir: &Path) -> Result<(), String>;
}
