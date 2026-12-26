use std::fs::File;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use palaclips_app_core::AppEvent;
use palaclips_app_core::export::{ExportFinished, ExportProgress};
use palaclips_app_core::i18n;
use palaclips_app_core::library::LibraryChange;
use palaclips_app_core::testing::{TestApp, delete_once_free, hold, listed_clip, wait_until};
use palaclips_app_core::view::cut::{AtCutEnd, Cut, CutEdge};
use palaclips_app_core::view::drafts::DraftMix;
use palaclips_engine::EngineError;
use palaclips_engine::events::{EngineEvent, EngineState};
use palaclips_engine::player::Event;
use slint::Model;
use slint::platform::Key;
use slint::private_unstable_api::re_exports::{AccessibleRole, AccessibleStringProperty};

use super::media::Playback;
use super::*;
use crate::testing::{
    LostStates, Opened as OnScreen, ask_focus, has_focus, inside, label, read_without_a_role,
};
use crate::ui::{Compress, CutSide, Gallery, Place, Shell};
use palaclips_app_core::view::export::Export;

mod beside;
mod endings;
mod fullscreen;
mod origin;
mod outcomes;
mod replace;
mod scale;
mod sharing;
mod volume;
mod waves;
mod zoom;

const LENGTH: f64 = 60.0;

#[derive(Debug, Default)]
struct Told {
    playing: bool,
    position: f64,
    gains: Vec<f32>,
    seeks: usize,
    _file: Option<File>,
}

#[derive(Clone, Default)]
struct FakePlayer(Arc<Mutex<Told>>);

impl FakePlayer {
    fn holding(clip: &Path) -> Self {
        Self(Arc::new(Mutex::new(Told {
            _file: Some(hold(clip)),
            ..Told::default()
        })))
    }

    fn told(&self) -> MutexGuard<'_, Told> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn at(&self) -> (f64, bool) {
        let told = self.told();
        (told.position, told.playing)
    }

    fn reaches(&self, seconds: f64) {
        self.told().position = seconds;
    }
}

impl Playback for FakePlayer {
    fn play(&self) {
        self.told().playing = true;
    }

    fn pause(&self) {
        self.told().playing = false;
    }

    fn seek(&self, seconds: f64) {
        let mut told = self.told();
        told.position = seconds;
        told.seeks += 1;
    }

    fn set_gains(&self, gains: &[f32]) {
        self.told().gains = gains.to_vec();
    }

    fn redraw(&self) {}

    fn playing(&self) -> bool {
        self.told().playing
    }

    fn position(&self) -> f64 {
        self.told().position
    }
}

fn clip() -> Clip {
    Clip {
        game: "Jeu".into(),
        duration_secs: LENGTH,
        tracks: ["Mix complet", "Micro", "Jeu", "Discord"]
            .map(Into::into)
            .to_vec(),
        ..listed_clip("clip", 1_699_963_200_000)
    }
}

impl OnScreen {
    fn player(&self) -> &Rc<PlayerPage> {
        self.page.player()
    }

    fn player_shown(&self) -> Shown<'_> {
        Shown::get(self.page.ui())
    }

    fn play(&self, clip: Clip) -> FakePlayer {
        self.page.clip_found(Ok(ClipToPlay {
            clip,
            mix: None,
            plays: false,
        }));
        let player = FakePlayer::default();
        self.player()
            .change(|opened| opened.media.start(Box::new(player.clone())));
        let readable_tracks = vec![true; 4];
        self.player().event(Event::Opened {
            duration_secs: LENGTH,
            readable_tracks,
        });
        self.settle();
        player
    }
}

fn finished(id: u32, path: Option<&str>, error: Option<&'static str>) -> ExportFinished {
    ExportFinished {
        id,
        source: String::new(),
        path: path.map(Into::into),
        replaced: false,
        error: error.map(Localized::new),
        warnings: Vec::new(),
    }
}

