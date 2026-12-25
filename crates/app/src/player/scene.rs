use palaclips_app_core::i18n::{Language, phrase, text};
use palaclips_app_core::settings;
use palaclips_app_core::view::alerts::message;
use palaclips_app_core::view::cut::CutEdge;
use palaclips_app_core::view::extract::{export_troubles, exported_label};
use palaclips_app_core::view::format::{bytes, clock, percent, track_number};
use palaclips_app_core::view::gallery::{
    Calendar, clip_title, game_beside_the_title, read_together,
};
use palaclips_app_core::view::mix::audible_tracks;
use palaclips_app_core::view::player::{
    TrackFindings, TrackState, place_of, play_key, played_share, time, track_name,
};
use palaclips_app_core::view::scrub::ScrubMedia;
use palaclips_app_core::view::sharing::{Sharing, SharingLine, progress_label};
use palaclips_app_core::view::stage::LANE_HEIGHT;
use palaclips_app_core::view::tracks::{app_order, track_color};
use palaclips_engine::config::AudioSettings;
use palaclips_engine::events::Localized;
use slint::SharedString;

use super::state::{Opened, Wave};
use super::waves;
use crate::tiles::color_index;
use crate::ui::{Player, PlayerTrack};

pub struct Scene<'a> {
    pub opened: &'a Opened,
    pub sharing: &'a Sharing,
    pub calendar: &'a Calendar,
    pub audio: &'a AudioSettings,
    pub player: settings::Player,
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
        percent(self.language(), share * 100.0, 0).into()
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
        shown.set_lane_height(LANE_HEIGHT);
        shown.set_error(self.message(opened.error.as_ref()));
        shown.set_failure(self.message(opened.failure.as_ref()));
        // A clip that does not play says why once, over the video.
        let plays = opened.failure.is_none();
        let waves = opened.waves_error.as_ref();
        shown.set_waves_failed(plays && waves.is_some());
        let has_sound = !opened.kinds.is_empty();
        shown.set_trouble(if plays {
            opened.troubles.text(language, has_sound, waves).into()
        } else {
            SharedString::default()
        });
        shown.set_notice(if opened.copied {
            self.text("gallery.copied")
        } else {
            SharedString::default()
        });
    }

    pub fn show_cut(&self, shown: &Player<'_>) {
        let (cut, zoom) = (self.opened.cut, self.opened.zoom);
        shown.set_duration(clock(self.opened.duration).into());
        shown.set_can_zoom_in(!zoom.is_narrowest());
        shown.set_can_zoom_out(!zoom.is_whole());
        shown.set_cut_from(place_of(cut.start, zoom) as f32);
        shown.set_cut_to(place_of(cut.end, zoom) as f32);
        shown.set_cut_start(self.opened.edge_time(CutEdge::Start).into());
        shown.set_cut_end(self.opened.edge_time(CutEdge::End).into());
        shown.set_cut_end_chosen(self.player.at_cut_end.changes_the_playback());
    }

    // The clock is only read out when someone acts: it would never be quiet while the clip plays.
    pub fn show_time(&self, shown: &Player<'_>, width: f32) {
        let opened = self.opened;
        let (position, playing) = (opened.position(), opened.media.playing());
        let time = time(position, opened.clip.fps, playing);
        shown.set_played(played_share(position, opened.zoom, width));
        shown.set_time(time.shown.into());
        if let Some(spoken) = time.spoken {
            shown.set_spoken_time(spoken.into());
        }
        if !opened.scrub.scrubbing() {
            shown.set_playing(playing);
            shown.set_play_label(text(self.language(), play_key(playing)).into());
        }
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
                let name = track_name(self.language(), index, title);
                let named = |key| {
                    let params = [("name", name.as_str().into())];
                    phrase(self.language(), key, &params).into()
                };
                let state = self.track_state(index);
                PlayerTrack {
                    number: track_number(index).into(),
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
                    message: state.message(self.language()).into(),
                    warns: state.warns(),
                    mute_label: named("player.mute"),
                    solo_label: named("player.solo"),
                    volume_label: named("player.volume"),
                    exported: kept.contains(&index),
                    aside: if !audible && kept.contains(&index) {
                        self.text("player.inExport")
                    } else {
                        SharedString::default()
                    },
                    name: name.into(),
                }
            })
            .collect()
    }

    fn track_state(&self, index: usize) -> TrackState {
        let opened = self.opened;
        let wave = opened.waves.get(index);
        let waits = matches!(wave, Some(Wave::Waiting));
        let found = TrackFindings {
            missing: matches!(wave, Some(Wave::Missing)),
            unreadable: opened.readable.get(index) == Some(&false),
            too_late: opened.late.contains(&index),
            damaged: opened.damaged.contains(&index),
            preparing: waits && opened.waves_error.is_none(),
        };
        found.state()
    }

    pub fn show_extract(&self, shown: &Player<'_>) {
        let (opened, language) = (self.opened, self.language());
        let (extract, export) = (&opened.extract, &opened.export);
        let texts = extract.texts(
            language,
            opened.cut,
            opened.clip.fps,
            &opened.kinds,
            &opened.mix,
        );
        shown.set_extract_label(texts.label.into());
        shown.set_extract_length(texts.length.into());
        shown.set_mode_help(texts.mode_help.into());
        shown.set_summary(texts.summary.into());
        shown.set_follows_mix(extract.follows_mix());
        shown.set_extract_warning(texts.warning.into());
        shown.set_replaces(extract.replaces);
        shown.set_ready(extract.is_ready());
        self.show_work(shown);
        shown.set_copied(export.copied);
        shown.set_from_original(opened.origin.is_some());
    }

    // The last of an export and a compression: only one runs at a time.
    fn show_work(&self, shown: &Player<'_>) {
        let (export, sharing, language) = (&self.opened.export, self.sharing, self.language());
        let line = if sharing.asked().is_some() {
            sharing.line(language)
        } else {
            let path = export.path.as_deref();
            let result = path.map(|path| exported_label(language, path, export.replaced));
            SharingLine {
                running: export.running,
                waits: false,
                done: export.progress,
                percent: self.percent(export.progress).into(),
                result: result.unwrap_or_default(),
                stopped: if export.stopped {
                    text(language, "export.cancelled")
                } else {
                    String::new()
                },
                trouble: export_troubles(language, export.error.as_ref(), &export.warnings),
            }
        };
        shown.set_exporting(line.running);
        shown.set_waits(line.waits);
        shown.set_progress(line.done as f32);
        shown.set_progress_label(progress_label(language, sharing).into());
        shown.set_percent(line.percent.into());
        shown.set_exported(line.result.into());
        shown.set_stopped(line.stopped.into());
        shown.set_shows_file(sharing.asked().is_none() || sharing.can_be_shown());
        shown.set_export_error(line.trouble.into());
    }
}
