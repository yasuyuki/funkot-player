use std::{
    collections::{BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
    time::Instant,
};

pub static ANALYSIS_QUEUE: Mutex<AnalysisQueue> = Mutex::new(AnalysisQueue::new());

/// Count every holder. A press checks in the opposite order under the render lock.
pub struct AnalysisClaim<'a>(&'a AtomicUsize);
impl<'a> AnalysisClaim<'a> {
    pub fn acquire(busy: &'a AtomicUsize, waiting: impl FnOnce() -> bool) -> Option<Self> {
        busy.fetch_add(1, Ordering::SeqCst);
        let claim = Self(busy);
        (!waiting()).then_some(claim)
    }
}
impl Drop for AnalysisClaim<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The files the library analysis still has to do, shared by its workers.
///
/// Only a rescan adds files. One that cannot be analyzed is therefore tried
/// once per rescan, and the workers always run out of files.
#[derive(Default)]
pub struct AnalysisQueue {
    waiting: VecDeque<PathBuf>,
    failed: BTreeSet<PathBuf>,
    in_flight: Vec<PathBuf>,
    pub workers: usize,
    done: usize,
    total: usize,
    started: Option<Instant>,
}

impl AnalysisQueue {
    pub const fn new() -> Self {
        Self {
            waiting: VecDeque::new(),
            failed: BTreeSet::new(),
            in_flight: Vec::new(),
            workers: 0,
            done: 0,
            total: 0,
            started: None,
        }
    }

    /// Add files, also while workers run. Returns how many workers the caller
    /// must start; they already count as running.
    pub fn add(&mut self, paths: Vec<PathBuf>, worker_limit: usize) -> usize {
        if self.workers == 0 {
            self.done = 0;
            self.total = 0;
            self.started = Some(Instant::now());
        }
        let mut waiting: std::collections::HashSet<PathBuf> =
            self.waiting.iter().cloned().collect();
        let before = self.waiting.len();
        self.waiting.extend(
            paths
                .into_iter()
                .filter(|path| waiting.insert(path.clone())),
        );
        self.total += self.waiting.len() - before;
        let new_workers = worker_limit
            .min(self.waiting.len() + self.in_flight.len())
            .saturating_sub(self.workers);
        self.workers += new_workers;
        new_workers
    }

    /// The next file, or `None` when the calling worker must end. A file that
    /// was added again while a worker holds it is left to that worker, which
    /// asks once more after finishing it.
    pub fn take(&mut self) -> Option<PathBuf> {
        let next = self
            .waiting
            .iter()
            .position(|path| !self.in_flight.contains(path))
            .and_then(|index| self.waiting.remove(index));
        match &next {
            Some(path) => self.in_flight.push(path.clone()),
            None => self.workers -= 1,
        }
        next
    }

    /// Keep failures observable through a quiet reload. Only a rescan can
    /// queue another attempt, and a successful attempt clears the failure.
    pub fn failed(&self, path: &Path) -> bool {
        self.failed.contains(path)
    }
    pub fn finish(&mut self, path: &Path, failed: bool) {
        if failed {
            self.failed.insert(path.to_owned());
        } else {
            self.failed.remove(path);
        }
        self.in_flight.retain(|held| held != path);
        self.done += 1;
    }
}

/// Analyze files until the queue is empty. The last worker reports the end.
/// Reports happen under the queue lock so that they arrive in order.
pub fn run_worker<Row>(
    queue: &Mutex<AnalysisQueue>,
    analyze: impl Fn(&Path) -> (bool, Row),
    progress: impl Fn(usize, usize, &Path, Row),
    finished: impl Fn(),
) {
    let lock = || queue.lock().unwrap_or_else(|error| error.into_inner());
    loop {
        let path = {
            let mut queue = lock();
            let Some(path) = queue.take() else {
                if queue.workers == 0 {
                    log::info!(
                        "analyzed {} track(s) in {:.1}s",
                        queue.total,
                        queue.started.map_or(0.0, |at| at.elapsed().as_secs_f64())
                    );
                    finished();
                }
                return;
            };
            path
        };
        let (failed, row) = analyze(&path);
        let mut queue = lock();
        queue.finish(&path, failed);
        progress(queue.done, queue.total, &path, row);
    }
}
