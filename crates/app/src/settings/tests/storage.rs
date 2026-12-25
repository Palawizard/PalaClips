use palaclips_engine::events::Localized;
use slint::platform::Key;

use super::*;
use crate::dialogs::{PICKED, REFUSED};
use crate::testing::{has_focus, is_whole};
use crate::ui::{Status, StorageSettings};

const GAMES: [(&str, &str); 3] = [
    ("celeste.exe", "Celeste"),
    ("hades.exe", "Hades"),
    ("zelda.exe", "Zelda"),
];
const ZELDA: &str = "Nom du dossier pour zelda.exe";
const FORBIDDEN: &str = "« Zelda: BOTW » ne peut pas servir de nom de fichier";
const GIB: u64 = 1 << 30;

fn app_with_games(name: &str) -> TestApp {
    let app = TestApp::with_engine(name);
    let saved = app.core.update(|settings| {
        let games = GAMES.iter();
        settings.engine.storage.game_names = games
            .map(|(exe, name)| ((*exe).to_owned(), (*name).to_owned()))
            .collect();
    });
    saved.expect("saved");
    app
}

// The two oldest are over a quota of 1 GB.
fn app_with_large_clips(name: &str) -> (TestApp, [std::path::PathBuf; 2]) {
    let app = TestApp::new(name);
    let clips = ["first", "second"].map(|name| app.large_clip(name, GIB + GIB / 2));
    app.start_engine();
    app.open_library();
    (app, clips)
}

fn app_with_a_clip(name: &str) -> TestApp {
    let app = TestApp::new(name);
    app.clip("known");
    app.start_engine();
    app.open_library();
    app
}

impl Opened {
    fn on_storage(app: &TestApp) -> Self {
        Self::on_settings(app, Section::Storage)
    }

    fn storage_shown(&self) -> StorageSettings<'_> {
        StorageSettings::get(self.page.ui())
    }

    fn change_folder(&self, picked: Option<&std::path::Path>) {
        PICKED.set(picked.map(Into::into));
        self.click_on(AccessibleRole::Button, "Changer…");
        self.work_done();
        // The disk is read once the folder has moved.
        self.work_done();
    }

    fn ask_quota(&self, quota: &str) {
        self.click_on(AccessibleRole::Spinbox, "Quota en gigaoctets");
        self.type_over(quota);
        self.press(Key::Return);
        self.work_done();
    }

    fn folder_names(&self) -> Vec<String> {
        let games = self.storage_shown().get_games();
        games.iter().map(|game| game.name.into()).collect()
    }

    fn name_error(&self, exe: &str) -> String {
        let games = self.storage_shown().get_games();
        let game = games.iter().find(|game| game.exe == exe);
        game.expect("game").error.into()
    }

    fn type_a_forbidden_name(&self) {
        self.click_on(AccessibleRole::TextInput, ZELDA);
        self.type_over("Zelda: BOTW");
    }
}

#[test]
fn a_chosen_folder_is_saved_and_its_free_space_is_told() {
    let app = TestApp::with_engine("storage-folder");
    let opened = Opened::on_storage(&app);
    let shown = opened.storage_shown();
    let before = app.clips_dir();
    assert_eq!(shown.get_folder(), before.to_string_lossy().as_ref());
    assert!(shown.get_free_space().contains(" libres sur "));

    opened.change_folder(None);
    assert_eq!(app.core.clips_root().expect("root"), before);

    let other = app.dir.join("other");
    std::fs::create_dir(&other).expect("dir");
    opened.change_folder(Some(&other));
    assert_eq!(app.core.clips_root().expect("root"), other);
    assert_eq!(shown.get_folder(), other.to_string_lossy().as_ref());
    assert!(shown.get_free_space().contains(" libres sur "));
}

// Files cannot be written under a file.
pub(super) fn refusing_folder(app: &TestApp) -> std::path::PathBuf {
    let file = app.dir.join("file");
    std::fs::write(&file, b"").expect("write");
    file
}

