//! Share-import decisions: sanitize a display name, number collisions, and walk staging.
use crate::ports::driven::media_files::MediaFiles;
use std::path::{Path, PathBuf};

pub const SUPPORTED_EXTENSIONS: &[&str] = &["wav", "mp3", "flac", "m4a", "ogg"];

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImportResult {
    pub tracks: u32,
    pub skipped: u32,
    pub failed: u32,
    pub in_flight: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportDecision {
    Skip,
    CopyTo(PathBuf),
}

/// Last path component after `/` and `\`, rejecting `.`, `..` and an empty name.
pub fn sanitize_display_name(raw: &str) -> Option<String> {
    let name = raw.rsplit(['/', '\\']).next().unwrap_or(raw).trim();
    if name.is_empty() || name == "." || name == ".." {
        None
    } else {
        Some(name.to_string())
    }
}

pub fn is_supported_track(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|e| {
            SUPPORTED_EXTENSIONS
                .iter()
                .any(|allowed| e.eq_ignore_ascii_case(allowed))
        })
        .unwrap_or(false)
}

pub fn classify_import(
    candidate: &Path,
    music_dir: &Path,
    exists: impl Fn(&Path) -> bool,
) -> ImportDecision {
    if !is_supported_track(candidate) {
        return ImportDecision::Skip;
    }
    let Some(raw) = candidate.file_name().and_then(|n| n.to_str()) else {
        return ImportDecision::Skip;
    };
    let Some(file_name) = sanitize_display_name(raw) else {
        return ImportDecision::Skip;
    };
    let stem = Path::new(&file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let ext = Path::new(&file_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let visible_stem = stem.trim_start_matches('.');
    if visible_stem.is_empty() {
        return ImportDecision::Skip;
    }
    let mut n: u32 = 1;
    loop {
        let name = if n == 1 {
            format!("{visible_stem}.{ext}")
        } else {
            format!("{visible_stem} ({n}).{ext}")
        };
        let dest = music_dir.join(&name);
        if !exists(&dest) {
            return ImportDecision::CopyTo(dest);
        }
        n += 1;
    }
}

/// Copy through a sibling temp file so a crash never leaves a half-written track.
pub fn copy_atomic_with(
    src: &Path,
    dest: &Path,
    copy: impl FnOnce(&Path, &Path) -> std::io::Result<u64>,
    rename: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    remove_tmp: impl FnOnce(&Path),
) -> std::io::Result<()> {
    let Some(parent) = dest.parent() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "dest has no parent",
        ));
    };
    let tmp = parent.join(".funkot-import.part");
    let result = copy(src, &tmp).and_then(|_bytes| rename(&tmp, dest));
    if result.is_err() {
        remove_tmp(&tmp);
    }
    result
}

pub fn copy_atomic(media: &impl MediaFiles, src: &Path, dest: &Path) -> std::io::Result<()> {
    copy_atomic_with(
        src,
        dest,
        |from, to| media.copy(from, to),
        |from, to| media.rename(from, to),
        |tmp| {
            let _ = media.remove_file(tmp);
        },
    )
}

fn remove_staged(media: &impl MediaFiles, staged: &Path) {
    let removed = if media.is_dir(staged).unwrap_or(false) {
        media.remove_dir_all(staged)
    } else {
        media.remove_file(staged)
    };
    if let Err(e) = removed {
        if e.kind() != std::io::ErrorKind::NotFound {
            log::warn!("cannot remove staged import {}: {e}", staged.display());
        }
    }
}

fn is_part(staged: &Path) -> bool {
    staged.extension().and_then(|e| e.to_str()) == Some("part")
}

/// Import and remove one staging entry. A `.part` is kept while a copy may still write it.
pub fn take_staged_import(
    media: &impl MediaFiles,
    staged: &Path,
    music_dir: &Path,
    mut has_in_flight: impl FnMut() -> Result<bool, String>,
    result: &mut ImportResult,
) {
    if is_part(staged) {
        if result.in_flight {
            return;
        }
        match has_in_flight() {
            Ok(true) => result.in_flight = true,
            Ok(false) => remove_staged(media, staged),
            Err(e) => log::warn!("keeping {}: {e}", staged.display()),
        }
        return;
    }
    let files = if media.is_dir(staged).unwrap_or(false) {
        match media.read_dir(staged) {
            Ok(mut files) => {
                files.sort();
                files
            }
            Err(e) => {
                result.failed += 1;
                log::warn!("cannot read staged import {}: {e}", staged.display());
                return;
            }
        }
    } else {
        vec![staged.to_path_buf()]
    };
    for file in files {
        match classify_import(&file, music_dir, |p| media.exists(p).unwrap_or(false)) {
            ImportDecision::Skip => result.skipped += 1,
            ImportDecision::CopyTo(dest) => match copy_atomic(media, &file, &dest) {
                Ok(()) => result.tracks += 1,
                Err(e) => {
                    result.failed += 1;
                    log::warn!(
                        "cannot import {} to {}: {e}",
                        file.display(),
                        dest.display()
                    );
                }
            },
        }
    }
    remove_staged(media, staged);
}

