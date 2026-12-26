use palaclips_engine::config::{CaptureTarget, EncoderChoice, VideoCodec, VideoQuality};

pub fn parse_quality(value: &str) -> std::result::Result<VideoQuality, String> {
    match value.to_lowercase().as_str() {
        "qualite" | "qualité" => Ok(VideoQuality::Quality),
        "equilibre" | "équilibré" => Ok(VideoQuality::Balanced),
        "leger" | "léger" => Ok(VideoQuality::Light),
        _ => Err("qualité attendue : qualite, equilibre ou leger".into()),
    }
}

pub fn parse_encoder(value: &str) -> std::result::Result<EncoderChoice, String> {
    match value.to_ascii_lowercase().as_str() {
        "auto" => Ok(EncoderChoice::Auto),
        "materiel" | "matériel" | "gpu" => Ok(EncoderChoice::Hardware),
        "cpu" | "processeur" => Ok(EncoderChoice::Cpu),
        _ => Err("encodeur attendu : auto, materiel ou cpu".into()),
    }
}

pub fn parse_codec(value: &str) -> std::result::Result<VideoCodec, String> {
    match value.to_ascii_lowercase().as_str() {
        "h264" => Ok(VideoCodec::H264),
        "hevc" | "h265" => Ok(VideoCodec::Hevc),
        "av1" => Ok(VideoCodec::Av1),
        _ => Err("codec attendu : h264, hevc ou av1".into()),
    }
}

pub fn parse_target(value: &str) -> std::result::Result<CaptureTarget, String> {
    if value.eq_ignore_ascii_case("primary") {
        return Ok(CaptureTarget::PrimaryMonitor);
    }
    match value.split_once(':') {
        Some(("monitor", device_name)) if !device_name.is_empty() => Ok(CaptureTarget::Monitor {
            device_name: device_name.into(),
            monitor_path: None,
        }),
        Some(("monitor-path", path)) if !path.is_empty() => Ok(CaptureTarget::Monitor {
            device_name: String::new(),
            monitor_path: Some(path.into()),
        }),
        Some(("window", rest)) if !rest.is_empty() => {
            let (exe_name, title_hint) = match rest.split_once(':') {
                Some((exe, hint)) => (exe, Some(hint.to_owned())),
                None => (rest, None),
            };
            Ok(CaptureTarget::Window {
                exe_name: exe_name.into(),
                title_hint,
            })
        }
        _ => {
            Err("cible attendue : primary, monitor:<périphérique> ou window:<exe>[:<titre>]".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_primary_monitor_and_window_targets() {
        assert_eq!(parse_target("primary"), Ok(CaptureTarget::PrimaryMonitor));
        assert_eq!(
            parse_target(r"monitor:\.\DISPLAY2"),
            Ok(CaptureTarget::Monitor {
                device_name: r"\.\DISPLAY2".into(),
                monitor_path: None,
            })
        );
        assert_eq!(
            parse_target("window:FortniteClient-Win64-Shipping.exe:Fortnite"),
            Ok(CaptureTarget::Window {
                exe_name: "FortniteClient-Win64-Shipping.exe".into(),
                title_hint: Some("Fortnite".into())
            })
        );
    }

    #[test]
    fn rejects_unknown_target() {
        assert!(parse_target("screen").is_err());
        assert!(parse_target("window:").is_err());
    }
}
