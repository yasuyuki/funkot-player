use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use funkot_player_core::tag_core::store::Tag as TrackTag;
#[cfg(test)]
pub use funkot_player_core::tag_core::year::{resolve_year, YearResolution};
pub use funkot_player_core::tag_core::year::{Metadata, YearCandidate, YearSemantic};
use symphonia::{
    core::{
        formats::{probe::Hint, FormatOptions},
        io::MediaSourceStream,
        meta::{MetadataOptions, StandardTag, Tag},
    },
    default::get_probe,
};

pub fn probe(path: &Path) -> Result<Metadata, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|extension| extension.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|error| error.to_string())?;

    let mut metadata = Metadata::default();
    let mut log = format.metadata();
    while let Some(revision) = log.current() {
        for tag in &revision.media.tags {
            collect_tag(tag, &mut metadata);
        }
        for track in &revision.per_track {
            for tag in &track.metadata.tags {
                collect_tag(tag, &mut metadata);
            }
        }
        if log.pop().is_none() {
            break;
        }
    }
    collect_wav_info_fallback(path, &mut metadata)?;
    Ok(metadata)
}

fn collect_tag(tag: &Tag, metadata: &mut Metadata) {
    let raw_key = tag.raw.key.clone();
    let raw_value = tag.raw.value.to_string();
    match &tag.std {
        Some(StandardTag::TrackTitle(value)) => {
            if let Some(value) = cleaned(value) {
                metadata.title = Some(value);
            }
        }
        Some(StandardTag::Artist(value)) => {
            if let Some(value) = cleaned(value) {
                metadata.artist = Some(value);
            }
        }
        Some(StandardTag::Genre(value)) => push_genre(metadata, value),
        _ => {
            if is_genre_key(&raw_key) {
                push_genre(metadata, &raw_value);
            }
        }
    }

    if let Some(semantic) = year_semantic(tag, &raw_key) {
        push_candidate(metadata, raw_key, raw_value, semantic);
    }
}

const MAX_RIFF_INFO_VALUE_BYTES: u64 = 1024 * 1024;

/// Symphonia 0.6's `WavReader` parses local RIFF INFO but discards it when it
/// constructs the reader (`opts.external_data.metadata.unwrap_or_default()`).
/// Read the four documented fields directly as a narrow, read-only fallback.
fn collect_wav_info_fallback(path: &Path, metadata: &mut Metadata) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"))
    {
        return Ok(());
    }
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let file_len = file.metadata().map_err(|error| error.to_string())?.len();
    let mut header = [0_u8; 12];
    if file.read_exact(&mut header).is_err() || &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return Ok(());
    }
    let riff_len = u64::from(u32::from_le_bytes(
        header[4..8].try_into().expect("four bytes"),
    ));
    let riff_end = 8_u64.checked_add(riff_len).ok_or("malformed RIFF size")?;
    if riff_end > file_len {
        return Err("malformed RIFF: declared size exceeds file".into());
    }

    loop {
        let mut chunk = [0_u8; 8];
        if file.read_exact(&mut chunk).is_err() {
            return Ok(());
        }
        let size = u64::from(u32::from_le_bytes(
            chunk[4..].try_into().expect("four bytes"),
        ));
        let chunk_start = file.stream_position().map_err(|error| error.to_string())?;
        let padded_size = size
            .checked_add(size % 2)
            .ok_or("malformed RIFF chunk size")?;
        if !matches!(chunk_start.checked_add(padded_size), Some(end) if end <= riff_end) {
            return Err("malformed RIFF: chunk exceeds declared bounds".into());
        }
        if &chunk[..4] != b"LIST" || size < 4 {
            skip_riff_bytes(&mut file, size).map_err(|error| error.to_string())?;
            continue;
        }
        let mut form = [0_u8; 4];
        file.read_exact(&mut form)
            .map_err(|_| "malformed RIFF LIST form")?;
        if &form != b"INFO" {
            skip_riff_bytes(&mut file, size - 4).map_err(|error| error.to_string())?;
            continue;
        }
        let mut remaining = size - 4;
        while remaining >= 8 {
            let mut field = [0_u8; 8];
            file.read_exact(&mut field)
                .map_err(|_| "malformed RIFF INFO field")?;
            remaining -= 8;
            let value_len = u64::from(u32::from_le_bytes(
                field[4..].try_into().expect("four bytes"),
            ));
            let padding = value_len % 2;
            if !matches!(value_len.checked_add(padding), Some(len) if len <= remaining) {
                return Err("malformed RIFF INFO field length".into());
            }
            let key: &[u8; 4] = field[..4].try_into().expect("four bytes");
            if matches!(key, b"INAM" | b"IART" | b"ICRD" | b"IGNR") {
                if value_len > MAX_RIFF_INFO_VALUE_BYTES {
                    seek_riff_bytes(&mut file, value_len).map_err(|error| error.to_string())?;
                    diagnostic_once(
                        metadata,
                        format!(
                            "ignored oversized RIFF INFO value: {}",
                            String::from_utf8_lossy(key)
                        ),
                    );
                    remaining -= value_len;
                    if padding == 1 {
                        file.seek(SeekFrom::Current(1))
                            .map_err(|error| error.to_string())?;
                        remaining -= 1;
                    }
                    continue;
                }
                let value_len_usize =
                    usize::try_from(value_len).map_err(|_| "RIFF INFO value too large")?;
                let mut value = vec![0_u8; value_len_usize];
                file.read_exact(&mut value)
                    .map_err(|_| "truncated RIFF INFO value")?;
                let value = String::from_utf8_lossy(&value);
                collect_riff_info(key, &value, metadata);
            } else {
                seek_riff_bytes(&mut file, value_len).map_err(|error| error.to_string())?;
            }
            remaining -= value_len;
            if padding == 1 {
                file.seek(SeekFrom::Current(1))
                    .map_err(|error| error.to_string())?;
                remaining -= 1;
            }
        }
        if remaining != 0 {
            return Err("malformed RIFF INFO trailing bytes".into());
        }
        return Ok(());
    }
}

