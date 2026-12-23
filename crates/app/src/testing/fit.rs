use palaclips_app_core::i18n::LanguageSetting;
use palaclips_app_core::testing::TestApp;
use slint::private_unstable_api::re_exports::{
    ComplexText, ItemRc, Orientation, SimpleText, TextWrap, WindowInner,
};

use super::{Opened, ROUNDING, children};

const LANGUAGES: [LanguageSetting; 3] = [
    LanguageSetting::Es,
    LanguageSetting::En,
    LanguageSetting::Fr,
];

fn written(item: &ItemRc) -> Option<(String, bool)> {
    if let Some(text) = item.downcast::<SimpleText>() {
        return Some((text.as_pin_ref().text().into(), false));
    }
    let text = item.downcast::<ComplexText>()?;
    let text = text.as_pin_ref();
    Some((text.text().into(), text.wrap() != TextWrap::NoWrap))
}

fn is_cut(window: &WindowInner, item: &ItemRc, wraps: bool) -> bool {
    let place = item.geometry().size;
    let needed = |orientation, across| {
        let adapter = window.window_adapter();
        item.borrow()
            .as_ref()
            .layout_info(orientation, across, &adapter, item)
    };
    let wide = needed(Orientation::Horizontal, -1.0);
    if !wraps {
        return wide.preferred > place.width + ROUNDING;
    }
    let height = needed(Orientation::Vertical, place.width).preferred;
    wide.min > place.width + ROUNDING || height > place.height + ROUNDING
}

fn sides(item: &ItemRc) -> (f32, f32) {
    let place = item.geometry();
    let left = item.map_to_window(place.origin).x;
    (left, left + place.size.width)
}

fn cut_below(
    window: &WindowInner,
    item: &ItemRc,
    (left, right): (f32, f32),
    cut: &mut Vec<String>,
) {
    let clips = item.borrow().as_ref().clips_children();
    let (first, last) = sides(item);
    let shown = if clips {
        (left.max(first), right.min(last))
    } else {
        (left, right)
    };
    for child in children(item) {
        if let Some((text, wraps)) = written(&child) {
            let (first, last) = sides(&child);
            let inside = shown.0 <= first + ROUNDING && last <= shown.1 + ROUNDING;
            if !text.is_empty() && (!inside || is_cut(window, &child, wraps)) {
                cut.push(text);
            }
        }
        cut_below(window, &child, shown, cut);
    }
}

impl Opened {
    fn cut_texts(&self) -> Vec<String> {
        let mut cut = Vec::new();
        let root = ItemRc::new_root(self.window().component());
        let edges = sides(&root);
        cut_below(self.window(), &root, edges, &mut cut);
        cut
    }

    #[track_caller]
    pub fn assert_every_language_fits(&self, app: &TestApp) {
        for language in LANGUAGES {
            let chosen = app.core.update(|settings| settings.language = language);
            chosen.expect("language");
            self.page.refresh();
            self.settle();
            self.assert_texts_are_whole(language);
        }
    }

    #[track_caller]
    pub fn assert_texts_are_whole(&self, language: LanguageSetting) {
        assert_eq!(self.cut_texts(), Vec::<String>::new(), "{language:?}");
    }
}
