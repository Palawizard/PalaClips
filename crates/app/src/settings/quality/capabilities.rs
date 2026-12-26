use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_app_core::i18n::{Language, phrase, text};
use palaclips_app_core::view::format::UNKNOWN;
use palaclips_engine::encode::{EncoderInfo, EncoderTarget, FormatCapability};

use crate::ui::EncoderCapability;
use crate::{app, encoder_probe, window};

#[derive(Default)]
pub(super) struct Probes {
    answers: Vec<(EncoderTarget, Vec<FormatCapability>)>,
    active: Option<(EncoderTarget, Arc<AtomicBool>)>,
}

impl Drop for Probes {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Probes {
    pub(super) fn stop(&mut self) {
        if let Some((_, cancelled)) = self.active.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn retry(&mut self, encoders: &[&EncoderInfo]) {
        self.stop();
        self.answers.retain(|(target, _)| {
            !encoders
                .iter()
                .any(|e| EncoderTarget::for_encoder(e).as_ref() == Some(target))
        });
    }

    pub(super) fn remember(&mut self, target: EncoderTarget, rows: Vec<FormatCapability>) {
        self.answers.retain(|(known, _)| known != &target);
        self.answers.push((target, rows));
    }

    fn next(&self, wanted: &[Option<EncoderTarget>]) -> Option<EncoderTarget> {
        let known = |key: &EncoderTarget| self.answers.iter().any(|(target, _)| target == key);
        let mut left = wanted.iter().flatten().filter(|key| !known(key));
        self.active.is_none().then(|| left.next().cloned())?
    }

    fn begin(&mut self, target: &EncoderTarget) -> Arc<AtomicBool> {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.active = Some((target.clone(), cancelled.clone()));
        cancelled
    }

    // The answer of a measure that was given up says nothing.
    fn answered(&mut self, asked: &Arc<AtomicBool>, rows: Vec<FormatCapability>) -> bool {
        let current =
            |(_, current): &mut (EncoderTarget, Arc<AtomicBool>)| Arc::ptr_eq(current, asked);
        let Some((target, _)) = self.active.take_if(current) else {
            return false;
        };
        self.remember(target, rows);
        true
    }

    fn launch(&mut self, target: EncoderTarget) {
        let cancelled = self.begin(&target);
        let asked = cancelled.clone();
        let started = std::thread::Builder::new()
            .name("encoder-probe".into())
            .spawn(move || {
                let rows = encoder_probe::measure(&target, &cancelled);
                app::on_main_thread(move || {
                    window::with_page(|page| {
                        let settings = page.settings();
                        let mut probes = settings.quality().probes.borrow_mut();
                        let shown = probes.answered(&cancelled, rows);
                        drop(probes);
                        if shown {
                            settings.refresh();
                        }
                    });
                });
            });
        if let Err(error) = started {
            tracing::warn!(%error, "formats not measured: no thread");
            self.answered(&asked, Vec::new());
        }
    }

    pub(super) fn table(
        &mut self,
        language: Language,
        encoders: &[&EncoderInfo],
    ) -> Vec<EncoderCapability> {
        let keys: Vec<_> = encoders
            .iter()
            .map(|e| EncoderTarget::for_encoder(e))
            .collect();
        if self
            .active
            .as_ref()
            .is_some_and(|(target, _)| !keys.iter().flatten().any(|key| key == target))
        {
            self.stop();
        }
        if !cfg!(test)
            && let Some(next) = self.next(&keys)
        {
            self.launch(next);
        }
        let mut rows = Vec::new();
        for (encoder, key) in encoders.iter().zip(keys) {
            let base = EncoderCapability {
                codec: encoder.codec.label().into(),
                encoder: encoder.name.as_str().into(),
                ..Default::default()
            };
            let measured = self
                .answers
                .iter()
                .find(|(target, _)| Some(target) == key.as_ref());
            if let Some((_, formats)) = measured
                && !formats.is_empty()
            {
                rows.extend(formats.iter().map(|row| presented(language, &base, row)));
            } else {
                let pending = key.is_some() && measured.is_none();
                let status = if pending {
                    "settings.hardware.probing"
                } else {
                    "settings.hardware.unknown"
                };
                rows.push(EncoderCapability {
                    limit: text(language, status).into(),
                    ..base
                });
            }
        }
        rows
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
        (Some(w), Some(h)) if !row.full_frame => format!("{w} × {h}*"),
        (w, h) => format!("{} × {}", side(w), side(h)),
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
        let first = probes.next(&wanted).expect("first");
        assert_eq!(first.name, "first");
        let asked = probes.begin(&first);
        assert_eq!(probes.next(&wanted), None);
        assert!(probes.answered(&asked, Vec::new()));
        let second = probes.next(&wanted).expect("second");
        assert_eq!(second.name, "second");
        let asked = probes.begin(&second);
        assert!(probes.answered(&asked, Vec::new()));
        assert_eq!(probes.next(&wanted), None);
    }

    #[test]
    fn the_answer_of_a_measure_given_up_is_left_out_and_asked_again() {
        let mut probes = Probes::default();
        let wanted = [target("first")];
        let first = probes.next(&wanted).expect("first");
        let given_up = probes.begin(&first);
        probes.stop();
        assert!(given_up.load(Ordering::Relaxed));
        assert!(!probes.answered(&given_up, Vec::new()));
        assert_eq!(probes.next(&wanted), Some(first.clone()));
        let asked = probes.begin(&first);
        assert!(!probes.answered(&given_up, Vec::new()));
        assert!(probes.answered(&asked, Vec::new()));
    }
}
