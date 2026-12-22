use super::destination::View;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Front {
    pub view: View,
    pub player_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailurePlace {
    Player,
    Page(View),
    StatusNotice,
    Footer,
}

// The notice of the status page lasts a moment and the footer empties at the next change: what they say is kept as well.
pub fn failure_place(front: Front) -> FailurePlace {
    match front.view {
        _ if front.player_open => FailurePlace::Player,
        View::Gallery | View::Compress => FailurePlace::Page(front.view),
        View::Status => FailurePlace::StatusNotice,
        View::Capture | View::Audio | View::Settings => FailurePlace::Footer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(view: View) -> Front {
        Front {
            view,
            player_open: false,
        }
    }

    #[test]
    fn a_failure_is_said_by_what_is_in_front() {
        let over_the_gallery = Front {
            view: View::Gallery,
            player_open: true,
        };
        assert_eq!(failure_place(over_the_gallery), FailurePlace::Player);
        for view in [View::Gallery, View::Compress] {
            assert_eq!(failure_place(on(view)), FailurePlace::Page(view));
        }
        assert_eq!(failure_place(on(View::Status)), FailurePlace::StatusNotice);
    }

    #[test]
    fn a_page_with_a_draft_says_a_failure_in_its_footer() {
        for view in [View::Capture, View::Audio, View::Settings] {
            assert_eq!(failure_place(on(view)), FailurePlace::Footer);
        }
    }
}