#[test]
fn the_page_reads_the_clip_and_leaves_nothing_unnamed() {
    let app = TestApp::new("player-page");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let title = opened.item(AccessibleRole::Text, "clip, ");
    assert!(has_focus(opened.window(), &title), "{}", label(&title));
    let tracks = opened.player_shown().get_tracks();
    let names: Vec<String> = tracks.iter().map(|track| track.name.into()).collect();
    assert_eq!(names, ["Mix complet", "Micro", "Jeu", "Discord"]);
    assert_eq!(read_without_a_role(opened.window()), Vec::<String>::new());
}

#[test]
fn a_screen_reader_can_give_the_focus_to_every_control() {
    let app = TestApp::new("player-screen-reader");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    opened.player_shown().set_options_open(true);
    opened.settle();
    assert_eq!(opened.reach_every_control(), 50);
    opened.resize(900, 600);
    opened.assert_every_language_fits(&app);
}

#[test]
fn no_card_of_the_gallery_is_taken_for_a_track_to_export() {
    let app = TestApp::new("player-ids");
    app.clip("known");
    app.open_library();
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.work_done();
    opened.play(clip());
    opened.player_shown().set_options_open(true);
    opened.settle();
    let mut states = LostStates::watched_from(opened.window());
    opened.click_on(AccessibleRole::Checkbox, "Micro");
    opened.click_on(AccessibleRole::Button, "Retour à la galerie");
    opened.work_done();
    opened.item(AccessibleRole::ListItem, "app-core-known");
    let taken = states.inherited(opened.window());
    let card = taken.iter().find(|name| name.starts_with("app-core-known"));
    assert_eq!(card, None);
}

#[test]
fn the_keys_play_move_and_cut() {
    let app = TestApp::new("player-keys");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    opened.press(" ");
    assert!(player.told().playing);
    assert!(opened.player_shown().get_playing());
    assert_eq!(opened.player_shown().get_play_label(), "Pause");
    opened.press(" ");
    assert!(!player.told().playing);
    assert_eq!(opened.player_shown().get_play_label(), "Lecture");
    player.reaches(20.0);
    opened.press("i");
    opened.press(Key::RightArrow);
    let after = player.told().position;
    assert!(after > 20.0, "{after}");
    player.reaches(40.0);
    opened.press("o");
    let shown = opened.player_shown();
    assert_eq!(shown.get_cut_start(), "00:20.00");
    assert_eq!(shown.get_cut_end(), "00:40.00");
    opened.press(Key::Home);
    assert_eq!(player.told().position, 20.0);
    opened.press(Key::End);
    assert_eq!(player.told().position, 40.0);
}

#[test]
fn a_name_being_typed_does_not_play_the_clip() {
    let app = TestApp::new("player-typing");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    opened.player_shown().set_options_open(true);
    opened.settle();
    let name = opened.item(AccessibleRole::TextInput, "");
    assert!(ask_focus(opened.window(), &name));
    opened.press(" ");
    opened.press("i");
    assert!(!player.told().playing);
    assert_eq!(opened.player_shown().get_cut_from(), 0.0);
    opened.press(Key::Escape);
    assert!(opened.player_shown().get_open());
}

#[test]
fn dragging_an_edge_of_the_cut_shows_its_picture() {
    let app = TestApp::new("player-drag");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    opened.press(" ");
    let shown = opened.player_shown();
    shown.invoke_move_cut(CutSide::Start, 25.0, 100.0);
    assert_eq!((shown.get_cut_from(), player.told().playing), (0.25, false));
    shown.invoke_release_cut();
    assert_eq!(player.at(), (15.0, false));
    opened.player().event(Event::Shown { at_secs: 15.0 });
    assert!(player.told().playing, "the clip played before the drag");
    shown.invoke_move_cut(CutSide::End, 75.0, 100.0);
    assert_eq!((shown.get_cut_to(), player.told().playing), (0.75, false));
    shown.invoke_release_cut();
    assert_eq!(player.at(), (45.0, false));
    opened.player().event(Event::Shown { at_secs: 45.0 });
    assert!(player.told().playing);
}

