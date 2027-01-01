//! Tags and year of each track: the committed index joined with the manual tags.
//! Only the manual tags are ever saved. Nothing here takes playback, queue or scan locks.
pub mod store;
pub mod year;
use crate::library_core::arrivals::HashIndexEntry;
use std::collections::{BTreeMap, BTreeSet};
use store as tags;

/// The extraction policy that an index entry must have for its metadata to count.
pub const METADATA_VERSION: u32 = 1;

#[derive(Debug, Clone, serde::Serialize)]
pub struct CommandError {
    pub code: &'static str,
    pub message: String,
}
fn error(code: &'static str) -> CommandError {
    CommandError {
        code,
        message: code.into(),
    }
}
fn store_error(e: tags::StoreError) -> CommandError {
    error(match e {
        tags::StoreError::ReadOnly(_) => "store_read_only",
        tags::StoreError::Conflict => "stale_revision",
        tags::StoreError::Busy => "busy",
        tags::StoreError::InvalidPatch => "invalid_input",
        tags::StoreError::Io(_) => "persist_failed",
    })
}
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Target {
    pub path: String,
    pub expected_hash: String,
}
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct Patch {
    pub year_change: Option<tags::YearState>,
    #[serde(default)]
    pub add: Vec<tags::Tag>,
    #[serde(default)]
    pub remove: Vec<tags::Tag>,
}
#[derive(Debug, Clone, serde::Deserialize)]
pub struct UpdateRequest {
    pub targets: Vec<Target>,
    pub expected_revision: String,
    pub patch: Patch,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct TagView {
    pub key: String,
    pub kind: &'static str,
    pub value: String,
    pub origin: &'static str,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct ManualView {
    pub year: tags::YearState,
    pub manual_additions: Vec<tags::Tag>,
    pub suppressed_auto_tags: Vec<tags::Tag>,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct TrackState {
    pub content_hash: Option<String>,
    pub effective: Vec<TagView>,
    pub manual: ManualView,
    pub auto_year: Option<u16>,
    pub year_status: &'static str,
    pub metadata_status: &'static str,
    pub candidates: Vec<year::YearCandidate>,
    pub diagnostics: Vec<String>,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct Snapshot {
    pub revision: String,
    pub ready: bool,
    pub store_status: &'static str,
    pub tracks: BTreeMap<String, TrackState>,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct UpdateResult {
    pub snapshot: Snapshot,
    pub changed: usize,
    pub no_op: usize,
}

/// One file of the committed index. Scans publish it, and nothing here reads or changes a scan.
pub type IndexEntry = HashIndexEntry<year::Metadata>;
/// Files by path. None is a file without a resolved content hash.
pub type CommittedIndex = BTreeMap<String, Option<IndexEntry>>;
/// Tells whether the file still has the content that the index names.
pub type SameContent = Box<dyn Fn(&str, &IndexEntry) -> bool + Send>;

/// Joins the committed index with the manual tags. The current year and the identity of the
/// process are inputs, so equal inputs give equal results.
pub struct TagService {
    manual: tags::TrackTagsStore,
    same_content: SameContent,
    library: CommittedIndex,
    ready: bool,
    epoch: u64,
    session: String,
}
impl TagService {
    /// `session` must differ between processes, so that a revision never outlives its process.
    pub fn new(manual: tags::TrackTagsStore, same_content: SameContent, session: String) -> Self {
        Self {
            manual,
            same_content,
            library: BTreeMap::new(),
            ready: false,
            epoch: 0,
            session,
        }
    }
    pub fn library(&self) -> &CommittedIndex {
        &self.library
    }
    pub fn revision(&self, year: u16) -> String {
        let revision = self
            .manual
            .snapshot()
            .map(|s| s.revision)
            .unwrap_or_else(|_| "read-only".into());
        format!("{}/{}/{}/{}", self.session, self.epoch, year, revision)
    }
    pub fn publish(&mut self, library: CommittedIndex) {
        if !self.ready || self.library != library {
            self.library = library;
            self.epoch += 1;
            self.ready = true;
        }
    }
    pub fn snapshot(&self, year: u16) -> Snapshot {
        let manual = self.manual.snapshot().ok();
        let store_status = match self.manual.load_state() {
            tags::LoadState::Missing => "missing",
            tags::LoadState::Ready => "ready",
            tags::LoadState::Corrupt => "corrupt",
            tags::LoadState::UnsupportedSchema => "unsupported_schema",
            tags::LoadState::IoError => "io_error",
        };
        let tracks = self
            .library
            .iter()
            .map(|(path, entry)| {
                let record = entry
                    .as_ref()
                    .and_then(|e| manual.as_ref()?.tracks.get(&e.hash))
                    .cloned()
                    .unwrap_or_default();
                (path.clone(), track_state(entry.as_ref(), record, year))
            })
            .collect();
        Snapshot {
            revision: self.revision(year),
            ready: self.ready,
            store_status,
            tracks,
        }
    }
    pub fn update(
        &mut self,
        request: UpdateRequest,
        year: u16,
    ) -> Result<UpdateResult, CommandError> {
        if !self.ready {
            return Err(error("identity_unavailable"));
        }
        if self.revision(year) != request.expected_revision {
            return Err(error("stale_revision"));
        }
        if request.targets.is_empty() {
            return Err(error("invalid_input"));
        }
        let mut hashes = Vec::new();
        let mut auto = BTreeMap::new();
        for target in &request.targets {
            let entry = self
                .library
                .get(&target.path)
                .and_then(Option::as_ref)
                .ok_or_else(|| error("identity_unavailable"))?;
            if target.expected_hash != entry.hash || !(self.same_content)(&target.path, entry) {
                return Err(error("identity_changed"));
            }
            hashes.push(entry.hash.clone());
        }
        let selected: BTreeSet<_> = hashes.iter().collect();
        for entry in self.library.values().flatten() {
            if selected.contains(&entry.hash) {
                auto.entry(entry.hash.clone())
                    .or_insert_with(Vec::new)
                    .extend(auto_tags(entry));
            }
        }
        let normalize = |values: Vec<tags::Tag>| -> Result<Vec<tags::Tag>, CommandError> {
            values
                .into_iter()
                .map(|t| tags::Tag::new(t.value).map_err(|_| error("invalid_input")))
                .collect()
        };
        let patch = tags::TrackTagPatch {
            year_change: request.patch.year_change,
            add: normalize(request.patch.add)?,
            remove: normalize(request.patch.remove)?,
        };
        let revision = self.manual.snapshot().map_err(store_error)?.revision;
        let result = self
            .manual
            .apply_patch_with_auto(&hashes, &revision, &patch, &auto)
            .map_err(store_error)?;
        Ok(UpdateResult {
            snapshot: self.snapshot(year),
            changed: result.changed,
            no_op: result.no_op,
        })
    }
}
fn auto_tags(entry: &IndexEntry) -> Vec<tags::Tag> {
    if entry.metadata_version != METADATA_VERSION || entry.metadata_error.is_some() {
        return vec![];
    }
    entry
        .embedded_metadata
        .as_ref()
        .map(|m| {
            m.genres
                .iter()
                .filter_map(|v| tags::Tag::new(v).ok())
                .collect()
        })
        .unwrap_or_default()
}
fn track_state(
    entry: Option<&IndexEntry>,
    manual: tags::TrackManualState,
    current_year: u16,
) -> TrackState {
    let metadata = entry.and_then(|e| e.embedded_metadata.as_ref());
    let candidates = metadata
        .map(|m| m.year_candidates.clone())
        .unwrap_or_default();
    let mut diagnostics = metadata.map(|m| m.diagnostics.clone()).unwrap_or_default();
    let metadata_status = match entry {
        Some(e) if e.metadata_error.is_some() => {
            diagnostics.push(e.metadata_error.clone().unwrap());
            "error"
        }
        Some(e) if e.metadata_version == METADATA_VERSION && metadata.is_some() => "ready",
        _ => "pending",
    };
    let (auto_year, year_status) = match year::resolve_year(&candidates, current_year) {
        year::YearResolution::Ready { year, .. } => (Some(year), "resolved"),
        year::YearResolution::Missing => (None, "missing"),
        year::YearResolution::Future { .. } => (None, "future"),
        year::YearResolution::Conflict { .. } => (None, "conflict"),
        year::YearResolution::Invalid { .. } => (None, "invalid"),
    };
    let auto_year = if metadata_status == "ready" {
        auto_year
    } else {
        None
    };
    let auto = entry.map(auto_tags).unwrap_or_default();
    let resolved = tags::effective_tags(&auto, &manual);
    let resolved = if resolved.len() > tags::MAX_TAGS {
        diagnostics.push("too_many_effective_tags".into());
        tags::effective_tags(&[], &manual)
    } else {
        resolved
    };
    let mut effective: Vec<_> = resolved
        .into_iter()
        .map(|t| TagView {
            key: format!("tag:{}", t.tag.key()),
            kind: "tag",
            value: t.tag.value,
            origin: match t.origin {
                tags::TagOrigin::Embedded => "embedded",
                tags::TagOrigin::Manual => "manual",
                tags::TagOrigin::Both => "both",
            },
        })
        .collect();
    let effective_year = match manual.year {
        tags::YearState::Auto => auto_year,
        tags::YearState::Set { value } => Some(value),
        tags::YearState::Unset => None,
    };
    if let Some(value) = effective_year {
        effective.insert(
            0,
            TagView {
                key: format!("year:{value}"),
                kind: "year",
                value: value.to_string(),
                origin: if matches!(manual.year, tags::YearState::Set { .. }) {
                    "manual"
                } else {
                    "embedded"
                },
            },
        );
    }
    TrackState {
        content_hash: entry.map(|e| e.hash.clone()),
        effective,
        manual: ManualView {
            year: manual.year,
            manual_additions: manual.manual_additions,
            suppressed_auto_tags: manual.suppressed_auto_tags,
        },
        auto_year,
        year_status,
        metadata_status,
        candidates,
        diagnostics,
    }
}
