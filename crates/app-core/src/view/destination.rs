use crate::view::quality_tabs::QualityTab;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Status,
    Gallery,
    Capture,
    Audio,
    Compress,
    Settings,
}

impl View {
    pub const ALL: [Self; 6] = [
        Self::Status,
        Self::Gallery,
        Self::Capture,
        Self::Audio,
        Self::Compress,
        Self::Settings,
    ];

    pub fn name_key(self) -> &'static str {
        match self {
            Self::Status => "nav.status",
            Self::Gallery => "nav.gallery",
            Self::Capture => "nav.capture",
            Self::Audio => "nav.audio",
            Self::Compress => "nav.compress",
            Self::Settings => "nav.settings",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Replay,
    Hardware,
    Games,
    Hotkeys,
    Storage,
    Playback,
    General,
}

impl Section {
    pub const ALL: [Self; 7] = [
        Self::Replay,
        Self::Hardware,
        Self::Games,
        Self::Hotkeys,
        Self::Storage,
        Self::Playback,
        Self::General,
    ];

    pub fn name_key(self) -> &'static str {
        match self {
            Self::Replay => "settings.sections.replay",
            Self::Hardware => "settings.sections.hardware",
            Self::Games => "settings.sections.games",
            Self::Hotkeys => "settings.sections.hotkeys",
            Self::Storage => "settings.sections.storage",
            Self::Playback => "settings.sections.playback",
            Self::General => "settings.sections.general",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Destination {
    pub view: View,
    pub section: Option<Section>,
    pub quality: Option<QualityTab>,
    pub advanced: bool,
    pub clip: Option<String>,
}

impl Destination {
    pub fn page(view: View) -> Self {
        Self {
            view,
            ..Self::default()
        }
    }

    pub fn settings(section: Section) -> Self {
        Self {
            section: Some(section),
            ..Self::page(View::Settings)
        }
    }

    pub fn quality(tab: QualityTab) -> Self {
        Self {
            quality: Some(tab),
            ..Self::settings(Section::Replay)
        }
    }

    pub fn unfolded(self) -> Self {
        Self {
            advanced: true,
            ..self
        }
    }

    pub fn clip(path: &str) -> Self {
        Self {
            clip: Some(path.to_owned()),
            ..Self::page(View::Gallery)
        }
    }

    pub fn name_key(&self) -> &'static str {
        self.section.map_or(self.view.name_key(), Section::name_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_destination_goes_by_the_name_of_its_section_or_of_its_page() {
        let named = |destination: Destination| destination.name_key();
        assert_eq!(named(Destination::page(View::Audio)), "nav.audio");
        let storage = Destination::settings(Section::Storage);
        assert_eq!(named(storage), "settings.sections.storage");
    }
}
