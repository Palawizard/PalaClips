use palaclips_engine::library::Clip;

use crate::i18n::{Language, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAction {
    Open,
    Favorite,
    Rename,
    Copy,
    CopyForDiscord,
    Compress,
    Join,
    Reveal,
    Select,
    Trash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardMenuRow {
    pub action: CardAction,
    pub text: String,
    pub keys: String,
}

pub fn all_favorites(targets: &[Clip]) -> bool {
    targets.iter().all(|clip| clip.favorite)
}

pub fn favorite_key(favorite: bool) -> &'static str {
    if favorite {
        "gallery.unfavorite"
    } else {
        "gallery.favorite"
    }
}

// What a screen reader adds to the name of a card.
pub fn standing_key(favorite: bool) -> Option<&'static str> {
    favorite.then_some("gallery.favorites")
}

impl CardAction {
    pub fn is_for_one_clip(self) -> bool {
        matches!(
            self,
            Self::Open | Self::Rename | Self::CopyForDiscord | Self::Reveal
        )
    }

    fn is_offered_for(self, clips: usize) -> bool {
        match self {
            Self::Join => clips > 1,
            _ => clips == 1 || !self.is_for_one_clip(),
        }
    }

    // From the keyboard, what is for one clip is for the card that has the focus.
    pub fn targets(self, clips: &[Clip], index: usize, chosen: Vec<Clip>) -> Vec<Clip> {
        if self.is_for_one_clip() {
            clips.get(index).cloned().into_iter().collect()
        } else {
            chosen
        }
    }
}

pub fn card_menu(language: Language, targets: &[Clip], selected: bool) -> Vec<CardMenuRow> {
    let select = if selected {
        "gallery.unselect"
    } else {
        "gallery.select"
    };
    let favorite = favorite_key(all_favorites(targets));
    let rows = [
        (CardAction::Open, "gallery.openItem", "keys.enter"),
        (CardAction::Favorite, favorite, "keys.favorite"),
        (CardAction::Rename, "gallery.rename", "keys.rename"),
        (CardAction::Copy, "gallery.copy", "keys.copy"),
        (CardAction::CopyForDiscord, "gallery.copyForDiscord", ""),
        (CardAction::Compress, "gallery.compress", ""),
        (CardAction::Join, "gallery.join", ""),
        (CardAction::Reveal, "gallery.reveal", ""),
        (CardAction::Select, select, "keys.select"),
        (CardAction::Trash, "gallery.trash", "keys.delete"),
    ];
    rows.into_iter()
        .filter(|(action, ..)| action.is_offered_for(targets.len()))
        .map(|row| menu_row(language, row))
        .collect()
}

const RECENT_MENU: [(CardAction, &str, &str); 5] = [
    (CardAction::Open, "gallery.openItem", "keys.enter"),
    (CardAction::Copy, "gallery.copy", "keys.copy"),
    (CardAction::CopyForDiscord, "gallery.copyForDiscord", ""),
    (CardAction::Compress, "gallery.compress", ""),
    (CardAction::Reveal, "gallery.reveal", ""),
];

pub fn recent_menu(language: Language) -> Vec<CardMenuRow> {
    let rows = RECENT_MENU.into_iter();
    rows.map(|row| menu_row(language, row)).collect()
}

fn menu_row(
    language: Language,
    (action, key, keys): (CardAction, &'static str, &'static str),
) -> CardMenuRow {
    CardMenuRow {
        action,
        text: text(language, key),
        keys: if keys.is_empty() {
            String::new()
        } else {
            text(language, keys)
        },
    }
}

fn shortcuts(language: Language, rows: &[(&str, &str)]) -> Vec<(String, String)> {
    let translated = |(keys, label): &(&str, &str)| (text(language, keys), text(language, label));
    rows.iter().map(translated).collect()
}

pub const GALLERY_HELP: [(&str, &str); 11] = [
    ("keys.arrows", "shortcuts.move"),
    ("keys.enter", "shortcuts.open"),
    ("keys.favorite", "shortcuts.favorite"),
    ("keys.rename", "shortcuts.rename"),
    ("keys.copy", "shortcuts.copy"),
    ("keys.delete", "shortcuts.trash"),
    ("keys.menu", "shortcuts.menu"),
    ("keys.select", "shortcuts.select"),
    ("keys.selectRange", "shortcuts.selectRange"),
    ("keys.selectAll", "shortcuts.selectAll"),
    ("keys.escape", "shortcuts.clearSelection"),
];

pub const PLAYER_HELP: [(&str, &str); 14] = [
    ("keys.space", "shortcuts.playPause"),
    ("keys.seek", "shortcuts.seek"),
    ("keys.seekFurther", "shortcuts.seekFurther"),
    ("keys.frame", "shortcuts.frame"),
    ("keys.cutPoints", "shortcuts.cutPoints"),
    ("keys.jumpCut", "shortcuts.jumpCut"),
    ("keys.mute", "shortcuts.mute"),
    ("keys.volume", "shortcuts.volume"),
    ("keys.fullscreen", "shortcuts.fullscreen"),
    ("keys.export", "shortcuts.export"),
    ("keys.copy", "shortcuts.copy"),
    ("keys.delete", "shortcuts.trash"),
    ("keys.beside", "shortcuts.beside"),
    ("keys.escape", "shortcuts.back"),
];

pub fn gallery_shortcuts(language: Language) -> Vec<(String, String)> {
    shortcuts(language, &GALLERY_HELP)
}

