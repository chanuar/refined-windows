use refined_windows_core::media::Artwork;
use refined_windows_shell::{ClipboardContent, ClipboardPicture};
use windows::ApplicationModel::DataTransfer::{DataPackageView, StandardDataFormats};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::Streams::{
    DataReader, DataWriter, IRandomAccessStream, InMemoryRandomAccessStream,
};
use windows::Win32::Foundation::{E_FAIL, E_OUTOFMEMORY};
use windows::core::{Array, HSTRING, Interface, Param, Result};

use crate::media::decode_with_size;

const LONGEST_LOOK: usize = 10_000;
const LOOK_SIDE: u32 = 1400;
const DPI: f64 = 96.0;
/// Enough for a screenshot of three 4K monitors, or for one of 8K. Each pixel takes four bytes
/// while the picture is read.
const MOST_PIXELS: u64 = 40_000_000;

/// An item that was copied, held by the app itself, because Windows forgets the oldest ones.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct KeptCopy {
    text: Option<String>,
    html: Option<String>,
    rtf: Option<String>,
    png: Option<Vec<u8>>,
}

/// An item as its preview shows it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Look {
    Text(String),
    Picture {
        picture: Artwork,
        width: u32,
        height: u32,
    },
}

impl KeptCopy {
    pub(crate) fn of(content: &DataPackageView) -> Result<Self> {
        let text = text_in(content).ok();
        let html = || Ok(content.GetHtmlFormatAsync()?.join()?.to_string_lossy());
        let rtf = || Ok(content.GetRtfAsync()?.join()?.to_string_lossy());
        let png = match &text {
            Some(_) => None,
            None => Some(as_png(&picture_stream(content)?)?),
        };
        Ok(Self {
            html: only_with(content, &StandardDataFormats::Html()?, html),
            rtf: only_with(content, &StandardDataFormats::Rtf()?, rtf).filter(|rtf| rtf.is_ascii()),
            text,
            png,
        })
    }

