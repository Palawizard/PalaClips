use palaclips_engine::config::quota_bytes;
use palaclips_engine::events::{Localized, Severity};
use palaclips_engine::library::{QuotaOutcome, log_unseen};

use super::QUOTA_TURNED_OFF;
use crate::AppCore;
use crate::status::alert;

impl AppCore {
    pub(super) fn apply_the_quota(&self) -> Result<QuotaOutcome, Localized> {
        let (outcome, agreed) = self.with_library(|library| {
            // Read once the library is held: its folder may have changed while waiting for it.
            let (quota_gb, agreed_ms) = self.read(|settings| {
                let here = settings.quota_folder.as_deref() == Some(library.root());
                let agreed_ms = here.then_some(settings.quota_agreed_ms);
                (settings.engine.storage.quota_gb, agreed_ms)
            });
            let Some(quota_gb) = quota_gb else {
                return Ok((Some(QuotaOutcome::default()), None));
            };
            let quota = quota_bytes(quota_gb);
            if let Some(agreed_ms) = agreed_ms {
                return Ok((library.apply_quota(quota, agreed_ms)?, None));
            }
            let filling = library.is_being_filled()?;
            let plan = library.plan_quota(quota)?;
            let nothing = plan.deleted.is_empty().then(QuotaOutcome::default);
            if filling && nothing.is_some() {
                tracing::info!("clip en cours d'écriture, quota pas encore appliqué");
                return Ok((nothing, None));
            }
            log_unseen(
                &plan.deleted,
                "clips à supprimer sans accord dans ce dossier",
            );
            Ok((
                nothing,
                Some((library.root().to_path_buf(), plan.counted_ms)),
            ))
        })?;
        let Some(outcome) = outcome else {
            self.turn_the_quota_off()?;
            return Ok(QuotaOutcome::default());
        };
        if let Some((root, counted_ms)) = agreed {
            self.update(|settings| {
                settings.quota_folder = Some(root);
                settings.quota_agreed_ms = counted_ms;
            })?;
        }
        Ok(outcome)
    }

    // Nobody agreed to what it would delete.
    fn turn_the_quota_off(&self) -> Result<(), Localized> {
        let mut quota_gb = None;
        self.update(|settings| quota_gb = settings.engine.storage.quota_gb.take())?;
        if let Some(quota_gb) = quota_gb {
            tracing::warn!(
                quota_gb,
                "quota désactivé, des clips n'avaient pas été comptés"
            );
            let text = Localized::new(QUOTA_TURNED_OFF).with("quota_gb", quota_gb);
            self.publish(alert(Severity::Warning, text));
        }
        Ok(())
    }
}