pub fn player_shortcuts(language: Language) -> Vec<(String, String)> {
    shortcuts(language, &PLAYER_HELP)
}

#[derive(Debug, Clone, Copy)]
pub struct MenuEntry<'a> {
    pub text: &'a str,
    pub disabled: bool,
}

// `current` may be just before the first row or just after the last one.
pub fn next_row(rows: &[MenuEntry<'_>], current: i32, step: i32) -> Option<usize> {
    let count = rows.len() as i32;
    let mut places =
        (1..=count).map(|distance| (current + step * distance).rem_euclid(count) as usize);
    places.find(|place| !rows[*place].disabled)
}

pub fn row_starting_with(rows: &[MenuEntry<'_>], current: i32, typed: &str) -> Option<usize> {
    let typed = typed.to_lowercase();
    if typed.trim().is_empty() {
        return None;
    }
    let after = (current + 1).max(0) as usize;
    let mut places = (after..rows.len()).chain(0..after.min(rows.len()));
    places.find(|place| {
        !rows[*place].disabled && rows[*place].text.to_lowercase().starts_with(&typed)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::listed_clip;

    fn actions(targets: &[Clip]) -> Vec<CardAction> {
        let rows = card_menu(Language::Fr, targets, false);
        rows.iter().map(|row| row.action).collect()
    }

    fn entries<'a>(texts: &[&'a str]) -> Vec<MenuEntry<'a>> {
        let entries = texts.iter().map(|text| MenuEntry {
            text: text.trim_start_matches('-'),
            disabled: text.starts_with('-'),
        });
        entries.collect()
    }

    #[test]
    fn every_shortcut_has_its_keys_and_its_words_in_every_language() {
        for language in Language::ALL {
            for (keys, label) in [gallery_shortcuts(language), player_shortcuts(language)].concat()
            {
                assert!(!keys.contains("keys."), "{keys}");
                assert!(!label.contains("shortcuts."), "{label}");
            }
        }
    }

    #[test]
    fn several_clips_only_offer_what_applies_to_all_of_them() {
        let clips = [listed_clip("a", 1), listed_clip("b", 2)];
        assert_eq!(actions(&clips[..1]).len(), 9);
        assert_eq!(
            actions(&clips),
            [
                CardAction::Favorite,
                CardAction::Copy,
                CardAction::Compress,
                CardAction::Join,
                CardAction::Select,
                CardAction::Trash,
            ]
        );
    }

    #[test]
    fn a_key_for_one_clip_acts_on_the_card_that_has_the_focus() {
        let clips = [
            listed_clip("a", 1),
            listed_clip("b", 2),
            listed_clip("c", 3),
        ];
        let names = |action: CardAction, index: usize| {
            let targets = action.targets(&clips, index, clips.to_vec());
            let names = targets.iter().map(|clip| clip.name.clone());
            names.collect::<Vec<_>>()
        };
        for action in [
            CardAction::Open,
            CardAction::Rename,
            CardAction::CopyForDiscord,
            CardAction::Reveal,
        ] {
            assert_eq!(names(action, 1), ["b"], "{action:?}");
            assert!(names(action, 9).is_empty(), "{action:?}");
        }
        for action in [CardAction::Favorite, CardAction::Copy, CardAction::Trash] {
            assert_eq!(names(action, 1), ["a", "b", "c"], "{action:?}");
        }
    }

    #[test]
    fn favorites_are_only_removed_when_every_clip_is_one() {
        let mut clips = [listed_clip("a", 1), listed_clip("b", 2)];
        let label = |clips: &[Clip]| card_menu(Language::En, clips, false)[0].text.clone();
        clips[0].favorite = true;
        assert_eq!(label(&clips), text(Language::En, "gallery.favorite"));
        clips[1].favorite = true;
        assert_eq!(label(&clips), text(Language::En, "gallery.unfavorite"));
    }

    #[test]
    fn arrows_go_round_the_menu_and_skip_disabled_rows() {
        let rows = entries(&["-undo", "redo", "-cut", "paste"]);
        for (current, step, expected) in [
            (-1, 1, 1),
            (1, 1, 3),
            (3, 1, 1),
            (1, -1, 3),
            (4, -1, 3),
            (0, 1, 1),
        ] {
            assert_eq!(next_row(&rows, current, step), Some(expected), "{current}");
        }
        assert_eq!(next_row(&entries(&["-a"]), -1, 1), None);
        assert_eq!(next_row(&[], -1, 1), None);
    }

    #[test]
    fn a_favorite_card_says_so_and_offers_to_stop_being_one() {
        assert_eq!(favorite_key(true), "gallery.unfavorite");
        assert_eq!(favorite_key(false), "gallery.favorite");
        assert_eq!(standing_key(true), Some("gallery.favorites"));
        assert_eq!(standing_key(false), None);
    }

    #[test]
    fn a_typed_letter_goes_to_the_next_row_that_starts_with_it() {
        let rows = entries(&["Rename", "-Restore", "Reveal", "Trash"]);
        for (current, typed, expected) in [
            (0, "r", Some(2)),
            (2, "R", Some(0)),
            (0, "t", Some(3)),
            (0, "x", None),
            (0, " ", None),
            (0, "", None),
        ] {
            assert_eq!(
                row_starting_with(&rows, current, typed),
                expected,
                "{typed}"
            );
        }
    }
}
