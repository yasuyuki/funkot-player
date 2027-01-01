//! Serialize edits with persistence. Scans release the writer lock during
//! hashing and revalidate changed rows before publishing.
pub mod analysis;
pub mod arrivals;
use crate::{
    ports::{
        driven::{
            media_files::{Listing, MediaFiles},
            persistence::Persistence,
        },
        driving::library::Library,
    },
    store,
};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderLabelUndo {
    pub hash: String,
    pub label: Option<store::TrackLabel>,
    pub funkot: Option<bool>,
}

fn load_label_edit(data_dir: &Path) -> Result<(store::Labels, store::Overrides), String> {
    let labels =
        store::try_load_labels(data_dir).map_err(|e| format!("cannot persist labels: {e}"))?;
    let overrides = store::try_load_overrides(data_dir).map_err(|e| e.to_string())?;
    Ok((labels, overrides))
}

#[derive(Default)]
pub struct LibraryCore {
    scan_id: u64,
    revision: u64,
    rows: BTreeMap<String, u64>,
    cleared: u64,
    startup_reset: Option<Result<(), String>>,
}

/// Revisions advance only after a successful commit. This watermark
/// avoids copying the entire edit history into every outstanding scan.
#[derive(Clone, Copy)]
pub struct Scan {
    pub id: u64,
    revision: u64,
}
impl LibraryCore {
    pub const fn new() -> Self {
        Self {
            scan_id: 0,
            revision: 0,
            rows: BTreeMap::new(),
            cleared: 0,
            startup_reset: None,
        }
    }
    pub fn revision(&self, hash: &str) -> u64 {
        self.rows.get(hash).copied().unwrap_or(self.cleared)
    }
    pub fn latest_revision(&self) -> u64 {
        self.revision
    }
    fn saved<'a>(&mut self, hashes: impl IntoIterator<Item = &'a str>) {
        self.revision += 1;
        for hash in hashes {
            self.rows.insert(hash.to_owned(), self.revision);
        }
    }
    pub fn current(&self, scan: &Scan) -> bool {
        scan.id == self.scan_id
    }
    pub fn accepts(&self, scan: &Scan, hash: &str) -> bool {
        self.current(scan) && self.revision(hash) <= scan.revision
    }
    pub fn startup(
        &mut self,
        store: &impl Persistence,
        data: &Path,
        purge: impl FnOnce() -> Result<(), String>,
    ) {
        self.startup_reset = match store.take_analysis_reset(data) {
            Ok(true) => Some(purge()),
            Ok(false) => None,
            Err(e) => Some(Err(e.to_string())),
        };
    }
    pub fn start_analysis(&mut self) -> Result<bool, String> {
        self.startup_reset
            .take()
            .map_or(Ok(true), |result| result.map(|_| false))
    }
}
impl Library for LibraryCore {
    fn scan(&mut self) -> Scan {
        self.scan_id += 1;
        Scan {
            id: self.scan_id,
            revision: self.revision,
        }
    }
    fn reset_analysis(&self, store: &impl Persistence, data: &Path) -> Result<(), String> {
        store
            .request_analysis_reset(data)
            .map_err(|e| e.to_string())
    }
    fn set_bars(
        &mut self,
        data_dir: &Path,
        hash: &str,
        intro_bars: Option<u32>,
        outro_structure_bars: Option<u32>,
        mark_manual: bool,
        apply: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<store::Overrides, String> {
        let mut overrides = store::try_load_overrides(data_dir).map_err(|e| e.to_string())?;
        if mark_manual {
            let entry = overrides.entry(hash.to_owned()).or_default();
            if let Some(n) = intro_bars {
                entry.intro_bars = Some(n);
            }
            if let Some(n) = outro_structure_bars {
                entry.outro_structure_bars = Some(n);
            }
        } else if let Some(entry) = overrides.get_mut(hash) {
            if intro_bars.is_some() {
                entry.intro_bars = None;
            }
            if outro_structure_bars.is_some() {
                entry.outro_structure_bars = None;
            }
            if entry.intro_bars.is_none()
                && entry.outro_structure_bars.is_none()
                && entry.funkot.is_none()
            {
                overrides.remove(hash);
            }
        }
        store::save_overrides_then(data_dir, &overrides, apply)
            .map_err(|e| format!("cannot persist manual bars: {e}"))?;
        self.saved([hash]);
        Ok(overrides)
    }
    fn label(
        &mut self,
        data_dir: &Path,
        hash: &str,
        verdict: Option<bool>,
        labeled_at_ms: u64,
    ) -> Result<(store::Labels, store::Overrides), String> {
        let (mut labels, mut overrides) = load_label_edit(data_dir)?;
        if let Some(verdict) = verdict {
            labels.insert(
                hash.to_owned(),
                store::TrackLabel {
                    verdict,
                    labeled_at_ms,
                },
            );
            overrides.entry(hash.to_owned()).or_default().funkot = Some(verdict);
        } else {
            labels.remove(hash);
            if let Some(entry) = overrides.get_mut(hash) {
                entry.funkot = None;
                if entry.intro_bars.is_none() && entry.outro_structure_bars.is_none() {
                    overrides.remove(hash);
                }
            }
        }
        store::save_labels_and_overrides(data_dir, &labels, &overrides)
            .map_err(|e| format!("cannot persist labels: {e}"))?;
        self.saved([hash]);
        Ok((labels, overrides))
    }
    fn folder_label(
        &mut self,
        data_dir: &Path,
        hashes: Vec<String>,
        verdict: bool,
        labeled_at_ms: u64,
    ) -> Result<(usize, Vec<FolderLabelUndo>), String> {
        let (mut labels, mut overrides) = load_label_edit(data_dir)?;

        let mut count = 0usize;
        let mut undo: Vec<FolderLabelUndo> = Vec::new();
        let mut snapshotted = std::collections::HashSet::new();

        for hash in hashes {
            if snapshotted.insert(hash.clone()) {
                undo.push(FolderLabelUndo {
                    hash: hash.clone(),
                    label: labels.get(&hash).cloned(),
                    funkot: overrides.get(&hash).and_then(|o| o.funkot),
                });
            }
            labels.insert(
                hash.clone(),
                store::TrackLabel {
                    verdict,
                    labeled_at_ms,
                },
            );
            overrides.entry(hash).or_default().funkot = Some(verdict);
            count += 1;
        }

        store::save_labels_and_overrides(data_dir, &labels, &overrides)
            .map_err(|e| format!("cannot persist labels: {e}"))?;
        self.saved(undo.iter().map(|e| e.hash.as_str()));
        Ok((count, undo))
    }

    fn undo_folder_label(
        &mut self,
        data_dir: &Path,
        entries: &[FolderLabelUndo],
    ) -> Result<usize, String> {
        let (mut labels, mut overrides) = load_label_edit(data_dir)?;

        for entry in entries {
            match &entry.label {
                Some(label) => {
                    labels.insert(entry.hash.clone(), label.clone());
                }
                None => {
                    labels.remove(&entry.hash);
                }
            }
            match entry.funkot {
                Some(v) => {
                    overrides.entry(entry.hash.clone()).or_default().funkot = Some(v);
                }
                None => {
                    if let Some(o) = overrides.get_mut(&entry.hash) {
                        o.funkot = None;
                        if o.intro_bars.is_none() && o.outro_structure_bars.is_none() {
                            overrides.remove(&entry.hash);
                        }
                    }
                }
            }
        }

        store::save_labels_and_overrides(data_dir, &labels, &overrides)
            .map_err(|e| format!("cannot persist labels: {e}"))?;
        self.saved(entries.iter().map(|e| e.hash.as_str()));
        Ok(entries.len())
    }

    fn clear_labels(&mut self, data_dir: &Path) -> Result<(), String> {
        let mut overrides = store::try_load_overrides(data_dir).map_err(|e| e.to_string())?;
        for entry in overrides.values_mut() {
            entry.funkot = None;
        }
        overrides
            .retain(|_, entry| entry.intro_bars.is_some() || entry.outro_structure_bars.is_some());
        store::save_labels_and_overrides(data_dir, &store::Labels::new(), &overrides)
            .map_err(|e| format!("cannot persist labels: {e}"))?;
        self.revision += 1;
        self.cleared = self.revision;
        self.rows.clear();
        Ok(())
    }
}
pub fn scan_tracks(media: &impl MediaFiles, dir: &Path) -> Result<Listing, String> {
    media
        .list(dir)
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_successful_edits_supersede_their_own_rows() {
        let data = tempfile::tempdir().unwrap();
        let mut core = LibraryCore::new();
        let scan = core.scan();
        let failed = core.set_bars(data.path(), "a", Some(32), None, true, || {
            Err(std::io::Error::other("cache failure"))
        });
        assert!(failed.is_err());
        assert!(core.accepts(&scan, "a"));
        core.label(data.path(), "a", Some(false), 1).unwrap();
        assert!(!core.accepts(&scan, "a"));
        assert!(core.accepts(&scan, "b"));
        let newer = core.scan();
        assert!(!core.accepts(&scan, "b"));
        assert!(core.accepts(&newer, "a"));
    }
}
