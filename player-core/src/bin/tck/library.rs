//! Deterministic media and worker scheduling. The real edit store lives in
//! the supervisor's isolated directory. No paths cross the wire.
use super::{ControlCore, Device, FilePersistence};
use funkot_player_core::{
    control_core::manual_next_owns_analysis,
    library_core::{
        analysis::{AnalysisClaim as Claim, AnalysisQueue},
        arrivals::*,
        scan_tracks, FolderLabelUndo, LibraryCore, Scan,
    },
    ports::{driven::persistence::RESET_ANALYSIS, driving::library::Library},
    store,
    wire::LibraryAction::{self, *},
};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

pub fn actor(action: LibraryAction) -> &'static str {
    match action {
        AnalysisClaim | AnalysisFail | AnalysisDone => "analysis",
        Label | FolderLabel | UndoLabel | Bars | ResetAnalysis | Startup => "store",
        _ => "control",
    }
}

#[derive(Clone, Copy, Default)]
struct Row {
    revision: u64,
    label: u8,
    bars: u32,
}

#[derive(Default)]
pub struct Fixture<'a> {
    core: LibraryCore,
    id: u64,
    published: u64,
    rows: [Row; 2],
    pending: VecDeque<(Scan, [Row; 2])>,
    undo: Option<Vec<FolderLabelUndo>>,
    baseline: bool,
    index: HashIndex<()>,
    queue: AnalysisQueue,
    held: Option<(PathBuf, Claim<'a>)>,
    analyzed: bool,
    attempts: u64,
}

impl<'a> Fixture<'a> {
    pub fn open(dir: &Path) -> Self {
        let mut this = Self::default();
        this.reload(dir);
        this.startup(dir);
        this
    }
    fn startup(&mut self, dir: &Path) {
        self.core.startup(&FilePersistence, dir, || {
            self.analyzed = false;
            self.queue = AnalysisQueue::new();
            Ok(())
        });
    }
    fn reload(&mut self, dir: &Path) {
        let labels = store::load_labels(dir);
        let overrides = store::load_overrides(dir);
        self.rows = ["a", "b"].map(|h| Row {
            revision: self.core.revision(h),
            label: labels.get(h).map_or(0, |l| if l.verdict { 2 } else { 1 }),
            bars: overrides.get(h).and_then(|o| o.intro_bars).unwrap_or(0),
        });
    }
    pub fn step(
        &mut self,
        action: LibraryAction,
        dir: &Path,
        device: &mut Device,
        control: &'a ControlCore,
    ) -> Result<(), String> {
        match action {
            ScanBegin | ScanEmpty | ScanPartial => {
                let scan = self.core.scan();
                self.id = scan.id;
                device.empty = action == ScanEmpty;
                device.partial = action == ScanPartial;
                let listing = scan_tracks(device, Path::new("library"));
                device.empty = false;
                device.partial = false;
                let listing = listing?;
                let kind = arrivals_kind(self.baseline, HashIndexProvenance::Loaded);
                let mut index = self.index.clone();
                let result = index_listing(&mut index, &listing, kind, "now", |path, index| {
                    index
                        .entry(path.to_string_lossy().into_owned())
                        .or_insert_with(|| HashIndexEntry {
                            hash: "a".into(),
                            ..Default::default()
                        });
                    true
                });
                if !result.ordering_ready {
                    return Err("order exhausted".into());
                }
                if result.commit.save_index {
                    self.index = index;
                }
                self.baseline |= result.commit.mark_baseline_done;
                if !result.complete {
                    return Err("incomplete scan".into());
                }
                if action == ScanBegin {
                    self.pending.push_back((scan, self.rows));
                    if self.core.start_analysis()? && !self.analyzed {
                        self.queue.add(listing.files, 1);
                    }
                }
            }
            ScanPublish => {
                let (scan, rows) = self.pending.pop_front().ok_or("no scan")?;
                if self.core.current(&scan) {
                    self.published = scan.id;
                }
                for (i, h) in ["a", "b"].iter().enumerate() {
                    if self.core.accepts(&scan, h) {
                        self.rows[i] = rows[i];
                    }
                }
            }
            Label => {
                self.core.label(dir, "a", Some(false), 1)?;
                self.reload(dir);
            }
            FolderLabel => {
                self.undo = Some(
                    self.core
                        .folder_label(dir, vec!["a".into(), "b".into()], true, 2)?
                        .1,
                );
                self.reload(dir);
            }
            UndoLabel => {
                self.core
                    .undo_folder_label(dir, self.undo.as_deref().ok_or("no undo")?)?;
                self.undo = None;
                self.reload(dir);
            }
            Bars => {
                self.core
                    .set_bars(dir, "a", Some(32), None, true, || Ok(()))?;
                self.reload(dir);
            }
            ResetAnalysis => self.core.reset_analysis(&FilePersistence, dir)?,
            Startup => {
                if self.held.is_some() {
                    return Err("worker active".into());
                }
                self.startup(dir);
                self.reload(dir);
            }
            LibraryAction::AnalysisClaim => {
                if self.held.is_some() || self.queue.workers == 0 {
                    return Err("no worker".into());
                }
                let claim = Claim::acquire(&control.library_analysis_busy, || {
                    manual_next_owns_analysis(
                        control.manual_next_pending.load(Ordering::Acquire),
                        control.manual_next_in_flight.load(Ordering::Acquire),
                    )
                })
                .ok_or("next waiting")?;
                let path = self.queue.take().ok_or("no pending analysis")?;
                self.held = Some((path, claim));
                self.attempts += 1;
            }
            AnalysisFail | AnalysisDone => {
                let (path, _claim) = self.held.take().ok_or("no claim")?;
                self.analyzed = action == AnalysisDone;
                self.queue.finish(&path, !self.analyzed);
            }
        }
        Ok(())
    }
    pub fn snapshot(&self, dir: &Path, control: &ControlCore) -> Value {
        let a = self.index.values().next();
        json!({
            "scanId":self.id,
            "published":self.published,
            "revision":self.rows.map(|r|r.revision),
            "labels":self.rows.map(|r|r.label),
            "bars":self.rows[0].bars,
            "baseline":self.baseline,
            "first_seen":a.is_some_and(|e|e.first_seen.is_some()),
            "added_order":a.and_then(|e|e.added_order).unwrap_or(0),
            "busy":control.library_analysis_busy.load(Ordering::SeqCst),
            "attempts":self.attempts,
            "failed":self.queue.failed(Path::new("library/fixture")),
            "analyzed":self.analyzed,
            "marker":dir.join(RESET_ANALYSIS).exists()
        })
    }
}
