use palaclips_engine::events::Localized;

use crate::actions::about_clips;

// Why clips were left aside: those that share a reason are told together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Refusals(Vec<(Localized, Vec<String>)>);

impl Refusals {
    // The action failed as a whole, before it said anything about one clip.
    pub fn of_all(error: Localized) -> Self {
        Self(vec![(error, Vec::new())])
    }

    pub fn add(&mut self, clip: &str, error: Localized) {
        let clip = clip.to_owned();
        let known = self.0.iter_mut().find(|(reason, _)| *reason == error);
        match known {
            Some((_, clips)) => clips.push(clip),
            None => self.0.push((error, vec![clip])),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn troubles(&self, asked: &[String]) -> Vec<Localized> {
        let told = |(error, clips): &(Localized, Vec<String>)| {
            about_clips(if clips.is_empty() { asked } else { clips }, error)
        };
        self.0.iter().map(told).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(refusals: &Refusals, asked: &[String]) -> Vec<(String, serde_json::Value)> {
        let troubles = refusals.troubles(asked).into_iter();
        troubles
            .map(|told| (told.code.to_string(), told.params["reason"]["code"].clone()))
            .collect()
    }

    #[test]
    fn clips_are_told_together_only_when_they_share_a_reason() {
        let mut refusals = Refusals::default();
        assert!(refusals.is_empty());
        refusals.add("C:/a.mp4", Localized::new("clip_in_use"));
        refusals.add("C:/b.mp4", Localized::new("clip_unknown"));
        refusals.add("C:/c.mp4", Localized::new("clip_in_use"));
        let pair = |code: &str, reason: &str| (code.to_owned(), reason.into());
        assert_eq!(
            told(&refusals, &[]),
            [
                pair("clips_failed", "clip_in_use"),
                pair("clip_failed", "clip_unknown")
            ]
        );
    }

    #[test]
    fn an_action_that_failed_as_a_whole_names_every_clip_it_was_for() {
        let asked = ["C:/a.mp4", "C:/b.mp4"].map(str::to_owned);
        let refusals = Refusals::of_all(Localized::new("internal_error"));
        let [trouble] = &refusals.troubles(&asked)[..] else {
            panic!("{refusals:?}");
        };
        assert_eq!(trouble.params["clip"], "a.mp4");
        assert_eq!(trouble.params["others"], 1);
    }
}
