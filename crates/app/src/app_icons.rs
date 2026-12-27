use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::Arc;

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
use crate::open_windows::{self, AppSource};
use crate::package_logo;

const ICON_PIXELS: i32 = 48;
const BYTES_PER_PIXEL: usize = 4;
const ICON_REQUEST_MS: u32 = 100;
const MAX_CLOSED_APP_ICONS: usize = 64;

#[derive(Default)]
pub(crate) struct AppIcons {
    cache: HashMap<AppId, Option<Artwork>>,
    window_cache: HashMap<WindowId, Option<Artwork>>,
    pending_apps: HashSet<AppId>,
    pending_windows: HashSet<WindowId>,
}

impl AppIcons {
    pub(crate) fn icon(
        &mut self,
        app: &AppId,
        source: &AppSource,
        loader: Option<&DockLoader>,
    ) -> Option<Artwork> {
        if let Some(icon) = self.cache.get(app) {
            return icon.clone();
        }
        if self.pending_apps.contains(app) {
            return None;
        }
        if loader
            .is_some_and(|loader| loader.request(Request::AppIcon(app.clone(), source.clone())))
        {
            self.pending_apps.insert(app.clone());
            return None;
        }
        let icon = load(source);
        self.cache.insert(app.clone(), icon.clone());
        icon
    }

    pub(crate) fn window_icon(
        &mut self,
        window: WindowId,
        loader: Option<&DockLoader>,
    ) -> Option<Artwork> {
        if let Some(icon) = self.window_cache.get(&window) {
            return icon.clone();
        }
        if self.pending_windows.contains(&window) {
            return None;
        }
        if loader.is_some_and(|loader| loader.request(Request::WindowIcon(window))) {
            self.pending_windows.insert(window);
            return None;
        }
        let icon = load_window(window);
        self.window_cache.insert(window, icon.clone());
        icon
    }

    pub(crate) fn forget_closed(
        &mut self,
        apps: &HashSet<&AppId>,
        is_open: impl Fn(WindowId) -> bool,
    ) {
        self.window_cache.retain(|window, _| is_open(*window));
        let too_many = self.cache.len() > apps.len() + MAX_CLOSED_APP_ICONS;
        self.cache
            .retain(|app, icon| apps.contains(app) || (icon.is_some() && !too_many));
    }

    pub(crate) fn accept(&mut self, loaded: Loaded) {
        match loaded {
            Loaded::AppIcon(app, icon) => {
                self.pending_apps.remove(&app);
                self.cache.insert(app, icon);
            }
            Loaded::WindowIcon(window, icon) => {
                self.pending_windows.remove(&window);
                self.window_cache.insert(window, icon);
            }
            Loaded::AppName(..)
            | Loaded::Pins(_)
            | Loaded::ImportFailed
            | Loaded::ImportedPins(..)
            | Loaded::KeptPins(..)
            | Loaded::NewPin(_) => {}
        }
    }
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

    fn picture() -> Option<Artwork> {
        Artwork::from_premultiplied_bgra(1, 1, Arc::from([0u8; 4].as_slice()))
    }

    #[test]
    fn closed_windows_and_failed_icons_are_forgotten() {
        let app = |name: &str| AppId::new(name);
        let mut icons = AppIcons::default();
        icons.accept(Loaded::AppIcon(app("open"), None));
        icons.accept(Loaded::AppIcon(app("closed"), picture()));
        icons.accept(Loaded::AppIcon(app("closed without icon"), None));
        icons.accept(Loaded::WindowIcon(WindowId(1), picture()));
        icons.accept(Loaded::WindowIcon(WindowId(2), picture()));
        let open = app("open");
        icons.forget_closed(&HashSet::from([&open]), |window| window == WindowId(1));
        assert_eq!(icons.cache.len(), 2);
        assert!(!icons.cache.contains_key(&app("closed without icon")));
        assert_eq!(
            icons.window_cache.keys().collect::<Vec<_>>(),
            [&WindowId(1)]
        );
    }

    #[test]
    fn many_closed_apps_do_not_keep_their_icons() {
        let mut icons = AppIcons::default();
        for number in 0..=MAX_CLOSED_APP_ICONS {
            icons.accept(Loaded::AppIcon(AppId::new(&number.to_string()), picture()));
        }
        icons.forget_closed(&HashSet::new(), |_| false);
        assert!(icons.cache.is_empty());
    }
}
