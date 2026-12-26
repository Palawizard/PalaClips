use palaclips_engine::library::ClipKind;
use palaclips_engine::paths;
use serde_json::Value;

use super::*;
use crate::testing::Scratch;

#[test]
fn a_clip_is_renamed_only_with_another_name() {
    let named = clip("Fortnite", "Victoire", 0);
    assert_eq!(new_name(" Top 1 ", &named).as_deref(), Some("Top 1"));
    for typed in ["", "  ", "Victoire", " Victoire "] {
        assert_eq!(new_name(typed, &named), None, "{typed:?}");
    }
}

#[test]
fn a_notice_names_the_clip_when_there_is_only_one() {
    let named = clip("Fortnite", "Victoire", 0);
    let gone = Notice::Gone(Box::new(named.clone()));
    assert_eq!(
        gone.text(Language::Fr),
        "« Victoire » n'existe plus : il a été supprimé ou déplacé."
    );
    assert_eq!(
        Notice::Copied(1).text(Language::Fr),
        "Fichier copié : colle-le dans Discord ou dans l'Explorateur."
    );
    assert!(
        Notice::Copied(3)
            .text(Language::Fr)
            .starts_with("3 fichiers")
    );
    assert_eq!(TrashNotice::of(&[]), None);
    let one = TrashNotice::of(std::slice::from_ref(&named)).expect("one");
    assert_eq!(one.text(Language::Fr), "« Victoire » part à la Corbeille.");
    let many = TrashNotice::of(&[named.clone(), named]).expect("many");
    assert_eq!(many.text(Language::Fr), "2 clips partent à la Corbeille.");
}

#[test]
fn an_empty_list_blames_the_filters_only_when_they_hide_clips() {
    assert_eq!(listed(None, false, true), Listed::Loading);
    assert_eq!(listed(None, true, false), Listed::Unreadable);
    assert_eq!(listed(Some(2), true, true), Listed::Clips);
    assert_eq!(listed(Some(0), false, true), Listed::NoMatch);
    assert_eq!(listed(Some(0), false, false), Listed::NoClips);
}

#[test]
fn the_error_of_an_action_is_shown_before_the_error_of_the_list() {
    let action = Localized::new("clip_unknown");
    let list = Localized::new("library_unreadable");
    assert_eq!(error_shown(Some(&action), Some(&list)), Some(&action));
    assert_eq!(error_shown(None, Some(&list)), Some(&list));
    assert_eq!(error_shown(Some(&action), None), Some(&action));
    assert_eq!(error_shown(None, None), None);
}

const HOUR_MS: u64 = 3_600_000;
const NOON_AFTER_SPRING_CHANGE: u64 = 1_774_778_400_000;

fn clip(game: &str, name: &str, modified_ms: u64) -> Clip {
    Clip {
        path: format!("C:\\Clips\\{name}.mp4"),
        name: name.into(),
        game: game.into(),
        kind: ClipKind::Replay,
        modified_ms,
        size_bytes: 1,
        duration_secs: 30.0,
        fps: 60.0,
        tracks: Vec::new(),
        thumbnail: None,
        favorite: false,
    }
}

fn calendar(language: Language, now_ms: u64) -> Calendar {
    Calendar {
        language,
        zone: Zone::named("Romance Standard Time"),
        now_ms,
    }
}

fn expected() -> (Value, u64) {
    let expected: Value =
        serde_json::from_str(include_str!("../../../fixtures/formats.json")).expect("formats");
    let now = expected["now"].as_u64().expect("now");
    (expected, now)
}

#[test]
fn days_match_the_calendar_fixtures() {
    let (expected, now) = expected();
    for (language, name) in [
        (Language::Fr, "fr"),
        (Language::En, "en"),
        (Language::Es, "es"),
    ] {
        let calendar = calendar(language, now);
        for case in expected[name]["days"].as_array().expect("days") {
            let shown = calendar.day_label(case[0].as_u64().expect("date"));
            assert_eq!(Value::from(shown), case[1], "{case}");
        }
    }
}

#[test]
fn chinese_calendar_puts_the_year_first_when_needed() {
    let calendar = calendar(Language::ZhCn, 1_797_685_509_000);
    assert_eq!(calendar.day_label(1_797_634_800_000), "今天");
    assert_eq!(calendar.day_label(1_797_634_799_000), "昨天");
    assert_eq!(calendar.day_label(1_785_578_400_000), "8月1日");
    assert_eq!(calendar.day_label(1_709_220_000_000), "2024年2月29日");
}

#[test]
fn periods_start_at_midnight() {
    let (expected, now) = expected();
    let calendar = calendar(Language::Fr, now);
    let since = [Period::All, Period::Today, Period::Week, Period::Month]
        .map(|period| Value::from(calendar.since_ms(period)));
    let cases = expected["since"].as_array().expect("since");
    assert_eq!(cases.len(), since.len());
    for (case, since) in cases.iter().zip(since) {
        assert_eq!(case[1], since, "{case}");
    }
}

#[test]
fn a_short_day_does_not_shift_yesterday_nor_the_week() {
    let monday = calendar(Language::En, NOON_AFTER_SPRING_CHANGE + 24 * HOUR_MS);
    let sunday_midnight = NOON_AFTER_SPRING_CHANGE - 11 * HOUR_MS;
    assert_eq!(monday.day_label(sunday_midnight), "Yesterday");
    assert_eq!(monday.day_label(sunday_midnight - 1), "Mar 28");
    assert_eq!(
        monday.since_ms(Period::Week),
        Some(sunday_midnight - 5 * 24 * HOUR_MS)
    );
}

