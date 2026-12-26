use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use palaclips_app_core::i18n::{Language, phrase, text};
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

    fn launch(&mut self, target: EncoderTarget) {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.active = Some((target.clone(), cancelled.clone()));
        let started = std::thread::Builder::new()
            .name("encoder-probe".into())
            .spawn(move || {
                let rows = encoder_probe::measure(&target, &cancelled).unwrap_or_default();
                app::on_main_thread(move || {
                    window::with_page(|page| {
                        let settings = page.settings();
                        let mut probes = settings.quality().probes.borrow_mut();
                        if probes
                            .active
                            .as_ref()
                            .is_some_and(|(_, current)| Arc::ptr_eq(current, &cancelled))
                        {
                            probes.active = None;
                            probes.remember(target, rows);
                            drop(probes);
                            settings.refresh();
                        }
                    });
                });
            });
        if started.is_err()
            && let Some((target, _)) = self.active.take()
        {
            self.remember(target, Vec::new());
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
            && self.active.is_none()
            && let Some(next) = keys
                .iter()
                .flatten()
                .find(|next| !self.answers.iter().any(|(key, _)| key == *next))
        {
            self.launch(next.clone());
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
    let side = |n: Option<u32>| n.map_or_else(|| "—".to_string(), |value| value.to_string());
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
