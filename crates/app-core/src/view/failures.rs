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
    Kept,
}

// The notice of the status page lasts a moment, so what it says is kept as well.
pub fn failure_place(front: Front) -> FailurePlace {
    match front.view {
        _ if front.player_open => FailurePlace::Player,
        View::Gallery | View::Compress => FailurePlace::Page(front.view),
        View::Status => FailurePlace::StatusNotice,
        _ => FailurePlace::Kept,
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
    fn a_failure_waits_on_the_status_page_when_its_page_cannot_say_it() {
        assert_eq!(failure_place(on(View::Settings)), FailurePlace::Kept);
        assert_eq!(failure_place(on(View::Audio)), FailurePlace::Kept);
    }
}
