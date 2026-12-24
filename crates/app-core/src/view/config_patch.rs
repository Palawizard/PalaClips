use palaclips_engine::config::EngineConfig;
use serde_json::{Map, Value};

pub fn config_patch(saved: &EngineConfig, next: &EngineConfig) -> serde_json::Result<Value> {
    let (saved, next) = (serde_json::to_value(saved)?, serde_json::to_value(next)?);
    Ok(difference(&saved, &next).unwrap_or_else(|| Value::Object(Map::new())))
}

fn difference(saved: &Value, next: &Value) -> Option<Value> {
    if saved == next {
        return None;
    }
    match (saved, next) {
        (Value::Object(saved), Value::Object(next))
            if !saved.contains_key("kind") && !next.contains_key("kind") =>
        {
            let mut changed: Map<String, Value> = next
                .iter()
                .filter_map(|(key, value)| {
                    let before = saved.get(key).unwrap_or(&Value::Null);
                    Some((key.clone(), difference(before, value)?))
                })
                .collect();
            let removed = saved.keys().filter(|key| !next.contains_key(*key));
            changed.extend(removed.map(|key| (key.clone(), Value::Null)));
            Some(Value::Object(changed))
        }
        _ => Some(next.clone()),
    }
}

#[cfg(test)]
mod tests {
    use palaclips_engine::config::{
        AppTrack, CaptureTarget, OutputResolution, RecordSplit, RecordVideo, VideoCodec,
        VideoQuality,
    };
    use proptest::collection::{btree_map, vec};
    use proptest::option;
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::settings::patched;

    fn base() -> EngineConfig {
        let mut config = EngineConfig {
            capture: CaptureTarget::Window {
                exe_name: "game.exe".into(),
                title_hint: None,
            },
            ..EngineConfig::default()
        };
        config.audio.app_tracks = vec![AppTrack {
            exe_name: "discord.exe".into(),
            label: "Discord".into(),
            enabled: true,
            sync_offset_ms: 0,
        }];
        config
    }

    fn with(config: &EngineConfig, change: impl FnOnce(&mut EngineConfig)) -> EngineConfig {
        let mut config = config.clone();
        change(&mut config);
        config
    }

    fn capture() -> impl Strategy<Value = CaptureTarget> {
        prop_oneof![
            Just(CaptureTarget::PrimaryMonitor),
            ("[a-c]", option::of("[a-c]")).prop_map(|(device_name, monitor_path)| {
                CaptureTarget::Monitor {
                    device_name,
                    monitor_path,
                }
            }),
            ("[a-c]", option::of("[a-c]")).prop_map(|(exe_name, title_hint)| {
                CaptureTarget::Window {
                    exe_name,
                    title_hint,
                }
            }),
        ]
    }

    fn resolution() -> impl Strategy<Value = OutputResolution> {
        prop_oneof![
            Just(OutputResolution::Native),
            (720..1440u32).prop_map(|height| OutputResolution::Height { height }),
        ]
    }

    fn split() -> impl Strategy<Value = RecordSplit> {
        prop_oneof![
            Just(RecordSplit::Never),
            (1..600u32).prop_map(|minutes| RecordSplit::Duration { minutes }),
            (100..900u32).prop_map(|megabytes| RecordSplit::Size { megabytes }),
        ]
    }

    fn record_video() -> impl Strategy<Value = RecordVideo> {
        (30..120u32, resolution(), any::<bool>()).prop_map(|(fps, resolution, light)| RecordVideo {
            fps,
            resolution,
            codec: if light {
                VideoCodec::Av1
            } else {
                VideoCodec::H264
            },
            quality: if light {
                VideoQuality::Light
            } else {
                VideoQuality::Custom
            },
            bitrate_kbps: fps * 100,
        })
    }

    fn app_track() -> impl Strategy<Value = AppTrack> {
        ("[a-c]", any::<bool>(), -5..5i32).prop_map(|(name, enabled, sync_offset_ms)| AppTrack {
            exe_name: name.clone(),
            label: name,
            enabled,
            sync_offset_ms,
        })
    }

