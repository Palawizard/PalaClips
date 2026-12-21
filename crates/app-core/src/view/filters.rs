use palaclips_engine::library::{ClipKind, ClipQuery, ClipSort};

use crate::i18n::{Language, text};
use crate::view::gallery::{Calendar, Period};

pub const SORTS: [ClipSort; 5] = [
    ClipSort::Newest,
    ClipSort::Oldest,
    ClipSort::Largest,
    ClipSort::Longest,
    ClipSort::Name,
];
pub const KINDS: [Option<ClipKind>; 3] = [None, Some(ClipKind::Replay), Some(ClipKind::Recording)];
pub const PERIODS: [Period; 4] = [Period::All, Period::Today, Period::Week, Period::Month];

pub fn sort_key(sort: ClipSort) -> &'static str {
    match sort {
        ClipSort::Newest => "gallery.sorts.newest",
        ClipSort::Oldest => "gallery.sorts.oldest",
        ClipSort::Largest => "gallery.sorts.largest",
        ClipSort::Longest => "gallery.sorts.longest",
        ClipSort::Name => "gallery.sorts.name",
    }
}

pub fn kind_key(kind: Option<ClipKind>) -> &'static str {
    match kind {
        None => "gallery.kinds.all",
        Some(ClipKind::Replay) => "gallery.kinds.replay",
        Some(ClipKind::Recording) => "gallery.kinds.recording",
    }
}

pub fn period_key(period: Period) -> &'static str {
    match period {
        Period::All => "gallery.periods.all",
        Period::Today => "gallery.periods.today",
        Period::Week => "gallery.periods.week",
        Period::Month => "gallery.periods.month",
    }
}

// Every game comes first, then each of them.
pub fn game_choices(language: Language, games: &[String]) -> Vec<String> {
    let every = text(language, "gallery.allGames");
    std::iter::once(every)
        .chain(games.iter().cloned())
        .collect()
}

// The game of the filter keeps its name in the list when its last clip leaves.
pub fn games_to_pick(mut games: Vec<String>, chosen: Option<&String>) -> Vec<String> {
    if let Some(chosen) = chosen.filter(|chosen| !games.contains(chosen)) {
        games.push(chosen.clone());
    }
    games
}

pub fn game_index(games: &[String], chosen: Option<&str>) -> usize {
    let found = chosen.and_then(|chosen| games.iter().position(|game| game == chosen));
    found.map_or(0, |index| index + 1)
}

pub fn game_at(games: &[String], index: usize) -> Option<String> {
    games.get(index.checked_sub(1)?).cloned()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filters {
    pub search: String,
    pub game: Option<String>,
    pub kind: Option<ClipKind>,
    pub favorites: bool,
    pub period: Period,
    pub sort: ClipSort,
}

impl Filters {
    // The sort hides no clip, so it does not count.
    pub fn hide_clips(&self) -> bool {
        *self
            != Self {
                sort: self.sort,
                ..Self::default()
            }
    }

    pub fn query(&self, calendar: &Calendar) -> ClipQuery {
        let search = self.search.trim();
        ClipQuery {
            game: self.game.clone(),
            kind: self.kind,
            favorites: self.favorites,
            since_ms: calendar.since_ms(self.period),
            search: (!search.is_empty()).then(|| search.to_owned()),
            sort: self.sort,
            limit: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::time::Zone;

    fn calendar() -> Calendar {
        Calendar {
            language: Language::Fr,
            zone: Zone::named("UTC"),
            now_ms: 1_774_778_400_000,
        }
    }

    #[test]
    fn every_game_is_the_first_choice_of_the_list() {
        let games = ["Fortnite", "Minecraft"].map(String::from);
        let choices = game_choices(Language::Fr, &games);
        assert_eq!(choices, ["Tous les jeux", "Fortnite", "Minecraft"]);
        for (index, chosen) in [(0, None), (1, Some("Fortnite")), (2, Some("Minecraft"))] {
            assert_eq!(game_index(&games, chosen), index);
            assert_eq!(game_at(&games, index).as_deref(), chosen);
        }
        assert_eq!(game_at(&games, 3), None);
    }

    #[test]
    fn the_chosen_game_stays_in_the_list_without_any_clip() {
        let games = || vec!["Fortnite".to_owned()];
        let gone = "Minecraft".to_owned();
        let left = games_to_pick(games(), Some(&gone));
        assert_eq!(left, ["Fortnite", "Minecraft"]);
        assert_eq!(game_index(&left, Some(&gone)), 2);
        assert_eq!(games_to_pick(left.clone(), Some(&gone)), left);
        assert_eq!(games_to_pick(games(), None), games());
    }

    #[test]
    fn without_a_filter_every_clip_is_asked_newest_first() {
        let filters = Filters::default();
        assert!(!filters.hide_clips());
        assert_eq!(filters.query(&calendar()), ClipQuery::default());
        let sorted = Filters {
            sort: ClipSort::Name,
            ..filters
        };
        assert!(!sorted.hide_clips());
        assert_eq!(sorted.query(&calendar()).sort, ClipSort::Name);
    }

    #[test]
    fn each_filter_hides_clips_and_reaches_the_library() {
        let none = Filters::default;
        let filters = [
            Filters {
                search: " but ".into(),
                ..none()
            },
            Filters {
                game: Some(String::new()),
                ..none()
            },
            Filters {
                kind: Some(ClipKind::Replay),
                ..none()
            },
            Filters {
                favorites: true,
                ..none()
            },
            Filters {
                period: Period::Today,
                ..none()
            },
        ];
        let asked = ClipQuery::default;
        let expected = [
            ClipQuery {
                search: Some("but".into()),
                ..asked()
            },
            ClipQuery {
                game: Some(String::new()),
                ..asked()
            },
            ClipQuery {
                kind: Some(ClipKind::Replay),
                ..asked()
            },
            ClipQuery {
                favorites: true,
                ..asked()
            },
            ClipQuery {
                since_ms: calendar().since_ms(Period::Today),
                ..asked()
            },
        ];
        assert!(expected[4].since_ms.is_some());
        for (filter, expected) in filters.iter().zip(expected) {
            assert!(filter.hide_clips(), "{filter:?}");
            assert_eq!(filter.query(&calendar()), expected, "{filter:?}");
        }
    }

    #[test]
    fn every_choice_has_its_own_text() {
        let keys = SORTS.map(sort_key).into_iter();
        let keys = keys
            .chain(KINDS.map(kind_key))
            .chain(PERIODS.map(period_key));
        for language in [Language::Fr, Language::En] {
            for key in keys.clone() {
                assert_ne!(text(language, key), key);
            }
        }
    }
}