/// Walk the staging directory after the caller has already observed `in_flight`.
pub fn take_pending_import(
    media: &impl MediaFiles,
    staging_dir: &Path,
    music_dir: &Path,
    in_flight: bool,
    failed: u32,
    mut has_in_flight: impl FnMut() -> Result<bool, String>,
) -> Result<ImportResult, String> {
    let mut result = ImportResult {
        in_flight,
        failed,
        ..ImportResult::default()
    };
    let mut entries = match media.read_dir(staging_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(result),
        Err(e) => return Err(format!("cannot read {}: {e}", staging_dir.display())),
    };
    entries.sort();
    for staged in entries {
        take_staged_import(media, &staged, music_dir, &mut has_in_flight, &mut result);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::driven::media_files::FsMediaFiles;
    use std::fs;

    fn stage(staging: &Path, id: &str, name: &str, bytes: &[u8]) -> PathBuf {
        let dir = staging.join(id);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(name), bytes).unwrap();
        dir
    }

    #[test]
    fn sanitize_strips_separators_and_dot_names() {
        assert_eq!(
            sanitize_display_name("../../etc/song.mp3").as_deref(),
            Some("song.mp3")
        );
        assert_eq!(
            sanitize_display_name("..\\..\\song.mp3").as_deref(),
            Some("song.mp3")
        );
        assert_eq!(sanitize_display_name(".."), None);
        assert_eq!(sanitize_display_name("."), None);
        assert_eq!(sanitize_display_name(""), None);
    }

    #[test]
    fn classify_import_skips_an_unsupported_extension() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/photo.jpg"), music_dir, |_| false);
        assert_eq!(decision, ImportDecision::Skip);
    }

    #[test]
    fn classify_import_avoids_overwriting_an_existing_file() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/song.mp3"), music_dir, |p| {
            p == Path::new("/music/song.mp3")
        });
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/song (2).mp3"))
        );
    }

    #[test]
    fn classify_import_keeps_counting_up_past_the_first_collision() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/song.mp3"), music_dir, |p| {
            p == Path::new("/music/song.mp3") || p == Path::new("/music/song (2).mp3")
        });
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/song (3).mp3"))
        );
    }

    #[test]
    fn classify_import_keeps_the_destination_inside_music_dir() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("../../etc/song.mp3"), music_dir, |_| false);
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/song.mp3"))
        );
    }

    #[test]
    fn classify_import_strips_a_leading_dot() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/.hidden.mp3"), music_dir, |_| false);
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/hidden.mp3"))
        );
    }

    #[test]
    fn classify_import_accepts_an_uppercase_extension() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/SONG.MP3"), music_dir, |_| false);
        assert_eq!(
            decision,
            ImportDecision::CopyTo(PathBuf::from("/music/SONG.MP3"))
        );
    }

    #[test]
    fn classify_import_skips_a_bare_dotfile_extension() {
        let music_dir = Path::new("/music");
        let decision = classify_import(Path::new("/cache/.mp3"), music_dir, |_| false);
        assert_eq!(decision, ImportDecision::Skip);
    }

    #[test]
    fn classify_import_skips_paths_with_no_file_name() {
        let music_dir = Path::new("/music");
        assert_eq!(
            classify_import(Path::new("/"), music_dir, |_| false),
            ImportDecision::Skip
        );
        assert_eq!(
            classify_import(Path::new(".."), music_dir, |_| false),
            ImportDecision::Skip
        );
    }

    #[test]
    fn same_content_is_numbered_instead_of_deduplicated() {
        let staging = tempfile::tempdir().unwrap();
        let music = tempfile::tempdir().unwrap();
        fs::write(music.path().join("song.mp3"), b"same").unwrap();
        let staged = stage(staging.path(), "id-1", "song.mp3", b"same");
        let mut result = ImportResult::default();
        take_staged_import(
            &FsMediaFiles,
            &staged,
            music.path(),
            || Ok(false),
            &mut result,
        );
        assert_eq!((result.tracks, result.skipped, result.failed), (1, 0, 0));
        assert_eq!(fs::read(music.path().join("song.mp3")).unwrap(), b"same");
        assert_eq!(
            fs::read(music.path().join("song (2).mp3")).unwrap(),
            b"same"
        );
    }

    #[test]
    fn staged_files_with_the_same_display_name_are_all_imported() {
        let staging = tempfile::tempdir().unwrap();
        let music = tempfile::tempdir().unwrap();
        let first = stage(staging.path(), "id-1", "01.mp3", b"first");
        let second = stage(staging.path(), "id-2", "01.mp3", b"second");
        let legacy = staging.path().join("01.mp3");
        fs::write(&legacy, b"legacy").unwrap();
        let photo = stage(staging.path(), "id-3", "photo.jpg", b"photo");

        let mut result = ImportResult::default();
        for staged in [&first, &second, &legacy, &photo] {
            take_staged_import(
                &FsMediaFiles,
                staged,
                music.path(),
                || Ok(false),
                &mut result,
            );
        }

        assert_eq!((result.tracks, result.skipped, result.failed), (3, 1, 0));
        let read = |name: &str| fs::read(music.path().join(name)).unwrap();
        assert_eq!(read("01.mp3"), b"first");
        assert_eq!(read("01 (2).mp3"), b"second");
        assert_eq!(read("01 (3).mp3"), b"legacy");
        assert_eq!(fs::read_dir(staging.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_part_is_removed_only_when_no_copy_runs_after_it_was_listed() {
        let staging = tempfile::tempdir().unwrap();
        let music = tempfile::tempdir().unwrap();
        let part = stage(staging.path(), "id.part", "01.mp3", b"half");

        let mut result = ImportResult::default();
        take_staged_import(&FsMediaFiles, &part, music.path(), || Ok(true), &mut result);
        assert!(part.join("01.mp3").exists());
        assert!(result.in_flight, "the frontend must look again");

        take_staged_import(
            &FsMediaFiles,
            &part,
            music.path(),
            || Ok(false),
            &mut result,
        );
        assert!(part.exists(), "a copy was running during this scan");

        let mut result = ImportResult::default();
        take_staged_import(
            &FsMediaFiles,
            &part,
            music.path(),
            || Err("jni".into()),
            &mut result,
        );
        assert!(part.exists());

        let legacy = staging.path().join("02.mp3.part");
        fs::write(&legacy, b"half").unwrap();
        for abandoned in [&part, &legacy] {
            take_staged_import(
                &FsMediaFiles,
                abandoned,
                music.path(),
                || Ok(false),
                &mut result,
            );
            assert!(!abandoned.exists());
        }
        assert_eq!((result.tracks, result.skipped, result.failed), (0, 0, 0));
        assert!(!result.in_flight);
    }

    #[test]
    fn a_failed_directory_read_keeps_the_staged_original() {
        let staging = tempfile::tempdir().unwrap();
        let music = tempfile::tempdir().unwrap();
        let dir = staging.path().join("id-1");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("01.mp3"), b"keep").unwrap();

        struct Unreadable;
        impl MediaFiles for Unreadable {
            fn list(
                &self,
                _: &Path,
            ) -> std::io::Result<crate::ports::driven::media_files::Listing> {
                Err(std::io::ErrorKind::PermissionDenied.into())
            }
            fn read(&self, _: &Path) -> std::io::Result<Vec<u8>> {
                Err(std::io::ErrorKind::PermissionDenied.into())
            }
            fn is_file(&self, path: &Path) -> std::io::Result<bool> {
                Ok(path.is_file())
            }
            fn is_dir(&self, path: &Path) -> std::io::Result<bool> {
                Ok(path.is_dir())
            }
            fn read_dir(&self, _: &Path) -> std::io::Result<Vec<PathBuf>> {
                Err(std::io::ErrorKind::PermissionDenied.into())
            }
        }

        let mut result = ImportResult::default();
        take_staged_import(&Unreadable, &dir, music.path(), || Ok(false), &mut result);
        assert_eq!(result.failed, 1);
        assert!(dir.join("01.mp3").exists());
        assert!(!music.path().join("01.mp3").exists());
    }

    #[test]
    fn copy_atomic_with_removes_the_temp_file_on_copy_failure() {
        let removed = std::cell::Cell::new(None);
        let result = copy_atomic_with(
            Path::new("/staging/song.mp3"),
            Path::new("/music/song.mp3"),
            |_from, _to| Err(std::io::Error::other("boom")),
            |_from, _to| Ok(()),
            |tmp| removed.set(Some(tmp.to_path_buf())),
        );
        assert!(result.is_err());
        assert_eq!(
            removed.into_inner(),
            Some(PathBuf::from("/music/.funkot-import.part"))
        );
    }

    #[test]
    fn copy_atomic_with_removes_the_temp_file_on_rename_failure() {
        let removed = std::cell::Cell::new(None);
        let result = copy_atomic_with(
            Path::new("/staging/song.mp3"),
            Path::new("/music/song.mp3"),
            |_from, _to| Ok(0),
            |_from, _to| Err(std::io::Error::other("boom")),
            |tmp| removed.set(Some(tmp.to_path_buf())),
        );
        assert!(result.is_err());
        assert_eq!(
            removed.into_inner(),
            Some(PathBuf::from("/music/.funkot-import.part"))
        );
    }

    #[test]
    fn copy_atomic_with_leaves_the_temp_file_alone_on_success() {
        let removed = std::cell::Cell::new(false);
        let result = copy_atomic_with(
            Path::new("/staging/song.mp3"),
            Path::new("/music/song.mp3"),
            |_from, _to| Ok(0),
            |_from, _to| Ok(()),
            |_tmp| removed.set(true),
        );
        assert!(result.is_ok());
        assert!(!removed.get());
    }
}
