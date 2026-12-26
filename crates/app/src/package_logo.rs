use std::path::{Path, PathBuf};
use std::sync::Arc;

use refined_windows_core::media::Artwork;
use windows::Data::Xml::Dom::{XmlDocument, XmlElement};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Management::Deployment::PackageManager;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::core::{HSTRING, Interface, Result};

const TARGET_SIZES: [u32; 15] = [16, 20, 24, 30, 32, 36, 40, 44, 48, 60, 64, 72, 80, 96, 256];
const MANIFEST: &str = "AppxManifest.xml";
const PACKAGES_FOLDER: &str = "WindowsApps";
const LOGO_ATTRIBUTE: &str = "Square44x44Logo";
const BYTE_ORDER_MARK: char = '\u{feff}';

enum Entry<'a> {
    Id(&'a str),
    Executable(String),
}

pub(crate) fn unplated(user_model_id: &str, pixels: u32) -> Option<Artwork> {
    let (family, app_id) = user_model_id.split_once('!')?;
    let folder = installed_folder(family)?;
    logo_from(&folder, &Entry::Id(app_id), pixels)
}

pub(crate) fn unplated_for_executable(executable: &Path, pixels: u32) -> Option<Artwork> {
    let folder = package_folder_of(executable)?;
    let relative = executable.strip_prefix(&folder).ok()?.to_str()?.to_owned();
    logo_from(&folder, &Entry::Executable(relative), pixels)
}

fn package_folder_of(executable: &Path) -> Option<PathBuf> {
    executable
        .ancestors()
        .find(|folder| {
            folder
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name.eq_ignore_ascii_case(PACKAGES_FOLDER))
        })
        .map(Path::to_path_buf)
}

fn logo_from(folder: &Path, entry: &Entry<'_>, pixels: u32) -> Option<Artwork> {
    let logo = logo_in_manifest(&folder.join(MANIFEST), entry)?;
    candidates(&logo, pixels)
        .into_iter()
        .map(|relative| folder.join(relative))
        .find(|path| path.is_file())
        .and_then(|path| decode(&path, pixels).ok())
}

fn installed_folder(family: &str) -> Option<PathBuf> {
    let manager = PackageManager::new().ok()?;
    let packages = manager
        .FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(family))
        .ok()?;
    let package = packages.First().ok()?.Current().ok()?;
    Some(PathBuf::from(
        package.InstalledPath().ok()?.to_string_lossy(),
    ))
}

fn logo_in_manifest(manifest: &Path, entry: &Entry<'_>) -> Option<String> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let document = XmlDocument::new().ok()?;
    document
        .LoadXml(&HSTRING::from(text.trim_start_matches(BYTE_ORDER_MARK)))
        .ok()?;
    let applications = document
        .GetElementsByTagName(&HSTRING::from("Application"))
        .ok()?;
    for index in 0..applications.Length().ok()? {
        let Some(application) = applications
            .Item(index)
            .ok()
            .and_then(|node| node.cast::<XmlElement>().ok())
        else {
            continue;
        };
        if !matches_entry(&application, entry) {
            continue;
        }
        let children = application.ChildNodes().ok()?;
        for child in 0..children.Length().ok()? {
            let Some(element) = children
                .Item(child)
                .ok()
                .and_then(|node| node.cast::<XmlElement>().ok())
            else {
                continue;
            };
            let is_visual = element
                .TagName()
                .is_ok_and(|name| name.to_string_lossy().ends_with("VisualElements"));
            if is_visual {
                let logo = element
                    .GetAttribute(&HSTRING::from(LOGO_ATTRIBUTE))
                    .ok()?
                    .to_string_lossy();
                return (!logo.is_empty()).then_some(logo);
            }
        }
    }
    None
}

fn matches_entry(application: &XmlElement, entry: &Entry<'_>) -> bool {
    match entry {
        Entry::Id(id) => application
            .GetAttribute(&HSTRING::from("Id"))
            .is_ok_and(|value| value == *id),
        Entry::Executable(relative) => application
            .GetAttribute(&HSTRING::from("Executable"))
            .is_ok_and(|value| same_relative_path(&value.to_string_lossy(), relative)),
    }
}

fn same_relative_path(left: &str, right: &str) -> bool {
    left.replace('/', "\\")
        .eq_ignore_ascii_case(&right.replace('/', "\\"))
}

fn candidates(logo: &str, pixels: u32) -> Vec<String> {
    let logo = logo.replace('\\', "/");
    let (stem, extension) = logo.rsplit_once('.').unwrap_or((logo.as_str(), "png"));
    let larger = TARGET_SIZES.iter().filter(|&&size| size >= pixels);
    let smaller = TARGET_SIZES.iter().rev().filter(|&&size| size < pixels);
    larger
        .chain(smaller)
        .map(|size| format!("{stem}.targetsize-{size}_altform-unplated.{extension}"))
        .collect()
}

fn decode(path: &Path, pixels: u32) -> Result<Artwork> {
    let bytes = std::fs::read(path).map_err(windows::core::Error::from)?;
    decode_image(&bytes, Some(pixels))
}

pub(crate) fn decode_image(bytes: &[u8], side: Option<u32>) -> Result<Artwork> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let transform = BitmapTransform::new()?;
    let (width, height) = match side {
        Some(side) => (side, side),
        None => (decoder.PixelWidth()?, decoder.PixelHeight()?),
    };
    transform.SetScaledWidth(width)?;
    transform.SetScaledHeight(height)?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let data = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?
        .DetachPixelData()?;
    Artwork::from_premultiplied_bgra(width, height, Arc::from(data.to_vec().into_boxed_slice()))
        .ok_or_else(windows::core::Error::empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_larger_unplated_size_comes_first() {
        let found = candidates("assets/Square44x44Logo.png", 48);
        assert_eq!(
            found[0],
            "assets/Square44x44Logo.targetsize-48_altform-unplated.png"
        );
        assert_eq!(
            found[1],
            "assets/Square44x44Logo.targetsize-60_altform-unplated.png"
        );
        assert_eq!(
            found.last().map(String::as_str),
            Some("assets/Square44x44Logo.targetsize-16_altform-unplated.png")
        );
    }

    #[test]
    fn smaller_sizes_follow_the_larger_ones() {
        let found = candidates(r"Images\Logo.png", 100);
        assert_eq!(found[0], "Images/Logo.targetsize-256_altform-unplated.png");
        assert_eq!(found[1], "Images/Logo.targetsize-96_altform-unplated.png");
        assert_eq!(found.len(), TARGET_SIZES.len());
    }

    #[test]
    fn a_store_executable_maps_to_its_package_folder() {
        let executable =
            Path::new(r"C:\Program Files\WindowsApps\Vendor.App_1.0.0.0_x64__abc\app\App.exe");
        assert_eq!(
            package_folder_of(executable),
            Some(PathBuf::from(
                r"C:\Program Files\WindowsApps\Vendor.App_1.0.0.0_x64__abc"
            ))
        );
        assert_eq!(
            package_folder_of(Path::new(r"C:\Program Files\Tool\tool.exe")),
            None
        );
    }

    #[test]
    fn executable_paths_match_with_either_slash_and_any_case() {
        assert!(same_relative_path("app/ChatGPT.exe", r"app\chatgpt.EXE"));
        assert!(!same_relative_path("app/Other.exe", r"app\ChatGPT.exe"));
    }

    #[test]
    #[ignore = "needs a Store app installed for the current user"]
    fn a_store_app_logo_is_found() {
        assert!(unplated("OpenAI.Codex_2p2nqsd0c76g0!App", 48).is_some());
    }
}
