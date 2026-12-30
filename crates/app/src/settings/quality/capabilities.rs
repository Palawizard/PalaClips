use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_app_core::i18n::{Language, phrase, text};
use palaclips_app_core::view::format::{UNKNOWN, dimensions};
use palaclips_engine::EngineConfig;
use palaclips_engine::config::EncoderChoice;
use palaclips_engine::encode::{EncoderInfo, EncoderTarget, FormatCapability};
use slint::Global;

use crate::encoder_probe::{self, Measured};
use crate::settings::quality::QualitySection;
use crate::ui::{EncoderCapability, QualitySettings};
use crate::wiring::on;
use crate::{app, window};

#[derive(Default)]
pub(super) struct Probes {
    answers: Vec<(EncoderTarget, Measured)>,
    // A measure takes the card for a moment: during a capture, only the button starts it.
    asked: Vec<EncoderTarget>,
    active: Option<(EncoderTarget, Arc<AtomicBool>)>,
}

impl QualitySection {
    pub(in crate::settings) fn poll_output(&self) {
        if !self.state.borrow().reading_displays {
            self.read_output();
        }
    }

    pub(in crate::settings) fn read_output(&self) {
        let target = self.draft.config().capture;
        {
            let mut state = self.state.borrow_mut();
            state.encoders.look_at(&target);
            if std::mem::replace(&mut state.reading_displays, true) {
                state.read_displays_again = true;
                return;
            }
        }
        let asked = target.clone();
        self.worker.run(
            move |core| Some(core.display_map(&asked)),
            move |answer| {
                window::with_page(|page| {
                    let quality = page.settings().quality();
                    let mut state = quality.state.borrow_mut();
                    state.reading_displays = false;
                    if std::mem::take(&mut state.read_displays_again)
                        || quality.draft.config().capture != target
                    {
                        drop(state);
                        page.settings().read_output_if_needed();
                        return;
                    }
                    let map = answer.unwrap_or_default();
                    let changed = state.displays.as_ref() != Some(&map)
                        || state.encoders.output() != map.output.as_ref();
                    state.encoders.set_output(&target, map.output.clone());
                    state.displays = Some(map);
                    drop(state);
                    if changed {
                        page.settings().refresh();
                    }
                });
            },
        );
    }

    fn hardware_choice(&self, config: &EngineConfig) -> EncoderChoice {
        if self.draft.armed()
            && let Some(active) = self.core.active_encoder_for(config)
        {
            return active;
        }
        self.state.borrow().encoders.selected(config)
    }

    pub(super) fn offer_the_test(self: &Rc<Self>) {
        let section = Rc::downgrade(self);
        on!(
            QualitySettings::get(&self.ui),
            section,
            on_probe_again,
            |section| {
                let choice = section.hardware_choice(&section.draft.config());
                {
                    let state = section.state.borrow();
                    let encoders = state.encoders.capabilities(choice);
                    section.probes.borrow_mut().retry(&encoders);
                }
                section.draw_hardware();
            }
        );
    }

    pub fn draw_hardware(&self) {
        let config = self.draft.config();
        self.estimate(&config);
        let state = self.state.borrow();
        let facts = self.facts(&state, &config);
        let shown = QualitySettings::get(&self.ui);
        let choice = self.hardware_choice(&config);
        let output = state.encoders.output();
        let capture = state.encoders.capture_card(choice);
        let unknown = text(facts.language, "settings.hardware.unknown");
        let screens = state
            .displays
            .as_ref()
            .map_or(&[][..], |map| map.screens.as_slice());
        let labels = if screens.len() > 1 {
            display_labels(screens, facts.language, self.draft.armed())
        } else {
            state.encoders.output_name(facts.language)
        };
        shown.set_output_device(labels.into());
        shown.set_capture_device(capture.map_or(unknown.as_str(), |card| &card.name).into());
        shown.set_cross_adapter(output.zip(capture).is_some_and(|(a, b)| a.id != b.id));
        shown.set_recheck_output(
            self.draft.armed()
                && config.video.encoder == EncoderChoice::Auto
                && choice != state.encoders.selected(&config),
        );
        shown.set_device(state.encoders.processor_name(facts.language, choice).into());
        let encoders = state.encoders.capabilities(choice);
        let capturing = self.draft.armed();
        let (rows, waits) = {
            let mut probes = self.probes.borrow_mut();
            probes.table(facts.language, &encoders, capturing)
        };
        shown.set_capabilities(rows.as_slice().into());
        let waits = waits.then(|| text(facts.language, "settings.hardware.waiting"));
        shown.set_test_waits(waits.unwrap_or_default().into());
        self.draw_the_questions(facts.hardware_questions());
    }

