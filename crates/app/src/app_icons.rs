use std::collections::HashSet;
use std::ffi::c_void;
use std::hash::Hash;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use refined_windows_core::dock::{AppId, WindowId};
use refined_windows_core::media::Artwork;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, IShellItemImageFactory, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
    SHCreateItemInKnownFolder, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GCLP_HICON, GCLP_HICONSM, GET_CLASS_LONG_INDEX, GetClassLongPtrW, GetIconInfo, HICON, ICON_BIG,
    ICON_SMALL2, ICONINFO, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_GETICON,
};
use windows::core::HSTRING;

use crate::dock_loader::{DockLoader, Loaded, Request};
use crate::icon_cache::IconCache;
use crate::open_windows::{self, AppSource};
use crate::package_logo;

const ICON_PIXELS: i32 = 48;
const BYTES_PER_PIXEL: usize = 4;
const ICON_REQUEST_MS: u32 = 100;
const MAX_CLOSED_APP_ICONS: usize = 64;

#[derive(Default)]
pub(crate) struct AppIcons {
    apps: IconCache<AppId>,
    windows: IconCache<WindowId>,
}

impl AppIcons {
    pub(crate) fn icon(
        &mut self,
        app: &AppId,
        source: &AppSource,
        loader: Option<&DockLoader>,
    ) -> Option<Artwork> {
        let request = || Request::AppIcon(app.clone(), source.clone());
        find(&mut self.apps, app, loader, request, || load(source))
    }

    pub(crate) fn window_icon(
        &mut self,
        window: WindowId,
        loader: Option<&DockLoader>,
    ) -> Option<Artwork> {
        let request = || Request::WindowIcon(window);
        find(&mut self.windows, &window, loader, request, || {
            load_window(window)
        })
    }

    pub(crate) fn forget_closed(
        &mut self,
        apps: &HashSet<&AppId>,
        is_open: impl Fn(WindowId) -> bool,
    ) {
        self.windows.forget(|window| is_open(*window), 0);
        self.apps
            .forget(|app| apps.contains(app), MAX_CLOSED_APP_ICONS);
    }

    pub(crate) fn accept(&mut self, loaded: Loaded) {
        let now = Instant::now();
        match loaded {
            Loaded::AppIcon(app, icon) => self.apps.answered(app, icon, now),
            Loaded::WindowIcon(window, icon) => self.windows.answered(window, icon, now),
            Loaded::AppName(..)
            | Loaded::Pins(_)
            | Loaded::ImportFailed
            | Loaded::ImportedPins(..)
            | Loaded::KeptPins(..)
            | Loaded::NewPin(_) => {}
        }
    }
}

fn find<K: Eq + Hash + Clone>(
    icons: &mut IconCache<K>,
    key: &K,
    loader: Option<&DockLoader>,
    request: impl Fn() -> Request,
    load_here: impl Fn() -> Option<Artwork>,
) -> Option<Artwork> {
    let now = Instant::now();
    if icons.should_load(key, now) {
        if loader.is_some_and(|loader| loader.request(request())) {
            icons.asked(key.clone());
        } else {
            icons.answered(key.clone(), load_here(), now);
        }
    }
    icons.get(key)
}

pub(crate) fn load_window(window: WindowId) -> Option<Artwork> {
    icon_of_window(open_windows::window_of(window))
}

fn icon_of_window(window: HWND) -> Option<Artwork> {
    let icon = requested_icon(window, ICON_BIG)
        .or_else(|| requested_icon(window, ICON_SMALL2))
        .or_else(|| class_icon(window, GCLP_HICON))
        .or_else(|| class_icon(window, GCLP_HICONSM))?;
    artwork_from_icon(icon)
}

fn requested_icon(window: HWND, size: u32) -> Option<HICON> {
    let mut icon = 0usize;
    // SAFETY: WM_GETICON carries no pointers; the timeout keeps a hung window from blocking, and
    // `icon` is a valid out pointer for the result.
    let answered = unsafe {
        SendMessageTimeoutW(
            window,
            WM_GETICON,
            WPARAM(usize::try_from(size).unwrap_or_default()),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            ICON_REQUEST_MS,
            Some(&raw mut icon),
        )
    };
    (answered.0 != 0 && icon != 0).then_some(HICON(icon as *mut c_void))
}

fn class_icon(window: HWND, index: GET_CLASS_LONG_INDEX) -> Option<HICON> {
    // SAFETY: GetClassLongPtrW only reads from the handle; a closed window returns zero.
    let icon = unsafe { GetClassLongPtrW(window, index) };
    (icon != 0).then_some(HICON(icon as *mut c_void))
}

fn artwork_from_icon(icon: HICON) -> Option<Artwork> {
    let mut info = ICONINFO::default();
    // SAFETY: `icon` is a handle the window or its class owns; `info` is a valid out pointer and
    // the bitmaps it receives are deleted below.
    unsafe { GetIconInfo(icon, &raw mut info) }.ok()?;
    let color = (!info.hbmColor.is_invalid())
        .then(|| pixels_of(info.hbmColor))
        .flatten();
    let mask = (!info.hbmMask.is_invalid())
        .then(|| pixels_of(info.hbmMask))
        .flatten();
    for bitmap in [info.hbmColor, info.hbmMask] {
        if !bitmap.is_invalid() {
            // SAFETY: GetIconInfo created these copies for this call and they are not used again.
            let _deleted = unsafe { DeleteObject(HGDIOBJ(bitmap.0)) };
        }
    }
    let (width, height, mut pixels) = color?;
    if let Some((_, _, mask)) = mask.filter(|_| {
        pixels
            .as_chunks::<BYTES_PER_PIXEL>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 0)
    }) {
        apply_mask(&mut pixels, &mask);
    }
    premultiply_if_needed(&mut pixels);
    Artwork::from_premultiplied_bgra(width, height, Arc::from(pixels.into_boxed_slice()))
}