#[test]
fn a_clip_that_stops_with_the_cut_plays_the_cut_again_after_its_end_was_moved() {
    let app = TestApp::new("player-drag-end");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let stop = |settings: &mut palaclips_app_core::settings::Settings| {
        settings.player.at_cut_end = AtCutEnd::Stop;
    };
    app.core.update(stop).expect("settings");
    opened
        .player()
        .change(|opened| opened.move_edge(CutEdge::Start, 10.0));
    let shown = opened.player_shown();
    for (playing, position) in [(false, 45.0), (true, 10.0)] {
        player.told().playing = playing;
        shown.invoke_move_cut(CutSide::End, 75.0, 100.0);
        shown.invoke_release_cut();
        let at_secs = player.told().position;
        opened.player().event(Event::Shown { at_secs });
        assert_eq!(player.at(), (position, playing));
    }
}

#[test]
fn the_times_of_the_cut_are_typed() {
    let app = TestApp::new("player-typed-cut");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let shown = opened.player_shown();
    let times = || (shown.get_cut_start(), shown.get_cut_end());
    let type_in = |name: &str, typed: &str| {
        let field = opened.item(AccessibleRole::TextInput, name);
        assert!(ask_focus(opened.window(), &field));
        opened.type_over(typed);
        assert!(!player.told().playing);
        opened.press(Key::Return);
        opened.settle();
        String::from(
            field
                .accessible_string_property(AccessibleStringProperty::Value)
                .unwrap_or_default(),
        )
    };
    assert_eq!(type_in("Début", "12,34"), "00:12.33");
    assert_eq!(player.told().position, 740.0 / 60.0);
    assert_eq!(type_in("Fin", "0:41.2"), "00:41.20");
    assert_eq!(player.told().position, 41.2);
    assert_eq!(times(), ("00:12.33".into(), "00:41.20".into()));
    let seeks = player.told().seeks;
    assert_eq!(type_in("Fin", "bientôt"), "00:41.20", "nothing to read");
    assert_eq!(player.told().seeks, seeks);
    assert_eq!(type_in("Fin", "5"), "00:12.83", "after the start");
    assert_eq!(type_in("Fin", "9:00"), "01:00.00", "in the clip");
}

#[test]
fn the_clip_does_at_the_end_of_the_cut_what_was_chosen() {
    let app = TestApp::new("player-cut-end");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    opened.player().change(|opened| {
        opened.move_edge(CutEdge::Start, 10.0);
        opened.move_edge(CutEdge::End, 30.0);
    });
    for (choice, playing, position) in [
        (AtCutEnd::Continue, true, 30.1),
        (AtCutEnd::Stop, false, 30.0),
        (AtCutEnd::Repeat, true, 10.0),
    ] {
        let kept = app
            .core
            .update(|settings| settings.player.at_cut_end = choice);
        kept.expect("settings");
        opened.player().change(|opened| {
            opened.media.pause();
            opened.seek(29.9);
            opened.toggle(choice);
        });
        player.reaches(30.1);
        opened.player().tick();
        let told = player.told();
        assert_eq!(
            (told.playing, told.position),
            (playing, position),
            "{choice:?}"
        );
    }
}

#[test]
fn a_change_of_the_mix_is_heard_and_kept() {
    let app = TestApp::new("player-mix");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    let shown = opened.player_shown();
    shown.invoke_solo(2);
    assert_eq!(player.told().gains, [0.0, 0.0, 1.0, 0.0]);
    shown.invoke_solo(2);
    shown.invoke_set_volume(1, 50.0);
    assert_eq!(player.told().gains, [0.0, 0.5, 1.0, 1.0]);
    let unsaved = || {
        let opened = opened.player().opened.borrow();
        opened.as_ref().map(|opened| opened.mix_unsaved)
    };
    assert_eq!(unsaved(), Some(true));
    opened.screen.pass(500);
    assert_eq!(unsaved(), Some(false));
}

