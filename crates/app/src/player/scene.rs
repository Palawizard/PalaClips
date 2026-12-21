use palaclips_app_core::i18n::{Language, phrase, text};
use palaclips_app_core::settings;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::cut::CUT_ENDS;
use palaclips_app_core::view::extract::{MODE_KEYS, SOUND_KEYS, range_label};
use palaclips_app_core::view::format::{bytes, clock, number, precise_time};
use palaclips_app_core::view::gallery::{
    Calendar, clip_title, game_beside_the_title, read_together,
};
use palaclips_app_core::view::mix::audible_tracks;
use palaclips_app_core::view::scrub::ScrubMedia;
use palaclips_app_core::view::tracks::{app_order, track_color};
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::Localized;
use slint::SharedString;

use super::state::{Opened, Wave};
use super::waves;
use crate::menus::choices;
use crate::tiles::color_index;
use crate::ui::{MenuRow, Player, PlayerTrack};

pub struct Scene<'a> {
    pub opened: &'a Opened,
    pub calendar: &'a Calendar,
    pub audio: &'a AudioSettings,
    pub player: settings::Player,
}

pub fn cut_end_choices(language: Language) -> Vec<MenuRow> {
    choices(CUT_ENDS.map(|choice| text(language, choice.key())))
}

pub fn mode_choices(language: Language) -> Vec<MenuRow> {
    choices(MODE_KEYS.map(|key| text(language, key)))
}

pub fn sound_choices(language: Language) -> Vec<MenuRow> {
    choices(SOUND_KEYS.map(|key| text(language, key)))
}

