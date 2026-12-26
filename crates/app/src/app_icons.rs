use std::collections::HashMap;
use std::sync::Arc;

use refined_windows_core::dock::AppId;
use refined_windows_core::media::Artwork;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, IShellItemImageFactory, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
    SHCreateItemInKnownFolder, SIIGBF_ICONONLY,
};
use windows::core::HSTRING;

use crate::open_windows::AppSource;
use crate::package_logo;

const ICON_PIXELS: i32 = 48;
const BYTES_PER_PIXEL: usize = 4;

#[derive(Default)]
pub(crate) struct AppIcons {
    cache: HashMap<AppId, Option<Artwork>>,
}

impl AppIcons {
    pub(crate) fn icon(&mut self, app: &AppId, source: &AppSource) -> Option<Artwork> {
        self.cache
            .entry(app.clone())
            .or_insert_with(|| load(source))
            .clone()
    }
}

fn load(source: &AppSource) -> Option<Artwork> {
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
    premultiply_if_needed(&mut pixels);
    Artwork::from_premultiplied_bgra(
        u32::try_from(width).ok()?,
        rows,
        Arc::from(pixels.into_boxed_slice()),
    )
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
    fn premultiplied_pixels_are_left_alone() {
        let mut pixels = vec![100, 50, 25, 128, 255, 255, 255, 255];
        premultiply_if_needed(&mut pixels);
        assert_eq!(pixels, vec![100, 50, 25, 128, 255, 255, 255, 255]);
    }
}