#[test]
fn a_player_that_fails_keeps_the_place_in_the_clip() {
    let app = TestApp::new("player-failed");
    let opened = OnScreen::at(&app, Place::Gallery);
    let player = opened.play(clip());
    player.reaches(12.0);
    let stopped = EngineError::PlaybackStopped("son");
    opened.player().event(Event::Failed(stopped));
    opened.settle();
    let shown = opened.player_shown();
    assert_ne!(shown.get_failure(), "");
    assert_eq!(shown.get_time(), "00:12.00");

    opened.player().change(|opened| {
        opened.waves_error = Some(Localized::new("file_missing"));
        opened.troubles.no_output = true;
    });
    assert_eq!(shown.get_trouble(), "", "the page says why once");
    assert!(!shown.get_waves_failed());
    let play = opened.item(AccessibleRole::Button, "Lecture");
    let enabled = play.accessible_string_property(AccessibleStringProperty::Enabled);
    assert_eq!(enabled.as_deref(), Some("false"));
    opened.press(" ");
    assert!(!shown.get_playing());

    shown.invoke_retry();
    assert!(!shown.get_waves_failed(), "read again too");
    assert_eq!(shown.get_failure(), "");
    let kept = opened.player().opened.borrow();
    assert_eq!(kept.as_ref().map(Opened::position), Some(12.0));
}

#[test]
fn what_goes_wrong_is_said_next_to_what_it_touches() {
    let app = TestApp::new("player-troubles");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let trouble = || opened.player_shown().get_trouble();
    opened.player().event(Event::Audible(false));
    opened.player().event(Event::Unreadable { at_secs: 3.0 });
    assert!(trouble().starts_with("Image illisible"));
    assert!(trouble().contains("Aucune sortie audio"), "on one line");
    opened.player().event(Event::Shown { at_secs: 4.0 });
    opened.player().event(Event::Audible(true));
    assert_eq!(trouble(), "");
    opened.player().event(Event::TrackTooLate { track: 1 });
    let tracks = opened.player_shown().get_tracks();
    let warns: Vec<bool> = tracks.iter().map(|track| track.warns).collect();
    assert_eq!(warns, [false, true, false, false]);
    for _ in 0..2 {
        opened.player().event(Event::SoundUnreadable { track: 3 });
    }
    let tracks = opened.player_shown().get_tracks();
    let warns: Vec<bool> = tracks.iter().map(|track| track.warns).collect();
    assert_eq!(warns, [false, true, false, true]);
    let told = tracks.row_data(3).expect("track").message;
    assert_eq!(told, "Son abîmé par endroits : remplacé par du silence");
}

#[test]
fn an_export_is_followed_even_when_it_ends_before_its_number_is_known() {
    let app = TestApp::new("player-export");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let page = opened.player();
    let shown = opened.player_shown();
    page.change(|opened| opened.export = Export::started());
    assert!(shown.get_exporting());
    assert!(
        page.export_finished(finished(7, Some("C:/a/x.mp4"), None))
            .is_empty()
    );
    assert!(shown.get_exporting());
    page.change(|opened| assert!(opened.export.numbered(7).is_empty()));
    assert!(!shown.get_exporting());
    assert!(shown.get_exported().contains("x.mp4"));

    page.change(|opened| opened.export = Export::started());
    page.change(|opened| assert!(opened.export.numbered(8).is_empty()));
    page.export_moved(&ExportProgress {
        id: 8,
        progress: 0.5,
    });
    assert_eq!(shown.get_progress(), 0.5);
    let refused = finished(8, None, Some("export_too_short"));
    assert!(page.export_finished(refused).is_empty());
    assert_ne!(shown.get_export_error(), "");
    page.change(|opened| opened.export = Export::started());
    page.change(|opened| assert!(opened.export.numbered(9).is_empty()));
    page.export_finished(finished(9, None, Some("export_cancelled")));
    assert_eq!(shown.get_export_error(), "");
    assert_eq!(shown.get_stopped(), "Export annulé.");
    page.change(|opened| opened.export = Export::started());
    assert_eq!(shown.get_stopped(), "");
}