    prop_compose! {
        fn any_config()(
            capture in capture(),
            (fps, resolution) in (30..240u32, resolution()),
            (full_mix_label, app_tracks) in (option::of("[a-c]"), vec(app_track(), 0..3)),
            (split, video) in (split(), option::of(record_video())),
            clips_dir in option::of("[A-C]:"),
            game_names in btree_map("[a-c]|kind", "[a-c]", 0..4),
            quota_gb in option::of(1..9u32),
        ) -> EngineConfig {
            let mut config = EngineConfig { capture, ..EngineConfig::default() };
            config.video.fps = fps;
            config.video.resolution = resolution;
            config.audio.full_mix_label = full_mix_label;
            config.audio.app_tracks = app_tracks;
            config.record.split = split;
            config.record.video = video;
            config.storage.clips_dir = clips_dir.map(Into::into);
            config.storage.game_names = game_names;
            config.storage.quota_gb = quota_gb;
            config
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn a_patch_always_leads_to_the_wanted_settings(saved in any_config(), next in any_config()) {
            let patch = config_patch(&saved, &next).expect("patch");
            prop_assert_eq!(patched(&saved, patch).expect("config"), next);
        }
    }

    #[test]
    fn a_game_name_taken_out_leaves_the_others() {
        let named = with(&base(), |config| {
            config.storage.game_names = [("a.exe", "A"), ("b.exe", "B")]
                .map(|(exe, name)| (exe.to_owned(), name.to_owned()))
                .into();
        });
        let next = with(&named, |config| {
            config.storage.game_names.remove("a.exe");
        });
        let patch = config_patch(&named, &next).expect("patch");
        assert_eq!(
            patch,
            json!({ "storage": { "game_names": { "a.exe": null } } })
        );
        let renamed_meanwhile = with(&named, |config| {
            config.storage.game_names.insert("c.exe".into(), "C".into());
        });
        let names = patched(&renamed_meanwhile, patch)
            .expect("config")
            .storage
            .game_names;
        assert_eq!(names.into_keys().collect::<Vec<_>>(), ["b.exe", "c.exe"]);
    }

    #[test]
    fn patch_holds_only_the_changed_fields() {
        let next = with(&base(), |config| config.video.fps = 120);
        let patch = config_patch(&base(), &next).expect("patch");
        assert_eq!(patch, json!({ "video": { "fps": 120 } }));
    }

    #[test]
    fn tagged_values_and_lists_are_replaced_whole() {
        let next = with(&base(), |config| {
            config.capture = CaptureTarget::PrimaryMonitor;
            config.video.resolution = OutputResolution::Height { height: 1080 };
            config.audio.app_tracks.clear();
        });
        let patch = config_patch(&base(), &next).expect("patch");
        assert_eq!(
            patch,
            json!({
                "capture": { "kind": "primary_monitor" },
                "video": { "resolution": { "kind": "height", "height": 1080 } },
                "audio": { "app_tracks": [] },
            })
        );
        assert_eq!(patched(&base(), patch).expect("config"), next);
    }

    #[test]
    fn a_page_opened_before_another_change_keeps_that_change() {
        let capture_page = with(&base(), |config| config.video.fps = 120);
        let patch = config_patch(&base(), &capture_page).expect("patch");
        let changed_elsewhere = with(&base(), |config| config.replay.duration_secs = 120);
        let draft = patched(&changed_elsewhere, patch).expect("config");
        assert_eq!(draft.replay.duration_secs, 120);
        assert_eq!(draft.video.fps, 120);
    }

    #[test]
    fn no_change_gives_an_empty_patch() {
        assert_eq!(config_patch(&base(), &base()).expect("patch"), json!({}));
    }

    #[test]
    fn a_choice_taken_back_is_part_of_the_patch() {
        let named = with(&base(), |config| {
            config.audio.full_mix_label = Some("Tout".into());
        });
        let patch = config_patch(&named, &base()).expect("patch");
        assert_eq!(patch, json!({ "audio": { "full_mix_label": null } }));
        assert_eq!(patched(&named, patch).expect("config"), base());
    }
}
