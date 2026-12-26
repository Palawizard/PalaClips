use slint::fontique_012::fontique::{Collection, FallbackKey, FamilyId, Script};
use slint::fontique_012::shared_collection;

const CHINESE: &str = "Microsoft YaHei UI";

// Asked without a language, Windows picks a font for its own one, and a Japanese one lacks simplified characters.
pub fn show_chinese() {
    let mut fonts = shared_collection();
    let Some(family) = fonts.family_id(CHINESE) else {
        tracing::warn!(font = CHINESE, "no such font, Chinese may be incomplete");
        return;
    };
    let windows = fallbacks(&mut fonts);
    let others = windows.into_iter().filter(|known| *known != family);
    fonts.set_fallbacks(han(), std::iter::once(family).chain(others));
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