#[test]
fn a_clip_with_an_automatic_name_is_titled_by_its_game() {
    let title = |game: &str, name: &str| clip_title(&clip(game, name, 0)).to_owned();
    assert_eq!(
        title("Fortnite", "Fortnite_2026-12-19_14-05-09"),
        "Fortnite"
    );
    assert_eq!(
        title("Fortnite", "Fortnite_2026-12-19_14-05-09_replay"),
        "Fortnite"
    );
    assert_eq!(title("A_B", "A_B_2026-12-19_14-05-09_replay_12"), "A_B");
    assert_eq!(title("", "_2026-12-19_14-05-09"), "_2026-12-19_14-05-09");
    assert_eq!(title("", "Victoire"), "Victoire");
}

#[test]
fn the_game_is_not_said_twice_next_to_an_automatic_title() {
    let automatic = clip("Fortnite", "Fortnite_2026-12-19_14-05-09", 0);
    let named = clip("Fortnite", "Victoire", 0);
    assert_eq!(game_beside_the_title(&automatic), "");
    assert_eq!(game_beside_the_title(&named), "Fortnite");
    let read = read_together(Language::Fr, &["Fortnite", "hier 14:05", "12 Mo", ""]);
    assert_eq!(read, "Fortnite, hier 14:05, 12 Mo");
}

#[test]
fn a_card_is_described_by_everything_it_shows() {
    let (_, now) = expected();
    let mut shown = clip("Fortnite", "Victoire", now);
    shown.tracks = vec!["Mix".into(), "Jeu".into()];
    let calendar = calendar(Language::Fr, now);
    let description = card_description(&calendar, &shown);
    for part in ["Victoire", "Fortnite", "Aujourd'hui", "0:30", "Mix, Jeu"] {
        assert!(description.contains(part), "{part}: {description}");
    }
    shown.game.clear();
    let description = card_description(&calendar, &shown);
    assert!(
        description.starts_with("Victoire, Aujourd'hui"),
        "{description}"
    );
}

#[test]
fn the_names_given_by_the_engine_are_automatic() {
    let dir = Scratch::new("automatic-names");
    let stamp = paths::local_timestamp();
    std::fs::create_dir(dir.join("A_B")).expect("folder");
    for _ in 0..2 {
        for path in [
            paths::replay_clip_path(&dir, "A_B", &stamp),
            paths::recording_path(&dir, "A_B", &stamp),
        ] {
            std::fs::write(&path, b"").expect("clip");
            let name = path.file_stem().expect("stem").to_string_lossy();
            assert!(auto_named(&clip("A_B", &name, 0)), "{name}");
        }
    }
}

#[test]
fn a_renamed_clip_keeps_its_name() {
    for name in [
        "Victoire",
        "Valorant_2026-12-19_14-05-09",
        "Fortnite_2026-12-19_14-05",
        "Fortnite_2026-12-19_14-05-09_",
        "Fortnite_2026-12-19_14-05-09_final",
        "Fortnite_2026-12-19_14-05-0é",
    ] {
        assert_eq!(clip_title(&clip("Fortnite", name, 0)), name);
    }
}

fn cards(rows: &[GridRow]) -> Vec<Range<usize>> {
    rows.iter()
        .filter_map(|row| match row {
            GridRow::Cards(cards) => Some(cards.clone()),
            GridRow::Day { .. } => None,
        })
        .collect()
}

#[test]
fn clips_are_grouped_by_day_only_when_sorted_by_date() {
    let (_, now) = expected();
    let calendar = calendar(Language::En, now);
    let clips: Vec<Clip> = [0, 1, 2, 24, 25]
        .map(|hours| clip("", "a", now - hours * HOUR_MS))
        .into();
    let rows = grid_rows(&clips, 2, ClipSort::Newest, &calendar);
    let day = |label: &str, count| GridRow::Day {
        label: label.into(),
        count,
    };
    assert_eq!(
        rows,
        [
            day("Today", 3),
            GridRow::Cards(0..2),
            GridRow::Cards(2..3),
            day("Yesterday", 2),
            GridRow::Cards(3..5),
        ]
    );
    let rows = grid_rows(&clips, 2, ClipSort::Largest, &calendar);
    assert_eq!(cards(&rows), [0..2, 2..4, 4..5]);
    assert_eq!(rows.len(), 3);
    assert!(grid_rows(&[], 2, ClipSort::Newest, &calendar).is_empty());
}

#[test]
fn arrows_move_through_rows_of_different_lengths() {
    let day = || GridRow::Day {
        label: String::new(),
        count: 0,
    };
    let rows = [
        day(),
        GridRow::Cards(0..3),
        GridRow::Cards(3..4),
        day(),
        GridRow::Cards(4..7),
    ];
    let moves = |index, step| neighbour(&rows, index, step);
    assert_eq!(moves(2, Step::Down), 3);
    assert_eq!(moves(3, Step::Down), 4);
    assert_eq!(moves(6, Step::Up), 3);
    assert_eq!(moves(3, Step::Up), 0);
    assert_eq!(moves(1, Step::Up), 1);
    assert_eq!(moves(5, Step::Down), 5);
    assert_eq!(moves(0, Step::Left), 0);
    assert_eq!(moves(2, Step::Right), 3);
    assert_eq!(moves(6, Step::Right), 6);
    assert_eq!(neighbour(&[], 0, Step::Right), 0);
}

#[test]
fn a_card_says_its_day_when_no_title_does() {
    let (_, now) = expected();
    let calendar = calendar(Language::Fr, now);
    let hour = card_time(&calendar, ClipSort::Newest, now);
    assert_eq!(card_time(&calendar, ClipSort::Oldest, now), hour);
    for sort in [ClipSort::Largest, ClipSort::Longest, ClipSort::Name] {
        let shown = card_time(&calendar, sort, now);
        assert_eq!(shown, format!("Aujourd'hui {hour}"), "{sort:?}");
    }
}
