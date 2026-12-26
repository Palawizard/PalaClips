use std::collections::VecDeque;

use crate::view::destination::{Destination, Section, View};

const REMEMBERED: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Visit,
    Back,
    Forward,
}

// The pages and the clips gone through, like a browser does: one clip after another counts as one.
#[derive(Debug, Default)]
pub struct Navigation {
    here: Destination,
    section: Section,
    before: VecDeque<Destination>,
    after: Vec<Destination>,
}

impl Navigation {
    pub fn view(&self) -> View {
        self.here.view
    }

    pub fn section(&self) -> Section {
        self.section
    }

    pub fn leaves_page(&self, destination: &Destination) -> bool {
        destination.view != self.view()
            || destination
                .section
                .is_some_and(|section| section != self.section)
    }

    pub fn next(&self, step: Move) -> Option<&Destination> {
        match step {
            Move::Visit => None,
            Move::Back => self.before.back(),
            Move::Forward => self.after.last(),
        }
    }

    // Where a clip that is closed gives way.
    pub fn exit(&self) -> Destination {
        let page = Destination::page(View::Gallery);
        self.before.back().cloned().unwrap_or(page)
    }

    pub fn open(&mut self, destination: &Destination, step: Move) {
        let there = self.place(destination);
        self.section = there.section.unwrap_or(self.section);
        if there == self.here {
            return;
        }
        let closes = self.here.clip.is_some() && there.clip.is_none() && there == self.exit();
        let step = if closes { Move::Back } else { step };
        let left = std::mem::replace(&mut self.here, there);
        match step {
            Move::Back if self.before.back() == Some(&self.here) => {
                self.before.pop_back();
                self.after.push(left);
            }
            Move::Forward if self.after.last() == Some(&self.here) => {
                self.after.pop();
                self.before.push_back(left);
            }
            _ => {
                self.after.clear();
                if left.clip.is_none() || self.here.clip.is_none() {
                    self.before.push_back(left);
                }
            }
        }
        if self.before.len() > REMEMBERED {
            self.before.pop_front();
        }
    }

    // The clip on the page gives its place to another file, and stays where it is.
    pub fn turned_into(&mut self, clip: &str) {
        if let Some(here) = &mut self.here.clip {
            clip.clone_into(here);
        }
    }

    pub fn renamed(&mut self, old: &str, new: &str) {
        let before = self.before.iter_mut();
        let places = before.chain(&mut self.after).chain([&mut self.here]);
        for clip in places.filter_map(|place| place.clip.as_mut()) {
            if clip == old {
                new.clone_into(clip);
            }
        }
    }

    // A clip that is gone is no longer a place to go to, nor a reason to stop twice on a page.
    pub fn forget(&mut self, clips: &[String]) {
        let gone =
            |place: &Destination| place.clip.as_ref().is_some_and(|clip| clips.contains(clip));
        if gone(&self.here) {
            self.here = Destination::page(View::Gallery);
        }
        let mut before: Vec<_> = self.before.drain(..).filter(|place| !gone(place)).collect();
        before.dedup();
        self.after.retain(|place| !gone(place));
        self.after.dedup();
        if before.last() == Some(&self.here) {
            before.pop();
        }
        if self.after.last() == Some(&self.here) {
            self.after.pop();
        }
        self.before = before.into();
    }