#[test]
fn an_export_left_behind_tells_its_failure_but_not_that_it_was_cancelled() {
    let app = TestApp::new("player-export-left");
    let opened = OnScreen::at(&app, Place::Gallery);
    let page = opened.player();
    let refused = page.export_finished(finished(3, None, Some("disk_full")));
    let codes = |told: Vec<Localized>| told.iter().map(|told| told.code).collect::<Vec<_>>();
    assert_eq!(codes(refused), ["disk_full"]);
    let cancelled = finished(3, None, Some("export_cancelled"));
    assert!(page.export_finished(cancelled).is_empty());
}

#[test]
fn an_export_shorter_than_asked_says_so_next_to_its_file_or_to_whoever_is_left() {
    let app = TestApp::new("player-export-shorter");
    let opened = OnScreen::at(&app, Place::Gallery);
    let page = opened.player();
    let shorter = |id| ExportFinished {
        warnings: vec![Localized::new("export_shorter").with("seconds", 2)],
        ..finished(id, Some("C:/a/x.mp4"), None)
    };
    let left = page.export_finished(shorter(3));
    assert_eq!(left[0].code, "export_shorter");

    opened.play(clip());
    let shown = opened.player_shown();
    page.change(|opened| opened.export = Export::started());
    page.change(|opened| assert!(opened.export.numbered(4).is_empty()));
    assert!(page.export_finished(shorter(4)).is_empty());
    assert!(shown.get_exported().contains("x.mp4"));
    assert!(
        shown.get_export_error().contains("2 s"),
        "{}",
        shown.get_export_error()
    );
}

#[test]
fn the_player_goes_back_where_the_clip_was_opened() {
    let app = TestApp::new("player-back");
    let opened = OnScreen::at(&app, Place::Gallery);
    let shell = || Shell::get(opened.page.ui()).get_view();
    opened.play(clip());
    opened.press(Key::Escape);
    assert_eq!(
        (shell(), opened.player_shown().get_open()),
        (Place::Gallery, false)
    );
    Shell::get(opened.page.ui()).invoke_open_view(Place::Status);
    opened.play(clip());
    assert_eq!(
        (shell(), opened.player_shown().get_open()),
        (Place::Gallery, true)
    );
    opened.press(Key::Escape);
    assert_eq!(
        (shell(), opened.player_shown().get_open()),
        (Place::Status, false)
    );
}

#[test]
fn the_part_that_is_kept_and_the_chosen_mix_go_to_the_compression() {
    let app = TestApp::new("player-compress");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let whole = opened.player().to_compress().expect("clip");
    assert_eq!((whole.start_secs, whole.end_secs), (0.0, None));
    assert_eq!(whole.mix, DraftMix::Chosen(None));
    opened.player().change(|opened| {
        opened.cut = Cut {
            start: 2.0,
            end: 5.0,
        }
    });
    opened.player_shown().invoke_mute(1);
    let part = opened.player().to_compress().expect("clip");
    assert_eq!((part.start_secs, part.end_secs), (2.0, Some(5.0)));
    assert!(matches!(part.mix, DraftMix::Chosen(Some(_))));
    opened.player_shown().invoke_compress();
    opened.settle();
    assert_eq!(Shell::get(opened.page.ui()).get_view(), Place::Compress);
    assert!(!opened.player_shown().get_open());
    let drafts = Compress::get(opened.page.ui()).get_drafts();
    assert_eq!(drafts.row_data(0).expect("draft").path, clip().path);
}