#[test]
fn a_folder_where_nothing_can_be_written_is_refused_and_told() {
    let app = TestApp::with_engine("storage-folder-refused");
    let opened = Opened::on_storage(&app);
    let shown = opened.storage_shown();
    let error = || opened.footer().get_error();
    let before = app.clips_dir();
    let refusing = refusing_folder(&app);
    opened.change_folder(Some(&refusing));
    let said = format!("PalaClips ne peut pas écrire dans {}", refusing.display());
    assert!(error().starts_with(&said), "{}", error());
    assert_eq!(app.core.clips_root().expect("root"), before);
    assert_eq!(shown.get_folder(), before.to_string_lossy().as_ref());

    let other = app.dir.join("other");
    opened.change_folder(Some(&other));
    assert_eq!(error(), "");
    assert_eq!(app.core.clips_root().expect("root"), other);
}

#[test]
fn only_the_last_folder_chosen_is_refused_out_loud() {
    let app = TestApp::with_engine("storage-folder-twice");
    let opened = Opened::on_storage(&app);
    let shown = opened.storage_shown();
    let (refusing, other) = (refusing_folder(&app), app.dir.join("other"));
    let choose = |folder: &std::path::Path| {
        PICKED.set(Some(folder.into()));
        shown.invoke_change_folder();
    };
    choose(&refusing);
    choose(&other);
    opened.work_done();
    assert_eq!(opened.footer().get_error(), "");
    assert_eq!(app.core.clips_root().expect("root"), other);

    choose(&app.dir.join("third"));
    choose(&refusing);
    opened.work_done();
    assert_ne!(opened.footer().get_error(), "");
    assert_eq!(
        app.core.clips_root().expect("root"),
        app.dir.join("third"),
        "chosen before the one that is refused"
    );
}

#[test]
fn a_folder_refused_once_the_section_is_left_is_told_where_the_user_is() {
    let app = TestApp::with_engine("storage-folder-left");
    let opened = Opened::on_storage(&app);
    PICKED.set(Some(refusing_folder(&app)));
    opened.storage_shown().invoke_change_folder();
    opened.choose_section(Section::General);
    opened.work_done();
    let error = opened.footer().get_error();
    assert!(error.starts_with("PalaClips ne peut pas écrire"), "{error}");
}

#[test]
fn a_folder_chosen_just_before_the_window_closes_is_kept() {
    let app = TestApp::with_engine("storage-folder-closed");
    let opened = Opened::on_storage(&app);
    let other = app.dir.join("other");
    PICKED.set(Some(other.clone()));
    opened.storage_shown().invoke_change_folder();
    crate::window::forget_in_a_test();
    opened.work_done();
    assert_eq!(app.core.clips_root().expect("root"), other);
}

#[test]
fn a_quota_asked_for_after_the_folder_keeps_its_question() {
    let (app, _) = app_with_large_clips("storage-quota-after-folder");
    let opened = Opened::on_storage(&app);
    let shown = opened.storage_shown();
    PICKED.set(Some(app.clips_dir()));
    shown.invoke_change_folder();
    shown.invoke_set_quota(1);
    opened.work_done();
    assert!(shown.get_quota_question().starts_with("2 clips"));
}

#[test]
fn a_folder_that_does_not_open_and_a_broken_picker_are_told() {
    let app = app_with_a_clip("storage-folder-errors");
    let opened = Opened::on_storage(&app);
    app.lose_clips_dir();
    opened.click_on(AccessibleRole::Button, "Ouvrir");
    opened.work_done();
    let error = || opened.footer().get_error();
    assert!(error().starts_with("Dossier des clips inaccessible"));
    opened.change_folder(None);
    assert_eq!(error(), "", "a new try forgets the last one");
    REFUSED.set(Some(Localized::new("internal_error")));
    opened.change_folder(None);
    assert_ne!(error(), "");
    opened.change_folder(None);
    assert_eq!(error(), "", "the picker can be opened again");
}

#[test]
fn a_quota_that_deletes_nothing_is_saved_without_a_question() {
    let app = app_with_a_clip("storage-quota");
    let opened = Opened::on_storage(&app);
    let saved = || app.core.config().storage.quota_gb;
    assert_eq!(saved(), None);
    opened.click_on(AccessibleRole::Switch, "Quota");
    opened.work_done();
    assert_eq!(saved(), Some(100));
    opened.ask_quota("250");
    assert_eq!(saved(), Some(250));
    assert_eq!(opened.storage_shown().get_quota_question(), "");
    opened.click_on(AccessibleRole::Switch, "Quota");
    opened.work_done();
    assert_eq!(saved(), None);
    assert!(!opened.storage_shown().get_has_quota());
}

