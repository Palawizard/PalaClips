use palaclips_app_core::i18n::{Language, phrase, text};
use palaclips_app_core::view::filters::{KINDS, PERIODS, SORTS, kind_key, period_key, sort_key};
use palaclips_app_core::view::format::{bytes, clock};
use palaclips_app_core::view::gallery::{
    Calendar, card_description, card_time, clip_title, game_beside_the_title,
};
use palaclips_app_core::view::grid::{PlacedCard, PlacedDay};
use palaclips_app_core::view::menu::{
    CardAction, CardMenuRow, favorite_key, gallery_shortcuts, standing_key,
};
use palaclips_engine::config::AudioSettings;
use palaclips_engine::library::{Clip, ClipKind, ClipSort};
use slint::{Image, Model};

use crate::menus::{choices, shortcuts};
use crate::tiles::track_colors;
use crate::ui::{GalleryCard, GalleryDay, MenuIcon, MenuRow};

pub struct Scene<'a> {
    pub calendar: &'a Calendar,
    pub audio: &'a AudioSettings,
    pub sort: ClipSort,
}

impl Scene<'_> {
    pub fn card(
        &self,
        clip: &Clip,
        place: &PlacedCard,
        picture: Option<&Image>,
        selected: bool,
    ) -> GalleryCard {
        let language = self.calendar.language;
        let title = clip_title(language, clip);
        let named = |key| phrase(language, key, &[("name", title.as_str().into())]).into();
        GalleryCard {
            path: clip.path.as_str().into(),
            index: place.index as i32,
            x: place.x,
            y: place.y,
            file_name: clip.name.as_str().into(),
            game: game_beside_the_title(language, clip).into(),
            time: card_time(self.calendar, self.sort, clip.modified_ms).into(),
            size: bytes(language, clip.size_bytes, 0).into(),
            duration: clock(clip.duration_secs).into(),
            description: card_description(self.calendar, clip).into(),
            actions: named("gallery.actions"),
            rename_label: named("gallery.renameLabel"),
            thumbnail: picture.cloned().unwrap_or_default(),
            waiting: picture.is_none(),
            recording: clip.kind == ClipKind::Recording,
            favorite: clip.favorite,
            favorite_label: text(language, favorite_key(clip.favorite)).into(),
            standing: standing_key(clip.favorite)
                .map(|key| text(language, key))
                .unwrap_or_default()
                .into(),
            selected,
            tracks: track_colors(&clip.tracks, self.audio),
            title: title.into(),
        }
    }

    pub fn day(&self, day: PlacedDay) -> GalleryDay {
        let params = [
            ("day", day.label.as_str().into()),
            ("count", day.count.into()),
        ];
        GalleryDay {
            description: phrase(self.calendar.language, "gallery.day", &params).into(),
            label: day.label.into(),
            count: day.count.to_string().into(),
            y: day.y,
        }
    }
}

pub fn same_card(a: &GalleryCard, b: &GalleryCard) -> bool {
    a.tracks.iter().eq(b.tracks.iter())
        && *a
            == GalleryCard {
                tracks: a.tracks.clone(),
                ..b.clone()
            }
}

pub fn sort_choices(language: Language) -> Vec<MenuRow> {
    choices(SORTS.map(|sort| text(language, sort_key(sort))))
}

pub fn kind_choices(language: Language) -> Vec<MenuRow> {
    choices(KINDS.map(|kind| text(language, kind_key(kind))))
}

pub fn period_choices(language: Language) -> Vec<MenuRow> {
    choices(PERIODS.map(|period| text(language, period_key(period))))
}

pub fn game_choices(language: Language, games: &[String]) -> Vec<MenuRow> {
    let every = text(language, "gallery.allGames");
    choices(std::iter::once(every).chain(games.iter().cloned()))
}

pub fn shortcut_rows(language: Language) -> Vec<MenuRow> {
    shortcuts(gallery_shortcuts(language))
}

pub fn menu_row(row: CardMenuRow) -> MenuRow {
    MenuRow {
        text: row.text.into(),
        keys: row.keys.into(),
        icon: match row.action {
            CardAction::Open => MenuIcon::Open,
            CardAction::Favorite => MenuIcon::Star,
            CardAction::Rename => MenuIcon::Pencil,
            CardAction::Copy => MenuIcon::Copy,
            CardAction::Compress => MenuIcon::Shrink,
            CardAction::Reveal => MenuIcon::Folder,
            CardAction::Select => MenuIcon::Select,
            CardAction::Trash => MenuIcon::Trash,
        },
        disabled: false,
    }
}
