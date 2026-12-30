use palaclips_engine::capture::DisplayOutput;

use crate::i18n::{Language, phrase, text};
use crate::view::format::{joined, numbered};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenLine {
    pub text: String,
    // What a screen reader says: the badge is only drawn.
    pub said: String,
    pub capturing: bool,
}

// One screen has nothing to be told apart from: its card is enough.
pub fn screen_lines(
    screens: &[DisplayOutput],
    language: Language,
    capturing: bool,
) -> Vec<ScreenLine> {
    if screens.len() < 2 {
        return Vec::new();
    }
    let unknown = text(language, "settings.hardware.unknown");
    let name = |screen: &DisplayOutput| match screen.name.as_str() {
        "" => unknown.clone(),
        name => name.to_owned(),
    };
    let names: Vec<_> = screens.iter().map(name).collect();
    let line = |(screen, name): (&DisplayOutput, String)| {
        let card = screen.card.as_ref().map_or(&unknown, |card| &card.name);
        let params = [("screen", name.into()), ("card", card.clone().into())];
        let shown = phrase(language, "settings.hardware.screenCard", &params);
        let capturing = capturing && screen.capturing;
        let badge = capturing.then(|| text(language, "settings.capture.capturing"));
        let said: Vec<_> = [shown.clone()].into_iter().chain(badge).collect();
        ScreenLine {
            text: shown,
            said: joined(language, &said),
            capturing,
        }
    };
    screens.iter().zip(numbered(&names)).map(line).collect()
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::{AdapterId, AdapterLocation};
    use palaclips_engine::encode::AdapterInfo;

    use super::*;

    fn screen(name: &str, card: Option<&str>, capturing: bool) -> DisplayOutput {
        let card = card.map(|name| AdapterInfo {
            id: AdapterId {
                vendor: 1,
                device: 2,
                subsystem: 0,
                location: AdapterLocation::Pci([1, 0, 0]),
            },
            name: name.into(),
            is_default: false,
        });
        DisplayOutput {
            name: name.into(),
            card,
            capturing,
        }
    }

    #[test]
    fn each_screen_is_named_with_its_card_and_the_captured_one_is_said() {
        let screens = [
            screen("Panel", Some("Intel"), true),
            screen("Desk", None, false),
        ];
        let lines = screen_lines(&screens, Language::Fr, true);
        let told: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(told, ["Panel : Intel", "Desk : Inconnu"]);
        assert_eq!(lines[0].said, "Panel : Intel, En capture");
        assert_eq!(lines[1].said, lines[1].text);
        assert!(lines[0].capturing && !lines[1].capturing);
        let idle = screen_lines(&screens, Language::Fr, false);
        assert!(
            idle.iter()
                .all(|line| !line.capturing && line.said == line.text)
        );
    }

    #[test]
    fn a_screen_without_a_name_is_said_unknown() {
        let screens = [
            screen("", Some("Intel"), false),
            screen("Desk", None, false),
        ];
        let lines = screen_lines(&screens, Language::Fr, false);
        assert_eq!(lines[0].text, "Inconnu : Intel");
    }

    #[test]
    fn one_screen_has_no_list() {
        let alone = [screen("Panel", Some("Intel"), true)];
        assert!(screen_lines(&alone, Language::En, true).is_empty());
        assert!(screen_lines(&[], Language::En, true).is_empty());
    }

    #[test]
    fn two_screens_of_one_model_are_numbered() {
        let screens = ["Same", "Other", "Same"].map(|name| screen(name, Some("Card"), false));
        let lines = screen_lines(&screens, Language::En, false).into_iter();
        let told: Vec<_> = lines.map(|line| line.text).collect();
        assert_eq!(told, ["Same #1: Card", "Other: Card", "Same #2: Card"]);
    }
}
