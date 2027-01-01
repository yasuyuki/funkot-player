//! What the player tells the outside about the current track.
use std::path::{Path, PathBuf};

/// The current track at one moment. It is empty before a track is known, and while an audition
/// plays or is being prepared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NowPlaying {
    pub track: Option<PathBuf>,
    /// Only while the main mix is heard. A paused or stalled track stays current.
    pub playing: bool,
}

/// The tags read from a file, before the display rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackText {
    pub title: Option<String>,
    pub artist: Option<String>,
}

/// The title and artist to show. A blank tag counts as absent.
pub fn display_metadata(path: &Path, tags: &TrackText) -> (String, String) {
    let text = |tag: &Option<String>| {
        tag.as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    (
        text(&tags.title).unwrap_or_else(|| file_name(path)),
        text(&tags.artist).unwrap_or_default(),
    )
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("?")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_metadata_trims_tags_and_falls_back_to_the_file_name() {
        for (title, artist, expected) in [
            (
                Some(" My Title\t"),
                Some(" The Artist "),
                ("My Title", "The Artist"),
            ),
            (None, Some("The Artist"), ("track.wav", "The Artist")),
            (Some("   "), Some("\t"), ("track.wav", "")),
            (Some("My Title"), None, ("My Title", "")),
            (None, None, ("track.wav", "")),
        ] {
            let tags = TrackText {
                title: title.map(Into::into),
                artist: artist.map(Into::into),
            };
            let (title, artist) = display_metadata(Path::new("/music/track.wav"), &tags);
            assert_eq!((title.as_str(), artist.as_str()), expected);
        }
    }
}