fn skip_riff_bytes(file: &mut File, bytes: u64) -> std::io::Result<()> {
    let padded = bytes
        .checked_add(bytes % 2)
        .ok_or_else(|| std::io::Error::other("RIFF chunk too large"))?;
    seek_riff_bytes(file, padded)
}

fn seek_riff_bytes(file: &mut File, bytes: u64) -> std::io::Result<()> {
    let offset = i64::try_from(bytes).map_err(|_| std::io::Error::other("RIFF chunk too large"))?;
    file.seek(SeekFrom::Current(offset)).map(|_| ())
}

fn collect_riff_info(key: &[u8; 4], value: &str, metadata: &mut Metadata) {
    let value = value.trim_matches('\0');
    match key {
        b"INAM" => {
            if let Some(value) = cleaned(value) {
                metadata.title = Some(value)
            }
        }
        b"IART" => {
            if let Some(value) = cleaned(value) {
                metadata.artist = Some(value)
            }
        }
        b"IGNR" => push_genre(metadata, value),
        b"ICRD" => push_candidate(
            metadata,
            "ICRD".into(),
            value.to_owned(),
            YearSemantic::Recording,
        ),
        _ => {}
    }
}

fn push_candidate(
    metadata: &mut Metadata,
    raw_key: String,
    raw_value: String,
    semantic: YearSemantic,
) {
    let candidate = YearCandidate::new(raw_key, raw_value, semantic);
    if !metadata.year_candidates.contains(&candidate) {
        metadata.year_candidates.push(candidate);
    }
}

fn cleaned(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && !value.chars().any(char::is_control)).then(|| value.to_owned())
}

fn push_genre(metadata: &mut Metadata, value: &str) {
    match TrackTag::new(value) {
        Ok(tag) => metadata.genres.push(tag.value),
        Err(_) => diagnostic_once(metadata, "ignored invalid genre value".into()),
    }
}

fn diagnostic_once(metadata: &mut Metadata, message: String) {
    if !metadata
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic == &message)
    {
        metadata.diagnostics.push(message);
    }
}

fn is_genre_key(key: &str) -> bool {
    matches!(
        key.to_ascii_uppercase().as_str(),
        "TCON" | "GENRE" | "IGNR" | "©GEN"
    )
}

