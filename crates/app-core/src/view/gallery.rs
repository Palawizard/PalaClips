use std::ops::Range;

use palaclips_engine::events::Localized;
use palaclips_engine::library::{Clip, ClipSort};

use crate::i18n::{Language, phrase, text};
use crate::status::unix_millis;
use crate::view::format::{clock, day_and_month, time_of_day};
use crate::view::time::Zone;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Period {
    #[default]
    All,
    Today,
    Week,
    Month,
}

#[derive(Debug, Clone)]
pub struct Calendar {
    pub language: Language,
    pub zone: Zone,
    pub now_ms: u64,
}

impl Calendar {
    pub fn now(language: Language) -> Self {
        Self {
            language,
            zone: Zone::system(),
            now_ms: unix_millis(),
        }
    }

    pub fn since_ms(&self, period: Period) -> Option<u64> {
        let days = match period {
            Period::All => return None,
            Period::Today => 0,
            Period::Week => 6,
            Period::Month => 29,
        };
        Some(self.zone.start_of_day_before(self.now_ms, days))
    }

    pub fn day_label(&self, ms: u64) -> String {
        if self.same_day(ms, self.now_ms) {
            return text(self.language, "gallery.today");
        }
        if self.zone.start_of_day(ms) == self.zone.start_of_day_before(self.now_ms, 1) {
            return text(self.language, "gallery.yesterday");
        }
        let label = day_and_month(self.language, &self.zone, ms);
        let year = self.zone.local(ms).year;
        if year == self.zone.local(self.now_ms).year {
            return label;
        }
        match self.language {
            Language::Fr => format!("{label} {year}"),
            Language::En => format!("{label}, {year}"),
        }
    }

    pub fn day_and_time(&self, ms: u64) -> String {
        let time = time_of_day(self.language, &self.zone, ms);
        format!("{} {time}", self.day_label(ms))
    }

    fn same_day(&self, a: u64, b: u64) -> bool {
        self.zone.start_of_day(a) == self.zone.start_of_day(b)
    }
}

pub fn auto_named(clip: &Clip) -> bool {
    clip.name
        .strip_prefix(clip.game.as_str())
        .and_then(|rest| strip_pattern(rest, "_0000-00-00_00-00-00"))
        .is_some_and(|rest| {
            let rest = rest.strip_prefix("_replay").unwrap_or(rest);
            rest.is_empty()
                || rest.strip_prefix('_').is_some_and(|number| {
                    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
                })
        })
}

fn strip_pattern<'a>(text: &'a str, pattern: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(pattern.len())?;
    let matches = start.bytes().zip(pattern.bytes()).all(|(byte, expected)| {
        if expected == b'0' {
            byte.is_ascii_digit()
        } else {
            byte == expected
        }
    });
    matches.then_some(rest)
}

