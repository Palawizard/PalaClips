use std::sync::LazyLock;

use palaclips_engine::events::Localized;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::view::format::{enumerated, number as decimal};

#[cfg(test)]
mod catalogue_tests;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageSetting {
    #[default]
    System,
    Fr,
    En,
    Es,
    #[serde(rename = "zh-CN")]
    ZhCn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Fr,
    En,
    Es,
    #[serde(rename = "zh-CN")]
    ZhCn,
}

impl Language {
    pub const ALL: [Self; 4] = [Self::Fr, Self::En, Self::Es, Self::ZhCn];

    fn catalogue(self) -> &'static Value {
        match self {
            Self::Fr => &FR,
            Self::En => &EN,
            Self::Es => &ES,
            Self::ZhCn => &ZH_CN_TEXTS,
        }
    }
}

impl LanguageSetting {
    pub fn resolve(self) -> Language {
        match self {
            Self::System => system_language(),
            Self::Fr => Language::Fr,
            Self::En => Language::En,
            Self::Es => Language::Es,
            Self::ZhCn => Language::ZhCn,
        }
    }
}

const PRIMARY_LANGUAGE_MASK: u16 = 0x3ff;
const LANG_FRENCH: u16 = 0x0c;
const LANG_SPANISH: u16 = 0x0a;
const ZH_HANS: u16 = 0x0004;
const ZH_CN: u16 = 0x0804;
const ZH_SG: u16 = 0x1004;

pub fn system_language() -> Language {
    language_of(windows_language())
}

pub fn windows_language() -> u16 {
    // SAFETY: GetUserDefaultUILanguage takes no argument and only reads the user's profile.
    unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() }
}

fn language_of(windows_id: u16) -> Language {
    // Simplified and Traditional Chinese share the same primary language ID.
    if matches!(windows_id, ZH_HANS | ZH_CN | ZH_SG) {
        return Language::ZhCn;
    }
    match windows_id & PRIMARY_LANGUAGE_MASK {
        LANG_FRENCH => Language::Fr,
        LANG_SPANISH => Language::Es,
        _ => Language::En,
    }
}

static FR: LazyLock<Value> = LazyLock::new(|| parse(include_str!("../locales/fr.json")));
static EN: LazyLock<Value> = LazyLock::new(|| parse(include_str!("../locales/en.json")));
static ES: LazyLock<Value> = LazyLock::new(|| parse(include_str!("../locales/es.json")));
static ZH_CN_TEXTS: LazyLock<Value> =
    LazyLock::new(|| parse(include_str!("../locales/zh-CN.json")));

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

fn lookup(language: Language, key: &str) -> Option<&'static Value> {
    key.split('.')
        .try_fold(language.catalogue(), |node, part| node.get(part))
}

pub fn text(language: Language, key: &str) -> String {
    lookup(language, key)
        .and_then(Value::as_str)
        .map_or_else(|| key.to_owned(), str::to_owned)
}

pub fn phrase(language: Language, key: &str, params: &[(&str, Value)]) -> String {
    let param = |name: &str| {
        params
            .iter()
            .find_map(|(known, value)| (*known == name).then_some(value))
    };
    let Some(entry) = lookup(language, key) else {
        return key.to_owned();
    };
    let count = param("count").and_then(Value::as_f64).unwrap_or(0.0);
    let template = entry.as_str().or_else(|| {
        entry
            .get(if is_one(language, count) {
                "one"
            } else {
                "other"
            })
            .and_then(Value::as_str)
    });
    template.map_or_else(
        || key.to_owned(),
        |template| fill(language, template, param),
    )
}

fn is_one(language: Language, count: f64) -> bool {
    match language {
        Language::Fr => count.abs() < 2.0,
        Language::En | Language::Es => count.abs() == 1.0,
        Language::ZhCn => false,
    }
}

pub fn render(language: Language, message: &Localized) -> String {
    render_code(language, message.code, &message.params)
}

fn render_code(language: Language, code: &str, params: &Map<String, Value>) -> String {
    let template = text(language, &format!("messages.{code}"));
    fill(language, &template, |name| params.get(name))
}

