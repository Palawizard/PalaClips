use palaclips_app_core::i18n::LanguageSetting;
use palaclips_app_core::testing::TestApp;
use slint::private_unstable_api::re_exports::{
    ComplexText, ItemRc, Orientation, SimpleText, TextWrap, WindowInner,
};

use super::{Opened, ROUNDING, children};

pub const LANGUAGES: [LanguageSetting; 4] = [
    LanguageSetting::ZhCn,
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
    // What is not visible is under a clip without a width nor a height.
    let size = item.geometry().size;
    if clips && size.width == 0.0 && size.height == 0.0 {
        return;
    }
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

fn cut_texts(window: &WindowInner) -> Vec<String> {
    let mut cut = Vec::new();
    let root = ItemRc::new_root(window.component());
    let edges = sides(&root);
    cut_below(window, &root, edges, &mut cut);
    cut
}

impl Opened {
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
        assert_eq!(
            cut_texts(self.window()),
            Vec::<String>::new(),
            "{language:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use slint::ComponentHandle;

    use super::*;
    use crate::testing::draw_without_a_screen;

    slint::slint! {
        #[edition = "1.19"]
        export component Witness inherits Window {
            width: 400px;
            height: 300px;
            Text { text: "whole"; width: 200px; }
            Text { text: "wrapped and whole"; width: 200px; height: 200px; wrap: word-wrap; }
            Text { text: "too narrow for its line"; width: 20px; }
            Text { text: "too low for its lines"; width: 60px; height: 10px; wrap: word-wrap; }
            Text { text: "one-word-wider-than-its-place"; width: 20px; height: 300px; wrap: word-wrap; }
            Text { text: "out of the window"; x: 300px; width: 200px; }
            Rectangle {
                x: 0px;
                width: 30px;
                clip: true;
                for text in ["hidden by what is around"]: Text { text: text; x: 0px; width: 300px; }
            }
            Rectangle {
                width: 0px;
                height: 20px;
                clip: true;
                for text in ["in a panel that lost its width"]: Text { text: text; x: 0px; width: 300px; }
            }
            Rectangle {
                visible: false;
                for text in ["not visible"]: Text { text: text; width: 20px; }
            }
        }
    }

    #[test]
    fn a_text_that_does_not_fit_is_found_and_the_others_are_not() {
        let screen = draw_without_a_screen();
        let witness = Witness::new().expect("witness");
        witness.show().expect("show");
        screen.resize(400, 300);
        let window = WindowInner::from_pub(witness.window());
        assert_eq!(
            cut_texts(window),
            [
                "too narrow for its line",
                "too low for its lines",
                "one-word-wider-than-its-place",
                "out of the window",
                "hidden by what is around",
                "in a panel that lost its width",
            ]
        );
    }
}
