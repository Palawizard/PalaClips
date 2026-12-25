use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

use self::sources::{Literal, files, literals};
use super::{EN, ES, FR, Language};

mod sources;

const LISTS_FORBIDDEN_CHARACTERS: &str = "messages.name_forbidden_characters";
const AN_ENCODER: &str = "h264_mf";
const NOT_KEYS: [&str; 5] = [".json", ".tmp", ".bak", ".db", "com.palawi.palaclips"];
const FRENCH_LETTERS: &str = "àâçéèêëîïôùûœÀÉÈÊ«»";
const FRENCH_WORDS: &str = "tout toute sauf sortie le la les un une des du de et est sont pas ne pour dans avec sans sur par \
    aucun aucune fichier dossier erreur illisible absent absente introuvable indisponible perdu invalide \
    piste inconnu lecture enregistrement enregistrements interrompu interrompue flux cours niveaux \
    transmis encodeur encodeurs choisi choisie fichiers omis appli applis sauvegarde reprise attente ouverture \
    fermeture trop lecteur charge";
// The months of the French dates, and what Windows calls its own programs.
const FRENCH_ON_PURPOSE: [&str; 4] = [
    "févr.",
    "août",
    "déc.",
    "système d'exploitation microsoft windows",
];
const NOT_SHOWN: [&str; 3] = ["commands:", "font-family:", "-font:"];

fn texts(language: Language) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let catalogue = match language {
        Language::Fr => &FR,
        Language::En => &EN,
        Language::Es => &ES,
    };
    flatten(catalogue, String::new(), &mut found);
    found
}

fn flatten(node: &Value, path: String, found: &mut BTreeMap<String, String>) {
    if let Some(text) = node.as_str() {
        found.insert(path, text.to_owned());
        return;
    }
    for (key, value) in node.as_object().expect("a text or a group") {
        let dot = if path.is_empty() { "" } else { "." };
        flatten(value, format!("{path}{dot}{key}"), found);
    }
}