fn fill<'a>(
    language: Language,
    template: &str,
    param: impl Fn(&str) -> Option<&'a Value>,
) -> String {
    let mut filled = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        filled.push_str(&rest[..start]);
        rest = &rest[start..];
        let shown = rest.find('}').and_then(|end| {
            let value = param(&rest[1..end]).filter(|value| !value.is_null())?;
            let mut shown = match value {
                Value::String(keys) if &rest[1..end] == "keys" => shown_keys(language, keys),
                Value::String(tracks) if &rest[1..end] == "tracks" => {
                    let tracks: Vec<String> = tracks.split(", ").map(str::to_owned).collect();
                    enumerated(language, &tracks)
                }
                value => shown(language, value),
            };
            // The outer Chinese sentence supplies the stop for a nested message.
            // Leave plain parameters such as paths and device names untouched.
            if language == Language::ZhCn
                && value.is_object()
                && rest[end + 1..].starts_with(['。', '）'])
                && shown.ends_with('。')
            {
                shown.pop();
            }
            Some((end, shown))
        });
        let consumed = if let Some((end, shown)) = shown {
            filled.push_str(&shown);
            end + 1
        } else {
            filled.push('{');
            1
        };
        rest = &rest[consumed..];
    }
    filled.push_str(rest);
    filled
}

// Hotkeys are kept with the names of their parser, whatever the language.
pub fn shown_keys(language: Language, keys: &str) -> String {
    let shown = |name: &str| match name {
        "Shift" => text(language, "keys.shift"),
        "Super" => text(language, "keys.super"),
        name => name.to_owned(),
    };
    let one = |keys: &str| keys.split('+').map(shown).collect::<Vec<_>>().join("+");
    enumerated(language, &keys.split(", ").map(one).collect::<Vec<_>>())
}

