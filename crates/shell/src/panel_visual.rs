use windows::Foundation::Numerics::{Matrix3x2, Vector2, Vector3};
use windows::Foundation::TimeSpan;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Graphics::SizeInt32;
use windows::UI::Colors;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionDrawingSurface, ContainerVisual, DropShadow, RectangleClip, SpriteVisual,
};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1DeviceContext,
};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorDesktopInterop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, Interface, Result};

use refined_windows_core::scene::{Area, Point, Scene};

use crate::appearance::Look;
use crate::glass::{Glass, STANDARD_DPI, filling_sprite};
use crate::paint::Painter;

pub(crate) const MARGIN_DIPS: f32 = 56.0;
const HOVER_RADIUS_DIPS: f32 = 10.0;
const FOCUS_STROKE_DIPS: f32 = 2.0;
const SHADOW_BLUR_DIPS: f32 = 40.0;
const SHADOW_OFFSET_DIPS: f32 = 14.0;
const RISE_DIPS: f32 = 8.0;
const OPEN_DURATION: TimeSpan = TimeSpan {
    duration: 2_200_000,
};
const CLOSE_DURATION: TimeSpan = TimeSpan {
    duration: 1_000_000,
};

#[derive(Clone, Copy, Default)]
pub(crate) struct Marked {
    pub(crate) hovered: Option<Area>,
    pub(crate) focused: Option<Area>,
}

pub(crate) struct PanelVisual {
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    moving: ContainerVisual,
    shadow_caster: SpriteVisual,
    shadow: DropShadow,
    mask: CompositionDrawingSurface,
    panel: ContainerVisual,
    clip: RectangleClip,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    content: CompositionDrawingSurface,
    corner_dips: f32,
}

impl PanelVisual {
    pub(crate) fn new(glass: &Glass, window: HWND, corner_dips: f32) -> Result<Self> {
        let interop: ICompositorDesktopInterop = glass.compositor.cast()?;
        // SAFETY: `window` is a live window owned by this thread, which also owns the compositor.
        let target = unsafe { interop.CreateDesktopWindowTarget(window, true) }?;
        let compositor = &glass.compositor;
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
        let moving = compositor.CreateContainerVisual()?;
        moving.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
        target.SetRoot(&root)?;
        root.Children()?.InsertAtTop(&moving)?;

        let mask = new_surface(glass)?;
        let shadow = compositor.CreateDropShadow()?;
        shadow.SetColor(Colors::Black()?)?;
        shadow.SetOpacity(glass.chrome().shadow_opacity)?;
        shadow.SetMask(&compositor.CreateSurfaceBrushWithSurface(&mask)?)?;
        let shadow_caster = compositor.CreateSpriteVisual()?;
        shadow_caster.SetShadow(&shadow)?;

        let panel = compositor.CreateContainerVisual()?;
        let clip = compositor.CreateRectangleClip()?;
        panel.SetClip(&clip)?;
        let backdrop = filling_sprite(compositor)?;
        let tint = filling_sprite(compositor)?;
        tint.SetBrush(&glass.tint)?;
        let content = new_surface(glass)?;
        let content_sprite = filling_sprite(compositor)?;
        content_sprite.SetBrush(&compositor.CreateSurfaceBrushWithSurface(&content)?)?;
        let layers = panel.Children()?;
        layers.InsertAtTop(&backdrop)?;
        layers.InsertAtTop(&tint)?;
        layers.InsertAtTop(&content_sprite)?;

        let children = moving.Children()?;
        children.InsertAtTop(&shadow_caster)?;
        children.InsertAtTop(&panel)?;
        Ok(Self {
            _target: target,
            root,
            moving,
            shadow_caster,
            shadow,
            mask,
            panel,
            clip,
            backdrop,
            tint,
            content,
            corner_dips,
        })
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        match look {
            Look::Glass => self.backdrop.SetBrush(&glass.blurred_backdrop)?,
            Look::Solid => self.backdrop.SetBrush(&glass.solid_fill)?,
        }
        self.tint.SetIsVisible(look == Look::Glass)
    }

