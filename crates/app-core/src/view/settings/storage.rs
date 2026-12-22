use palaclips_engine::config::{StorageSettings, check_file_name};
use palaclips_engine::events::Localized;
use serde_json::json;

use crate::i18n::{Language, phrase};
use crate::library::QuotaPreview;
use crate::system::StorageStatus;
use crate::view::format::{bytes, typed_name};

pub const DEFAULT_QUOTA_GB: u32 = 100;

pub fn free_text(language: Language, disk: &StorageStatus) -> String {
    let size = |value| json!(bytes(language, value, 0));
    let named = [
        ("free", size(disk.free_bytes)),
        ("total", size(disk.total_bytes)),
    ];
    phrase(language, "settings.storage.freeOf", &named)
}

// Nothing to ask when the quota deletes nothing.
pub fn quota_question(language: Language, preview: &QuotaPreview) -> Option<String> {
    let count = preview.deleted.len();
    let freed = preview.deleted.iter().map(|clip| clip.size_bytes).sum();
    let named = [
        ("count", json!(count)),
        ("size", json!(bytes(language, freed, 0))),
    ];
    (count > 0).then(|| phrase(language, "settings.storage.quotaConfirm", &named))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameFolder {
    pub exe: String,
    pub name: String,
}

// By name, but a game already shown keeps its place: renaming it must not move it away.
pub fn game_folders(storage: &StorageSettings, shown: &[String]) -> Vec<GameFolder> {
    let names = storage.game_names.iter();
    let mut games: Vec<GameFolder> = names
        .map(|(exe, name)| GameFolder {
            exe: exe.clone(),
            name: name.clone(),
        })
        .collect();
    games.sort_by_cached_key(|game| {
        let place = shown.iter().position(|exe| *exe == game.exe);
        (place.unwrap_or(shown.len()), game.name.to_lowercase())
    });
    games
}

#[derive(Debug, Clone, PartialEq)]
pub enum NameChoice {
    Keep,
    Refused(Localized),
    Rename(String),
}

pub fn name_choice(storage: &StorageSettings, exe: &str, typed: &str) -> NameChoice {
    let name = typed_name(typed);
    if storage
        .game_names
        .get(exe)
        .is_none_or(|saved| *saved == name)
    {
        return NameChoice::Keep;
    }
    match check_file_name(&name) {
        Ok(()) => NameChoice::Rename(name),
        Err(refused) => NameChoice::Refused(refused.into()),
    }
}

pub fn field_label(language: Language, exe: &str) -> String {
    phrase(
        language,
        "settings.storage.folderFor",
        &[("exe", json!(exe))],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::listed_clip;

    fn storage(games: &[(&str, &str)]) -> StorageSettings {
        let names = games.iter();
        StorageSettings {
            game_names: names
                .map(|(exe, name)| ((*exe).to_owned(), (*name).to_owned()))
                .collect(),
            ..StorageSettings::default()
        }
    }

    fn exes(games: &[GameFolder]) -> Vec<&str> {
        games.iter().map(|game| game.exe.as_str()).collect()
    }

    #[test]
    fn the_games_are_sorted_by_name_and_keep_their_place_once_shown() {
        let before = storage(&[("a.exe", "zelda"), ("b.exe", "Celeste"), ("c.exe", "Hades")]);
        let shown = game_folders(&before, &[]);
        assert_eq!(exes(&shown), ["b.exe", "c.exe", "a.exe"]);
        let shown: Vec<String> = shown.into_iter().map(|game| game.exe).collect();
        let after = storage(&[
            ("a.exe", "Aventure"),
            ("b.exe", "Celeste"),
            ("c.exe", "Hades"),
            ("d.exe", "Braid"),
        ]);
        let games = game_folders(&after, &shown);
        assert_eq!(exes(&games), ["b.exe", "c.exe", "a.exe", "d.exe"]);
        assert_eq!(games[2].name, "Aventure");
        let again = game_folders(&after, &[]);
        assert_eq!(exes(&again), ["a.exe", "d.exe", "b.exe", "c.exe"]);
    }

    #[test]
    fn a_folder_name_is_checked_before_it_is_saved() {
        let storage = storage(&[("zelda.exe", "Zelda")]);
        let choice = |typed: &str| name_choice(&storage, "zelda.exe", typed);
        assert_eq!(choice(" Zelda  "), NameChoice::Keep);
        assert_eq!(
            choice("Breath  of the   Wild "),
            NameChoice::Rename("Breath of the Wild".into())
        );
        let refused = |typed: &str| match choice(typed) {
            NameChoice::Refused(refused) => refused.code.to_string(),
            other => panic!("{typed}: {other:?}"),
        };
        assert_eq!(refused("  "), "name_empty");
        assert_eq!(refused("Zelda: BOTW"), "name_forbidden_characters");
        assert_eq!(refused("con"), "name_reserved");
        let unknown = name_choice(&storage, "gone.exe", "Hades");
        assert_eq!(unknown, NameChoice::Keep);
    }

    #[test]
    fn a_quota_asks_only_before_it_deletes_clips() {
        let question = |deleted: usize| {
            let mut clip = listed_clip("old", 0);
            clip.size_bytes = 3 << 29;
            let preview = QuotaPreview {
                total_bytes: 0,
                deleted: vec![clip; deleted],
            };
            quota_question(Language::Fr, &preview)
        };
        assert_eq!(question(0), None);
        let one = question(1).expect("question");
        assert!(one.starts_with("1 clip, le plus ancien"), "{one}");
        let two = question(2).expect("question");
        assert!(two.starts_with("2 clips"), "{two}");
        assert!(two.contains("(3 Go)"), "{two}");
    }

    #[test]
    fn the_free_space_is_told_in_the_language_of_the_app() {
        let disk = StorageStatus {
            clips_dir: String::new(),
            free_bytes: 17 << 30,
            total_bytes: 192 << 30,
        };
        assert_eq!(free_text(Language::Fr, &disk), "17 Go libres sur 192 Go");
        assert_eq!(free_text(Language::En, &disk), "17 GB free of 192 GB");
    }
}