fn shown(language: Language, value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Object(nested) => match (
            nested.get("code").and_then(Value::as_str),
            nested.get("params").and_then(Value::as_object),
        ) {
            (Some(code), Some(params)) => render_code(language, code, params),
            _ => value.to_string(),
        },
        Value::Number(number) if number.is_f64() => number
            .as_f64()
            .map_or_else(|| number.to_string(), |value| decimal(language, value, 1)),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decimal_is_written_in_the_language_of_the_app() {
        let late = Localized::new("compress_starts_late").with("seconds", 1.5);
        assert!(render(Language::Fr, &late).contains("1,5 s"));
        assert!(render(Language::En, &late).contains("1.5 s"));
        assert!(render(Language::Es, &late).contains("1,5 s"));
        assert!(render(Language::ZhCn, &late).contains("1.5 秒"));
    }

    #[test]
    fn the_keys_of_a_hotkey_are_named_as_on_the_keyboard() {
        let keys = |language| {
            let taken = Localized::new("hotkeys_taken").with("keys", "Ctrl+Shift+S, Super+F9");
            render(language, &taken)
        };
        assert!(keys(Language::Fr).starts_with("Ctrl+Maj+S, Win+F9 "));
        assert!(keys(Language::En).starts_with("Ctrl+Shift+S, Win+F9 "));
        assert!(keys(Language::Es).starts_with("Ctrl+Mayús+S, Win+F9 "));
        assert!(keys(Language::ZhCn).starts_with("Ctrl+Shift+S\u{3001}Win+F9 "));
    }

    #[test]
    fn the_tracks_of_a_message_are_separated_as_the_language_does() {
        let late = Localized::new("export_sound_late").with("tracks", "2, 3");
        assert!(render(Language::Fr, &late).contains("2, 3"));
        assert!(render(Language::ZhCn, &late).contains("2\u{3001}3"));
    }

    #[test]
    fn every_dictionary_parses() {
        let status = Language::ALL.map(|language| text(language, "nav.status"));
        assert_eq!(status, ["État", "Status", "Estado", "状态"]);
    }

    #[test]
    fn simplified_chinese_round_trips_in_settings() {
        let setting: LanguageSetting = serde_json::from_str(r#""zh-CN""#).expect("language");
        assert_eq!(setting.resolve(), Language::ZhCn);
        assert_eq!(
            serde_json::to_string(&setting).expect("setting"),
            r#""zh-CN""#
        );
        assert_eq!(
            serde_json::to_string(&setting.resolve()).expect("language"),
            r#""zh-CN""#
        );
    }

    #[test]
    fn only_simplified_chinese_ui_languages_select_simplified_chinese() {
        for id in [0x0004, 0x0804, 0x1004] {
            assert_eq!(language_of(id), Language::ZhCn, "{id:#06x}");
        }
        for id in [0x0404, 0x0c04, 0x1404, 0x7c04] {
            assert_eq!(language_of(id), Language::En, "{id:#06x}");
        }
    }

    #[test]
    fn the_main_language_of_windows_chooses_the_one_of_the_app() {
        let (france, canada) = (0x040c, 0x0c0c);
        let (spain, mexico, united_states) = (0x0c0a, 0x080a, 0x540a);
        let (english, german, catalan) = (0x0409, 0x0407, 0x0403);
        for id in [france, canada] {
            assert_eq!(language_of(id), Language::Fr, "{id:#06x}");
        }
        for id in [spain, mexico, united_states] {
            assert_eq!(language_of(id), Language::Es, "{id:#06x}");
        }
        for id in [english, german, catalan] {
            assert_eq!(language_of(id), Language::En, "{id:#06x}");
        }
    }

    #[test]
    fn the_exclusive_fullscreen_alert_carries_the_minecraft_advice() {
        let (advice, _) = palaclips_engine::capture::exclusive_fullscreen_advice(Some("javaw.exe"));
        let message = Localized::new("capture_exclusive_fullscreen").with("advice", advice);
        assert!(render(Language::Fr, &message).ends_with(
            "la vidéo reste figée. Minecraft Java : quitte le plein écran (F11) et agrandis la fenêtre, ou installe un mod de plein écran sans bordure comme Borderless Fullscreen."
        ));
        assert!(render(Language::En, &message).ends_with(
            "so the video freezes. Minecraft Java: leave fullscreen (F11) and maximize the window, or install a borderless fullscreen mod such as Borderless Fullscreen."
        ));
    }

    #[test]
    fn nested_messages_render_in_the_chosen_language() {
        let message = Localized::new("clip_save_failed").with(
            "reason",
            palaclips_engine::EngineError::ReplayNotArmed.localized(),
        );
        assert_eq!(
            render(Language::Fr, &message),
            "Clip non sauvegardé : le replay n'est pas armé."
        );
        assert_eq!(
            render(Language::En, &message),
            "Clip not saved: the replay isn't armed."
        );
        assert_eq!(
            render(Language::ZhCn, &message),
            "无法保存片段。尚未开启即时回放。"
        );
    }

    #[test]
    fn a_chinese_message_in_parentheses_keeps_the_outer_punctuation() {
        let reason = Localized::new("file_missing");
        let reset = Localized::new("encoder_reset").with("reason", reason);
        assert!(render(Language::ZhCn, &reset).starts_with("捕获中断（文件已被删除或移动）。"));
        let raw = Localized::new("capture_failed").with("detail", "demo。");
        assert_eq!(render(Language::ZhCn, &raw), "捕获失败（demo。）");
    }

    #[test]
    fn numbers_fill_their_placeholders() {
        let message = palaclips_engine::EngineError::ClipTooShort.localized();
        assert!(render(Language::En, &message).contains("less than 3 s"));
    }

    #[test]
    fn a_missing_key_shows_the_key() {
        assert_eq!(text(Language::En, "tray.nothing"), "tray.nothing");
    }

    #[test]
    fn a_text_filled_in_is_never_filled_again() {
        let message = Localized::new("clip_save_failed").with("reason", "{reason} {count}");
        assert!(render(Language::En, &message).contains("{reason} {count}"));
    }

    #[test]
    fn a_missing_value_leaves_its_placeholder() {
        assert_eq!(
            phrase(Language::En, "gallery.count", &[("count", Value::Null)]),
            "{count} clips"
        );
    }

    #[test]
    fn zero_is_singular_in_french_only() {
        let count =
            |language, count: u32| phrase(language, "gallery.count", &[("count", count.into())]);
        assert_eq!(count(Language::Fr, 0), "0 clip");
        assert_eq!(count(Language::Fr, 1), "1 clip");
        assert_eq!(count(Language::Fr, 2), "2 clips");
        assert_eq!(count(Language::En, 0), "0 clips");
        assert_eq!(count(Language::En, 1), "1 clip");
        assert_eq!(count(Language::En, 2), "2 clips");
        assert_eq!(count(Language::Es, 0), "0 clips");
        assert_eq!(count(Language::Es, 1), "1 clip");
        assert_eq!(count(Language::Es, 2), "2 clips");
        assert_eq!(count(Language::ZhCn, 0), "0 个片段");
        assert_eq!(count(Language::ZhCn, 1), "1 个片段");
        assert_eq!(count(Language::ZhCn, 2), "2 个片段");
    }
}
