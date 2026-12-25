#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn width(self) -> i32 {
        self.right - self.left
    }

    pub const fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub const fn center_x(self) -> i32 {
        self.left + self.width() / 2
    }

    pub const fn contains(self, other: Self) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dpi(u32);

impl Dpi {
    pub const STANDARD: Self = Self(96);

    pub const fn new(dots_per_inch: u32) -> Self {
        Self(dots_per_inch)
    }

    pub const fn value(self) -> u32 {
        self.0
    }

    pub fn to_pixels(self, device_independent: u32) -> i32 {
        let scaled = (u64::from(device_independent) * u64::from(self.0) + 48) / 96;
        i32::try_from(scaled).unwrap_or(i32::MAX)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PillRequest {
    pub width: u32,
    pub priority: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandSpacing {
    pub edge_margin: u32,
    pub gap: u32,
    pub vertical_inset: u32,
    pub reserved_center_width: u32,
}

impl BandSpacing {
    pub const DEFAULT: Self = Self {
        edge_margin: 12,
        gap: 8,
        vertical_inset: 6,
        reserved_center_width: 720,
    };
}

pub fn place_pills(
    band: Rect,
    dpi: Dpi,
    spacing: BandSpacing,
    pills: &[PillRequest],
) -> Vec<Option<Rect>> {
    let start = band.left + dpi.to_pixels(spacing.edge_margin);
    let limit = band.center_x() - dpi.to_pixels(spacing.reserved_center_width) / 2;
    let gap = dpi.to_pixels(spacing.gap);
    let inset = dpi.to_pixels(spacing.vertical_inset);
    let top = band.top + inset;
    let bottom = band.bottom - inset;

    let widths: Vec<i32> = pills.iter().map(|pill| dpi.to_pixels(pill.width)).collect();
    let shown = pills_that_fit(pills, &widths, gap, limit - start);

    let mut left = start;
    widths
        .iter()
        .zip(shown)
        .map(|(&width, is_shown)| {
            is_shown.then(|| {
                let rect = Rect {
                    left,
                    top,
                    right: left + width,
                    bottom,
                };
                left = rect.right + gap;
                rect
            })
        })
        .collect()
}

fn pills_that_fit(pills: &[PillRequest], widths: &[i32], gap: i32, available: i32) -> Vec<bool> {
    let mut shown = vec![true; pills.len()];
    let mut by_priority: Vec<usize> = (0..pills.len()).collect();
    by_priority.sort_by_key(|&index| (pills[index].priority, std::cmp::Reverse(index)));

    for index in by_priority {
        if total_width(widths, &shown, gap) <= available {
            break;
        }
        shown[index] = false;
    }
    shown
}

fn total_width(widths: &[i32], shown: &[bool], gap: i32) -> i32 {
    let visible: Vec<i32> = widths
        .iter()
        .zip(shown)
        .filter_map(|(&width, &is_shown)| is_shown.then_some(width))
        .collect();
    let gaps = i32::try_from(visible.len().saturating_sub(1)).unwrap_or(i32::MAX);
    visible.iter().sum::<i32>() + gap * gaps
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAND_1440P: Rect = Rect {
        left: 0,
        top: 1392,
        right: 2560,
        bottom: 1440,
    };

    fn pill(width: u32, priority: u8) -> PillRequest {
        PillRequest { width, priority }
    }

    #[test]
    fn dpi_scales_device_independent_pixels() {
        assert_eq!(Dpi::STANDARD.to_pixels(100), 100);
        assert_eq!(Dpi::new(120).to_pixels(100), 125);
        assert_eq!(Dpi::new(144).to_pixels(36), 54);
    }

    #[test]
    fn dpi_rounds_to_the_nearest_pixel() {
        assert_eq!(Dpi::new(120).to_pixels(6), 8);
        assert_eq!(Dpi::new(120).to_pixels(5), 6);
    }

    #[test]
    fn pills_line_up_from_the_left_edge_with_a_gap() {
        let placed = place_pills(
            BAND_1440P,
            Dpi::STANDARD,
            BandSpacing::DEFAULT,
            &[pill(120, 2), pill(200, 1)],
        );
        assert_eq!(
            placed,
            vec![
                Some(Rect {
                    left: 12,
                    top: 1398,
                    right: 132,
                    bottom: 1434
                }),
                Some(Rect {
                    left: 140,
                    top: 1398,
                    right: 340,
                    bottom: 1434
                }),
            ]
        );
    }

    #[test]
    fn pills_are_centered_vertically_in_the_band() {
        let placed = place_pills(
            BAND_1440P,
            Dpi::STANDARD,
            BandSpacing::DEFAULT,
            &[pill(120, 1)],
        );
        let rect = placed[0].expect("fits");
        assert_eq!(rect.top - BAND_1440P.top, BAND_1440P.bottom - rect.bottom);
    }

    #[test]
    fn everything_scales_with_dpi() {
        let band = Rect {
            left: 0,
            top: 1380,
            right: 2560,
            bottom: 1440,
        };
        let placed = place_pills(band, Dpi::new(120), BandSpacing::DEFAULT, &[pill(120, 1)]);
        assert_eq!(
            placed[0],
            Some(Rect {
                left: 15,
                top: 1388,
                right: 165,
                bottom: 1432
            })
        );
    }

    #[test]
    fn the_lowest_priority_pill_is_hidden_first_and_the_rest_close_the_gap() {
        let band = Rect {
            left: 0,
            top: 1032,
            right: 1200,
            bottom: 1080,
        };
        let placed = place_pills(
            band,
            Dpi::STANDARD,
            BandSpacing::DEFAULT,
            &[pill(100, 3), pill(100, 1), pill(100, 2)],
        );
        assert!(placed[0].is_some());
        assert_eq!(placed[1], None);
        assert_eq!(
            placed[2].map(|rect| rect.left),
            placed[0].map(|rect| rect.right + 8)
        );
    }

    #[test]
    fn equal_priorities_drop_the_rightmost_first() {
        let band = Rect {
            left: 0,
            top: 1032,
            right: 1200,
            bottom: 1080,
        };
        let placed = place_pills(
            band,
            Dpi::STANDARD,
            BandSpacing::DEFAULT,
            &[pill(100, 1), pill(100, 1), pill(100, 1)],
        );
        assert_eq!(
            placed.iter().map(Option::is_some).collect::<Vec<_>>(),
            vec![true, true, false]
        );
    }

    #[test]
    fn nothing_is_shown_when_no_pill_fits() {
        let band = Rect {
            left: 0,
            top: 0,
            right: 800,
            bottom: 48,
        };
        let placed = place_pills(band, Dpi::STANDARD, BandSpacing::DEFAULT, &[pill(100, 1)]);
        assert_eq!(placed, vec![None]);
    }

    #[test]
    fn pills_follow_a_band_that_does_not_start_at_zero() {
        let band = Rect {
            left: -1920,
            top: 1032,
            right: 0,
            bottom: 1080,
        };
        let placed = place_pills(band, Dpi::STANDARD, BandSpacing::DEFAULT, &[pill(100, 1)]);
        assert_eq!(placed[0].map(|rect| rect.left), Some(-1908));
    }
}