fn year_semantic(tag: &Tag, raw_key: &str) -> Option<YearSemantic> {
    // Raw field semantics take precedence over Symphonia's convenient standard
    // mapping: DATE means generic for Vorbis, while an MP4 `©day` is release.
    // TDAT/TDA and TIME/TIM are explicitly not years even if a reader assigns
    // them a date-related StandardTag.
    match raw_key.to_ascii_uppercase().as_str() {
        "TDAT" | "TDA" | "TIME" | "TIM" | "IDIT" => return None,
        "TDRC" | "TYER" | "TYE" | "RECORDINGDATE" | "RECORDINGYEAR" | "ICRD" => {
            return Some(YearSemantic::Recording)
        }
        "DATE" | "YEAR" => return Some(YearSemantic::Generic),
        "TDRL" | "RELEASEDATE" | "RELEASEYEAR" | "©DAY" => return Some(YearSemantic::Release),
        "TDOR"
        | "TORY"
        | "TOR"
        | "ORIGINALDATE"
        | "ORIGINALYEAR"
        | "ORIGINALRECORDINGDATE"
        | "ORIGINALRECORDINGYEAR" => return Some(YearSemantic::Original),
        _ => {}
    }
    match tag.std.as_ref() {
        Some(StandardTag::RecordingDate(_))
        | Some(StandardTag::RecordingTime(_))
        | Some(StandardTag::RecordingYear(_)) => Some(YearSemantic::Recording),
        Some(StandardTag::ReleaseDate(_))
        | Some(StandardTag::ReleaseTime(_))
        | Some(StandardTag::ReleaseYear(_)) => Some(YearSemantic::Release),
        Some(StandardTag::OriginalRecordingDate(_))
        | Some(StandardTag::OriginalRecordingTime(_))
        | Some(StandardTag::OriginalRecordingYear(_))
        | Some(StandardTag::OriginalReleaseDate(_))
        | Some(StandardTag::OriginalReleaseTime(_))
        | Some(StandardTag::OriginalReleaseYear(_)) => Some(YearSemantic::Original),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::Arc};

    #[test]
    fn observed_shapes_resolve_from_synthetic_audio() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/metadata");
        for (name, key, raw, semantic) in [
            ("release-year.m4a", "©day", "2024", YearSemantic::Release),
            (
                "duplicate-year.mp3",
                "TYER",
                "2024\n2024",
                YearSemantic::Recording,
            ),
        ] {
            let m = probe(&fixtures.join(name)).unwrap();
            assert!(m
                .year_candidates
                .iter()
                .any(|c| c.raw_key == key && c.raw_value == raw && c.semantic == semantic));
            assert_eq!(
                resolve_year(&m.year_candidates, 2026),
                YearResolution::Ready {
                    year: 2024,
                    semantic
                }
            );
        }
    }

    #[test]
    fn time_and_partial_date_keys_are_not_year_keys() {
        let time = Tag::new_from_parts(
            "TIME",
            "2024",
            Some(StandardTag::RecordingDate(Arc::new("2024".into()))),
        );
        let date = Tag::new_from_parts("TDAT", "1806", None);
        let digitized = Tag::new_from_parts(
            "IDIT",
            "2024",
            Some(StandardTag::RecordingDate(Arc::new("2024".into()))),
        );
        assert_eq!(year_semantic(&time, &time.raw.key), None);
        assert_eq!(year_semantic(&date, &date.raw.key), None);
        assert_eq!(year_semantic(&digitized, &digitized.raw.key), None);
        for standard in [
            StandardTag::EncodingDate(Arc::new("2024".into())),
            StandardTag::TaggingDate(Arc::new("2024".into())),
            StandardTag::DigitizedDate(Arc::new("2024".into())),
        ] {
            let tag = Tag::new_from_parts("non-year", "2024", Some(standard));
            assert_eq!(year_semantic(&tag, &tag.raw.key), None);
        }
    }

    #[test]
    fn raw_date_meaning_overrides_a_reader_release_mapping() {
        let date = Tag::new_from_parts(
            "DATE",
            "2024",
            Some(StandardTag::ReleaseDate(Arc::new("2024".into()))),
        );
        assert_eq!(
            year_semantic(&date, &date.raw.key),
            Some(YearSemantic::Generic)
        );
    }

    #[test]
    fn real_synthetic_fixtures_probe_without_writing_bytes_or_mtime() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/metadata");
        for (name, title) in [
            ("id3v23.mp3", "Synthetic 3"),
            ("id3v24.mp3", "Synthetic 4"),
            ("vorbis.flac", "Synthetic FLAC"),
            ("vorbis.ogg", "Synthetic Ogg"),
            ("release-only.m4a", "Synthetic M4A"),
            ("release-year.m4a", "Synthetic M4A"),
            ("duplicate-year.mp3", "Synthetic 3"),
            ("riff-info.wav", "Synthetic WAV"),
        ] {
            let path = fixtures.join(name);
            let before_bytes = fs::read(&path).unwrap();
            let before_mtime = fs::metadata(&path).unwrap().modified().unwrap();
            let metadata = probe(&path).unwrap();
            assert_eq!(metadata.title.as_deref(), Some(title), "{name}");
            assert_eq!(metadata.artist.as_deref(), Some("Fixture Artist"), "{name}");
            assert_eq!(fs::read(&path).unwrap(), before_bytes, "{name}");
            assert_eq!(
                fs::metadata(&path).unwrap().modified().unwrap(),
                before_mtime,
                "{name}"
            );
        }
    }

    #[test]
    fn synthetic_fixture_year_states_and_repeated_genres_are_observable() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/metadata");
        let flac = probe(&fixtures.join("vorbis.flac")).unwrap();
        assert_eq!(flac.genres, vec!["Funkot", "Breakbeat"]);
        assert!(matches!(
            resolve_year(&flac.year_candidates, 2026),
            YearResolution::Ready { year: 2024, .. }
        ));
        assert!(matches!(
            resolve_year(
                &probe(&fixtures.join("future.mp3")).unwrap().year_candidates,
                2026
            ),
            YearResolution::Future { .. }
        ));
        assert!(matches!(
            resolve_year(
                &probe(&fixtures.join("invalid.flac"))
                    .unwrap()
                    .year_candidates,
                2026
            ),
            YearResolution::Invalid { .. }
        ));
        assert!(matches!(
            resolve_year(
                &probe(&fixtures.join("conflicting.flac"))
                    .unwrap()
                    .year_candidates,
                2026
            ),
            YearResolution::Conflict { .. }
        ));
        assert_eq!(
            resolve_year(
                &probe(&fixtures.join("release-only.m4a"))
                    .unwrap()
                    .year_candidates,
                2026
            ),
            YearResolution::Ready {
                year: 2022,
                semantic: YearSemantic::Release
            }
        );
        assert_eq!(
            resolve_year(
                &probe(&fixtures.join("original-only.mp3"))
                    .unwrap()
                    .year_candidates,
                2026
            ),
            YearResolution::Missing
        );
        assert_eq!(
            resolve_year(
                &probe(&fixtures.join("id3-time-only.mp3"))
                    .unwrap()
                    .year_candidates,
                2026
            ),
            YearResolution::Missing
        );
        assert_eq!(
            probe(&fixtures.join("tagless.wav")).unwrap(),
            Metadata::default()
        );
    }

    #[test]
    fn malformed_riff_info_length_is_an_error_before_any_large_allocation() {
        let path = std::env::temp_dir().join(format!(
            "funkot-malformed-riff-info-{}.wav",
            std::process::id()
        ));
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&24_u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"LIST");
        bytes.extend_from_slice(&12_u32.to_le_bytes());
        bytes.extend_from_slice(b"INFOINAM");
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        fs::write(&path, bytes).unwrap();
        let mut metadata = Metadata::default();
        let result = collect_wav_info_fallback(&path, &mut metadata);
        fs::remove_file(&path).unwrap();
        assert!(
            matches!(result, Err(ref error) if error.contains("field length")),
            "{result:?}"
        );
        assert_eq!(metadata, Metadata::default());
    }

    #[test]
    fn in_bounds_oversized_riff_title_and_date_are_skipped_with_diagnostics() {
        let path = std::env::temp_dir().join(format!(
            "funkot-oversized-riff-info-{}.wav",
            std::process::id()
        ));
        let value_len = (MAX_RIFF_INFO_VALUE_BYTES + 1) as u32;
        let value = vec![b'x'; value_len as usize];
        let list_size = 4_u64
            + 8
            + u64::from(value_len)
            + (u64::from(value_len) % 2)
            + 8
            + u64::from(value_len)
            + (u64::from(value_len) % 2);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"LIST");
        bytes.extend_from_slice(&(list_size as u32).to_le_bytes());
        bytes.extend_from_slice(b"INFO");
        for key in [b"INAM", b"ICRD"] {
            bytes.extend_from_slice(key);
            bytes.extend_from_slice(&value_len.to_le_bytes());
            bytes.extend_from_slice(&value);
            if value_len % 2 == 1 {
                bytes.push(0);
            }
        }
        let riff_size = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&riff_size.to_le_bytes());
        fs::write(&path, bytes).unwrap();
        let mut metadata = Metadata::default();
        let result = collect_wav_info_fallback(&path, &mut metadata);
        fs::remove_file(&path).unwrap();
        assert_eq!(result, Ok(()));
        assert_eq!(metadata.title, None);
        assert!(metadata.year_candidates.is_empty());
        assert!(metadata
            .diagnostics
            .iter()
            .any(|message| message.contains("INAM")));
        assert!(metadata
            .diagnostics
            .iter()
            .any(|message| message.contains("ICRD")));
    }

    #[test]
    fn invalid_genre_does_not_discard_valid_sibling_or_normalized_metadata() {
        let mut metadata = Metadata::default();
        collect_riff_info(b"INAM", "  Metadata title\0", &mut metadata);
        push_genre(&mut metadata, "\0invalid");
        push_genre(&mut metadata, "  e\u{301}  ");
        push_genre(&mut metadata, "Funkot");
        push_genre(&mut metadata, &"x".repeat(129));
        push_genre(&mut metadata, &format!("  {}  ", "e\u{301}".repeat(128)));
        assert_eq!(metadata.title.as_deref(), Some("Metadata title"));
        assert_eq!(
            metadata.genres,
            vec!["é".into(), "Funkot".into(), "é".repeat(128)]
        );
        assert_eq!(metadata.diagnostics, vec!["ignored invalid genre value"]);
    }
}
