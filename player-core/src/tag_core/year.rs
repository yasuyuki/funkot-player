//! The production year that a track's embedded metadata gives. Reading the metadata is the
//! caller's part: its candidates arrive with the committed index.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YearSemantic {
    #[default]
    Recording,
    Generic,
    Release,
    Original,
}

impl YearSemantic {
    fn rank(self) -> u8 {
        match self {
            Self::Recording => 0,
            Self::Generic => 1,
            Self::Release => 2,
            Self::Original => 3,
        }
    }

    fn is_auto_year(self) -> bool {
        matches!(self, Self::Recording | Self::Generic | Self::Release)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearCandidate {
    pub raw_key: String,
    pub raw_value: String,
    pub semantic: YearSemantic,
    pub rank: u8,
}

impl YearCandidate {
    pub fn new(raw_key: String, raw_value: String, semantic: YearSemantic) -> Self {
        Self {
            raw_key,
            raw_value,
            rank: semantic.rank(),
            semantic,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum YearResolution {
    Ready {
        year: u16,
        semantic: YearSemantic,
    },
    #[default]
    Missing,
    Invalid {
        candidates: Vec<YearCandidate>,
    },
    Future {
        candidates: Vec<YearCandidate>,
    },
    Conflict {
        candidates: Vec<YearCandidate>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub genres: Vec<String>,
    pub year_candidates: Vec<YearCandidate>,
    pub diagnostics: Vec<String>,
}

pub fn resolve_year(candidates: &[YearCandidate], current_year: u16) -> YearResolution {
    let Some(best_rank) = candidates
        .iter()
        .filter(|c| c.semantic.is_auto_year())
        .map(|c| c.semantic.rank())
        .min()
    else {
        return YearResolution::Missing;
    };
    let best_candidates: Vec<_> = candidates
        .iter()
        .filter(|c| c.semantic.rank() == best_rank)
        .cloned()
        .collect();
    // Symphonia RawValue::StringList serializes with newline separators. Resolve
    // those already-cached elements individually without changing extraction.
    let values: Option<Vec<u16>> = best_candidates
        .iter()
        .flat_map(|c| c.raw_value.split('\n').map(parse_year))
        .collect();
    let Some(values) = values else {
        return YearResolution::Invalid {
            candidates: best_candidates,
        };
    };
    if values.iter().any(|year| *year != values[0]) {
        return YearResolution::Conflict {
            candidates: best_candidates,
        };
    }
    if values[0] > current_year {
        return YearResolution::Future {
            candidates: best_candidates,
        };
    }
    YearResolution::Ready {
        year: values[0],
        semantic: best_candidates[0].semantic,
    }
}

fn parse_year(value: &str) -> Option<u16> {
    let value = value.trim();
    let (date, has_time) = match value.split_once('T') {
        Some((date, time)) if valid_iso_time(time) => (date, true),
        Some(_) => return None,
        None => (value, false),
    };
    let mut parts = date.split('-');
    let year = parts.next()?;
    if year.len() != 4 || !year.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let year = year.parse::<u16>().ok()?;
    if year < 1000 {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) if !has_time => Some(year),
        (Some(month), None, None) if !has_time && valid_month(month) => Some(year),
        (Some(month), Some(day), None) if valid_date(year, month, day) => Some(year),
        _ => None,
    }
}

fn valid_iso_time(value: &str) -> bool {
    let (time, offset) = if let Some(time) = value.strip_suffix('Z') {
        (time, None)
    } else if let Some(index) = value
        .char_indices()
        .skip(1)
        .find_map(|(index, ch)| matches!(ch, '+' | '-').then_some(index))
    {
        (&value[..index], Some(&value[index..]))
    } else {
        (value, None)
    };
    if let Some(offset) = offset {
        if !offset.is_ascii() {
            return false;
        }
        let Some((sign, offset)) = offset.chars().next().map(|sign| (sign, &offset[1..])) else {
            return false;
        };
        if !matches!(sign, '+' | '-')
            || offset.len() != 5
            || &offset[2..3] != ":"
            || !valid_range(&offset[..2], 0, 23)
            || !valid_range(&offset[3..], 0, 59)
        {
            return false;
        }
    }
    let mut parts = time.split(':');
    let Some(hour) = parts.next() else {
        return false;
    };
    if !valid_range(hour, 0, 23) {
        return false;
    }
    let Some(minute) = parts.next() else {
        return true;
    };
    if !valid_range(minute, 0, 59) {
        return false;
    }
    match parts.next() {
        None => true,
        Some(second) => {
            let (second, fraction) = second
                .split_once('.')
                .map_or((second, None), |(second, fraction)| {
                    (second, Some(fraction))
                });
            valid_range(second, 0, 59)
                && (match fraction {
                    None => true,
                    Some(fraction) => {
                        !fraction.is_empty() && fraction.bytes().all(|byte| byte.is_ascii_digit())
                    }
                })
                && parts.next().is_none()
        }
    }
}

fn valid_month(value: &str) -> bool {
    valid_range(value, 1, 12)
}
fn valid_range(value: &str, min: u8, max: u8) -> bool {
    value.len() == 2
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && value
            .parse::<u8>()
            .is_ok_and(|value| (min..=max).contains(&value))
}
fn valid_date(year: u16, month: &str, day: &str) -> bool {
    if !valid_month(month) || !valid_range(day, 1, 31) {
        return false;
    }
    let month = month.parse::<u8>().expect("validated month");
    let day = day.parse::<u8>().expect("validated day");
    let max_day = match month {
        2 if year.is_multiple_of(400) || (year.is_multiple_of(4) && !year.is_multiple_of(100)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    day <= max_day
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(value: &str, semantic: YearSemantic) -> YearCandidate {
        YearCandidate::new("DATE".into(), value.into(), semantic)
    }

    #[test]
    fn strict_year_syntax_rejects_id3_partial_dates_and_bad_calendar_dates() {
        assert_eq!(parse_year("2024"), Some(2024));
        assert_eq!(parse_year("2024-02-29T23:59:59Z"), Some(2024));
        assert_eq!(parse_year("2024-02-29T23"), Some(2024));
        assert_eq!(parse_year("2023-02-29"), None);
        assert_eq!(parse_year("1806"), Some(1806));
        assert_eq!(parse_year("2024-13"), None);
        assert_eq!(parse_year("2024-01-01T24:00"), None);
        assert_eq!(parse_year("2024T12:00"), None);
        assert_eq!(parse_year("2024-01-01T12+あ:a"), None);
    }

    #[test]
    fn recording_generic_and_release_resolve_but_original_stays_diagnostic() {
        assert_eq!(
            resolve_year(&[candidate("1999", YearSemantic::Release)], 2026),
            YearResolution::Ready {
                year: 1999,
                semantic: YearSemantic::Release
            }
        );
        assert_eq!(
            resolve_year(&[candidate("2000", YearSemantic::Original)], 2026),
            YearResolution::Missing
        );
        assert_eq!(
            resolve_year(&[candidate("2024", YearSemantic::Recording)], 2026),
            YearResolution::Ready {
                year: 2024,
                semantic: YearSemantic::Recording
            }
        );
    }

    #[test]
    fn priority_and_protections_apply_to_release_fallback() {
        for semantic in [YearSemantic::Recording, YearSemantic::Generic] {
            let mut higher = candidate("2023", semantic);
            higher.rank = 99;
            let mut lower = candidate("2024", YearSemantic::Release);
            lower.rank = 0;
            assert_eq!(
                resolve_year(&[lower.clone(), higher], 2026),
                YearResolution::Ready {
                    year: 2023,
                    semantic
                }
            );
            assert!(matches!(
                resolve_year(&[lower.clone(), candidate("bad", semantic)], 2026),
                YearResolution::Invalid { .. }
            ));
            assert!(matches!(
                resolve_year(&[lower.clone(), candidate("2027", semantic)], 2026),
                YearResolution::Future { .. }
            ));
            assert!(matches!(
                resolve_year(
                    &[
                        lower,
                        candidate("2022", semantic),
                        candidate("2023", semantic)
                    ],
                    2026
                ),
                YearResolution::Conflict { .. }
            ));
        }
        assert_eq!(
            resolve_year(
                &[
                    candidate("2023", YearSemantic::Recording),
                    candidate("2024", YearSemantic::Generic)
                ],
                2026
            ),
            YearResolution::Ready {
                year: 2023,
                semantic: YearSemantic::Recording
            }
        );
        assert!(matches!(
            resolve_year(&[candidate("2027", YearSemantic::Release)], 2026),
            YearResolution::Future { .. }
        ));
        assert!(matches!(
            resolve_year(&[candidate("2024-02-30", YearSemantic::Release)], 2026),
            YearResolution::Invalid { .. }
        ));
        assert!(matches!(
            resolve_year(
                &[
                    candidate("2023", YearSemantic::Release),
                    candidate("2024", YearSemantic::Release)
                ],
                2026
            ),
            YearResolution::Conflict { .. }
        ));
    }

    #[test]
    fn native_multiple_year_values_preserve_conflicts_and_invalid_elements() {
        let duplicate = candidate("2024\n2024", YearSemantic::Recording);
        assert_eq!(
            resolve_year(std::slice::from_ref(&duplicate), 2026),
            YearResolution::Ready {
                year: 2024,
                semantic: YearSemantic::Recording
            }
        );
        for (raw, status) in [
            ("2023\n2024", "conflict"),
            ("2024\nbad", "invalid"),
            ("2024\n\n2024", "invalid"),
            ("2024\n", "invalid"),
            ("\n2024", "invalid"),
            ("2027\n2027", "future"),
            ("", "invalid"),
        ] {
            let c = candidate(raw, YearSemantic::Recording);
            let result = resolve_year(std::slice::from_ref(&c), 2026);
            let (actual, retained) = match result {
                YearResolution::Conflict { candidates } => ("conflict", candidates),
                YearResolution::Invalid { candidates } => ("invalid", candidates),
                YearResolution::Future { candidates } => ("future", candidates),
                other => panic!("unexpected {other:?}"),
            };
            assert_eq!(actual, status);
            assert_eq!(retained, vec![c]);
        }
    }

    #[test]
    fn future_conflict_and_invalid_are_distinct() {
        assert!(matches!(
            resolve_year(&[candidate("2027", YearSemantic::Recording)], 2026),
            YearResolution::Future { .. }
        ));
        assert!(matches!(
            resolve_year(&[candidate("bad", YearSemantic::Recording)], 2026),
            YearResolution::Invalid { .. }
        ));
        assert!(matches!(
            resolve_year(
                &[
                    candidate("2023", YearSemantic::Recording),
                    candidate("2024", YearSemantic::Recording)
                ],
                2026
            ),
            YearResolution::Conflict { .. }
        ));
    }
}
