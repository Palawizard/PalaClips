use palaclips_app_core::i18n::windows_language;
use slint::fontique_012::fontique::{Collection, FallbackKey, FamilyId, Script};
use slint::fontique_012::shared_collection;

const CHINESE: &str = "Microsoft YaHei UI";
const PRIMARY_LANGUAGE_MASK: u16 = 0x3ff;
const JAPANESE: u16 = 0x11;
const KOREAN: u16 = 0x12;
const TRADITIONAL_CHINESE: [u16; 4] = [0x0404, 0x0c04, 0x1404, 0x7c04];

// Asked without a language, Windows may pick a Japanese font, which lacks simplified characters.
pub fn show_chinese() {
    let mut fonts = shared_collection();
    let Some(family) = fonts.family_id(CHINESE) else {
        tracing::warn!(font = CHINESE, "no such font, Chinese may be incomplete");
        return;
    };
    let mut families = fallbacks(&mut fonts);
    families.retain(|known| *known != family);
    let place = if draws_its_own_way(windows_language()) {
        families.len()
    } else {
        0
    };
    families.insert(place, family);
    fonts.set_fallbacks(han(), families.into_iter());
}

// The same character has another shape there: the font of Windows comes first, the other one fills the gaps.
fn draws_its_own_way(windows_language: u16) -> bool {
    matches!(windows_language & PRIMARY_LANGUAGE_MASK, JAPANESE | KOREAN)
        || TRADITIONAL_CHINESE.contains(&windows_language)
}

fn fallbacks(fonts: &mut Collection) -> Vec<FamilyId> {
    fonts.fallback_families(han()).collect()
}

fn han() -> FallbackKey {
    FallbackKey::new(Script::from_bytes(*b"Hani"), None)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use palaclips_app_core::testing::TestApp;

    use super::*;
    use crate::testing::Opened;
    use crate::ui::Place;

    #[test]
    fn a_windows_with_its_own_shapes_keeps_its_font_first() {
        for id in [0x0411, 0x0412, 0x0404, 0x0c04, 0x1404] {
            assert!(draws_its_own_way(id), "{id:#06x}");
        }
        for id in [0x040c, 0x0409, 0x0c0a, 0x0804, 0x1004] {
            assert!(!draws_its_own_way(id), "{id:#06x}");
        }
    }

    const TEXTS: &str = include_str!("../../app-core/locales/zh-CN.json");

    #[test]
    fn every_chinese_character_of_the_texts_has_a_shape() {
        let app = TestApp::new("fonts-chinese");
        let _opened = Opened::at(&app, Place::Settings);
        let mut fonts = shared_collection();
        let family = *fallbacks(&mut fonts).first().expect("a font");
        let family = fonts.family(family).expect("family");
        let wide =
            |letter: &char| matches!(letter, '\u{3000}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}');
        let wanted: BTreeSet<char> = TEXTS.chars().filter(wide).collect();
        assert!(wanted.len() > 500, "{}", wanted.len());
        for font in family.fonts() {
            let data = font.load(None).expect("data");
            let shapes = font.charmap_index().charmap(data.as_ref()).expect("shapes");
            let missing = wanted
                .iter()
                .filter(|letter| shapes.map(**letter).is_none());
            assert_eq!(missing.collect::<String>(), "");
        }
    }
}
