use std::fmt;
use std::sync::Arc;
use std::time::Duration;

const BYTES_PER_PIXEL: usize = 4;

#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag mirrors an independent system media control"
)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub app_name: String,
    pub playing: bool,
    pub speed: f64,
    pub position: Option<Duration>,
    pub duration: Option<Duration>,
    pub can_toggle: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub artwork: Option<Artwork>,
}

impl NowPlaying {
    #[must_use]
    pub fn advanced_by(&self, elapsed: Duration) -> Self {
        let mut advanced = self.clone();
        if self.playing {
            advanced.position = self.position.map(|position| {
                let moved = position.saturating_add(played_in(elapsed, self.speed));
                self.duration.map_or(moved, |duration| moved.min(duration))
            });
        }
        advanced
    }
}

pub fn played_in(elapsed: Duration, speed: f64) -> Duration {
    Duration::try_from_secs_f64(elapsed.as_secs_f64() * speed).unwrap_or(elapsed)
}

#[derive(Clone)]
pub struct Artwork {
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
}

impl Artwork {
    pub fn from_premultiplied_bgra(width: u32, height: u32, pixels: Arc<[u8]>) -> Option<Self> {
        let expected = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(BYTES_PER_PIXEL)?;
        (width > 0 && height > 0 && pixels.len() == expected).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub const fn stride(&self) -> u32 {
        self.width * 4
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

impl PartialEq for Artwork {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && Arc::ptr_eq(&self.pixels, &other.pixels)
    }
}

impl fmt::Debug for Artwork {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Artwork")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.pixels.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaCommand {
    TogglePlayPause,
    Next,
    Previous,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(count: usize) -> Arc<[u8]> {
        vec![0; count].into()
    }

    fn song(playing: bool) -> NowPlaying {
        NowPlaying {
            title: "Song".to_owned(),
            artist: "Band".to_owned(),
            app_name: "Player".to_owned(),
            playing,
            speed: 1.0,
            position: Some(Duration::from_secs(100)),
            duration: Some(Duration::from_secs(120)),
            can_toggle: true,
            can_next: true,
            can_previous: false,
            artwork: None,
        }
    }

    #[test]
    fn artwork_needs_four_bytes_per_pixel() {
        assert!(Artwork::from_premultiplied_bgra(2, 3, pixels(24)).is_some());
        assert!(Artwork::from_premultiplied_bgra(2, 3, pixels(23)).is_none());
        assert!(Artwork::from_premultiplied_bgra(0, 3, pixels(0)).is_none());
    }

    #[test]
    fn artwork_reports_its_size_and_stride() {
        let artwork = Artwork::from_premultiplied_bgra(5, 2, pixels(40)).unwrap();
        assert_eq!((artwork.width(), artwork.height()), (5, 2));
        assert_eq!(artwork.stride(), 20);
        assert_eq!(artwork.pixels().len(), 40);
    }

    #[test]
    fn artwork_is_equal_only_when_it_shares_the_same_pixels() {
        let shared = pixels(16);
        let first = Artwork::from_premultiplied_bgra(2, 2, Arc::clone(&shared)).unwrap();
        let same = Artwork::from_premultiplied_bgra(2, 2, shared).unwrap();
        let copy = Artwork::from_premultiplied_bgra(2, 2, pixels(16)).unwrap();
        assert_eq!(first, same);
        assert_ne!(first, copy);
    }

    #[test]
    fn artwork_debug_leaves_out_the_pixels() {
        let artwork = Artwork::from_premultiplied_bgra(1, 1, pixels(4)).unwrap();
        assert_eq!(
            format!("{artwork:?}"),
            "Artwork { width: 1, height: 1, bytes: 4 }"
        );
    }

    #[test]
    fn a_playing_song_advances_up_to_its_end() {
        let advanced = song(true).advanced_by(Duration::from_secs(5));
        assert_eq!(advanced.position, Some(Duration::from_secs(105)));
        let finished = song(true).advanced_by(Duration::from_secs(60));
        assert_eq!(finished.position, Some(Duration::from_secs(120)));
    }

    #[test]
    fn a_song_at_another_speed_advances_at_that_speed() {
        let faster = NowPlaying {
            speed: 1.5,
            ..song(true)
        };
        let advanced = faster.advanced_by(Duration::from_secs(4));
        assert_eq!(advanced.position, Some(Duration::from_secs(106)));
    }

    #[test]
    fn a_paused_song_keeps_its_position() {
        let advanced = song(false).advanced_by(Duration::from_secs(5));
        assert_eq!(advanced.position, Some(Duration::from_secs(100)));
    }
}