    /// Gives it to `write` in every form it has, or only as text.
    pub(crate) fn written_by<T>(
        &self,
        plain: bool,
        write: impl FnOnce(&ClipboardContent<'_>) -> Result<T>,
    ) -> Result<T> {
        if plain && let Some(text) = &self.text {
            return write(&ClipboardContent {
                text: Some(text),
                ..ClipboardContent::default()
            });
        }
        let content = ClipboardContent {
            text: self.text.as_deref(),
            html: self.html.as_deref(),
            rtf: self.rtf.as_deref(),
            picture: None,
        };
        let Some(png) = &self.png else {
            return write(&content);
        };
        let (width, height, pixels) = pixels_of(&stream_of(png)?)?;
        write(&ClipboardContent {
            picture: Some(ClipboardPicture {
                png,
                width,
                height,
                pixels: &pixels,
            }),
            ..content
        })
    }

    pub(crate) fn look(&self) -> Result<Look> {
        match (&self.text, &self.png) {
            (Some(text), _) => Ok(look_of_text(text)),
            (None, Some(png)) => look_of_picture(&stream_of(png)?.cast()?),
            (None, None) => Err(E_FAIL.into()),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        let texts = [&self.text, &self.html, &self.rtf];
        let text = |text: &Option<String>| text.as_ref().map_or(0, String::len);
        texts.into_iter().map(text).sum::<usize>() + self.png.as_ref().map_or(0, Vec::len)
    }

    /// `None` when it is a text.
    pub(crate) fn thumbnail(&self, side: u32) -> Option<Artwork> {
        let stream = stream_of(self.png.as_ref()?).ok()?;
        decode_with_size(&stream, side).ok()?.0
    }

    #[cfg(test)]
    pub(crate) fn of_text(text: &str) -> Self {
        Self {
            text: Some(text.to_owned()),
            html: None,
            rtf: None,
            png: None,
        }
    }
}

pub(crate) fn text_in(content: &DataPackageView) -> Result<String> {
    Ok(content.GetTextAsync()?.join()?.to_string_lossy())
}

pub(crate) fn picture_stream(content: &DataPackageView) -> Result<IRandomAccessStream> {
    let picture = content.GetBitmapAsync()?.join()?;
    picture.OpenReadAsync()?.join()?.cast()
}

pub(crate) fn look_in(content: &DataPackageView) -> Result<Look> {
    if content.Contains(&StandardDataFormats::Text()?)? {
        return text_in(content).map(|text| look_of_text(&text));
    }
    look_of_picture(&picture_stream(content)?)
}

fn look_of_text(text: &str) -> Look {
    let text = text.trim_end().trim_start_matches(['\r', '\n']);
    let mut start: String = text.chars().take(LONGEST_LOOK).collect();
    if start.len() < text.len() {
        start.push('…');
    }
    Look::Text(start)
}

fn look_of_picture(stream: &IRandomAccessStream) -> Result<Look> {
    let (picture, (width, height)) = decode_with_size(stream, LOOK_SIDE)?;
    let picture = picture.ok_or(E_FAIL)?;
    Ok(Look::Picture {
        picture,
        width,
        height,
    })
}

fn only_with(
    content: &DataPackageView,
    format: &HSTRING,
    read: impl FnOnce() -> Result<String>,
) -> Option<String> {
    content.Contains(format).ok()?.then(read)?.ok()
}

fn pixels_of(stream: impl Param<IRandomAccessStream>) -> Result<(u32, u32, Array<u8>)> {
    let decoder = BitmapDecoder::CreateAsync(stream)?.join()?;
    let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err(E_OUTOFMEMORY.into());
    }
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &BitmapTransform::new()?,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?
        .DetachPixelData()?;
    Ok((width, height, pixels))
}

fn as_png(stream: &IRandomAccessStream) -> Result<Vec<u8>> {
    let (width, height, pixels) = pixels_of(stream)?;
    let written = InMemoryRandomAccessStream::new()?;
    let encoder = BitmapEncoder::CreateAsync(BitmapEncoder::PngEncoderId()?, &written)?.join()?;
    encoder.SetPixelData(
        BitmapPixelFormat::Bgra8,
        BitmapAlphaMode::Straight,
        width,
        height,
        DPI,
        DPI,
        &pixels,
    )?;
    encoder.FlushAsync()?.join()?;
    let size = u32::try_from(written.Size()?).map_err(|_| E_FAIL)?;
    let reader = DataReader::CreateDataReader(&written.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut png = vec![0; usize::try_from(size).unwrap_or_default()];
    reader.ReadBytes(&mut png)?;
    Ok(png)
}

fn stream_of(bytes: &[u8]) -> Result<InMemoryRandomAccessStream> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_the_same_after_keeping_it() {
        let bgra = [[10, 20, 30, 255], [40, 50, 60, 255]].concat();
        let written = InMemoryRandomAccessStream::new().expect("a stream");
        let bmp = BitmapEncoder::BmpEncoderId().expect("the format");
        let encoder = BitmapEncoder::CreateAsync(bmp, &written)
            .and_then(|encoder| encoder.join())
            .expect("an encoder");
        encoder
            .SetPixelData(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Ignore,
                2,
                1,
                DPI,
                DPI,
                &bgra,
            )
            .expect("pixels");
        encoder
            .FlushAsync()
            .and_then(|done| done.join())
            .expect("written");
        let png = as_png(&written.cast().expect("a stream")).expect("kept");
        let kept = stream_of(&png).expect("read again");
        let (width, height, pixels) = pixels_of(&kept).expect("pixels");
        assert_eq!((width, height, &pixels[..]), (2, 1, &bgra[..]));
        let copy = KeptCopy {
            text: None,
            html: None,
            rtf: None,
            png: Some(png),
        };
        assert!(copy.thumbnail(1).is_some_and(|small| small.width() == 1));
        let look = copy.look().expect("a picture");
        assert!(matches!(
            look,
            Look::Picture {
                width: 2,
                height: 1,
                ..
            }
        ));
    }

    #[test]
    fn a_text_too_long_to_look_at_says_that_it_goes_on() {
        let Look::Text(text) = look_of_text(&"ñ".repeat(LONGEST_LOOK + 1)) else {
            panic!("a text");
        };
        assert_eq!(text.chars().count(), LONGEST_LOOK + 1);
        assert!(text.ends_with('…'));
        assert_eq!(
            look_of_text("\n  one\ntwo \n"),
            Look::Text("  one\ntwo".to_owned())
        );
    }
}