    pub(crate) fn draw(
        &self,
        glass: &Glass,
        scene: &Scene,
        marked: Marked,
        dpi: u32,
    ) -> Result<()> {
        let scale = scale_of(dpi);
        let size = Vector2::new(
            (scene.size.width * scale).ceil(),
            (scene.size.height * scale).ceil(),
        );
        let margin = (MARGIN_DIPS * scale).round();
        let offset = Vector3::new(margin, margin, 0.0);
        let radius = Vector2::new(self.corner_dips * scale, self.corner_dips * scale);
        self.panel.SetOffset(offset)?;
        self.panel.SetSize(size)?;
        self.clip.SetRight(size.x)?;
        self.clip.SetBottom(size.y)?;
        self.clip.SetTopLeftRadius(radius)?;
        self.clip.SetTopRightRadius(radius)?;
        self.clip.SetBottomRightRadius(radius)?;
        self.clip.SetBottomLeftRadius(radius)?;
        self.shadow_caster.SetOffset(offset)?;
        self.shadow_caster.SetSize(size)?;
        self.shadow.SetOpacity(glass.chrome().shadow_opacity)?;
        self.shadow.SetBlurRadius(SHADOW_BLUR_DIPS * scale)?;
        self.shadow
            .SetOffset(Vector3::new(0.0, SHADOW_OFFSET_DIPS * scale, 0.0))?;
        let pixels = SizeInt32 {
            Width: pixels_of(size.x),
            Height: pixels_of(size.y),
        };
        self.mask.Resize(pixels)?;
        self.content.Resize(pixels)?;
        draw_on(&self.mask, |context, origin| {
            prepare(context, origin, dpi);
            fill_rounded(
                context,
                scene.size.width,
                scene.size.height,
                self.corner_dips,
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
            )
        })?;
        draw_on(&self.content, |context, origin| {
            prepare(context, origin, dpi);
            if let Some(area) = marked.hovered {
                fill_area(context, area, HOVER_RADIUS_DIPS, glass.chrome().hover)?;
            }
            Painter::new(context, glass.text())?.paint(scene, Point { x: 0.0, y: 0.0 })?;
            if let Some(area) = marked.focused {
                let stroke = FOCUS_STROKE_DIPS;
                outline(
                    context,
                    area,
                    HOVER_RADIUS_DIPS,
                    stroke,
                    glass.chrome().focus,
                )?;
            }
            outline(
                context,
                Area::new(0.0, 0.0, scene.size.width, scene.size.height),
                self.corner_dips,
                scale.round().max(1.0) / scale,
                glass.chrome().border,
            )
        })
    }

    pub(crate) fn animate_open(&self, glass: &Glass, dpi: u32) -> Result<()> {
        if !animations_enabled() {
            self.root.SetOpacity(1.0)?;
            return self.moving.SetOffset(Vector3::new(0.0, 0.0, 0.0));
        }
        let compositor = &glass.compositor;
        let easing = compositor
            .CreateCubicBezierEasingFunction(Vector2::new(0.2, 0.8), Vector2::new(0.2, 1.0))?;
        let duration = OPEN_DURATION;
        let fade = compositor.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(0.0, 0.0)?;
        fade.InsertKeyFrameWithEasingFunction(1.0, 1.0, &easing)?;
        fade.SetDuration(duration)?;
        let rise = compositor.CreateVector3KeyFrameAnimation()?;
        rise.InsertKeyFrame(0.0, Vector3::new(0.0, RISE_DIPS * scale_of(dpi), 0.0))?;
        rise.InsertKeyFrameWithEasingFunction(1.0, Vector3::new(0.0, 0.0, 0.0), &easing)?;
        rise.SetDuration(duration)?;
        self.root.StartAnimation(&"Opacity".into(), &fade)?;
        self.moving.StartAnimation(&"Offset".into(), &rise)
    }

    pub(crate) fn animate_close(&self, glass: &Glass, dpi: u32) -> Result<()> {
        let compositor = &glass.compositor;
        let easing = compositor
            .CreateCubicBezierEasingFunction(Vector2::new(0.4, 0.0), Vector2::new(1.0, 1.0))?;
        let fade = compositor.CreateScalarKeyFrameAnimation()?;
        fade.InsertKeyFrame(0.0, 1.0)?;
        fade.InsertKeyFrameWithEasingFunction(1.0, 0.0, &easing)?;
        fade.SetDuration(CLOSE_DURATION)?;
        let sink = compositor.CreateVector3KeyFrameAnimation()?;
        sink.InsertKeyFrame(0.0, Vector3::new(0.0, 0.0, 0.0))?;
        sink.InsertKeyFrameWithEasingFunction(
            1.0,
            Vector3::new(0.0, RISE_DIPS / 2.0 * scale_of(dpi), 0.0),
            &easing,
        )?;
        sink.SetDuration(CLOSE_DURATION)?;
        self.root.StartAnimation(&"Opacity".into(), &fade)?;
        self.moving.StartAnimation(&"Offset".into(), &sink)
    }
}