impl Scene<'_> {
    fn language(&self) -> Language {
        self.calendar.language
    }

    fn text(&self, key: &str) -> SharedString {
        text(self.language(), key).into()
    }

    fn message(&self, error: Option<&Localized>) -> SharedString {
        let message = error.map(|error| message(self.language(), error));
        message.unwrap_or_default().into()
    }

    fn percent(&self, share: f64) -> SharedString {
        let value = number(self.language(), share * 100.0, 0);
        phrase(
            self.language(),
            "units.percent",
            &[("value", value.as_str().into())],
        )
        .into()
    }

    fn precise(&self, seconds: f64) -> SharedString {
        precise_time(seconds, self.opened.clip.fps).into()
    }

    pub fn show_clip(&self, shown: &Player<'_>) {
        let (opened, language) = (self.opened, self.language());
        let clip = &opened.clip;
        let game = game_beside_the_title(language, clip);
        let title = clip_title(language, clip);
        let when = self.calendar.day_and_time(clip.modified_ms);
        let size = bytes(language, clip.size_bytes, 0);
        shown.set_heading_label(read_together(&[&title, &when, &size, &game]).into());
        shown.set_title(title.into());
        shown.set_file_name(clip.name.as_str().into());
        shown.set_when(when.into());
        shown.set_size(size.into());
        shown.set_game(game.into());
        shown.set_favorite(clip.favorite);
        shown.set_wave_height(waves::HEIGHT);
        shown.set_error(self.message(opened.error.as_ref()));
        shown.set_failure(self.message(opened.failure.as_ref()));
        shown.set_waves_error(self.message(opened.waves_error.as_ref()));
        shown.set_notice(if opened.copied {
            self.text("gallery.copied")
        } else {
            SharedString::default()
        });
    }

    pub fn show_cut(&self, shown: &Player<'_>) {
        let (cut, duration) = (self.opened.cut, self.opened.duration);
        let share = |seconds: f64| share_of(seconds, duration) as f32;
        shown.set_duration(clock(duration).into());
        shown.set_cut_from(share(cut.start));
        shown.set_cut_to(share(cut.end));
        shown.set_cut_start(self.precise(cut.start));
        shown.set_cut_end(self.precise(cut.end));
        let at_cut_end = self.player.at_cut_end;
        shown.set_at_cut_end(at_cut_end.index() as i32);
        shown.set_cut_end_chosen(at_cut_end.changes_the_playback());
    }

    // The clock is only read out when someone acts: it would never be quiet while the clip plays.
    pub fn show_time(&self, shown: &Player<'_>, width: f32) {
        let opened = self.opened;
        let (position, playing) = (opened.position(), opened.media.playing());
        let steps = f64::from(width.max(1.0));
        let played = (share_of(position, opened.duration) * steps).round() / steps;
        shown.set_played(played as f32);
        shown.set_time(if playing {
            clock(position).into()
        } else {
            self.precise(position)
        });
        if !playing {
            shown.set_spoken_time(self.precise(position));
        }
        if !opened.scrub.scrubbing() {
            shown.set_playing(playing);
        }
    }

    pub fn troubles(&self) -> Vec<SharedString> {
        let troubles = self.opened.troubles;
        [
            (troubles.unreadable_image, "player.unreadableImage"),
            (troubles.incomplete, "player.incomplete"),
            (
                troubles.no_output && !self.opened.kinds.is_empty(),
                "player.noOutput",
            ),
        ]
        .into_iter()
        .filter(|(there, _)| *there)
        .map(|(_, key)| self.text(key))
        .collect()
    }

    pub fn tracks(&self) -> Vec<PlayerTrack> {
        let opened = self.opened;
        let heard = opened.heard(self.player);
        let audible = audible_tracks(&heard.tracks);
        let kept = opened.extract.tracks(&opened.mix);
        let order = app_order(self.audio);
        let tracks = heard.tracks.iter().zip(audible).enumerate();
        tracks
            .map(|(index, (track, audible))| {
                let title = opened.clip.tracks.get(index);
                let title = title.map(String::as_str).unwrap_or_default();
                let color = opened
                    .kinds
                    .get(index)
                    .map_or(0, |kind| color_index(track_color(*kind, title, &order)));
                let name = self.track_name(index, title);
                let named = |key| {
                    let params = [("name", name.as_str().into())];
                    phrase(self.language(), key, &params).into()
                };
                let (message, warns) = self.track_message(index);
                PlayerTrack {
                    number: format!("{:02}", index + 1).into(),
                    color,
                    audible,
                    mute: track.mute,
                    solo: track.solo,
                    volume: (track.volume * 100.0).round(),
                    percent: self.percent(track.volume.into()),
                    wave: match opened.waves.get(index) {
                        Some(Wave::Read { picture, .. }) => picture.clone(),
                        _ => slint::Image::default(),
                    },
                    message,
                    warns,
                    mute_label: named("player.mute"),
                    solo_label: named("player.solo"),
                    volume_label: named("player.volume"),
                    exported: kept.contains(&index),
                    name: name.into(),
                }
            })
            .collect()
    }

    fn track_name(&self, index: usize, title: &str) -> String {
        if title.trim().is_empty() {
            let params = [("number", (index + 1).into())];
            phrase(self.language(), "player.untitled", &params)
        } else {
            title.to_owned()
        }
    }

    fn track_message(&self, index: usize) -> (SharedString, bool) {
        let opened = self.opened;
        if opened.readable.get(index) == Some(&false) {
            return (self.text("player.trackUnreadable"), true);
        }
        if opened.late.contains(&index) {
            return (self.text("player.trackTooLate"), true);
        }
        if opened.damaged.contains(&index) {
            return (self.text("player.trackDamaged"), true);
        }
        let waits = matches!(opened.waves.get(index), Some(Wave::Waiting));
        if waits && opened.waves_error.is_none() {
            return (self.text("player.preparing"), false);
        }
        (SharedString::default(), false)
    }

    pub fn show_extract(&self, shown: &Player<'_>) {
        let (opened, language) = (self.opened, self.language());
        let (extract, export, cut) = (&opened.extract, &opened.export, opened.cut);
        let time = |seconds| {
            if extract.precise {
                precise_time(seconds, opened.clip.fps)
            } else {
                clock(seconds)
            }
        };
        let range = format!("{} → {}", time(cut.start), time(cut.end));
        let length = [("value", time(cut.length()).into())];
        let options = [
            ("count", extract.tracks(&opened.mix).len().into()),
            ("total", opened.kinds.len().into()),
        ];
        let warning = extract.warning(&opened.kinds, &opened.mix);
        let done = export.path.as_deref().map(|path| {
            let name = std::path::Path::new(path).file_name().unwrap_or_default();
            let name = name.to_string_lossy().into_owned();
            phrase(language, "export.done", &[("name", name.into())])
        });
        let length = phrase(language, "export.duration", &length);
        shown.set_extract_label(range_label(language, &range, &length).into());
        shown.set_extract_range(range.into());
        shown.set_extract_length(length.into());
        shown.set_mode(extract.mode() as i32);
        shown.set_sound(extract.sound() as i32);
        shown.set_mode_help(self.text(if extract.precise {
            "export.preciseHelp"
        } else {
            "export.fastHelp"
        }));
        shown.set_options(phrase(language, "export.options", &options).into());
        shown.set_follows_mix(extract.follows_mix());
        shown.set_extract_warning(warning.map(|key| self.text(key)).unwrap_or_default());
        shown.set_ready(extract.is_ready());
        shown.set_exporting(export.running);
        shown.set_progress(export.progress as f32);
        shown.set_percent(self.percent(export.progress));
        shown.set_exported(done.unwrap_or_default().into());
        let told = export.error.iter().chain(&export.warnings);
        let told: Vec<String> = told.map(|text| self.message(Some(text)).into()).collect();
        shown.set_export_error(told.join(" ").into());
        shown.set_copied(export.copied);
    }
}

fn share_of(seconds: f64, duration: f64) -> f64 {
    if duration > 0.0 {
        (seconds / duration).clamp(0.0, 1.0)
    } else {
        0.0
    }
}
