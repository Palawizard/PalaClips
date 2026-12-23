use palaclips_engine::library::{ClipKind, ClipQuery, ClipSort};

use crate::i18n::{Language, text};
use crate::view::choices::Offer;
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

// The chosen game stays in the list after its last clip is gone.
pub fn game_choices(
    language: Language,
    games: &[String],
    chosen: Option<&String>,
) -> Vec<Offer<Option<String>>> {
    let every = Offer::new(None, text(language, "gallery.allGames"));
    let gone = chosen.filter(|chosen| !games.contains(chosen));
    let games = games.iter().chain(gone);
    let games = games.map(|game| Offer::new(Some(game.clone()), game.clone()));
    std::iter::once(every).chain(games).collect()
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
        let shown = |chosen: Option<&str>| {
            let chosen = chosen.map(String::from);
            let choices = game_choices(Language::Fr, &games, chosen.as_ref());
            let choices = choices.into_iter();
            choices.map(|offer| (offer.value, offer.text)).collect()
        };
        let game = |name: &str| (Some(name.to_owned()), name.to_owned());
        let mut expected = vec![
            (None, "Tous les jeux".to_owned()),
            game("Fortnite"),
            game("Minecraft"),
        ];
        let listed: Vec<_> = shown(Some("Minecraft"));
        assert_eq!(listed, expected);
        expected.push(game("Rocket League"));
        let with_a_game_without_clips: Vec<_> = shown(Some("Rocket League"));
        assert_eq!(with_a_game_without_clips, expected);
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