    fn place(&self, destination: &Destination) -> Destination {
        let section = destination.section.unwrap_or(self.section);
        Destination {
            section: (destination.view == View::Settings).then_some(section),
            quality: None,
            advanced: false,
            ..destination.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::view::quality_tabs::QualityTab;

    fn page(view: View) -> Destination {
        Destination::page(view)
    }

    fn clip(name: &str) -> Destination {
        Destination::clip(name)
    }

    fn settings(section: Section) -> Destination {
        Destination::settings(section)
    }

    fn through(places: &[Destination]) -> Navigation {
        let mut navigation = Navigation::default();
        for place in places {
            navigation.open(place, Move::Visit);
        }
        navigation
    }

    fn step(navigation: &mut Navigation, step: Move) -> Option<Destination> {
        let there = navigation.next(step).cloned()?;
        navigation.open(&there, step);
        assert_eq!(navigation.here, there);
        Some(there)
    }

    fn all(navigation: &mut Navigation, way: Move) -> Vec<Destination> {
        std::iter::from_fn(|| step(navigation, way)).collect()
    }

    #[test]
    fn the_way_back_is_walked_again_forward() {
        let status = page(View::Status);
        let (gallery, audio) = (page(View::Gallery), page(View::Audio));
        let mut navigation = through(&[gallery.clone(), clip("a"), audio.clone()]);
        assert_eq!(
            all(&mut navigation, Move::Back),
            [clip("a"), gallery.clone(), status]
        );
        assert_eq!(
            all(&mut navigation, Move::Forward),
            [gallery, clip("a"), audio]
        );
    }

    #[test]
    fn a_page_opened_after_going_back_starts_another_way() {
        let mut navigation = through(&[page(View::Audio), page(View::Capture)]);
        step(&mut navigation, Move::Back);
        navigation.open(&page(View::Compress), Move::Visit);
        assert_eq!(navigation.next(Move::Forward), None);
        assert_eq!(navigation.next(Move::Back), Some(&page(View::Audio)));
    }

    #[test]
    fn a_page_opened_again_is_no_step() {
        let mut navigation = through(&[page(View::Audio), page(View::Audio)]);
        assert_eq!(all(&mut navigation, Move::Back), [page(View::Status)]);
        assert_eq!(navigation.next(Move::Forward), Some(&page(View::Audio)));
    }

    #[test]
    fn a_closed_clip_gives_way_to_the_page_it_was_opened_from() {
        for from in [View::Gallery, View::Status, View::Compress] {
            let mut navigation = through(&[page(View::Audio), page(from), clip("a")]);
            assert_eq!(navigation.view(), View::Gallery);
            assert_eq!(navigation.exit(), page(from));
            navigation.open(&page(from), Move::Visit);
            assert_eq!(navigation.next(Move::Back), Some(&page(View::Audio)));
            assert_eq!(navigation.next(Move::Forward), Some(&clip("a")));
        }
    }

    #[test]
    fn a_clip_after_another_takes_its_place() {
        let mut navigation = through(&[page(View::Audio), clip("a"), clip("b")]);
        assert_eq!(navigation.exit(), page(View::Audio));
        step(&mut navigation, Move::Back);
        assert_eq!(navigation.next(Move::Forward), Some(&clip("b")));
    }

    #[test]
    fn each_section_of_the_settings_is_a_page() {
        let mut navigation = through(&[
            page(View::Settings),
            settings(Section::Storage),
            page(View::Audio),
        ]);
        let replay = settings(Section::Replay);
        assert_eq!(
            all(&mut navigation, Move::Back),
            [settings(Section::Storage), replay, page(View::Status)]
        );
    }

    #[test]
    fn a_quality_link_opens_the_section_of_the_replay() {
        let mut navigation = through(&[settings(Section::Hotkeys)]);
        let quality = Destination::quality(QualityTab::Recording);
        assert!(navigation.leaves_page(&quality));
        navigation.open(&quality, Move::Visit);
        assert_eq!(navigation.section(), Section::Replay);
        assert!(!navigation.leaves_page(&quality));
    }

    #[test]
    fn the_settings_come_back_to_the_last_section() {
        let navigation = through(&[
            settings(Section::Storage),
            page(View::Audio),
            page(View::Settings),
        ]);
        assert_eq!(navigation.section(), Section::Storage);
    }

    #[test]
    fn a_clip_that_is_gone_is_passed_over() {
        let gallery = page(View::Gallery);
        let mut navigation = through(&[gallery.clone(), clip("a"), page(View::Audio)]);
        navigation.forget(&["a".into()]);
        assert_eq!(navigation.next(Move::Back), Some(&gallery));

        let mut navigation = through(&[gallery.clone(), clip("a")]);
        step(&mut navigation, Move::Back);
        navigation.forget(&["a".into()]);
        assert_eq!(navigation.next(Move::Forward), None);
    }

    #[test]
    fn a_clip_that_goes_away_while_it_plays_leaves_the_gallery() {
        for from in [View::Gallery, View::Status] {
            let mut navigation = through(&[page(from), clip("a")]);
            navigation.forget(&["a".into()]);
            assert_eq!(navigation.here, page(View::Gallery));
            assert_eq!(navigation.next(Move::Back), Some(&page(View::Status)));
        }
    }

    #[test]
    fn the_same_page_is_not_met_twice_in_a_row_once_the_clip_between_is_gone() {
        let gallery = page(View::Gallery);
        let mut navigation = through(&[gallery.clone(), clip("a"), page(View::Audio)]);
        step(&mut navigation, Move::Back);
        navigation.open(&page(View::Capture), Move::Visit);
        navigation.open(&gallery, Move::Visit);
        navigation.forget(&["a".into()]);
        assert_eq!(
            all(&mut navigation, Move::Back),
            [page(View::Capture), gallery, page(View::Status)]
        );
    }

    #[test]
    fn a_clip_that_gives_way_to_its_extract_is_the_extract_from_then_on() {
        let gallery = page(View::Gallery);
        let mut navigation = through(&[gallery.clone(), clip("a")]);
        navigation.turned_into("extract");
        navigation.forget(&["a".into()]);
        assert_eq!(navigation.exit(), gallery);
        step(&mut navigation, Move::Back);
        assert_eq!(navigation.next(Move::Forward), Some(&clip("extract")));
        navigation.turned_into("nothing is open");
        assert_eq!(navigation.here, gallery);
    }

    #[test]
    fn a_renamed_clip_keeps_its_places() {
        let mut navigation = through(&[clip("a"), page(View::Audio), clip("a")]);
        step(&mut navigation, Move::Back);
        navigation.renamed("a", "b");
        assert_eq!(navigation.next(Move::Back), Some(&clip("b")));
        assert_eq!(navigation.next(Move::Forward), Some(&clip("b")));
    }

    #[derive(Debug, Clone)]
    enum Event {
        Visit(Destination),
        Retrace(Move),
        Forget(String),
        Rename(String, String),
        Turn(String),
    }

    fn events() -> impl Strategy<Value = Vec<Event>> {
        let name = || prop::sample::select(vec!["a", "b", "c", "d"]).prop_map(str::to_owned);
        let pages = vec![View::Status, View::Gallery, View::Audio, View::Settings];
        let event = prop_oneof![
            3 => prop::sample::select(pages).prop_map(|view| Event::Visit(page(view))),
            3 => name().prop_map(|name| Event::Visit(clip(&name))),
            2 => Just(Event::Retrace(Move::Back)),
            2 => Just(Event::Retrace(Move::Forward)),
            1 => name().prop_map(Event::Forget),
            1 => (name(), name()).prop_map(|(old, new)| Event::Rename(old, new)),
            1 => name().prop_map(Event::Turn),
        ];
        prop::collection::vec(event, 1..80)
    }

    proptest! {
        #[test]
        fn the_way_back_leads_forward_again_whatever_happened(events in events()) {
            let mut navigation = Navigation::default();
            for event in events {
                match event {
                    Event::Visit(there) => navigation.open(&there, Move::Visit),
                    Event::Retrace(way) => {
                        if navigation.next(way).is_some() {
                            step(&mut navigation, way);
                        }
                    }
                    Event::Forget(name) => {
                        navigation.forget(std::slice::from_ref(&name));
                        let places = navigation.before.iter().chain(&navigation.after);
                        let mut places = places.chain([&navigation.here]);
                        prop_assert!(places.all(|place| place.clip.as_ref() != Some(&name)));
                    }
                    Event::Rename(old, new) => navigation.renamed(&old, &new),
                    Event::Turn(name) => navigation.turned_into(&name),
                }
                prop_assert!(navigation.before.len() <= REMEMBERED);
                let here = navigation.here.clone();
                if navigation.next(Move::Back).is_some_and(|there| *there != here) {
                    step(&mut navigation, Move::Back);
                    prop_assert_eq!(navigation.next(Move::Forward), Some(&here));
                    step(&mut navigation, Move::Forward);
                    prop_assert_eq!(&navigation.here, &here);
                }
            }
        }
    }

    #[test]
    fn a_long_way_forgets_its_beginning() {
        let mut navigation = Navigation::default();
        for _ in 0..REMEMBERED {
            navigation.open(&page(View::Audio), Move::Visit);
            navigation.open(&page(View::Capture), Move::Visit);
        }
        assert_eq!(all(&mut navigation, Move::Back).len(), REMEMBERED);
    }
}