pub(crate) fn scale_of(dpi: u32) -> f32 {
    f32::from(u16::try_from(dpi).unwrap_or(u16::MAX)) / STANDARD_DPI
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "panel sizes are a few thousand pixels at most"
)]
fn pixels_of(value: f32) -> i32 {
    value.ceil().clamp(1.0, 16_384.0) as i32
}

fn new_surface(glass: &Glass) -> Result<CompositionDrawingSurface> {
    glass.graphics.CreateDrawingSurface2(
        SizeInt32 {
            Width: 1,
            Height: 1,
        },
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        DirectXAlphaMode::Premultiplied,
    )
}

fn draw_on(
    surface: &CompositionDrawingSurface,
    draw: impl FnOnce(&ID2D1DeviceContext, POINT) -> Result<()>,
) -> Result<()> {
    let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
    let mut offset = POINT::default();
    // SAFETY: the surface belongs to this thread's graphics device and `offset` is a valid out
    // pointer; every successful BeginDraw is paired with the EndDraw below.
    let context: ID2D1DeviceContext = unsafe { interop.BeginDraw(None, &raw mut offset) }?;
    let drawn = draw(&context, offset);
    // SAFETY: BeginDraw succeeded above, so a draw is in progress on this surface.
    let ended = unsafe { interop.EndDraw() };
    drawn.and(ended)
}

fn prepare(context: &ID2D1DeviceContext, origin: POINT, dpi: u32) {
    let scale = scale_of(dpi);
    let dpi = f32::from(u16::try_from(dpi).unwrap_or(u16::MAX));
    let shift = Matrix3x2::translation(
        crate::glass::to_f32(origin.x) / scale,
        crate::glass::to_f32(origin.y) / scale,
    );
    // SAFETY: `context` comes from BeginDraw and stays valid until EndDraw; `shift` outlives the
    // call.
    unsafe {
        context.SetDpi(dpi, dpi);
    }
    // SAFETY: as above.
    unsafe { context.SetTransform(&raw const shift) };
    // SAFETY: as above.
    unsafe { context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
    // SAFETY: as above; clearing with no color clears to transparent black.
    unsafe { context.Clear(None) };
}

fn fill_rounded(
    context: &ID2D1DeviceContext,
    width: f32,
    height: f32,
    radius: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    fill_area(context, Area::new(0.0, 0.0, width, height), radius, color)
}

fn fill_area(
    context: &ID2D1DeviceContext,
    area: Area,
    radius: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let rounded = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: area.left,
            top: area.top,
            right: area.left + area.width,
            bottom: area.top + area.height,
        },
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: `context` is drawing and the color is a local that outlives the call.
    let brush = unsafe { context.CreateSolidColorBrush(&raw const color, None) }?;
    // SAFETY: `context` is drawing and `rounded` outlives the call.
    unsafe { context.FillRoundedRectangle(&raw const rounded, &brush) };
    Ok(())
}

fn outline(
    context: &ID2D1DeviceContext,
    area: Area,
    radius: f32,
    stroke: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let inset = stroke / 2.0;
    let rounded = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: area.left + inset,
            top: area.top + inset,
            right: area.left + area.width - inset,
            bottom: area.top + area.height - inset,
        },
        radiusX: radius - inset,
        radiusY: radius - inset,
    };
    // SAFETY: `context` is drawing and the color is a local that outlives the call.
    let brush = unsafe { context.CreateSolidColorBrush(&raw const color, None) }?;
    // SAFETY: `context` is drawing and `rounded` outlives the call.
    unsafe { context.DrawRoundedRectangle(&raw const rounded, &brush, stroke, None) };
    Ok(())
}

pub(crate) fn animations_enabled() -> bool {
    let mut enabled = BOOL::from(true);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL into `enabled`, which outlives the call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || enabled.as_bool()
}