    #[cfg(test)]
    pub(in crate::settings) fn set_test_output(
        &self,
        output: Option<palaclips_engine::encode::AdapterInfo>,
    ) {
        let target = self.draft.config().capture;
        self.state.borrow_mut().encoders.set_output(&target, output);
        self.draw_hardware();
    }

    #[cfg(test)]
    pub(in crate::settings) fn set_formats(
        &self,
        encoder: &EncoderInfo,
        rows: Vec<FormatCapability>,
    ) {
        let target = EncoderTarget::for_encoder(encoder).expect("target");
        let complete = true;
        let measured = Measured { rows, complete };
        self.probes.borrow_mut().remember(target, measured);
    }

    #[cfg(test)]
    pub(in crate::settings) fn pretend_to_measure(&self, encoder: &EncoderInfo) -> Arc<AtomicBool> {
        let target = EncoderTarget::for_encoder(encoder).expect("target");
        self.probes.borrow_mut().begin(&target)
    }
}

fn display_labels(
    screens: &[palaclips_engine::capture::DisplayOutput],
    language: Language,
    armed: bool,
) -> String {
    let unknown = text(language, "settings.hardware.unknown");
    let rows = screens.iter().enumerate().map(|(index, screen)| {
        let gpu = screen
            .card
            .as_ref()
            .map_or(unknown.as_str(), |card| card.name.as_str());
        let mut label = phrase(
            language,
            "settings.hardware.screenGpu",
            &[("number", ((index + 1) as u32).into()), ("gpu", gpu.into())],
        );
        if armed && screen.capturing {
            label.push_str("  ");
            label.push_str(&text(language, "settings.hardware.capturing"));
        }
        label
    });
    rows.collect::<Vec<_>>().join("\n")
}

