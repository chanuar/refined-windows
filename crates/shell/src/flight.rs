use std::time::Duration;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, SetWindowPos};
use windows::core::{Interface, Result};

use refined_windows_core::figure::Reel;
use refined_windows_core::layout::Rect;
use refined_windows_core::scene::{Area, Point};

use crate::glass::{Glass, STANDARD_DPI, to_f32};
use crate::motion::span;
use crate::panel_visual::scale_of;
use crate::pill_window::create_pill_window;
use crate::reels::{ReelLayer, Stage};
use crate::shell::whole_pixels;
use crate::stacking;

pub(crate) const FLIGHT_MS: u32 = 460;
/// The highest point of the way, over the place it goes to.
const RISE_DIPS: f32 = 46.0;
const TOP_OF_THE_WAY: f32 = 0.55;
const LEFT_AT_THE_TOP: f32 = 0.45;

/// A figure on its way from the bar to a card, over everything else.
pub(crate) struct Flight {
    hwnd: HWND,
    target: Option<DesktopWindowTarget>,
    layer: ReelLayer,
}

impl Flight {
    pub(crate) fn start(
        instance: HINSTANCE,
        owner: HWND,
        glass: &Glass,
        reel: &Reel,
        (from, to): (Rect, Rect),
        dpi: u32,
    ) -> Result<Self> {
        let mut flight = Self {
            hwnd: create_pill_window(instance, owner)?,
            target: None,
            layer: ReelLayer::new(glass)?,
        };
        let interop: ICompositorDesktopInterop = glass.compositor.cast()?;
        // SAFETY: the window is live and owned by this thread, which also owns the compositor.
        let target = unsafe { interop.CreateDesktopWindowTarget(flight.hwnd, true) }?;
        let root = glass.compositor.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        root.Children()?.InsertAtTop(flight.layer.visual())?;
        flight.target = Some(target);
        let rise = RISE_DIPS * scale_of(dpi);
        let window = Rect {
            left: from.left.min(to.left),
            top: from.top.min(to.top - whole_pixels(rise)),
            right: from.right.max(to.right),
            bottom: from.bottom.max(to.bottom),
        };
        flight.dress(glass, reel, dpi)?;
        flight.fly(glass, window, (from, to), rise)?;
        flight.show(window)?;
        Ok(flight)
    }

    pub(crate) fn move_reel(&self, glass: &Glass) {
        self.layer.go_on(glass);
    }

    fn dress(&mut self, glass: &Glass, reel: &Reel, dpi: u32) -> Result<()> {
        let reel = Reel {
            area: Area {
                left: 0.0,
                top: 0.0,
                ..reel.area
            },
            view: None,
            ..reel.clone()
        };
        let stage = Stage {
            origin: Point { x: 0.0, y: 0.0 },
            dpi: scale_of(dpi) * STANDARD_DPI,
        };
        self.layer.update(glass, &[reel], stage, None)
    }

    /// Its feet leave from where they were, so it grows up and to the right.
    fn fly(&self, glass: &Glass, window: Rect, (from, to): (Rect, Rect), rise: f32) -> Result<()> {
        let compositor = &glass.compositor;
        let small = to_f32(from.height()) / to_f32(to.height().max(1));
        let halfway = f32::midpoint(1.0, small);
        let left = |rect: Rect| to_f32(rect.left - window.left);
        let feet = |rect: Rect| to_f32(rect.bottom - window.top);
        let height = to_f32(to.height());
        let place =
            |left: f32, feet: f32, scale: f32| Vector3::new(left, feet - height * scale, 0.0);
        let evenly = |scale: f32| Vector3::new(scale, scale, 1.0);
        let end = place(left(to), feet(to), 1.0);
        let top_of_the_way = place(
            left(to) + (left(from) - left(to)) * LEFT_AT_THE_TOP,
            feet(to) - rise,
            halfway,
        );
        let easing = compositor
            .CreateCubicBezierEasingFunction(Vector2::new(0.3, 0.1), Vector2::new(0.25, 1.0))?;
        for (property, first, middle, last) in [
            (
                "Offset",
                place(left(from), feet(from), small),
                top_of_the_way,
                end,
            ),
            ("Scale", evenly(small), evenly(halfway), evenly(1.0)),
        ] {
            let way = compositor.CreateVector3KeyFrameAnimation()?;
            way.InsertKeyFrame(0.0, first)?;
            way.InsertKeyFrameWithEasingFunction(TOP_OF_THE_WAY, middle, &easing)?;
            way.InsertKeyFrameWithEasingFunction(1.0, last, &easing)?;
            way.SetDuration(span(Duration::from_millis(FLIGHT_MS.into())))?;
            self.layer.visual().StartAnimation(&property.into(), &way)?;
        }
        Ok(())
    }

    fn show(&self, window: Rect) -> Result<()> {
        let (after, flags) = stacking::show_in_front();
        // SAFETY: `hwnd` is a window owned by this thread.
        unsafe {
            SetWindowPos(
                self.hwnd,
                after,
                window.left,
                window.top,
                window.width(),
                window.height(),
                flags,
            )
        }
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread; destroying a dead handle only fails.
        let _destroyed = unsafe { DestroyWindow(self.hwnd) };
    }
}
