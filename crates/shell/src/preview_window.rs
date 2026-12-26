use std::ffi::c_void;

use windows::Win32::Foundation::{HINSTANCE, HWND, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::core::{BOOL, Result};

use refined_windows_core::dock::{DockPreview, Thumbnail};
use refined_windows_core::layout::{Dpi, Rect};
use refined_windows_core::scene::{Action, Area};

use crate::appearance::Look;
use crate::glass::{Glass, PillShape, STANDARD_DPI};
use crate::pill_window::PillWindow;
use crate::presenter::PillView;

const PREVIEW_NAME: &str = "Vista previa";

pub(crate) struct PreviewWindow {
    window: PillWindow,
    thumbnails: Vec<LiveThumbnail>,
    shown: Option<(DockPreview, Rect)>,
}

impl PreviewWindow {
    pub(crate) fn create(instance: HINSTANCE, owner: HWND, glass: &Glass) -> Result<Self> {
        let mut window = PillWindow::create(instance, owner, glass)?;
        window.set_shape(PillShape::Card)?;
        Ok(Self {
            window,
            thumbnails: Vec::new(),
            shown: None,
        })
    }

    pub(crate) fn show(&mut self, glass: &Glass, preview: DockPreview, rect: Rect, dpi: Dpi) {
        if self
            .shown
            .as_ref()
            .is_some_and(|(shown, at)| *shown == preview && *at == rect)
        {
            return;
        }
        self.thumbnails.clear();
        self.window.set_view(Some(&PillView {
            scene: preview.scene.clone(),
            name: PREVIEW_NAME.to_owned(),
        }));
        self.window.show_at(glass, rect, dpi);
        let origin = self.window.scene_origin().unwrap_or_default();
        let scale = f32::from(u16::try_from(dpi.value()).unwrap_or(u16::MAX)) / STANDARD_DPI;
        self.thumbnails = preview
            .thumbnails
            .iter()
            .filter_map(|thumbnail| {
                LiveThumbnail::register(self.window.hwnd(), thumbnail, origin, scale)
            })
            .collect();
        self.shown = Some((preview, rect));
    }

    pub(crate) fn hide(&mut self) {
        self.thumbnails.clear();
        self.window.hide();
        self.shown = None;
    }

    pub(crate) fn anchor(&self) -> Option<Area> {
        self.shown.as_ref().map(|(preview, _)| preview.anchor)
    }

    pub(crate) fn sent(&self, wparam: WPARAM) -> bool {
        self.window.sent(wparam)
    }

    pub(crate) fn action_at(&self, client: (i32, i32)) -> Option<Action> {
        self.window.action_at(client)
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        self.window.apply_look(glass, look)
    }
}

struct LiveThumbnail(isize);

impl LiveThumbnail {
    fn register(
        destination: HWND,
        thumbnail: &Thumbnail,
        origin: (f32, f32),
        scale: f32,
    ) -> Option<Self> {
        let source = HWND(usize::try_from(thumbnail.window.0).ok()? as *mut c_void);
        // SAFETY: both handles are top-level windows; a closed source window makes the call fail.
        let handle = unsafe { DwmRegisterThumbnail(destination, source) }.ok()?;
        let live = Self(handle);
        // SAFETY: `handle` was registered above and is unregistered when `live` drops.
        let size = unsafe { DwmQueryThumbnailSourceSize(handle) }.ok()?;
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: fitted(pixels_of(thumbnail.area, origin, scale), size),
            opacity: u8::MAX,
            fVisible: BOOL::from(true),
            fSourceClientAreaOnly: BOOL::from(false),
            ..Default::default()
        };
        // SAFETY: `handle` is live and `properties` outlives the call.
        unsafe { DwmUpdateThumbnailProperties(handle, &raw const properties) }.ok()?;
        Some(live)
    }
}

impl Drop for LiveThumbnail {
    fn drop(&mut self) {
        // SAFETY: the handle came from DwmRegisterThumbnail and is unregistered only here.
        let _unregistered = unsafe { DwmUnregisterThumbnail(self.0) };
    }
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