pub fn clip_title(language: Language, clip: &Clip) -> String {
    if auto_named(clip) {
        game_name(language, &clip.game)
    } else {
        clip.name.clone()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    Copied(usize),
    Gone(Box<Clip>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum TrashNotice {
    One(Box<Clip>),
    Many(usize),
}

pub fn counted(language: Language, key: &str, count: usize) -> String {
    phrase(language, key, &[("count", count.into())])
}

impl Notice {
    pub fn text(&self, language: Language) -> String {
        match self {
            Self::Copied(1) => text(language, "gallery.copied"),
            Self::Copied(count) => counted(language, "gallery.copiedMany", *count),
            Self::Gone(clip) => {
                let name = clip_title(language, clip);
                phrase(language, "gallery.clipGone", &[("name", name.into())])
            }
        }
    }
}

impl TrashNotice {
    pub fn of(clips: &[Clip]) -> Option<Self> {
        match clips {
            [] => None,
            [clip] => Some(Self::One(Box::new(clip.clone()))),
            _ => Some(Self::Many(clips.len())),
        }
    }

    pub fn text(&self, language: Language) -> String {
        match self {
            Self::One(clip) => {
                let name = clip_title(language, clip);
                phrase(language, "gallery.trashPending", &[("name", name.into())])
            }
            Self::Many(count) => counted(language, "gallery.trashPendingMany", *count),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listed {
    Loading,
    Unreadable,
    Clips,
    NoMatch,
    NoClips,
}

// An empty list is only the fault of the filters when one of them hides clips.
pub fn listed(clips: Option<usize>, unreadable: bool, filtered: bool) -> Listed {
    match clips {
        None if unreadable => Listed::Unreadable,
        None => Listed::Loading,
        Some(count) if count > 0 => Listed::Clips,
        Some(_) if filtered => Listed::NoMatch,
        Some(_) => Listed::NoClips,
    }
}

// What the user just asked for comes before a list that could not be read again.
pub fn error_shown<'a>(
    action: Option<&'a Localized>,
    list: Option<&'a Localized>,
) -> Option<&'a Localized> {
    action.or(list)
}

// An automatic name already says the game.
pub fn game_beside_the_title(language: Language, clip: &Clip) -> String {
    if auto_named(clip) {
        String::new()
    } else {
        game_name(language, &clip.game)
    }
}

pub fn read_together(parts: &[&str]) -> String {
    let said: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|part| !part.is_empty())
        .collect();
    said.join(", ")
}

pub fn game_name(language: Language, game: &str) -> String {
    if game.is_empty() {
        text(language, "clips.fallbackName")
    } else {
        game.to_owned()
    }
}

pub fn track_names(language: Language, tracks: &[String]) -> String {
    let params = [
        ("count", tracks.len().into()),
        ("names", tracks.join(", ").into()),
    ];
    phrase(language, "clips.tracks", &params)
}

pub fn card_description(calendar: &Calendar, clip: &Clip) -> String {
    let language = calendar.language;
    let params = [
        ("name", clip_title(language, clip).into()),
        ("game", game_name(language, &clip.game).into()),
        ("date", calendar.day_and_time(clip.modified_ms).into()),
        ("duration", clock(clip.duration_secs).into()),
        ("tracks", track_names(language, &clip.tracks).into()),
    ];
    phrase(language, "gallery.card", &params)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridRow {
    Day { label: String, count: usize },
    Cards(Range<usize>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
}

fn days_have_a_title(sort: ClipSort) -> bool {
    matches!(sort, ClipSort::Newest | ClipSort::Oldest)
}

// Without the title of its day above it, a card has to say the day itself.
pub fn card_time(calendar: &Calendar, sort: ClipSort, ms: u64) -> String {
    if days_have_a_title(sort) {
        time_of_day(calendar.language, &calendar.zone, ms)
    } else {
        calendar.day_and_time(ms)
    }
}

pub fn grid_rows(
    clips: &[Clip],
    columns: usize,
    sort: ClipSort,
    calendar: &Calendar,
) -> Vec<GridRow> {
    let by_day = days_have_a_title(sort);
    let mut rows = Vec::new();
    let mut first = 0;
    for group in clips.chunk_by(|a, b| !by_day || calendar.same_day(a.modified_ms, b.modified_ms)) {
        if by_day {
            rows.push(GridRow::Day {
                label: calendar.day_label(group[0].modified_ms),
                count: group.len(),
            });
        }
        let end = first + group.len();
        rows.extend(
            (first..end)
                .step_by(columns.max(1))
                .map(|start| GridRow::Cards(start..end.min(start + columns.max(1)))),
        );
        first = end;
    }
    rows
}

pub fn neighbour(rows: &[GridRow], index: usize, step: Step) -> usize {
    let cards: Vec<Range<usize>> = rows
        .iter()
        .filter_map(|row| match row {
            GridRow::Cards(cards) => Some(cards.clone()),
            GridRow::Day { .. } => None,
        })
        .collect();
    neighbour_in_rows(&cards, index, step)
}

pub fn neighbour_in_rows(rows: &[Range<usize>], index: usize, step: Step) -> usize {
    let last = rows.last().map_or(0, |cards| cards.end - 1);
    let row = rows.iter().position(|cards| cards.contains(&index));
    let target = match step {
        Step::Left => return index.saturating_sub(1),
        Step::Right => return last.min(index + 1),
        Step::Up => row.and_then(|row| row.checked_sub(1)),
        Step::Down => row.map(|row| row + 1),
    };
    match (row, target.and_then(|target| rows.get(target))) {
        (Some(row), Some(target)) => (target.start + index - rows[row].start).min(target.end - 1),
        _ => index,
    }
}

#[cfg(test)]
mod tests;