fn apply_mask(pixels: &mut [u8], mask: &[u8]) {
    let masks = mask.as_chunks::<BYTES_PER_PIXEL>().0;
    for (pixel, mask) in pixels
        .as_chunks_mut::<BYTES_PER_PIXEL>()
        .0
        .iter_mut()
        .zip(masks)
    {
        pixel[3] = if mask[0] == 0 { u8::MAX } else { 0 };
    }
}

pub(crate) fn load(source: &AppSource) -> Option<Artwork> {
    let pixels = u32::try_from(ICON_PIXELS).unwrap_or(48);
    let store_logo = source
        .user_model_id
        .as_deref()
        .and_then(|id| package_logo::unplated(id, pixels))
        .or_else(|| {
            source
                .executable
                .as_deref()
                .and_then(|path| package_logo::unplated_for_executable(path, pixels))
        });
    if store_logo.is_some() {
        return store_logo;
    }
    source
        .user_model_id
        .as_deref()
        .and_then(factory_for_app)
        .or_else(|| {
            source
                .executable
                .as_deref()
                .and_then(|path| path.to_str())
                .and_then(factory_for_file)
        })
        .and_then(|factory| render(&factory))
}

pub(crate) fn load_file(path: &Path) -> Option<Artwork> {
    render(&factory_for_file(path.to_str()?)?)
}

pub(crate) fn is_installed(user_model_id: &str) -> bool {
    factory_for_app(user_model_id).is_some()
}

fn factory_for_app(user_model_id: &str) -> Option<IShellItemImageFactory> {
    let folder = FOLDERID_AppsFolder;
    // SAFETY: the folder id is a static GUID and the item name outlives the call.
    unsafe {
        SHCreateItemInKnownFolder(
            &raw const folder,
            KF_FLAG_DEFAULT,
            &HSTRING::from(user_model_id),
        )
    }
    .ok()
}

fn factory_for_file(path: &str) -> Option<IShellItemImageFactory> {
    // SAFETY: the path outlives the call and no bind context is passed.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()
}

fn render(factory: &IShellItemImageFactory) -> Option<Artwork> {
    let size = SIZE {
        cx: ICON_PIXELS,
        cy: ICON_PIXELS,
    };
    // SAFETY: the factory is a live shell item; the returned bitmap is deleted below.
    let bitmap = unsafe { factory.GetImage(size, SIIGBF_ICONONLY) }.ok()?;
    let artwork = artwork_from(bitmap);
    // SAFETY: the bitmap was created for this call and is not used afterwards.
    let _deleted = unsafe { DeleteObject(HGDIOBJ(bitmap.0)) };
    artwork
}

fn artwork_from(bitmap: HBITMAP) -> Option<Artwork> {
    let (width, height, mut pixels) = pixels_of(bitmap)?;
    premultiply_if_needed(&mut pixels);
    Artwork::from_premultiplied_bgra(width, height, Arc::from(pixels.into_boxed_slice()))
}

fn pixels_of(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut description = BITMAP::default();
    // SAFETY: `description` is a BITMAP and its exact size is passed.
    let read = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            i32::try_from(size_of::<BITMAP>()).ok()?,
            Some((&raw mut description).cast()),
        )
    };
    if read == 0 {
        return None;
    }
    let width = description.bmWidth;
    let height = description.bmHeight.abs();
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let rows = u32::try_from(height).ok()?;
    let mut pixels =
        vec![0u8; usize::try_from(width).ok()? * usize::try_from(height).ok()? * BYTES_PER_PIXEL];
    // SAFETY: a memory DC compatible with the screen needs no window; it is deleted below.
    let context = unsafe { CreateCompatibleDC(None) };
    // SAFETY: `pixels` holds `rows` top-down rows of 32-bit pixels as `info` describes.
    let copied = unsafe {
        GetDIBits(
            context,
            bitmap,
            0,
            rows,
            Some(pixels.as_mut_ptr().cast()),
            &raw mut info,
            DIB_RGB_COLORS,
        )
    };
    // SAFETY: the DC was created above and is not used afterwards.
    let _deleted = unsafe { DeleteDC(context) };
    if copied == 0 {
        return None;
    }
    Some((u32::try_from(width).ok()?, rows, pixels))
}

fn premultiply_if_needed(pixels: &mut [u8]) {
    let straight = pixels
        .as_chunks::<BYTES_PER_PIXEL>()
        .0
        .iter()
        .any(|pixel| pixel[..3].iter().any(|&channel| channel > pixel[3]));
    if !straight {
        return;
    }
    for pixel in pixels.as_chunks_mut::<BYTES_PER_PIXEL>().0 {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = u8::try_from((u16::from(*channel) * alpha + 127) / 255).unwrap_or(u8::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_alpha_is_premultiplied() {
        let mut pixels = vec![200, 100, 50, 128, 0, 0, 0, 0];
        premultiply_if_needed(&mut pixels);
        assert_eq!(pixels, vec![100, 50, 25, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn the_icon_mask_sets_the_alpha() {
        let mut pixels = vec![10, 20, 30, 0, 40, 50, 60, 0];
        apply_mask(&mut pixels, &[0, 0, 0, 0, 255, 255, 255, 0]);
        assert_eq!(pixels, vec![10, 20, 30, 255, 40, 50, 60, 0]);
    }

    #[test]
    fn premultiplied_pixels_are_left_alone() {
        let mut pixels = vec![100, 50, 25, 128, 255, 255, 255, 255];
        premultiply_if_needed(&mut pixels);
        assert_eq!(pixels, vec![100, 50, 25, 128, 255, 255, 255, 255]);
    }
}