#[test]
fn a_quota_that_deletes_clips_waits_for_an_answer() {
    let (app, clips) = app_with_large_clips("storage-quota-asks");
    let opened = Opened::on_storage(&app);
    let shown = opened.storage_shown();
    let saved = || app.core.config().storage.quota_gb;
    let kept = || clips.iter().filter(|clip| clip.exists()).count();
    opened.click_on(AccessibleRole::Switch, "Quota");
    opened.work_done();
    let ask = || {
        opened.ask_quota("1");
        assert!(shown.get_quota_question().starts_with("2 clips"));
        assert_eq!((saved(), kept()), (Some(100), 2));
        assert_eq!(shown.get_quota().value, 1);
    };
    let give_up: [fn(&Opened); 2] = [
        |opened| opened.click_on(AccessibleRole::Button, "Annuler"),
        |opened| {
            opened.press(Key::Tab);
            opened.press(Key::Tab);
            opened.assert_focus(AccessibleRole::Button, "Annuler");
            opened.press(Key::Escape);
        },
    ];
    for give_up in give_up {
        ask();
        give_up(&opened);
        opened.work_done();
        assert_eq!(shown.get_quota_question(), "");
        assert_eq!((saved(), kept()), (Some(100), 2));
        assert_eq!(shown.get_quota().value, 100);
        opened.assert_focus(AccessibleRole::Switch, "Quota");
    }

    ask();
    opened.choose_section(Section::General);
    opened.choose_section(Section::Storage);
    opened.work_done();
    assert_eq!(shown.get_quota_question(), "", "left without an answer");
    assert_eq!(shown.get_quota().value, 100);

    ask();
    opened.click_on(AccessibleRole::Button, "Supprimer et appliquer");
    opened.work_done();
    assert_eq!((saved(), kept()), (Some(1), 0));
    opened.assert_focus(AccessibleRole::Switch, "Quota");
}

#[test]
fn another_folder_takes_back_the_question_of_the_quota() {
    let (app, clips) = app_with_large_clips("storage-quota-moved");
    let opened = Opened::on_storage(&app);
    let shown = opened.storage_shown();
    opened.click_on(AccessibleRole::Switch, "Quota");
    opened.work_done();
    opened.ask_quota("1");
    assert_ne!(shown.get_quota_question(), "");
    let other = app.dir.join("other");
    std::fs::create_dir(&other).expect("dir");
    opened.change_folder(Some(&other));
    assert_eq!(shown.get_quota_question(), "");
    assert_eq!(app.core.config().storage.quota_gb, Some(100));
    assert!(clips.iter().all(|clip| clip.exists()));
}

#[test]
fn only_the_last_quota_asked_for_is_answered() {
    let (app, _) = app_with_large_clips("storage-quota-late");
    let opened = Opened::on_storage(&app);
    let shown = opened.storage_shown();
    let saved = || app.core.config().storage.quota_gb;
    shown.invoke_set_quota(1);
    shown.invoke_set_quota(300);
    opened.work_done();
    assert_eq!(shown.get_quota_question(), "");
    assert_eq!(saved(), Some(300));
    shown.invoke_set_quota(1);
    shown.invoke_limit(false);
    opened.work_done();
    assert_eq!(shown.get_quota_question(), "");
    assert_eq!(saved(), None);
}

#[test]
fn a_quota_that_cannot_be_checked_is_not_saved() {
    let app = app_with_a_clip("storage-quota-refused");
    let opened = Opened::on_storage(&app);
    app.lose_clips_dir();
    opened.click_on(AccessibleRole::Switch, "Quota");
    opened.work_done();
    let error = opened.footer().get_error();
    assert!(error.starts_with("Dossier des clips inaccessible"));
    assert!(!opened.storage_shown().get_has_quota());
    assert_eq!(app.core.config().storage.quota_gb, None);
}