fn placeholders(text: &str) -> Vec<&str> {
    let parts = text.split('{').skip(1);
    let mut names: Vec<_> = parts
        .filter_map(|part| Some(part.split_once('}')?.0))
        .collect();
    names.sort_unstable();
    names
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_code(text: &str) -> bool {
    is_word(text) && !text.contains(|letter: char| letter.is_ascii_uppercase())
}

fn is_key(text: &str) -> bool {
    text.contains('.')
        && text.starts_with(|letter: char| letter.is_ascii_lowercase())
        && text.split('.').all(is_word)
        && !NOT_KEYS.iter().any(|other| text.ends_with(other))
}

fn is_a_test(path: &Path) -> bool {
    path.components().any(|part| {
        let part = part.as_os_str().to_string_lossy();
        part.trim_end_matches(".rs").ends_with("tests") || part.starts_with("testing")
    })
}

fn names_a_file(literal: &Literal) -> bool {
    ["@image-url(", " from", "import"]
        .iter()
        .any(|end| literal.before.ends_with(end))
}

fn hardcoded(source: &str) -> Vec<String> {
    let shown = literals(source).into_iter().filter(|literal| {
        let set = NOT_SHOWN
            .iter()
            .any(|property| literal.before.ends_with(property));
        !set && !names_a_file(literal) && !is_key(&literal.text)
    });
    shown
        .map(|literal| literal.text)
        .filter(|text| text.contains(char::is_alphabetic))
        .collect()
}

// What the app itself says, its tests left out.
fn spoken(folders: &[&str]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for folder in folders {
        for (path, source) in files(folder, "rs") {
            if !is_a_test(&path) {
                let source = source.split("\nmod tests {").next().expect("source");
                found.extend(literals(source).into_iter().map(|literal| literal.text));
            }
        }
    }
    for (_, source) in files("app/ui", "slint") {
        let known = literals(&source).into_iter();
        found.extend(
            known
                .filter(|literal| !names_a_file(literal))
                .map(|literal| literal.text),
        );
    }
    found
}

#[test]
fn every_language_has_the_same_keys_and_placeholders_and_no_empty_text() {
    let french = texts(Language::Fr);
    for language in Language::ALL {
        let known = texts(language);
        assert!(known.keys().eq(french.keys()), "{language:?}");
        for (key, text) in &known {
            assert!(!text.trim().is_empty(), "{language:?} {key}");
            assert_eq!(
                placeholders(text),
                placeholders(&french[key]),
                "{language:?} {key}"
            );
        }
    }
}

#[test]
fn a_spanish_question_or_exclamation_is_opened_and_closed() {
    for (key, text) in texts(Language::Es) {
        if key != LISTS_FORBIDDEN_CHARACTERS {
            for (opened, closed) in [("¿", "?"), ("¡", "!")] {
                assert_eq!(
                    text.matches(opened).count(),
                    text.matches(closed).count(),
                    "{key}"
                );
            }
        }
    }
}

#[test]
fn every_code_sent_has_a_text() {
    let french = texts(Language::Fr);
    let mut codes = BTreeSet::new();
    for (_, source) in files("", "rs") {
        for Literal { before, text } in literals(&source) {
            let named = before.ends_with(": &str =") && text.contains('_');
            if is_code(&text) && (named || before.ends_with("Localized::new(")) {
                codes.insert(text);
            }
        }
    }
    assert!(codes.len() > 40, "{codes:?}");
    let named = "quota_turned_off";
    assert!(
        codes.contains(named),
        "a code behind a constant is found too"
    );
    codes.remove(AN_ENCODER);
    codes.retain(|code| !french.contains_key(&format!("messages.{code}")));
    assert!(codes.is_empty(), "{codes:?}");
}

fn is_french(text: &str) -> bool {
    let known: BTreeSet<_> = FRENCH_WORDS.split_whitespace().collect();
    let mut words = text.split(|letter: char| !letter.is_alphanumeric());
    text.contains(|letter| FRENCH_LETTERS.contains(letter))
        || text.contains(" : {")
        || text.trim_end().ends_with(" :")
        || words.any(|word| known.contains(word.to_lowercase().as_str()))
}

// The command line speaks French, but not in the log.
fn logged_by_the_cli() -> Vec<String> {
    let mut found = Vec::new();
    for (_, source) in files("cli/src", "rs") {
        for call in source.split("tracing::").skip(1) {
            let call = call.split(");").next().expect("call");
            found.extend(literals(call).into_iter().map(|literal| literal.text));
        }
    }
    found
}

// The log and the report are read by people who help from any country.
#[test]
fn what_goes_in_the_log_is_in_english() {
    let mut written = spoken(&["app/src", "app-core/src", "engine/src"]);
    written.extend(logged_by_the_cli());
    for known in ["replay armed", "GPU load calibrated"] {
        assert!(written.contains(known), "{known}");
    }
    let french = written.iter().filter(|text| is_french(text));
    let left: Vec<_> = french
        .filter(|text| !FRENCH_ON_PURPOSE.contains(&text.as_str()))
        .collect();
    assert!(left.is_empty(), "{left:#?}");
}

#[test]
fn a_french_message_is_found_with_or_without_accents() {
    for text in [
        "replay armé",
        "aucun clip",
        "encodeur : {error}",
        "Fichier",
        "flux audio interrompu",
        "lecture impossible",
        "enregistrement impossible",
        "jeu en cours",
        "niveaux audio non transmis",
        "capture interrompue",
        "Fichiers omis : ",
    ] {
        assert!(is_french(text), "{text}");
    }
    for text in ["replay armed", "{encoder}: {error}", "no image at {place}"] {
        assert!(!is_french(text), "{text}");
    }
}

#[test]
fn no_text_is_written_in_the_interface() {
    let sources = files("app/ui", "slint");
    assert!(sources.len() > 30, "{}", sources.len());
    for (path, source) in sources {
        assert_eq!(hardcoded(&source), [""; 0], "{}", path.display());
    }
}

#[test]
fn a_text_written_in_the_interface_is_found() {
    for (source, found) in [
        (r#"text: Texts.t("nav.status") + "Pause";"#, "Pause"),
        (
            r#"text: "See https://palaclips"; // "No""#,
            "See https://palaclips",
        ),
        (r#"font-family: "Barlow"; text: "Pause";"#, "Pause"),
        (r#"text: "\{Texts.t("nav.status")} left";"#, " left"),
    ] {
        assert_eq!(hardcoded(source), [found]);
    }
}

#[test]
fn every_text_asked_exists() {
    let french = texts(Language::Fr);
    let asked: Vec<_> = spoken(&["app/src", "app-core/src"])
        .into_iter()
        .filter(|text| is_key(text))
        .collect();
    assert!(asked.len() > 90, "{}", asked.len());
    for key in asked {
        assert!(
            french.contains_key(&key) || french.contains_key(&format!("{key}.one")),
            "{key}"
        );
    }
}

#[test]
fn every_text_is_asked() {
    let spoken = spoken(&["app/src", "app-core/src", "engine/src"]);
    let composed = |group: &str, name: &str| {
        spoken.contains(name)
            && spoken.iter().any(|text| {
                let after = text.strip_prefix(group);
                after.is_some_and(|after| after.starts_with(".{"))
            })
    };
    let asked = |key: &str| spoken.contains(key);
    let known = texts(Language::Fr);
    let unused: Vec<_> = known
        .keys()
        .filter(|key| {
            let (group, name) = key.rsplit_once('.').expect("group");
            let plural = matches!(name, "one" | "other") && asked(group);
            !(asked(key) || plural || composed(group, name))
        })
        .collect();
    assert!(unused.is_empty(), "{unused:#?}");
}
