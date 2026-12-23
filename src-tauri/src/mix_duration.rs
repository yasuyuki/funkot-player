//! How long a run of tracks stays on air when the engine plays it with
//! automatic transitions.
//!
//! `funkot_core` derives these markers privately while it prepares a track
//! (`engine::finish_prepare`, `engine::prepare_output_markers`) and plans a
//! transition (`transition_geometry::plan_transition`). This module repeats
//! those formulas on the cached analysis, without decoding audio. It drops
//! the corrections that need the rendered samples: the downbeat refinement
//! and the phase nudge of the incoming entry each move a marker by at most
//! about one beat. Keep the formulas in step with the pinned core by hand.

use funkot_core::{EngineOptions, TrackAnalysis, MAIN_GAP_BARS, NOMINAL_BPM};

const BEATS_PER_BAR: f64 = 4.0;

/// One analysed track on the output timeline, in seconds after the tempo
/// stretch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TrackTiming {
    /// Length of the whole stretched track.
    pub(crate) full: f64,
    /// Where the track starts when nothing before it is mixed in.
    first_downbeat: f64,
    /// Where the transition to the next track starts (`outro_start_out`).
    trigger: f64,
    intro_bars: u32,
    outro_bars: u32,
}

impl TrackTiming {
    /// `None` when `analysis.sample_rate` is `0` (an incomplete or stripped
    /// cache entry), the only input that leaves the timeline undefined.
    pub(crate) fn from_analysis(analysis: &TrackAnalysis, options: &EngineOptions) -> Option<Self> {
        if analysis.sample_rate == 0 {
            return None;
        }
        let sample_rate = f64::from(analysis.sample_rate);
        // finish_prepare: stretch so the intro BPM lands on the target BPM.
        let intro_bpm = if analysis.intro_bpm.is_finite() && analysis.intro_bpm > 0.0 {
            analysis.intro_bpm
        } else {
            NOMINAL_BPM
        };
        let speed = options.target_bpm() / intro_bpm;
        let out = |frames: u64| frames as f64 / sample_rate / speed;
        let full = out(analysis.total_frames);
        let bar = bar_secs(options);
        let first_downbeat = out(analysis.first_downbeat).min(full);
        // prepare_output_markers: a cached outro start becomes a whole number
        // of intro bars after the first downbeat; without one the trigger is
        // anchored `outro_bars` before the end.
        let trigger = if analysis.outro_start > 0 {
            let bar_in = (60.0 / intro_bpm * sample_rate * BEATS_PER_BAR).max(1.0);
            let bars = if analysis.outro_start > analysis.first_downbeat {
                ((analysis.outro_start - analysis.first_downbeat) as f64 / bar_in).round()
            } else {
                0.0
            };
            first_downbeat + bars * bar
        } else {
            full - f64::from(analysis.outro_bars) * bar
        }
        .clamp(0.0, full);
        Some(Self {
            full,
            first_downbeat,
            trigger,
            intro_bars: analysis.intro_bars,
            outro_bars: analysis.outro_bars,
        })
    }
}

/// The on-air length of a run, and how many of its tracks had no analysis to
/// count.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct MixDuration {
    pub secs: f64,
    pub unanalyzed: usize,
}

/// On-air length of `tracks` played in order with automatic transitions.
///
/// `None` marks a track without a usable analysis. It is left out, and its
/// neighbours are timed as if they followed each other.
///
/// The first track starts at its first downbeat (`start_track`). Every later
/// track enters `skip` bars into its intro (`plan_transition`). A track is on
/// air from its entry until its trigger, where the next track takes over the
/// timeline; the last track plays through to its end. So the overlap of each
/// transition is counted once, on the incoming side.
pub(crate) fn mix_duration(
    tracks: impl IntoIterator<Item = Option<TrackTiming>>,
    options: &EngineOptions,
) -> MixDuration {
    let bar = bar_secs(options);
    let mut unanalyzed = 0;
    let mut secs = 0.0;
    let mut playing: Option<(TrackTiming, f64)> = None;
    for track in tracks {
        let Some(next) = track else {
            unanalyzed += 1;
            continue;
        };
        let entry = match playing {
            None => next.first_downbeat,
            Some((prev, prev_entry)) => {
                secs += (prev.trigger - prev_entry).max(0.0);
                let skip = intro_skip_bars(options.fade_bars, next.intro_bars, prev.outro_bars);
                (next.first_downbeat + f64::from(skip) * bar).min(next.full)
            }
        };
        playing = Some((next, entry));
    }
    if let Some((last, entry)) = playing {
        secs += (last.full - entry).max(0.0);
    }
    MixDuration { secs, unanalyzed }
}

fn bar_secs(options: &EngineOptions) -> f64 {
    60.0 / options.target_bpm() * BEATS_PER_BAR
}

/// `plan_transition(fade_bars, intro_bars, outro_bars).skip`: the incoming
/// intro bars that are passed over so its main starts `m` bars after entry.
fn intro_skip_bars(fade_bars: u32, intro_bars: u32, outro_bars: u32) -> u32 {
    let fade = fade_bars
        .min(intro_bars.saturating_sub(MAIN_GAP_BARS) / 2)
        .min(outro_bars / 2);
    let m = (2 * fade + MAIN_GAP_BARS).min(intro_bars);
    intro_bars.saturating_sub(m)
}

