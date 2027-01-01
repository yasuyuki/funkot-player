use super::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "funkot-analysis-queue-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn unanalyzed_row(path: &Path) -> TrackRow {
    track_row(
        path,
        Path::new("no-cache"),
        &store::Overrides::new(),
        &store::Labels::new(),
        &store::History::new(),
        None,
        Some(CachedTags {
            title: None,
            artist: None,
        }),
    )
}

/// Run one worker; `during` runs while the worker holds each file.
fn drain(
    queue: &Mutex<AnalysisQueue>,
    during: impl Fn(&Path),
) -> (Vec<PathBuf>, Vec<(usize, usize)>, usize) {
    let analyzed = Mutex::new(Vec::new());
    let counts = Mutex::new(Vec::new());
    let ends = AtomicUsize::new(0);
    run_analysis_worker(
        queue,
        |path| {
            during(path);
            analyzed.lock().unwrap().push(path.to_path_buf());
            unanalyzed_row(path)
        },
        |progress| {
            assert_eq!(ends.load(Ordering::SeqCst), 0, "progress after the end");
            counts.lock().unwrap().push((progress.done, progress.total));
        },
        || {
            ends.fetch_add(1, Ordering::SeqCst);
        },
    );
    (
        analyzed.into_inner().unwrap(),
        counts.into_inner().unwrap(),
        ends.into_inner(),
    )
}

#[test]
fn a_track_found_during_the_analysis_is_analyzed_in_the_same_run() {
    let queue = Mutex::new(AnalysisQueue::new());
    assert_eq!(queue.lock().unwrap().add(vec!["old".into()], 1), 1);
    let (analyzed, counts, ends) = drain(&queue, |path| {
        if path == Path::new("old") {
            let found = vec!["new".into()];
            assert_eq!(queue.lock().unwrap().add(found, 1), 0);
        }
    });
    assert_eq!(analyzed, [PathBuf::from("old"), PathBuf::from("new")]);
    assert_eq!(counts, [(1, 2), (2, 2)]);
    assert_eq!(ends, 1);
    // The next run starts its own count.
    assert_eq!(queue.lock().unwrap().add(vec!["later".into()], 1), 1);
    assert_eq!(drain(&queue, |_| {}).1, [(1, 1)]);
}

#[test]
fn a_track_that_stays_unanalyzed_is_tried_once_per_rescan() {
    let queue = Mutex::new(AnalysisQueue::new());
    let broken = || vec![PathBuf::from("broken")];
    assert_eq!(queue.lock().unwrap().add(broken(), 1), 1);
    assert_eq!(queue.lock().unwrap().add(broken(), 1), 0);
    assert_eq!(drain(&queue, |_| {}).0, broken());

    // Two rescans find it while a worker is still on it: one more try.
    assert_eq!(queue.lock().unwrap().add(broken(), 1), 1);
    let tries = AtomicUsize::new(0);
    let (analyzed, _, ends) = drain(&queue, |_| {
        if tries.fetch_add(1, Ordering::SeqCst) == 0 {
            queue.lock().unwrap().add(broken(), 1);
            queue.lock().unwrap().add(broken(), 1);
        }
    });
    assert_eq!(analyzed.len(), 2);
    assert_eq!(ends, 1);
}

#[test]
fn a_file_is_never_in_two_hands_and_later_files_get_more_workers() {
    let mut queue = AnalysisQueue::new();
    assert_eq!(queue.add(vec!["a".into()], 4), 1);
    assert_eq!(queue.take(), Some("a".into()));
    assert_eq!(queue.add(vec!["a".into(), "b".into(), "c".into()], 4), 3);
    assert_eq!(queue.take(), Some("b".into()));
    assert_eq!(queue.take(), Some("c".into()));
    // "a" is held, so this worker ends and the holder takes it again.
    assert_eq!(queue.take(), None);
    assert_eq!(queue.workers, 3);
    queue.finish(Path::new("a"), false);
    assert_eq!(queue.take(), Some("a".into()));
}

#[test]
fn progress_rows_carry_a_label_saved_after_the_analysis_started() {
    let dir = TempDir::new("label");
    let track = dir.0.join("track.wav");
    std::fs::write(&track, b"synthetic").unwrap();
    let queue = Mutex::new(AnalysisQueue::new());
    queue
        .lock()
        .unwrap()
        .add(vec!["earlier".into(), track.clone()], 1);
    let rows = Mutex::new(Vec::new());
    run_analysis_worker(
        &queue,
        |path| {
            if path == Path::new("earlier") {
                set_label_impl(&dir.0, &dir.0, &track, Some(false)).unwrap();
                return unanalyzed_row(path);
            }
            let hash = store_cache::content_hash(&dir.0, path).unwrap();
            analyzed_row(path, &dir.0, &dir.0, Some(&hash))
        },
        |progress| rows.lock().unwrap().push(progress.row),
        || {},
    );
    assert_eq!(rows.lock().unwrap()[1].label, Some(false));
}