#[test]
fn a_folder_name_is_saved_once_accepted_or_left() {
    let app = app_with_games("storage-names");
    let opened = Opened::on_storage(&app);
    let saved = || app.core.config().storage.game_names["zelda.exe"].clone();
    assert_eq!(opened.folder_names(), ["Celeste", "Hades", "Zelda"]);
    opened.click_on(AccessibleRole::TextInput, ZELDA);
    opened.type_over("Aventure");
    assert_eq!(saved(), "Zelda");
    opened.press(Key::Return);
    opened.work_done();
    assert_eq!(saved(), "Aventure");
    assert_eq!(opened.folder_names(), ["Celeste", "Hades", "Aventure"]);
    opened.assert_focus(AccessibleRole::TextInput, ZELDA);
    opened.type_over(" Breath  of the Wild ");
    opened.hold(&[Key::Shift], Key::Tab);
    opened.work_done();
    assert_eq!(saved(), "Breath of the Wild");
    opened.assert_focus(AccessibleRole::TextInput, "Nom du dossier pour hades.exe");
    opened.choose_section(Section::General);
    opened.choose_section(Section::Storage);
    assert_eq!(
        opened.folder_names(),
        ["Breath of the Wild", "Celeste", "Hades"]
    );
}

#[test]
fn a_refused_folder_name_stays_to_be_corrected_and_escape_gives_it_up() {
    let app = app_with_games("storage-names-refused");
    let opened = Opened::on_storage(&app);
    let saved = || app.core.config().storage.game_names["zelda.exe"].clone();
    let typed = || opened.item(AccessibleRole::TextInput, ZELDA);
    let value = || {
        let value = typed().accessible_string_property(AccessibleStringProperty::Value);
        value.expect("value")
    };
    opened.type_a_forbidden_name();
    opened.press(Key::Return);
    opened.work_done();
    assert!(opened.name_error("zelda.exe").starts_with(FORBIDDEN));
    assert_eq!((value().as_str(), saved()), ("Zelda: BOTW", "Zelda".into()));
    opened.press("s");
    assert_eq!(opened.name_error("zelda.exe"), "");
    opened.press(Key::Return);
    assert_ne!(opened.name_error("zelda.exe"), "");
    opened.press(Key::Escape);
    assert_eq!(opened.name_error("zelda.exe"), "");
    assert_eq!(value(), "Zelda");
    assert!(has_focus(opened.window(), &typed()));
    opened.type_over(" ");
    opened.press(Key::Return);
    assert_eq!(
        opened.name_error("zelda.exe"),
        "Le nom ne peut pas être vide."
    );
}

#[test]
fn a_folder_name_refused_as_the_section_is_left_is_told_once_elsewhere() {
    let app = app_with_games("storage-names-left");
    let opened = Opened::on_storage(&app);
    let ui = opened.page.ui();
    opened.type_a_forbidden_name();
    opened.choose_section(Section::General);
    assert!(opened.footer().get_error().starts_with(FORBIDDEN));
    Shell::get(ui).invoke_open_view(Place::Status);
    opened.settle();
    assert_eq!(Status::get(ui).get_notice(), "", "it was told already");

    Shell::get(ui).invoke_open_view(Place::Settings);
    opened.choose_section(Section::Storage);
    opened.work_done();
    assert_eq!(opened.name_error("zelda.exe"), "");
    opened.type_a_forbidden_name();
    Shell::get(ui).invoke_open_view(Place::Status);
    opened.settle();
    assert!(Status::get(ui).get_notice().starts_with(FORBIDDEN));

    Shell::get(ui).invoke_open_view(Place::Settings);
    opened.work_done();
    opened.type_a_forbidden_name();
    assert!(opened.page.may_close());
    opened.page.settings().close();
    let alerts = app.core.status().expect("status").alerts;
    let codes: Vec<_> = alerts.iter().map(|alert| alert.text.code).collect();
    assert_eq!(codes, ["name_forbidden_characters"]);
}

#[test]
fn every_control_of_the_storage_can_be_reached() {
    let app = app_with_games("storage-reach");
    let opened = Opened::on_storage(&app);
    opened.click_on(AccessibleRole::Switch, "Quota");
    opened.work_done();
    opened.resize(900, 600);
    opened.type_a_forbidden_name();
    opened.press(Key::Return);
    opened.assert_focus(AccessibleRole::TextInput, ZELDA);
    let error = opened.items(AccessibleRole::Text).into_iter();
    let mut error = error.filter(|text| label(text).starts_with(FORBIDDEN));
    assert!(is_whole(opened.window(), &error.next().expect("error")));
    opened.press(Key::Escape);
    assert!(opened.reach_every_control() > 15);
    opened.assert_every_language_fits(&app);
}