#[test]
fn a_clip_thrown_or_gone_closes_the_player_and_says_so() {
    let app = TestApp::new("player-gone");
    let opened = OnScreen::at(&app, Place::Gallery);
    let gallery = Gallery::get(opened.page.ui());
    let playing = opened.play(clip());
    let path = clip().path;
    opened.player_shown().invoke_trash();
    assert!(!opened.player_shown().get_open());
    assert_ne!(gallery.get_trash_notice(), "");
    drop(playing);
    gallery.invoke_undo();
    opened.play(clip());
    let removed = vec![path];
    let change = LibraryChange { removed };
    opened.page.receive(AppEvent::LibraryChanged(change));
    assert!(!opened.player_shown().get_open());
    assert!(gallery.get_notice().contains("clip"));
}

#[test]
fn the_height_given_to_the_tracks_is_kept_for_the_next_clip() {
    let app = TestApp::new("player-tracks-height");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let bar = |opened: &OnScreen| {
        let name = i18n::text(app.core.language(), "player.tracksHeight");
        opened.item(AccessibleRole::Slider, &name)
    };
    let top = |opened: &OnScreen| inside(&bar(opened), 0.5, 0.5);
    let kept = |wanted: u32| {
        wait_until(|| app.core.player().tracks_height == Some(wanted));
    };
    let height = || opened.player_shown().get_tracks_height() as u32;

    let (x, start) = top(&opened);
    opened.drag((x, start), (x, start + 60.0));
    assert_eq!(top(&opened).1, start + 60.0);
    kept(height());

    let dragged = height();
    assert!(ask_focus(opened.window(), &bar(&opened)));
    opened.press(Key::DownArrow);
    assert_eq!(height(), dragged - 16);
    assert_eq!(top(&opened).1, start + 76.0);
    kept(dragged - 16);
    opened.press(Key::UpArrow);
    kept(dragged);

    opened.press(Key::Escape);
    opened.player_shown().set_tracks_height(-1);
    opened.play(clip());
    assert_eq!(top(&opened).1, start + 60.0);
}

#[test]
fn the_folded_tracks_leave_their_room_to_the_video_and_stay_so_for_the_next_clip() {
    let app = TestApp::new("player-tracks-folded");
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let micro = |opened: &OnScreen| {
        let buttons = opened.items(AccessibleRole::Button);
        buttons.iter().any(|item| label(item) == "Couper Micro")
    };
    let height = || opened.player().area.get().height;
    let open = height();
    assert!(micro(&opened));
    opened.click_on(AccessibleRole::Button, "Pistes");
    assert!(!micro(&opened));
    assert!(height() > open + 200.0, "{} then {}", open, height());
    wait_until(|| app.core.player().tracks_folded);

    opened.player().event(Event::Audible(false));
    opened.settle();
    opened.item(AccessibleRole::Text, "Aucune sortie audio");

    opened.press(Key::Escape);
    opened.play(clip());
    assert!(!micro(&opened));
    opened.click_on(AccessibleRole::Button, "Pistes");
    assert!(micro(&opened));
    wait_until(|| !app.core.player().tracks_folded);
}

#[test]
fn a_question_asked_over_the_player_is_seen_through_the_video() {
    let app = TestApp::new("player-question");
    app.receive(EngineEvent::StateChanged {
        state: EngineState::Recording,
    });
    let opened = OnScreen::at(&app, Place::Gallery);
    opened.play(clip());
    let hole = || opened.player().covers.get()[2];
    assert!(hole().is_empty());
    let question = app.core.quit_question().expect("a recording to stop");
    opened.page.ask_to_quit(question);
    opened.settle();
    let video = opened.player().area.get();
    assert!(!video.is_empty());
    let seen = hole();
    assert!(seen.width >= video.x + video.width && seen.height >= video.y + video.height);
    Shell::get(opened.page.ui()).invoke_stay_open();
    opened.settle();
    assert!(hole().is_empty());
}
