mod display;
mod gpu_priority;
mod icon;
mod pacer;
mod preview;
mod rate;
mod targets;
mod video;

pub use display::{
    ADVANCED_COLOR_MODE_HDR, AdvancedColorInfo2, DisplayColor, DisplayColorInfo, display_color,
    display_color_info,
};
pub use gpu_priority::set_gpu_priority;
pub use icon::{ICON_SIZE, app_icon_png};
pub use pacer::{CfrClock, emit_due};
pub use preview::{PREVIEW_BOX, PreviewCapture, PreviewEvent, PreviewSink, preview_size};
pub use rate::{RateWatch, composition_rate, exclusive_fullscreen, exclusive_fullscreen_advice};
pub(crate) use targets::output_card;
pub use targets::{
    DisplayMap, DisplayOutput, ResolvedTarget, TargetInfo, app_icon, chosen_window, display_map,
    list_targets, output_adapter, resolve_target, target_size,
};
pub use video::{VideoCapture, VideoCaptureStats, VideoOutput, VideoStream};
