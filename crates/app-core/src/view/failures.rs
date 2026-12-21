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
    Announced,
}

// The notice of the status page lasts a moment, so what it says is kept as well.
pub fn failure_place(front: Option<Front>) -> FailurePlace {
    match front {
        None => FailurePlace::Announced,
        Some(front) if front.player_open => FailurePlace::Player,
        Some(Front {
            view: View::Gallery,
            ..
        }) => FailurePlace::Page(View::Gallery),
        Some(Front {
            view: View::Status, ..
        }) => FailurePlace::StatusNotice,
        Some(_) => FailurePlace::Kept,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(view: View) -> Option<Front> {
        Some(Front {
            view,
            player_open: false,
        })
    }

    #[test]
    fn a_failure_is_said_by_what_is_in_front() {
        let over_the_gallery = Some(Front {
            view: View::Gallery,
            player_open: true,
        });
        assert_eq!(failure_place(over_the_gallery), FailurePlace::Player);
        assert_eq!(
            failure_place(on(View::Gallery)),
            FailurePlace::Page(View::Gallery)
        );
        assert_eq!(failure_place(on(View::Status)), FailurePlace::StatusNotice);
    }

    #[test]
    fn a_failure_waits_on_the_status_page_when_its_page_cannot_say_it() {
        assert_eq!(failure_place(on(View::Settings)), FailurePlace::Kept);
        assert_eq!(failure_place(on(View::Compress)), FailurePlace::Kept);
    }

    #[test]
    fn a_failure_is_announced_once_the_window_is_closed() {
        assert_eq!(failure_place(None), FailurePlace::Announced);
    }
}