/// A 48 kHz track at `bpm` whose markers sit on whole source bars.
#[cfg(test)]
pub(crate) fn test_analysis(
    bpm: f64,
    first_downbeat_bars: u32,
    body_bars: u32,
    tail_bars: u32,
    intro_bars: u32,
    outro_bars: u32,
) -> TrackAnalysis {
    const SR: u32 = 48_000;
    let bar = |bars: u32| (f64::from(bars) * 240.0 / bpm * f64::from(SR)).round() as u64;
    TrackAnalysis {
        version: funkot_core::cache::CACHE_VERSION,
        file_name: "t.wav".into(),
        sample_rate: SR,
        total_frames: bar(first_downbeat_bars + body_bars + tail_bars),
        intro_bpm: bpm,
        outro_bpm: bpm,
        first_downbeat: bar(first_downbeat_bars),
        outro_start: bar(first_downbeat_bars + body_bars),
        intro_bars,
        track_bars: 0,
        outro_bars,
        outro_structure_bars: 0,
        bars_estimated_low_confidence: false,
        intro_bars_low_confidence: false,
        outro_bars_low_confidence: false,
        intro_bars_manual: false,
        outro_bars_manual: false,
        outro_structure_bars_manual: false,
        needs_reanalysis: false,
        is_funkot: true,
        classify_scores: None,
        rms_dbfs: -14.0,
        gain_db: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(a: &TrackAnalysis) -> TrackTiming {
        TrackTiming::from_analysis(a, &EngineOptions::default()).unwrap()
    }

    fn close(got: f64, want: f64) {
        assert!((got - want).abs() < 1e-3, "got {got}, want {want}");
    }

    /// One bar at the default 198 BPM target.
    const BAR: f64 = 240.0 / 198.0;

    #[test]
    fn full_length_scales_by_target_over_intro_bpm() {
        let mut a = test_analysis(180.0, 0, 0, 0, 0, 0);
        a.total_frames = 48_000 * 200;
        close(timing(&a).full, 200.0 / 1.1);
    }

    #[test]
    fn missing_or_invalid_tempo_stretches_from_the_nominal_bpm() {
        let mut a = test_analysis(180.0, 2, 100, 4, 32, 16);
        let nominal = timing(&a);
        for bpm in [f64::NAN, 0.0, -3.0] {
            a.intro_bpm = bpm;
            assert_eq!(timing(&a), nominal);
        }
    }

    #[test]
    fn sample_rate_zero_has_no_timeline() {
        let mut a = test_analysis(180.0, 0, 10, 0, 0, 0);
        a.sample_rate = 0;
        assert_eq!(
            TrackTiming::from_analysis(&a, &EngineOptions::default()),
            None
        );
    }

    #[test]
    fn a_single_track_plays_from_its_first_downbeat_to_its_end() {
        let a = test_analysis(170.0, 3, 120, 6, 32, 16);
        let got = mix_duration([Some(timing(&a))], &EngineOptions::default());
        assert_eq!(got.unanalyzed, 0);
        close(got.secs, 126.0 * BAR);
    }

    #[test]
    fn each_transition_skips_intro_and_counts_the_overlap_once() {
        // Both tracks: 1 bar before the first downbeat, 100 bars to the
        // trigger, 16 bars after it, a 32-bar intro and 16-bar outro trigger.
        // The default 4-bar fades give m = 16, so B enters 16 bars into its
        // intro. A is on air for its 100 body bars, B from bar 16 to its end.
        let a = test_analysis(180.0, 1, 100, 16, 32, 16);
        let b = test_analysis(175.0, 1, 100, 16, 32, 16);
        let got = mix_duration(
            [Some(timing(&a)), Some(timing(&b))],
            &EngineOptions::default(),
        );
        close(got.secs, (100.0 + (116.0 - 16.0)) * BAR);
        // Summing the stretched lengths would also count both lead-ins (2),
        // A's tail under the transition (16) and B's skipped intro (16).
        close(timing(&a).full + timing(&b).full - got.secs, 34.0 * BAR);
    }

    #[test]
    fn short_intros_and_outros_shrink_the_skip_like_plan_transition() {
        assert_eq!(intro_skip_bars(4, 32, 16), 16);
        assert_eq!(intro_skip_bars(4, 12, 16), 0);
        assert_eq!(intro_skip_bars(4, 20, 4), 8);
        assert_eq!(intro_skip_bars(4, 0, 16), 0);
        assert_eq!(intro_skip_bars(0, 32, 16), 24);
    }

    #[test]
    fn unanalysed_tracks_are_counted_and_left_out() {
        let a = test_analysis(180.0, 0, 64, 16, 32, 16);
        let got = mix_duration([None, Some(timing(&a)), None], &EngineOptions::default());
        assert_eq!(got.unanalyzed, 2);
        close(got.secs, 80.0 * BAR);
        assert_eq!(
            mix_duration([], &EngineOptions::default()),
            MixDuration {
                secs: 0.0,
                unanalyzed: 0
            }
        );
    }

    #[test]
    fn an_entry_past_the_trigger_hands_over_at_once() {
        // The trigger sits 4 bars after the first downbeat, before the 16-bar
        // skip, so the track adds nothing between entry and handover.
        let a = test_analysis(180.0, 0, 64, 16, 32, 16);
        let b = test_analysis(180.0, 0, 4, 100, 32, 16);
        let c = test_analysis(180.0, 0, 64, 16, 32, 16);
        let got = mix_duration(
            [a, b, c].iter().map(|x| Some(timing(x))),
            &EngineOptions::default(),
        );
        close(got.secs, (64.0 + 0.0 + (80.0 - 16.0)) * BAR);
    }

    #[test]
    fn without_a_cached_outro_start_the_trigger_is_anchored_from_the_end() {
        let mut a = test_analysis(180.0, 0, 64, 16, 32, 16);
        a.outro_start = 0;
        let b = test_analysis(180.0, 0, 64, 16, 32, 16);
        let got = mix_duration(
            [Some(timing(&a)), Some(timing(&b))],
            &EngineOptions::default(),
        );
        close(got.secs, (64.0 + 64.0) * BAR);
    }
}
