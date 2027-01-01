use std::collections::{BTreeMap, BTreeSet};
#[derive(Default, Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HashIndexEntry<M> {
    #[serde(default)]
    pub metadata_version: u32,
    pub embedded_metadata: Option<M>,
    #[serde(default)]
    pub metadata_error: Option<String>,
    pub mtime_ms: u64,
    pub len: u64,
    pub hash: String,
    #[serde(default)]
    pub tags_cached: bool,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_seen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_order: Option<u64>,
}

pub type HashIndex<M> = BTreeMap<String, HashIndexEntry<M>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashIndexProvenance {
    Loaded,
    Missing,
    Corrupt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrivalsKind {
    Baseline,
    Recovery,
    Normal,
}

pub fn arrivals_kind(baseline_done: bool, provenance: HashIndexProvenance) -> ArrivalsKind {
    if !baseline_done {
        ArrivalsKind::Baseline
    } else if provenance == HashIndexProvenance::Loaded {
        ArrivalsKind::Normal
    } else {
        ArrivalsKind::Recovery
    }
}

pub fn stamp_new_paths<M>(index: &mut HashIndex<M>, original_keys: &BTreeSet<String>, now: &str) {
    for (key, entry) in index.iter_mut() {
        if !original_keys.contains(key) && entry.first_seen.is_none() {
            entry.first_seen = Some(now.to_string());
        }
    }
}

pub fn stamp_missing_added_order<M>(index: &mut HashIndex<M>, order: u64) -> Option<()> {
    let mut has_legacy = false;
    let mut has_recent = false;
    for entry in index.values() {
        if entry.added_order.is_none() {
            if entry.first_seen.is_some() {
                has_recent = true;
            } else {
                has_legacy = true;
            }
        }
    }
    let recent_order = if has_legacy && has_recent {
        order.checked_add(1)?
    } else {
        order
    };
    for entry in index.values_mut() {
        if entry.added_order.is_none() {
            entry.added_order = Some(if entry.first_seen.is_some() {
                recent_order
            } else {
                order
            });
        }
    }
    Some(())
}

pub fn next_added_order<M>(index: &HashIndex<M>) -> Option<u64> {
    index
        .values()
        .filter_map(|entry| entry.added_order)
        .max()
        .unwrap_or(0)
        .checked_add(1)
}

pub fn apply_baseline_markers<M>(index: &mut HashIndex<M>, scan_keys: &BTreeSet<String>) {
    for key in scan_keys {
        if let Some(entry) = index.get_mut(key) {
            entry.first_seen = None;
        }
    }
}

pub fn fold_played_arrivals<M>(index: &mut HashIndex<M>, played: impl Fn(&str) -> bool) -> bool {
    let mut changed = false;
    for entry in index.values_mut() {
        if entry.first_seen.is_some() && played(&entry.hash) {
            entry.first_seen = None;
            changed = true;
        }
    }
    changed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrivalsCommitPlan {
    pub save_index: bool,
    pub mark_baseline_done: bool,
}

pub fn arrivals_commit_plan(kind: ArrivalsKind, complete: bool) -> ArrivalsCommitPlan {
    match kind {
        ArrivalsKind::Normal => ArrivalsCommitPlan {
            save_index: true,
            mark_baseline_done: false,
        },
        ArrivalsKind::Baseline | ArrivalsKind::Recovery => {
            if complete {
                ArrivalsCommitPlan {
                    save_index: true,
                    mark_baseline_done: true,
                }
            } else {
                ArrivalsCommitPlan {
                    save_index: false,
                    mark_baseline_done: false,
                }
            }
        }
    }
}

pub struct ScanPlan {
    pub complete: bool,
    pub commit: ArrivalsCommitPlan,
    pub ordering_ready: bool,
}

/// Resolve one listing against the last durable index. A partial enumeration
/// cannot prove deletion. A failed first walk (including a hash failure)
/// commits neither index nor baseline. An empty successful walk commits both.
pub fn index_listing<M>(
    index: &mut HashIndex<M>,
    listing: &crate::ports::driven::media_files::Listing,
    kind: ArrivalsKind,
    now: &str,
    mut resolve: impl FnMut(&std::path::Path, &mut HashIndex<M>) -> bool,
) -> ScanPlan {
    let original = index.keys().cloned().collect();
    let next = next_added_order(index);
    let mut seen = BTreeSet::new();
    let mut complete = listing.complete;
    for path in &listing.files {
        let key = path.to_string_lossy().into_owned();
        let prior = index.get(&key).map(|entry| entry.hash.clone());
        if !resolve(path, index) {
            complete = false;
        } else if let Some(entry) = index.get_mut(&key) {
            if prior.is_some_and(|hash| hash != entry.hash) {
                entry.added_order = next;
            }
        } else {
            complete = false;
        }
        seen.insert(key);
    }
    if listing.complete {
        index.retain(|key, _| seen.contains(key));
    }
    match kind {
        ArrivalsKind::Normal => stamp_new_paths(index, &original, now),
        ArrivalsKind::Baseline | ArrivalsKind::Recovery => apply_baseline_markers(index, &seen),
    }
    let commit = arrivals_commit_plan(kind, complete);
    let ordering_ready = !commit.save_index
        || next
            .and_then(|order| stamp_missing_added_order(index, order))
            .is_some();
    ScanPlan {
        complete,
        commit,
        ordering_ready,
    }
}
