use std::path::PathBuf;

use palaclips_engine::config::quota_bytes;
use palaclips_engine::events::{Localized, Severity};
use palaclips_engine::library::{QuotaOutcome, log_unseen};

use super::QUOTA_TURNED_OFF;
use crate::AppCore;
use crate::settings::Settings;
use crate::status::alert;

#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    quota_gb: Option<u32>,
    folder: Option<PathBuf>,
    agreed_ms: u64,
}

impl Asked {
    fn of(settings: &Settings) -> Self {
        Self {
            quota_gb: settings.engine.storage.quota_gb,
            folder: settings.quota_folder.clone(),
            agreed_ms: settings.quota_agreed_ms,
        }
    }
}

#[derive(Debug)]
enum Decision {
    Nothing,
    Applied(QuotaOutcome),
    Agreed { root: PathBuf, counted_ms: u64 },
    TurnedOff,
}

impl AppCore {
    pub(super) fn apply_the_quota(&self) -> Result<QuotaOutcome, Localized> {
        let (asked, decision) = self.decide_on_the_quota()?;
        self.settle_the_quota(&asked, decision)
    }

    fn decide_on_the_quota(&self) -> Result<(Asked, Decision), Localized> {
        self.with_library(|library| {
            // Read once the library is held: its folder may have changed while waiting for it.
            let asked = self.read(Asked::of);
            let Some(quota_gb) = asked.quota_gb else {
                return Ok((asked, Decision::Nothing));
            };
            let quota = quota_bytes(quota_gb);
            if asked.folder.as_deref() == Some(library.root()) {
                let outcome = library.apply_quota(quota, asked.agreed_ms)?;
                let decision = outcome.map_or(Decision::TurnedOff, Decision::Applied);
                return Ok((asked, decision));
            }
            let filling = library.is_being_filled()?;
            let plan = library.plan_quota(quota)?;
            if filling && plan.deleted.is_empty() {
                tracing::info!("a clip is being written, quota not applied yet");
                return Ok((asked, Decision::Nothing));
            }
            log_unseen(
                &plan.deleted,
                "clips to delete without an agreement in this folder",
            );
            let decision = if plan.deleted.is_empty() {
                Decision::Agreed {
                    root: library.root().to_path_buf(),
                    counted_ms: plan.counted_ms,
                }
            } else {
                Decision::TurnedOff
            };
            Ok((asked, decision))
        })
    }

    fn settle_the_quota(
        &self,
        asked: &Asked,
        decision: Decision,
    ) -> Result<QuotaOutcome, Localized> {
        match decision {
            Decision::Nothing => {}
            Decision::Applied(outcome) => return Ok(outcome),
            Decision::Agreed { root, counted_ms } => self.update_the_quota(asked, |settings| {
                settings.quota_folder = Some(root);
                settings.quota_agreed_ms = counted_ms;
            })?,
            Decision::TurnedOff => self.turn_the_quota_off(asked)?,
        }
        Ok(QuotaOutcome::default())
    }

    // The library is no longer held: another quota may have been chosen since this one was read.
    fn update_the_quota(
        &self,
        asked: &Asked,
        change: impl FnOnce(&mut Settings),
    ) -> Result<(), Localized> {
        self.update(|settings| {
            if Asked::of(settings) == *asked {
                change(settings);
            } else {
                tracing::info!("quota changed in the meantime, decision dropped");
            }
        })
    }

    // Nobody agreed to what it would delete.
    fn turn_the_quota_off(&self, asked: &Asked) -> Result<(), Localized> {
        let mut quota_gb = None;
        self.update_the_quota(asked, |settings| {
            quota_gb = settings.engine.storage.quota_gb.take();
        })?;
        if let Some(quota_gb) = quota_gb {
            tracing::warn!(
                quota_gb,
                "quota turned off, some clips had not been counted"
            );
            let text = Localized::new(QUOTA_TURNED_OFF).with("quota_gb", quota_gb);
            self.publish(alert(Severity::Warning, text));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestApp;

    fn set_quota(app: &TestApp, quota_gb: u32) {
        let changed = app.core.update(|settings| {
            settings.engine.storage.quota_gb = Some(quota_gb);
            settings.quota_folder = None;
        });
        changed.expect("quota");
    }

    fn over_one_gb(name: &str) -> (TestApp, PathBuf) {
        let app = TestApp::new(name);
        let clip = app.large_clip("large", 2_000_000_000);
        app.open_library();
        app.stop_watching();
        (app, clip)
    }

    #[test]
    fn a_quota_changed_meanwhile_is_not_agreed_to_with_the_count_of_the_old_one() {
        let (app, clip) = over_one_gb("quota-changed-agreed");
        set_quota(&app, 10);
        let (asked, decision) = app.core.decide_on_the_quota().expect("decision");
        assert!(matches!(decision, Decision::Agreed { .. }), "{decision:?}");
        set_quota(&app, 1);
        app.core
            .settle_the_quota(&asked, decision)
            .expect("settled");
        assert_eq!(
            app.core.read(|settings| settings.quota_folder.clone()),
            None
        );
        app.core.library_changed(&[]);
        assert!(clip.exists(), "nobody agreed to lose it");
    }

    #[test]
    fn a_quota_changed_meanwhile_is_not_turned_off_for_the_old_one() {
        let (app, clip) = over_one_gb("quota-changed-off");
        set_quota(&app, 1);
        let (asked, decision) = app.core.decide_on_the_quota().expect("decision");
        assert!(matches!(decision, Decision::TurnedOff), "{decision:?}");
        set_quota(&app, 10);
        app.core
            .settle_the_quota(&asked, decision)
            .expect("settled");
        assert_eq!(app.core.config().storage.quota_gb, Some(10));
        assert!(app.core.status().expect("status").alerts.is_empty());
        assert!(clip.exists());
    }
}
