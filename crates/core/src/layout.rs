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

    pub const fn overlaps(self, other: Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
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

    pub fn from_pixels(self, pixels: i32) -> u32 {
        let pixels = u64::from(u32::try_from(pixels).unwrap_or_default());
        u32::try_from(pixels * 96 / u64::from(self.0.max(1))).unwrap_or(u32::MAX)
    }

    #[must_use]
    pub fn enlarged(self, percent: u32) -> Self {
        let scaled = u64::from(self.0) * u64::from(percent) / 100;
        Self(u32::try_from(scaled).unwrap_or(self.0))
    }

    #[must_use]
    pub fn shrunk_to_fit(self, device_independent: u32, available: i32) -> Self {
        if self.to_pixels(device_independent) <= available {
            return self;
        }
        let available = u64::from(u32::try_from(available).unwrap_or_default());
        let fitting = available * 96 / u64::from(device_independent.max(1));
        Self(u32::try_from(fitting).unwrap_or(self.0).max(1))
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
        vertical_inset: 3,
        reserved_center_width: 720,
    };

    #[must_use]
    pub fn leaving_center(self, dock_width: u32) -> Self {
        Self {
            reserved_center_width: dock_width + self.gap * 4,
            ..self
        }
    }
}

pub fn room_in_center(band: Rect, dpi: Dpi, spacing: BandSpacing, end_width: u32) -> u32 {
    let taken = dpi.to_pixels(spacing.edge_margin + end_width + spacing.gap);
    dpi.from_pixels((band.right - taken - band.center_x()) * 2)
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

/// As wide on both sides of the middle, so the middle stays where it is with every width.
pub fn centered_in_band(band: Rect, dpi: Dpi, spacing: BandSpacing, width: u32) -> Rect {
    let half = (dpi.to_pixels(width) + 1) / 2;
    let inset = dpi.to_pixels(spacing.vertical_inset);
    let middle = band.center_x();
    Rect {
        left: middle - half,
        top: band.top + inset,
        right: middle + half,
        bottom: band.bottom - inset,
    }
}

pub fn at_band_end(band: Rect, dpi: Dpi, spacing: BandSpacing, width: u32) -> Rect {
    let right = band.right - dpi.to_pixels(spacing.edge_margin);
    let inset = dpi.to_pixels(spacing.vertical_inset);
    Rect {
        left: right - dpi.to_pixels(width),
        top: band.top + inset,
        right,
        bottom: band.bottom - inset,
    }
}

pub fn touches_band(window: Rect, band: Rect) -> bool {
    window.width() > 0
        && window.height() > 0
        && window.left < band.right
        && window.right > band.left
        && window.top < band.top
        && window.bottom >= band.top
}

const POPUP_GAP: u32 = 8;
const POPUP_MARGIN: u32 = 8;

pub fn popup_dpi(band: Rect, dpi: Dpi, width: u32) -> Dpi {
    dpi.shrunk_to_fit(width + POPUP_MARGIN * 2, band.width())
}

pub fn above_band(band: Rect, dpi: Dpi, center_x: i32, width: u32, height: u32) -> Rect {
    let width = dpi.to_pixels(width);
    let height = dpi.to_pixels(height);
    let margin = dpi.to_pixels(POPUP_MARGIN);
    let lowest_left = band.left + margin;
    let highest_left = (band.right - margin - width).max(lowest_left);
    let left = (center_x - width / 2).clamp(lowest_left, highest_left);
    let bottom = band.top - dpi.to_pixels(POPUP_GAP);
    Rect {
        left,
        top: bottom - height,
        right: left + width,
        bottom,
    }
}

/// The side of a line of text where a panel goes, so the line stays in sight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// With the height of its lower edge.
    Above(i32),
    /// With the height of its upper edge.
    Below(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BesideText {
    pub side: Side,
    pub room: i32,
    /// The part of the screen it never leaves.
    pub free: Rect,
}

impl BesideText {
    pub fn top_of(&self, height: i32) -> i32 {
        let top = match self.side {
            Side::Above(bottom) => bottom - height,
            Side::Below(top) => top,
        };
        top.min(self.free.bottom - height).max(self.free.top)
    }

    /// Where the user leaves it, away from any line. Its upper edge stays there.
    pub fn left_at(top: i32, height: i32, free: Rect) -> Self {
        let wanted = Self {
            side: Side::Below(top),
            room: free.height(),
            free,
        };
        Self {
            side: Side::Below(wanted.top_of(height)),
            ..wanted
        }
    }
}

/// Below the line when the panel fits there, or else above it. Without room on either side it takes
/// the larger one.
pub fn beside_text(line: Rect, free: Rect, gap: i32, height: i32) -> BesideText {
    let lower_edge = (line.top - gap).clamp(free.top, free.bottom);
    let upper_edge = (line.bottom + gap).clamp(free.top, free.bottom);
    let above = BesideText {
        side: Side::Above(lower_edge),
        room: lower_edge - free.top,
        free,
    };
    let below = BesideText {
        side: Side::Below(upper_edge),
        room: free.bottom - upper_edge,
        free,
    };
    if below.room >= height || (above.room < height && below.room >= above.room) {
        below
    } else {
        above
    }
}

pub fn dividers_between(placed: &[Option<Rect>]) -> Vec<i32> {
    let mut shown: Vec<Rect> = placed.iter().flatten().copied().collect();
    shown.sort_by_key(|rect| rect.left);
    shown
        .windows(2)
        .map(|pair| i32::midpoint(pair[0].right, pair[1].left))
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

    const FREE: Rect = Rect {
        left: 0,
        top: 10,
        right: 2560,
        bottom: 1380,
    };

    fn line_at(top: i32) -> Rect {
        Rect {
            left: 400,
            top,
            right: 402,
            bottom: top + 20,
        }
    }

    #[test]
    fn a_panel_goes_below_the_text_while_it_fits() {
        let beside = beside_text(line_at(500), FREE, 6, 392);
        assert_eq!(beside.side, Side::Below(526));
        assert_eq!(beside.room, 854);
    }

    #[test]
    fn a_panel_goes_above_the_text_near_the_bottom_of_the_screen() {
        let beside = beside_text(line_at(1200), FREE, 6, 392);
        assert_eq!(beside.side, Side::Above(1194));
        assert_eq!(beside.room, 1184);
    }

    #[test]
    fn a_panel_that_fits_on_neither_side_takes_the_larger_one() {
        let low = Rect {
            bottom: 500,
            ..FREE
        };
        assert_eq!(beside_text(line_at(200), low, 6, 392).room, 274);
        assert_eq!(
            beside_text(line_at(300), low, 6, 392),
            BesideText {
                side: Side::Above(294),
                room: 284,
                free: low,
            }
        );
        let out_of_sight = beside_text(line_at(2000), FREE, 6, 392);
        assert_eq!(out_of_sight.side, Side::Above(FREE.bottom));
    }

    #[test]
    fn a_moved_panel_stays_on_the_screen_and_keeps_its_upper_edge() {
        let moved = BesideText::left_at(300, 392, FREE);
        assert_eq!(moved.side, Side::Below(300));
        assert_eq!(moved.room, FREE.height());
        assert_eq!(moved.top_of(200), 300);
        let too_low = BesideText::left_at(5_000, 392, FREE);
        assert_eq!(too_low.side, Side::Below(FREE.bottom - 392));
        assert_eq!(too_low.top_of(500), FREE.bottom - 500);
        let too_high = BesideText::left_at(-5_000, 392, FREE);
        assert_eq!(too_high.side, Side::Below(FREE.top));
    }

    const BAND_1440P: Rect = Rect {
        left: 0,
        top: 1392,
        right: 2560,
        bottom: 1440,
    };

    fn pill(width: u32, priority: u8) -> PillRequest {
        PillRequest { width, priority }
    }

    fn at(left: i32, right: i32) -> Option<Rect> {
        Some(Rect {
            left,
            top: 1395,
            right,
            bottom: 1437,
        })
        .filter(|rect| rect.width() > 0)
    }

    #[test]
    fn rects_overlap_only_when_they_share_area() {
        let tucked_away = Rect {
            top: 1438,
            bottom: 1486,
            ..BAND_1440P
        };
        let next_monitor = Rect {
            left: 2560,
            right: 5120,
            ..BAND_1440P
        };
        assert!(BAND_1440P.overlaps(BAND_1440P));
        assert!(BAND_1440P.overlaps(tucked_away));
        assert!(tucked_away.overlaps(BAND_1440P));
        assert!(!BAND_1440P.overlaps(next_monitor));
        assert!(!next_monitor.overlaps(BAND_1440P));
        assert!(!BAND_1440P.overlaps(Rect::default()));
    }

    #[test]
    fn the_dock_sits_in_the_middle_of_the_band() {
        let dock = centered_in_band(BAND_1440P, Dpi::STANDARD, BandSpacing::DEFAULT, 400);
        assert_eq!(
            dock,
            Rect {
                left: 1080,
                top: 1395,
                right: 1480,
                bottom: 1437
            }
        );
    }

    #[test]
    fn the_dock_scales_with_dpi() {
        let dock = centered_in_band(BAND_1440P, Dpi::new(120), BandSpacing::DEFAULT, 400);
        assert_eq!(dock.width(), 500);
        assert_eq!(dock.left, 1030);
    }

    #[test]
    fn the_middle_of_the_dock_never_moves() {
        for dpi in [96, 120, 144, 168] {
            for width in 300..310 {
                let dock = centered_in_band(BAND_1440P, Dpi::new(dpi), BandSpacing::DEFAULT, width);
                assert_eq!(dock.left + dock.right, BAND_1440P.center_x() * 2);
                assert!(dock.width() >= Dpi::new(dpi).to_pixels(width));
            }
        }
    }

    #[test]
    fn a_window_touches_the_band_when_its_bottom_reaches_it() {
        let window = |left, top, right, bottom| Rect {
            left,
            top,
            right,
            bottom,
        };
        assert!(touches_band(window(0, 0, 2560, 1392), BAND_1440P));
        assert!(touches_band(window(300, 900, 900, 1430), BAND_1440P));
        assert!(!touches_band(window(300, 200, 900, 1391), BAND_1440P));
        assert!(!touches_band(window(-1920, 0, 0, 1440), BAND_1440P));
        assert!(!touches_band(window(300, 1400, 900, 1440), BAND_1440P));
        assert!(!touches_band(window(300, 1000, 300, 1440), BAND_1440P));
    }

    #[test]
    fn the_status_group_ends_at_the_band_margin() {
        let status = at_band_end(BAND_1440P, Dpi::STANDARD, BandSpacing::DEFAULT, 150);
        assert_eq!(
            status,
            Rect {
                left: 2398,
                top: 1395,
                right: 2548,
                bottom: 1437
            }
        );
        let scaled = at_band_end(BAND_1440P, Dpi::new(120), BandSpacing::DEFAULT, 150);
        assert_eq!((scaled.left, scaled.right), (2357, 2545));
    }

    #[test]
    fn a_popup_sits_above_the_band_over_its_anchor() {
        let popup = above_band(BAND_1440P, Dpi::STANDARD, 1280, 200, 100);
        assert_eq!(
            popup,
            Rect {
                left: 1180,
                top: 1284,
                right: 1380,
                bottom: 1384
            }
        );
    }

    #[test]
    fn a_popup_stays_inside_the_band_edges() {
        assert_eq!(above_band(BAND_1440P, Dpi::STANDARD, 20, 200, 100).left, 8);
        assert_eq!(
            above_band(BAND_1440P, Dpi::STANDARD, 2550, 200, 100).right,
            2552
        );
        assert_eq!(
            above_band(BAND_1440P, Dpi::new(120), 1280, 200, 100).width(),
            250
        );
    }

    #[test]
    fn dividers_sit_halfway_between_shown_pills() {
        assert_eq!(
            dividers_between(&[at(12, 132), None, at(140, 340), at(348, 400)]),
            vec![136, 344]
        );
    }

    #[test]
    fn dividers_follow_screen_order_not_pill_order() {
        assert_eq!(dividers_between(&[at(140, 340), at(12, 132)]), vec![136]);
    }

    #[test]
    fn one_or_no_pill_needs_no_divider() {
        assert_eq!(dividers_between(&[at(12, 132)]), Vec::<i32>::new());
        assert_eq!(dividers_between(&[None, None]), Vec::<i32>::new());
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
                    top: 1395,
                    right: 132,
                    bottom: 1437
                }),
                Some(Rect {
                    left: 140,
                    top: 1395,
                    right: 340,
                    bottom: 1437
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
                top: 1384,
                right: 165,
                bottom: 1436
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

    #[test]
    fn a_popup_that_fits_keeps_the_scale_of_its_monitor() {
        assert_eq!(Dpi::new(144).shrunk_to_fit(600, 900), Dpi::new(144));
        assert_eq!(Dpi::STANDARD.shrunk_to_fit(600, 900), Dpi::STANDARD);
    }

    #[test]
    fn a_popup_too_big_for_its_monitor_shrinks_until_it_fits() {
        for dpi in [96, 120, 144, 168, 192, 288] {
            for size in (100..2_000).step_by(37) {
                for available in [400, 660, 984, 1_032, 1_392] {
                    let fitted = Dpi::new(dpi).shrunk_to_fit(size, available);
                    assert!(
                        fitted.to_pixels(size) <= available,
                        "{dpi} {size} {available}"
                    );
                    assert!(fitted.value() <= dpi);
                }
            }
        }
    }

    #[test]
    fn no_room_at_all_still_gives_a_usable_scale() {
        assert!(Dpi::STANDARD.shrunk_to_fit(600, 0).value() > 0);
        assert!(Dpi::STANDARD.shrunk_to_fit(600, -50).value() > 0);
    }

    #[test]
    fn a_dock_reserves_its_own_width_and_some_air() {
        let spacing = BandSpacing::DEFAULT;
        assert_eq!(spacing.leaving_center(300).reserved_center_width, 332);
        assert_eq!(spacing.leaving_center(900).reserved_center_width, 932);
    }

    #[test]
    fn a_dock_as_wide_as_its_room_does_not_reach_the_status_area() {
        let spacing = BandSpacing::DEFAULT;
        for (width, dpi) in [(1_280, 96), (1_920, 144), (2_560, 96), (1_920, 192)] {
            let dpi = Dpi::new(dpi);
            let band = Rect {
                left: -width,
                top: 1_032,
                right: 0,
                bottom: 1_080,
            };
            let dock =
                centered_in_band(band, dpi, spacing, room_in_center(band, dpi, spacing, 135));
            let status = at_band_end(band, dpi, spacing, 135);
            assert!(dock.right < status.left, "{width} {dpi:?}");
        }
    }

    #[test]
    fn a_small_dock_leaves_room_for_every_pill() {
        let pills = [176, 171, 169, 171, 220].map(|width| PillRequest { width, priority: 0 });
        let band = Rect {
            left: 0,
            top: 1_392,
            right: 2_560,
            bottom: 1_440,
        };
        let shown = |spacing| {
            let placed = place_pills(band, Dpi::STANDARD, spacing, &pills);
            placed.iter().flatten().count()
        };
        assert_eq!(shown(BandSpacing::DEFAULT), 4);
        assert_eq!(shown(BandSpacing::DEFAULT.leaving_center(320)), 5);
    }

    #[test]
    fn pills_give_way_to_a_wide_dock() {
        let band = Rect {
            left: 0,
            top: 1_032,
            right: 1_920,
            bottom: 1_080,
        };
        let pill = PillRequest {
            width: 170,
            priority: 0,
        };
        let spacing = BandSpacing::DEFAULT.leaving_center(1_400);
        let placed = place_pills(band, Dpi::STANDARD, spacing, &[pill, pill]);
        let dock = centered_in_band(band, Dpi::STANDARD, spacing, 1_400);
        assert_eq!(placed.iter().flatten().count(), 1);
        assert!(placed.iter().flatten().all(|pill| pill.right < dock.left));
    }
}
