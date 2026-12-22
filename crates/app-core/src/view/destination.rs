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
    Recording,
    Games,
    Hotkeys,
    Storage,
    General,
}

impl Section {
    pub const ALL: [Self; 6] = [
        Self::Replay,
        Self::Recording,
        Self::Games,
        Self::Hotkeys,
        Self::Storage,
        Self::General,
    ];

    pub fn name_key(self) -> &'static str {
        match self {
            Self::Replay => "settings.sections.replay",
            Self::Recording => "settings.sections.recording",
            Self::Games => "settings.sections.games",
            Self::Hotkeys => "settings.sections.hotkeys",
            Self::Storage => "settings.sections.storage",
            Self::General => "settings.sections.general",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Destination {
    pub view: View,
    pub section: Option<Section>,
    pub quality: Option<QualityTab>,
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

#[derive(Debug, Default)]
pub struct Navigation {
    view: View,
    section: Section,
    quality_tab: QualityTab,
    quality_focus: u64,
    request: Option<ClipRequest>,
}

impl Navigation {
    pub fn view(&self) -> View {
        self.view
    }

    pub fn section(&self) -> Section {
        self.section
    }

    pub fn quality_tab(&self) -> QualityTab {
        self.quality_tab
    }

    pub fn choose_quality_tab(&mut self, tab: QualityTab) {
        self.quality_tab = tab;
    }

    pub fn quality_focus(&self) -> u64 {
        self.quality_focus
    }

    pub fn request(&self) -> Option<&ClipRequest> {
        self.request.as_ref()
    }

    pub fn leaves_page(&self, destination: &Destination) -> bool {
        destination.view != self.view
            || destination
                .section
                .is_some_and(|section| section != self.section)
    }

    pub fn open(&mut self, destination: &Destination) {
        if self.leaves_page(destination) {
            self.request = clip_request(
                destination.clip.as_deref(),
                self.view,
                self.request.as_ref(),
            );
            self.view = destination.view;
            self.section = destination.section.unwrap_or(self.section);
        }
        if let Some(tab) = destination.quality {
            self.quality_tab = tab;
            self.quality_focus += 1;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipRequest {
    pub path: String,
    pub return_to: View,
    pub key: u64,
}

pub fn clip_request(
    clip: Option<&str>,
    from: View,
    previous: Option<&ClipRequest>,
) -> Option<ClipRequest> {
    clip.map(|path| ClipRequest {
        path: path.to_owned(),
        return_to: from,
        key: previous.map_or(0, |previous| previous.key) + 1,
    })
}

pub fn player_exit(request: Option<&ClipRequest>) -> View {
    request.map_or(View::Gallery, |request| request.return_to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_clip_from_status_returns_to_status() {
        let path = r"C:\clips\Fortnite\a.mp4";
        let request = clip_request(Some(path), View::Status, None);
        assert_eq!(
            request,
            Some(ClipRequest {
                path: path.into(),
                return_to: View::Status,
                key: 1,
            })
        );
        assert_eq!(player_exit(request.as_ref()), View::Status);
    }

    #[test]
    fn a_destination_without_a_clip_opens_no_player() {
        assert_eq!(clip_request(None, View::Status, None), None);
        assert_eq!(player_exit(None), View::Gallery);
    }

    #[test]
    fn opening_the_same_clip_again_is_a_new_request() {
        let first = clip_request(Some("a.mp4"), View::Status, None);
        let second = clip_request(Some("a.mp4"), View::Status, first.as_ref());
        assert_eq!(second.map(|request| request.key), Some(2));
    }

    #[test]
    fn a_quality_link_opens_the_section_and_asks_for_the_focus_each_time() {
        let mut navigation = Navigation::default();
        navigation.open(&Destination::settings(Section::Hotkeys));
        assert_eq!(navigation.quality_focus(), 0);
        let quality = Destination::quality(QualityTab::Recording);
        assert!(navigation.leaves_page(&quality));
        navigation.open(&quality);
        assert_eq!(navigation.section(), Section::Replay);
        assert!(!navigation.leaves_page(&quality));
        navigation.open(&quality);
        assert_eq!(navigation.quality_focus(), 2);
    }

    #[test]
    fn the_chosen_tab_is_kept_from_one_visit_to_the_next() {
        let mut navigation = Navigation::default();
        assert_eq!(navigation.quality_tab(), QualityTab::Replay);
        navigation.choose_quality_tab(QualityTab::Common);
        navigation.open(&Destination::page(View::Audio));
        navigation.open(&Destination::settings(Section::Replay));
        assert_eq!(navigation.quality_tab(), QualityTab::Common);
    }

    #[test]
    fn the_settings_come_back_to_the_last_section() {
        let mut navigation = Navigation::default();
        navigation.open(&Destination::settings(Section::Storage));
        navigation.open(&Destination::page(View::Audio));
        navigation.open(&Destination::page(View::Settings));
        assert_eq!(navigation.section(), Section::Storage);
    }

    #[test]
    fn a_clip_is_asked_for_once_then_forgotten_on_the_next_page() {
        let mut navigation = Navigation::default();
        navigation.open(&Destination::clip("a.mp4"));
        let request = navigation.request().expect("clip");
        assert_eq!(request.return_to, View::Status);
        navigation.open(&Destination::page(View::Status));
        assert_eq!(navigation.request(), None);
    }
}
