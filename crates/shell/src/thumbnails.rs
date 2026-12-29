use std::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use windows::Win32::Foundation::{HWND, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::core::BOOL;

use refined_windows_core::dock::WindowId;

const THREAD_NAME: &str = "thumbnails";

pub(crate) struct Thumbnails {
    wanted: Sender<Vec<Spot>>,
}

/// The picture of a window fills another window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spot {
    source: WindowId,
    destination: usize,
    size: SIZE,
}

impl Spot {
    pub(crate) fn new(source: WindowId, destination: HWND, (width, height): (i32, i32)) -> Self {
        Self {
            source,
            destination: destination.0 as usize,
            size: SIZE {
                cx: width,
                cy: height,
            },
        }
    }
}

impl Thumbnails {
    // Registering a thumbnail waits for the next desktop frame, which would stall the UI thread.
    pub(crate) fn new() -> Self {
        let (wanted, incoming) = channel();
        let _started = thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || serve(&incoming));
        Self { wanted }
    }

    pub(crate) fn show(&self, spots: Vec<Spot>) {
        let _sent = self.wanted.send(spots);
    }
}

fn serve(incoming: &Receiver<Vec<Spot>>) {
    let mut live: Vec<LiveThumbnail> = Vec::new();
    while let Ok(first) = incoming.recv() {
        let wanted = incoming.try_iter().last().unwrap_or(first);
        live.retain(|thumbnail| wanted.contains(&thumbnail.spot));
        for thumbnail in &live {
            thumbnail.place();
        }
        for spot in wanted {
            if live.iter().all(|thumbnail| thumbnail.spot != spot) {
                live.extend(LiveThumbnail::register(spot));
            }
        }
    }
}

struct LiveThumbnail {
    handle: isize,
    spot: Spot,
}

impl LiveThumbnail {
    fn register(spot: Spot) -> Option<Self> {
        let source = HWND(usize::try_from(spot.source.0).ok()? as *mut c_void);
        let destination = HWND(spot.destination as *mut c_void);
        // SAFETY: both handles are top-level windows; a closed one makes the call fail.
        let handle = unsafe { DwmRegisterThumbnail(destination, source) }.ok()?;
        let live = Self { handle, spot };
        live.place().then_some(live)
    }

    /// Fits the picture again, since its window may have changed size.
    fn place(&self) -> bool {
        // SAFETY: the handle is live until `self` drops.
        let Ok(size) = (unsafe { DwmQueryThumbnailSourceSize(self.handle) }) else {
            return false;
        };
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_RECTSOURCE
                | DWM_TNP_VISIBLE
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left: 0,
                top: 0,
                right: self.spot.size.cx,
                bottom: self.spot.size.cy,
            },
            rcSource: part_that_fills(self.spot.size, size),
            fVisible: BOOL::from(true),
            fSourceClientAreaOnly: BOOL::from(false),
            ..Default::default()
        };
        // SAFETY: as above, and `properties` outlives the call.
        unsafe { DwmUpdateThumbnailProperties(self.handle, &raw const properties) }.is_ok()
    }
}

impl Drop for LiveThumbnail {
    fn drop(&mut self) {
        // SAFETY: the handle came from DwmRegisterThumbnail and is unregistered only here.
        let _unregistered = unsafe { DwmUnregisterThumbnail(self.handle) };
    }
}

/// The largest part of the window with the proportions of the picture, from its top left corner.
fn part_that_fills(picture: SIZE, window: SIZE) -> RECT {
    let whole = RECT {
        left: 0,
        top: 0,
        right: window.cx,
        bottom: window.cy,
    };
    if picture.cx <= 0 || picture.cy <= 0 || window.cx <= 0 || window.cy <= 0 {
        return whole;
    }
    let (width, height) = (i64::from(picture.cx), i64::from(picture.cy));
    let (window_width, window_height) = (i64::from(window.cx), i64::from(window.cy));
    let part = |length: i64, most: i32| i32::try_from(length).unwrap_or(most).min(most);
    RECT {
        right: part(window_height * width / height, window.cx),
        bottom: part(window_width * height / width, window.cy),
        ..whole
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn size(cx: i32, cy: i32) -> SIZE {
        SIZE { cx, cy }
    }

    #[test]
    fn a_window_with_the_shape_of_its_picture_is_shown_whole() {
        let part = part_that_fills(size(200, 100), size(1600, 800));
        assert_eq!((part.right, part.bottom), (1600, 800));
    }

    #[test]
    fn a_very_wide_window_loses_its_right_side() {
        let part = part_that_fills(size(200, 100), size(3000, 1000));
        assert_eq!((part.left, part.right), (0, 2000));
        assert_eq!((part.top, part.bottom), (0, 1000));
    }

    #[test]
    fn a_very_tall_window_loses_its_bottom() {
        let part = part_that_fills(size(100, 100), size(400, 900));
        assert_eq!((part.right, part.bottom), (400, 400));
    }

    #[test]
    fn an_empty_window_is_left_as_it_is() {
        assert_eq!(part_that_fills(size(100, 100), size(0, 0)), RECT::default());
    }
}
