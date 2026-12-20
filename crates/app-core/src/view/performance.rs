use palaclips_engine::config::VideoCodec;
use palaclips_engine::events::{CapturePerformance, EngineEvent};
use serde_json::Value;

use crate::i18n::{Language, phrase, text};
use crate::status::ActiveAlert;
use crate::view::format::number;
use crate::view::status::ReplayPhase;

const MIB: f64 = 1024.0 * 1024.0;
const UNKNOWN: &str = "—";
const CPU_ENCODERS: [(&str, VideoCodec); 2] = [
    ("h264_mf", VideoCodec::H264),
    ("libsvtav1", VideoCodec::Av1),
];
const ENCODER_ALERTS: [&str; 2] = ["no_hardware_encoder", "no_video_encoder"];

#[derive(Debug, Clone, PartialEq)]
pub struct Measures {
    pub cpu_percent: Option<f64>,
    pub cpu_max_percent: Option<f64>,
    pub engine_bytes: Option<u64>,
    pub buffer_bytes: u64,
    pub buffered_secs: f64,
    pub capture: Option<CapturePerformance>,
}

impl Measures {
    pub fn read(event: &EngineEvent) -> Option<Self> {
        let EngineEvent::PerformanceStats {
            cpu_percent,
            cpu_max_percent,
            engine_bytes,
            buffer_bytes,
            buffered_secs,
            capture,
        } = event
        else {
            return None;
        };
        Some(Self {
            cpu_percent: *cpu_percent,
            cpu_max_percent: *cpu_max_percent,
            engine_bytes: *engine_bytes,
            buffer_bytes: *buffer_bytes,
            buffered_secs: *buffered_secs,
            capture: capture.clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineCell {
    pub cpu: String,
    pub cpu_max: Option<String>,
    pub memory: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureCells {
    pub buffer: String,
    pub buffered: String,
    pub size: String,
    pub lag: String,
    pub repeated: String,
    pub late: String,
    pub late_last_minute: String,
}

pub fn engine_cell(language: Language, measures: Option<&Measures>) -> EngineCell {
    let shown = |value: Option<f64>, decimals| {
        value.map_or_else(
            || UNKNOWN.to_owned(),
            |value| number(language, value, decimals),
        )
    };
    EngineCell {
        cpu: shown(measures.and_then(|measures| measures.cpu_percent), 2),
        cpu_max: measures
            .and_then(|measures| measures.cpu_max_percent)
            .map(|max| {
                let max = percent(language, max, 2);
                phrase(language, "performance.max", &[("value", max.into())])
            }),
        memory: shown(
            measures
                .and_then(|measures| measures.engine_bytes)
                .map(megabytes),
            0,
        ),
    }
}

pub fn capture_cells(language: Language, measures: &Measures) -> Option<CaptureCells> {
    let capture = measures.capture.as_ref()?;
    let with = |key, value: String| phrase(language, key, &[("value", value.into())]);
    let lag = with("units.ms", number(language, capture.lag_max_ms, 1));
    Some(CaptureCells {
        buffer: number(language, megabytes(measures.buffer_bytes), 0),
        buffered: with("units.seconds", number(language, measures.buffered_secs, 1)),
        size: format!(
            "{}×{} · {}",
            capture.width,
            capture.height,
            with("units.fps", capture.fps.to_string())
        ),
        lag: with("performance.lag", lag),
        repeated: percent(language, capture.repeated_percent, 1),
        late: number(language, capture.late_total as f64, 0),
        late_last_minute: phrase(
            language,
            "performance.lastMinute",
            &[("count", capture.late_last_minute.into())],
        ),
    })
}

pub fn encoder_name(
    language: Language,
    capture: Option<&CapturePerformance>,
    lacks_encoder: bool,
    phase: ReplayPhase,
) -> String {
    let Some(capture) = capture else {
        return text(
            language,
            if lacks_encoder {
                "performance.noEncoder"
            } else {
                phase.name_key()
            },
        );
    };
    CPU_ENCODERS
        .iter()
        .find(|(name, _)| *name == capture.encoder)
        .map_or_else(
            || capture.encoder.clone(),
            |(_, codec)| {
                phrase(
                    language,
                    "performance.cpuEncoder",
                    &[("codec", codec.label().into())],
                )
            },
        )
}

pub fn lacks_encoder(alerts: &[ActiveAlert]) -> bool {
    alerts.iter().any(|alert| {
        ENCODER_ALERTS.contains(&alert.text.code) || alert.text.params.values().any(names_encoder)
    })
}

fn names_encoder(value: &Value) -> bool {
    match value {
        Value::String(text) => ENCODER_ALERTS.contains(&text.as_str()),
        Value::Array(values) => values.iter().any(names_encoder),
        Value::Object(values) => values.values().any(names_encoder),
        _ => false,
    }
}

fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / MIB
}

fn percent(language: Language, value: f64, decimals: usize) -> String {
    let value = number(language, value, decimals);
    phrase(language, "units.percent", &[("value", value.into())])
}

#[cfg(test)]
mod tests {
    use palaclips_engine::events::{Localized, Severity};

    use super::*;

    fn capture(encoder: &str) -> CapturePerformance {
        CapturePerformance {
            encoder: encoder.into(),
            width: 2560,
            height: 1440,
            fps: 60,
            repeated_percent: 12.34,
            late_total: 1234,
            late_last_minute: 2,
            lag_max_ms: 3.21,
        }
    }

    fn measures(capture: Option<CapturePerformance>) -> Measures {
        Measures {
            cpu_percent: Some(0.456),
            cpu_max_percent: Some(1.5),
            engine_bytes: Some(80 * 1024 * 1024),
            buffer_bytes: 250 * 1024 * 1024,
            buffered_secs: 59.96,
            capture,
        }
    }

    fn alert(text: Localized) -> ActiveAlert {
        ActiveAlert {
            severity: Severity::Error,
            text,
            message: String::new(),
        }
    }

    #[test]
    fn nothing_is_invented_before_the_first_measure() {
        assert_eq!(
            engine_cell(Language::Fr, None),
            EngineCell {
                cpu: "—".into(),
                cpu_max: None,
                memory: "—".into(),
            }
        );
        assert_eq!(capture_cells(Language::Fr, &measures(None)), None);
    }

    #[test]
    fn the_measures_are_shown_in_the_language() {
        let measures = measures(Some(capture("h264_nvenc")));
        let engine = engine_cell(Language::Fr, Some(&measures));
        assert_eq!(engine.cpu, "0,46");
        assert_eq!(engine.memory, "80");
        let cells = capture_cells(Language::En, &measures).expect("capture");
        assert_eq!(cells.buffer, "250");
        assert_eq!(cells.buffered, "60 s");
        assert_eq!(cells.size, "2560×1440 · 60 fps");
        assert_eq!(cells.lag, "max lag 3.2 ms");
        assert_eq!(cells.repeated, "12.3%");
        assert_eq!(cells.late, "1,234");
        assert_eq!(cells.late_last_minute, "2 in the last minute");
    }

    #[test]
    fn the_processor_is_named_when_it_encodes() {
        let name = |encoder| {
            encoder_name(
                Language::Fr,
                Some(&capture(encoder)),
                false,
                ReplayPhase::Armed,
            )
        };
        assert_eq!(name("h264_nvenc"), "h264_nvenc");
        assert_eq!(name("libsvtav1"), "Processeur · AV1");
    }

    #[test]
    fn a_missing_encoder_is_told_even_inside_another_alert() {
        let nested =
            Localized::new("replay_arm_failed").with("reason", Localized::new("no_video_encoder"));
        assert!(lacks_encoder(&[alert(nested)]));
        assert!(!lacks_encoder(&[alert(Localized::new("disk_low"))]));
        let shown = |lacks| encoder_name(Language::Fr, None, lacks, ReplayPhase::Idle);
        assert_eq!(shown(true), "Aucun encodeur vidéo");
        assert_eq!(shown(false), "Replay désarmé");
    }
}
