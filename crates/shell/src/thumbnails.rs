use std::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use windows::Win32::Foundation::{HWND, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::core::BOOL;

use refined_windows_core::dock::{Thumbnail, WindowId};
use refined_windows_core::scene::Area;

const THREAD_NAME: &str = "thumbnails";

pub(crate) struct Thumbnails {
    requests: Sender<Request>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Spot {
    window: WindowId,
    area: RECT,
}

enum Request {
    Show(Vec<Spot>),
    Opacity(f32),
}

#[derive(Debug, Default, PartialEq)]
struct Latest {
    spots: Option<Vec<Spot>>,
    opacity: Option<f32>,
}

impl Spot {
    pub(crate) fn new(thumbnail: &Thumbnail, origin: (f32, f32), scale: f32) -> Self {
        Self {
            window: thumbnail.window,
            area: pixels_of(thumbnail.area, origin, scale),
        }
    }
}

impl Thumbnails {
    // Registering a thumbnail waits for the next desktop frame, which would stall the UI thread.
    pub(crate) fn new(destination: HWND) -> Self {
        let (requests, incoming) = channel();
        let destination = destination.0 as usize;
        let _started = thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || serve(HWND(destination as *mut c_void), &incoming));
        Self { requests }
    }

    pub(crate) fn show(&self, spots: Vec<Spot>) {
        let _sent = self.requests.send(Request::Show(spots));
    }

    pub(crate) fn set_opacity(&self, opacity: f32) {
        let _sent = self.requests.send(Request::Opacity(opacity));
    }
}

fn serve(destination: HWND, incoming: &Receiver<Request>) {
    let mut live: Vec<LiveThumbnail> = Vec::new();
    let mut opacity = 1.0;
    while let Ok(first) = incoming.recv() {
        let latest = Latest::of(first, incoming.try_iter());
        opacity = latest.opacity.unwrap_or(opacity);
        if let Some(spots) = latest.spots {
            if live.iter().map(|thumbnail| &thumbnail.spot).eq(&spots) {
                for thumbnail in &live {
                    thumbnail.place(opacity);
                }
                continue;
            }
            live.clear();
            live.extend(
                spots
                    .into_iter()
                    .filter_map(|spot| LiveThumbnail::register(destination, spot, opacity)),
            );
        } else {
            for thumbnail in &live {
                thumbnail.set_opacity(opacity);
            }
        }
    }
}

impl Latest {
    fn of(first: Request, rest: impl Iterator<Item = Request>) -> Self {
        let mut latest = Self::default();
        for request in std::iter::once(first).chain(rest) {
            match request {
                Request::Show(spots) => latest.spots = Some(spots),
                Request::Opacity(opacity) => latest.opacity = Some(opacity),
            }
        }
        latest
    }
}

struct LiveThumbnail {
    handle: isize,
    spot: Spot,
}

impl LiveThumbnail {
    fn register(destination: HWND, spot: Spot, opacity: f32) -> Option<Self> {
        let source = HWND(usize::try_from(spot.window.0).ok()? as *mut c_void);
        // SAFETY: both handles are top-level windows; a closed source window makes the call fail.
        let handle = unsafe { DwmRegisterThumbnail(destination, source) }.ok()?;
        let live = Self { handle, spot };
        live.place(opacity).then_some(live)
    }

    /// Fits the picture again, since its window may have changed size.
    fn place(&self, opacity: f32) -> bool {
        // SAFETY: the handle is live until `self` drops.
        let Ok(size) = (unsafe { DwmQueryThumbnailSourceSize(self.handle) }) else {
            return false;
        };
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: fitted(self.spot.area, size),
            opacity: opacity_byte(opacity),
            fVisible: BOOL::from(true),
            fSourceClientAreaOnly: BOOL::from(false),
            ..Default::default()
        };
        // SAFETY: as above, and `properties` outlives the call.
        unsafe { DwmUpdateThumbnailProperties(self.handle, &raw const properties) }.is_ok()
    }

    fn set_opacity(&self, opacity: f32) {
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_OPACITY,
            opacity: opacity_byte(opacity),
            ..Default::default()
        };
        // SAFETY: the handle is live until `self` drops and `properties` outlives the call.
        let _updated = unsafe { DwmUpdateThumbnailProperties(self.handle, &raw const properties) };
    }
}

impl Drop for LiveThumbnail {
    fn drop(&mut self) {
        // SAFETY: the handle came from DwmRegisterThumbnail and is unregistered only here.
        let _unregistered = unsafe { DwmUnregisterThumbnail(self.handle) };
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the opacity is clamped to 0..=1 before scaling to a byte"
)]
fn opacity_byte(opacity: f32) -> u8 {
    (opacity.clamp(0.0, 1.0) * f32::from(u8::MAX)).round() as u8
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "preview areas are a few hundred pixels wide"
)]
fn pixels_of(area: Area, (left, top): (f32, f32), scale: f32) -> RECT {
    RECT {
        left: (left + area.left * scale).round() as i32,
        top: (top + area.top * scale).round() as i32,
        right: (left + (area.left + area.width) * scale).round() as i32,
        bottom: (top + (area.top + area.height) * scale).round() as i32,
    }
}

fn fitted(area: RECT, source: SIZE) -> RECT {
    let width = i64::from(area.right - area.left);
    let height = i64::from(area.bottom - area.top);
    let (source_width, source_height) = (i64::from(source.cx), i64::from(source.cy));
    if source_width <= 0 || source_height <= 0 || width <= 0 || height <= 0 {
        return area;
    }
    let (fit_width, fit_height) = if source_width * height > source_height * width {
        (width, source_height * width / source_width)
    } else {
        (source_width * height / source_height, height)
    };
    let left = i64::from(area.left) + (width - fit_width) / 2;
    let top = i64::from(area.top) + (height - fit_height) / 2;
    let to_i32 = |value: i64| i32::try_from(value).unwrap_or_default();
    RECT {
        left: to_i32(left),
        top: to_i32(top),
        right: to_i32(left + fit_width),
        bottom: to_i32(top + fit_height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: RECT = RECT {
        left: 10,
        top: 20,
        right: 218,
        bottom: 137,
    };

    #[test]
    fn only_the_latest_windows_and_opacity_are_kept() {
        let spot = |id| Spot {
            window: WindowId(id),
            area: AREA,
        };
        let waiting = [
            Request::Opacity(0.2),
            Request::Show(vec![spot(2)]),
            Request::Opacity(0.4),
        ];
        assert_eq!(
            Latest::of(Request::Show(vec![spot(1)]), waiting.into_iter()),
            Latest {
                spots: Some(vec![spot(2)]),
                opacity: Some(0.4),
            }
        );
    }

    #[test]
    fn a_wide_window_fills_the_width_and_centers_vertically() {
        let fit = fitted(AREA, SIZE { cx: 2560, cy: 1080 });
        assert_eq!((fit.left, fit.right), (10, 218));
        assert_eq!(fit.bottom - fit.top, 87);
        assert_eq!(fit.top, 20 + (117 - 87) / 2);
    }

    #[test]
    fn a_tall_window_fills_the_height_and_centers_horizontally() {
        let fit = fitted(AREA, SIZE { cx: 400, cy: 800 });
        assert_eq!((fit.top, fit.bottom), (20, 137));
        assert_eq!(fit.right - fit.left, 58);
    }

    #[test]
    fn an_empty_source_keeps_the_area() {
        assert_eq!(fitted(AREA, SIZE::default()), AREA);
    }
}
