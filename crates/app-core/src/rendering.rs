use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use palaclips_engine::events::Localized;
use palaclips_engine::library::{Losses, partial_path};

use crate::internal_error;

pub(crate) struct Told {
    pub(crate) starts_late: &'static str,
    pub(crate) shorter: &'static str,
    pub(crate) sound_late: &'static str,
}

pub(crate) fn told(losses: &Losses, codes: &Told) -> Vec<Localized> {
    let timed = |code, secs: Option<f64>| {
        secs.map(|secs| Localized::new(code).with("seconds", (secs * 10.0).round() / 10.0))
    };
    let late = losses.late_tracks.iter();
    let late: Vec<String> = late.map(|track| (track + 1).to_string()).collect();
    let sound = Localized::new(codes.sound_late).with("tracks", late.join(", "));
    timed(codes.starts_late, losses.late_start_secs)
        .into_iter()
        .chain(timed(codes.shorter, losses.missing_secs))
        .chain((!late.is_empty()).then_some(sound))
        .collect()
}

// A panic leaves the partial file that the engine removes itself after an error.
pub(crate) fn guarded<T>(
    source: &Path,
    output: &Path,
    write: impl FnOnce() -> palaclips_engine::Result<T>,
) -> Result<T, Localized> {
    let source = source.display();
    let result = match catch_unwind(AssertUnwindSafe(write)) {
        Ok(result) => result.map_err(|error| {
            tracing::warn!(%error, %source, "vidéo non écrite");
            error.localized()
        }),
        Err(_) => {
            tracing::error!(%source, "écriture d'une vidéo interrompue par une panique");
            Err(internal_error())
        }
    };
    if result.is_err() {
        forget_partial(output);
    }
    result
}

// A partial file left behind would keep its name taken for every later export.
fn forget_partial(output: &Path) {
    let partial = partial_path(output);
    if let Err(error) = std::fs::remove_file(&partial)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, partial = %partial.display(), "fichier partiel non retiré");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;

    #[test]
    fn a_writing_that_panics_ends_with_an_error_and_leaves_no_partial_file() {
        let dir = Scratch::new("rendering-panic");
        let output = dir.join("extrait.mp4");
        let ended = guarded::<()>(&dir.join("source.mp4"), &output, || {
            std::fs::write(partial_path(&output), b"half").expect("partial");
            panic!("export")
        });
        assert_eq!(ended.expect_err("panic").code, "internal_error");
        assert!(!partial_path(&output).exists());
        let done = guarded(&dir.join("source.mp4"), &output, || {
            std::fs::write(partial_path(&output), b"whole")?;
            Ok(7)
        });
        assert_eq!(done, Ok(7));
        assert!(partial_path(&output).exists(), "only a failure removes it");
    }

    #[test]
    fn a_short_or_late_file_is_told_with_its_numbers() {
        let losses = Losses {
            late_start_secs: Some(1.46),
            missing_secs: Some(2.04),
            late_tracks: vec![1, 3],
        };
        let texts = |codes: &Told| {
            let told = told(&losses, codes).into_iter();
            told.map(|warning| crate::i18n::render(crate::i18n::Language::Fr, &warning))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            texts(&crate::export::TOLD),
            [
                "L'extrait commence plus tard que demandé : la première image lisible du clip arrive 1.5 s après le début de la découpe.",
                "L'extrait est plus court que demandé : le clip s'arrête 2 s avant la fin de la découpe.",
                "Du son manque dans l'extrait : il arrive trop tard dans le fichier (pistes : 2, 4).",
            ]
        );
        assert_eq!(
            texts(&crate::compress::TOLD),
            [
                "Le fichier compressé commence plus tard que demandé : la première image lisible du clip arrive 1.5 s après le début choisi.",
                "Le fichier compressé est plus court que demandé : le clip s'arrête 2 s avant la fin choisie.",
                "Du son manque dans le fichier compressé : il arrive trop tard dans le clip (pistes : 2, 4).",
            ]
        );
        assert!(told(&Losses::default(), &crate::export::TOLD).is_empty());
    }
}
