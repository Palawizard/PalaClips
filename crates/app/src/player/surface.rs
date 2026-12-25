use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HRGN, RGN_DIFF, RGN_ERROR, SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, RegisterClassW, SW_HIDE,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_ERASEBKGND,
    WM_NCHITTEST, WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS, WS_VISIBLE,
};
use windows::core::{Error, Result, w};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pixels {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Area {
    pub fn is_empty(self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    pub fn in_pixels(self, scale: f32) -> Pixels {
        let pixel = |length: f32| (length * scale).round() as i32;
        Pixels {
            left: pixel(self.x),
            top: pixel(self.y),
            right: pixel(self.x + self.width),
            bottom: pixel(self.y + self.height),
        }
    }
}

impl Pixels {
    fn width(self) -> i32 {
        self.right - self.left
    }

    fn height(self) -> i32 {
        self.bottom - self.top
    }

    fn seen_from(self, other: Self) -> Self {
        Self {
            left: self.left - other.left,
            top: self.top - other.top,
            right: self.right - other.left,
            bottom: self.bottom - other.top,
        }
    }

    pub fn meets(self, other: Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
}

pub fn window_of(window: &slint::Window) -> Option<std::result::Result<HWND, String>> {
    window.with_winit_window(|window| {
        let handle = window.window_handle().map_err(|error| error.to_string())?;
        match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Ok(HWND(handle.hwnd.get() as *mut _)),
            other => Err(format!("{other:?}")),
        }
    })
}

// The clicks go through to the page, which stays the only one to handle them.
unsafe extern "system" fn receive(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_ERASEBKGND => LRESULT(1),
        // SAFETY: forwards the untouched arguments received from Windows.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

// The video has its own window, over the page: nothing of the page shows there, except through its holes.
#[derive(Debug)]
pub struct Surface {
    window: HWND,
    place: Pixels,
}

impl Surface {
    pub fn new(parent: HWND, place: Pixels) -> Result<Self> {
        let class = w!("PalaClipsVideo");
        // SAFETY: the class name and procedure are static, and the parent belongs to this thread.
        let window = unsafe {
            let instance = GetModuleHandleW(None)?;
            // Refused from the second clip on: the class is already there.
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(receive),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            });
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                None,
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                place.left,
                place.top,
                place.width(),
                place.height(),
                Some(parent),
                None,
                Some(instance.into()),
                None,
            )?
        };
        Ok(Self { window, place })
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    // True when the picture has to be drawn again at its new size.
    pub fn place(&mut self, place: Pixels) -> Result<bool> {
        let before = self.place;
        if before == place {
            return Ok(false);
        }
        // SAFETY: the window belongs to this surface.
        unsafe {
            SetWindowPos(
                self.window,
                None,
                place.left,
                place.top,
                place.width(),
                place.height(),
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        }?;
        self.place = place;
        Ok((before.width(), before.height()) != (place.width(), place.height()))
    }

    pub fn show_through(&self, holes: &[Pixels]) -> Result<()> {
        let holes: Vec<Pixels> = holes
            .iter()
            .filter(|hole| hole.meets(self.place))
            .map(|hole| hole.seen_from(self.place))
            .collect();
        let region = if holes.is_empty() {
            None
        } else {
            Some(self.region_without(&holes)?)
        };
        // SAFETY: the window belongs to this surface, and Windows owns the region once it took it.
        if unsafe { SetWindowRgn(self.window, region, true) } == 0 {
            let error = Error::from_thread();
            if let Some(region) = region {
                delete(region);
            }
            return Err(error);
        }
        Ok(())
    }

    fn region_without(&self, holes: &[Pixels]) -> Result<HRGN> {
        let kept = rectangle(self.place.seen_from(self.place))?;
        for hole in holes {
            let cut = rectangle(*hole).inspect_err(|_| delete(kept))?;
            // SAFETY: both regions were just made and belong to this function.
            let combined = unsafe { CombineRgn(Some(kept), Some(kept), Some(cut), RGN_DIFF) };
            delete(cut);
            if combined == RGN_ERROR {
                delete(kept);
                return Err(Error::from_thread());
            }
        }
        Ok(kept)
    }

    pub fn hide(&self) {
        // SAFETY: the window belongs to this surface; the answer only tells if it was visible.
        let _was_visible = unsafe { ShowWindow(self.window, SW_HIDE) };
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this surface and to this thread.
        if let Err(error) = unsafe { DestroyWindow(self.window) } {
            tracing::debug!(%error, "video window already closed with the one of the app");
        }
    }
}

fn rectangle(area: Pixels) -> Result<HRGN> {
    // SAFETY: plain numbers.
    let region = unsafe { CreateRectRgn(area.left, area.top, area.right, area.bottom) };
    if region.is_invalid() {
        return Err(Error::from_thread());
    }
    Ok(region)
}

fn delete(region: HRGN) {
    // SAFETY: the region belongs to the caller, which no longer uses it.
    if !unsafe { DeleteObject(region.into()) }.as_bool() {
        tracing::debug!("region of the video window not freed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: Area = Area {
        x: 80.0,
        y: 60.0,
        width: 1100.0,
        height: 300.0,
    };

    #[test]
    fn an_area_follows_the_scale_of_the_screen_without_a_gap() {
        let below = Area {
            y: VIDEO.y + VIDEO.height,
            ..VIDEO
        };
        for scale in [1.0, 1.25, 1.5, 1.75] {
            let (video, below) = (VIDEO.in_pixels(scale), below.in_pixels(scale));
            assert_eq!(video.bottom, below.top, "{scale}");
        }
        assert_eq!(VIDEO.in_pixels(1.5).width(), 1650);
    }

    #[test]
    fn only_what_is_over_the_video_makes_a_hole() {
        let video = VIDEO.in_pixels(1.0);
        let at = |y: f32| Area {
            x: 900.0,
            y,
            width: 200.0,
            height: 40.0,
        };
        assert!(at(50.0).in_pixels(1.0).meets(video));
        assert!(!at(20.0).in_pixels(1.0).meets(video));
        assert!(!at(360.0).in_pixels(1.0).meets(video));
    }
}