impl Drop for Probes {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Probes {
    pub(super) fn stop(&mut self) {
        self.asked.clear();
        if let Some((_, cancelled)) = self.active.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn retry(&mut self, encoders: &[&EncoderInfo]) {
        self.stop();
        let targets = encoders
            .iter()
            .filter_map(|e| EncoderTarget::for_encoder(e));
        self.asked.extend(targets);
        self.answers
            .retain(|(target, _)| !self.asked.contains(target));
    }

    pub(super) fn remember(&mut self, target: EncoderTarget, measured: Measured) {
        self.answers.retain(|(known, _)| known != &target);
        self.answers.push((target, measured));
    }

    fn waits(&self, target: &EncoderTarget, capturing: bool) -> bool {
        let known = self.answers.iter().any(|(known, _)| known == target);
        !known && capturing && !self.asked.contains(target)
    }

    fn next(&self, wanted: &[Option<EncoderTarget>], capturing: bool) -> Option<EncoderTarget> {
        let known = |key: &EncoderTarget| self.answers.iter().any(|(target, _)| target == key);
        let left = wanted.iter().flatten().filter(|key| !known(key));
        let mut left = left.filter(|key| !self.waits(key, capturing));
        self.active.is_none().then(|| left.next().cloned())?
    }

    pub(super) fn begin(&mut self, target: &EncoderTarget) -> Arc<AtomicBool> {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.active = Some((target.clone(), cancelled.clone()));
        cancelled
    }

    // The answer of a measure that was given up says nothing.
    fn answered(&mut self, asked: &Arc<AtomicBool>, measured: Measured) -> bool {
        let current =
            |(_, current): &mut (EncoderTarget, Arc<AtomicBool>)| Arc::ptr_eq(current, asked);
        let Some((target, _)) = self.active.take_if(current) else {
            return false;
        };
        self.remember(target, measured);
        true
    }

    fn launch(&mut self, target: EncoderTarget) {
        let cancelled = self.begin(&target);
        let asked = cancelled.clone();
        let started = std::thread::Builder::new()
            .name("encoder-probe".into())
            .spawn(move || {
                let measured = encoder_probe::measure(&target, &cancelled);
                app::on_main_thread(move || {
                    window::with_page(|page| {
                        let settings = page.settings();
                        let mut probes = settings.quality().probes.borrow_mut();
                        let shown = probes.answered(&cancelled, measured);
                        drop(probes);
                        if shown {
                            settings.refresh();
                        }
                    });
                });
            });
        if let Err(error) = started {
            tracing::warn!(%error, "formats not measured: no thread");
            self.answered(&asked, Measured::default());
        }
    }

    pub(super) fn table(
        &mut self,
        language: Language,
        encoders: &[&EncoderInfo],
        capturing: bool,
    ) -> (Vec<EncoderCapability>, bool) {
        let keys: Vec<_> = encoders
            .iter()
            .map(|e| EncoderTarget::for_encoder(e))
            .collect();
        // Asked for before the capture, a measure would delay it all the same.
        if !capturing {
            self.asked.clear();
        }
        let unwanted = |target: &EncoderTarget| {
            self.waits(target, capturing) || !keys.iter().flatten().any(|key| key == target)
        };
        if self
            .active
            .as_ref()
            .is_some_and(|(target, _)| unwanted(target))
        {
            self.stop();
        }
        // More than one turn only when the thread of a measure cannot start.
        while !cfg!(test)
            && let Some(next) = self.next(&keys, capturing)
        {
            self.launch(next);
        }
        let waits = |key: &EncoderTarget| self.waits(key, capturing);
        let waiting = keys.iter().flatten().any(waits);
        let mut rows = Vec::new();
        for (encoder, key) in encoders.iter().zip(keys) {
            let base = EncoderCapability {
                codec: encoder.codec.label().into(),
                encoder: encoder.name.as_str().into(),
                ..Default::default()
            };
            let mut answers = self.answers.iter();
            let measured = answers.find(|(target, _)| Some(target) == key.as_ref());
            let formats = measured.map_or(&[][..], |(_, measured)| &measured.rows);
            rows.extend(formats.iter().map(|row| presented(language, &base, row)));
            let status = match (measured, &key) {
                (None, Some(key)) if waits(key) => "settings.hardware.untested",
                (None, Some(_)) => "settings.hardware.probing",
                (Some((_, measured)), _) if !measured.rows.is_empty() => {
                    if measured.complete {
                        continue;
                    }
                    "settings.hardware.partial"
                }
                _ => "settings.hardware.unknown",
            };
            rows.push(EncoderCapability {
                limit: text(language, status).into(),
                ..base
            });
        }
        (rows, waiting)
    }
}

fn presented(
    language: Language,
    base: &EncoderCapability,
    row: &FormatCapability,
) -> EncoderCapability {
    let side = |n: Option<u32>| n.map_or_else(|| UNKNOWN.to_owned(), |value| value.to_string());
    let limit = match (row.width, row.height) {
        (None, None) => text(language, "settings.hardware.unknown"),
        (Some(w), Some(h)) if !row.full_frame => format!("{}*", dimensions(w, h)),
        (w, h) => format!("{}×{}", side(w), side(h)),
    };
    EncoderCapability {
        chroma: row.chroma.as_str().into(),
        depth: phrase(
            language,
            "settings.hardware.bits",
            &[("depth", row.depth.into())],
        )
        .into(),
        limit: limit.into(),
        ..base.clone()
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::VideoCodec;

    use super::*;

    fn target(name: &str) -> Option<EncoderTarget> {
        Some(EncoderTarget {
            adapter: None,
            name: name.into(),
            codec: VideoCodec::H264,
        })
    }

    #[test]
    fn the_encoders_are_measured_one_at_a_time_and_only_once() {
        let mut probes = Probes::default();
        let wanted = [target("first"), None, target("second")];
        let first = probes.next(&wanted, false).expect("first");
        assert_eq!(first.name, "first");
        let asked = probes.begin(&first);
        assert_eq!(probes.next(&wanted, false), None);
        assert!(probes.answered(&asked, Measured::default()));
        let second = probes.next(&wanted, false).expect("second");
        assert_eq!(second.name, "second");
        let asked = probes.begin(&second);
        assert!(probes.answered(&asked, Measured::default()));
        assert_eq!(probes.next(&wanted, false), None);
    }

    #[test]
    fn the_answer_of_a_measure_given_up_is_left_out_and_asked_again() {
        let mut probes = Probes::default();
        let wanted = [target("first")];
        let first = probes.next(&wanted, false).expect("first");
        let given_up = probes.begin(&first);
        probes.stop();
        assert!(given_up.load(Ordering::Relaxed));
        assert!(!probes.answered(&given_up, Measured::default()));
        assert_eq!(probes.next(&wanted, false), Some(first.clone()));
        let asked = probes.begin(&first);
        assert!(!probes.answered(&given_up, Measured::default()));
        assert!(probes.answered(&asked, Measured::default()));
    }

    fn encoder(name: &str) -> EncoderInfo {
        EncoderInfo {
            name: name.into(),
            description: String::new(),
            codec: VideoCodec::H264,
            hardware: false,
            adapter: None,
            failure: None,
        }
    }

    fn limits(probes: &mut Probes, encoders: &[&EncoderInfo], capturing: bool) -> Vec<String> {
        let (rows, _) = probes.table(Language::Fr, encoders, capturing);
        rows.iter().map(|row| row.limit.to_string()).collect()
    }

    #[test]
    fn another_encoder_or_a_capture_stops_the_measure() {
        let (first, second) = (encoder("first"), encoder("second"));
        let mut probes = Probes::default();
        let measured = target("first").expect("first");
        let kept = probes.begin(&measured);
        assert_eq!(limits(&mut probes, &[&first], false), ["Test…"]);
        assert!(!kept.load(Ordering::Relaxed));
        limits(&mut probes, &[&second], false);
        assert!(kept.load(Ordering::Relaxed));
        let captured = probes.begin(&measured);
        assert_eq!(limits(&mut probes, &[&first], true), ["Non testé"]);
        assert!(captured.load(Ordering::Relaxed));
    }

    #[test]
    fn during_a_capture_only_the_button_starts_a_measure() {
        let first = encoder("first");
        let wanted = [target("first")];
        let mut probes = Probes::default();
        assert_eq!(probes.next(&wanted, true), None);
        assert!(probes.table(Language::Fr, &[&first], true).1);
        probes.retry(&[&first]);
        let asked = probes.next(&wanted, true).expect("asked");
        let running = probes.begin(&asked);
        assert_eq!(limits(&mut probes, &[&first], true), ["Test…"]);
        assert!(!running.load(Ordering::Relaxed));
        assert!(probes.answered(&running, Measured::default()));
        assert!(!probes.table(Language::Fr, &[&first], true).1);
    }

    #[test]
    fn a_measure_asked_for_before_a_capture_stops_when_it_starts() {
        let first = encoder("first");
        let mut probes = Probes::default();
        probes.retry(&[&first]);
        limits(&mut probes, &[&first], false);
        let running = probes.begin(&target("first").expect("first"));
        assert_eq!(limits(&mut probes, &[&first], true), ["Non testé"]);
        assert!(running.load(Ordering::Relaxed));
    }

    #[test]
    fn a_measure_that_ended_too_soon_says_so_after_what_it_found() {
        let first = encoder("first");
        let mut probes = Probes::default();
        let row = FormatCapability {
            chroma: "4:2:0".into(),
            depth: 8,
            width: Some(4096),
            height: Some(2160),
            full_frame: true,
        };
        let measured = |complete| Measured {
            rows: vec![row.clone()],
            complete,
        };
        let known = target("first").expect("first");
        probes.remember(known.clone(), measured(false));
        let shown = limits(&mut probes, &[&first], false);
        assert_eq!(shown, ["4096×2160", "Test incomplet"]);
        probes.remember(known, measured(true));
        assert_eq!(limits(&mut probes, &[&first], false), ["4096×2160"]);
    }
}
