use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Graphics::SizeInt32;
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionColorBrush, CompositionDrawingSurface, CompositionGraphicsDevice,
    Compositor, ContainerVisual, RectangleClip, SpriteVisual,
};
use windows::Win32::Foundation::{HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Device, ID2D1DeviceContext,
    ID2D1Factory1,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorDesktopInterop, ICompositorInterop,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
    RO_INIT_SINGLETHREADED, RoInitialize,
};
use windows::core::{Error, Interface, Result};

use crate::appearance::Look;
use crate::saturation::saturated;
use crate::text::Text;

const TINT: Color = Color {
    A: 166,
    R: 20,
    G: 20,
    B: 24,
};
const SOLID_FILL: Color = Color {
    A: 255,
    R: 0x20,
    G: 0x20,
    B: 0x24,
};
const BORDER: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.12,
};
const LABEL: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.92,
};
const STANDARD_DPI: f32 = 96.0;
const BACKDROP_SATURATION: f32 = 1.4;

pub(crate) struct Glass {
    compositor: Compositor,
    graphics: CompositionGraphicsDevice,
    blurred_backdrop: CompositionBrush,
    tint: CompositionColorBrush,
    solid_fill: CompositionColorBrush,
    text: Text,
    _queue: DispatcherQueueController,
}

impl Glass {
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: called once on the UI thread before any WinRT object is created.
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }?;
        let queue = create_dispatcher_queue()?;
        let compositor = Compositor::new()?;
        let graphics = create_software_graphics_device(&compositor)?;
        Ok(Self {
            blurred_backdrop: saturated(
                &compositor,
                &compositor.CreateHostBackdropBrush()?.cast()?,
                BACKDROP_SATURATION,
            )?,
            tint: compositor.CreateColorBrushWithColor(TINT)?,
            solid_fill: compositor.CreateColorBrushWithColor(SOLID_FILL)?,
            text: Text::new()?,
            graphics,
            compositor,
            _queue: queue,
        })
    }

    pub(crate) fn label_width_in_dips(&self, label: &str) -> Result<f32> {
        self.text.label_width_in_dips(label)
    }
}

pub(crate) struct PillVisual {
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    clip: RectangleClip,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    surface: CompositionDrawingSurface,
    label: String,
}

impl PillVisual {
    pub(crate) fn new(glass: &Glass, window: HWND, label: String) -> Result<Self> {
        let interop: ICompositorDesktopInterop = glass.compositor.cast()?;
        // SAFETY: `window` is a live window owned by this thread, which also owns the compositor.
        let target = unsafe { interop.CreateDesktopWindowTarget(window, true) }?;
        let compositor = &glass.compositor;
        let root = compositor.CreateContainerVisual()?;
        let clip = compositor.CreateRectangleClip()?;
        root.SetClip(&clip)?;
        target.SetRoot(&root)?;

        let backdrop = filling_sprite(compositor)?;
        let tint = filling_sprite(compositor)?;
        tint.SetBrush(&glass.tint)?;
        let surface = glass.graphics.CreateDrawingSurface2(
            SizeInt32 {
                Width: 1,
                Height: 1,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let content = filling_sprite(compositor)?;
        content.SetBrush(&compositor.CreateSurfaceBrushWithSurface(&surface)?)?;

        let children = root.Children()?;
        children.InsertAtTop(&backdrop)?;
        children.InsertAtTop(&tint)?;
        children.InsertAtTop(&content)?;
        Ok(Self {
            _target: target,
            root,
            clip,
            backdrop,
            tint,
            surface,
            label,
        })
    }

    pub(crate) fn set_label(&mut self, label: &str) {
        label.clone_into(&mut self.label);
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        match look {
            Look::Glass => self.backdrop.SetBrush(&glass.blurred_backdrop)?,
            Look::Solid => self.backdrop.SetBrush(&glass.solid_fill)?,
        }
        self.tint.SetIsVisible(look == Look::Glass)
    }

    pub(crate) fn resize(&self, glass: &Glass, width: i32, height: i32, dpi: u32) -> Result<()> {
        let size = Vector2::new(to_f32(width), to_f32(height));
        let radius = Vector2::new(size.y / 2.0, size.y / 2.0);
        self.root.SetSize(size)?;
        self.clip.SetRight(size.x)?;
        self.clip.SetBottom(size.y)?;
        self.clip.SetTopLeftRadius(radius)?;
        self.clip.SetTopRightRadius(radius)?;
        self.clip.SetBottomRightRadius(radius)?;
        self.clip.SetBottomLeftRadius(radius)?;
        self.surface.Resize(SizeInt32 {
            Width: width,
            Height: height,
        })?;
        self.draw(glass, size, to_f32_dpi(dpi))
    }

    fn draw(&self, glass: &Glass, size: Vector2, dpi: f32) -> Result<()> {
        let interop: ICompositionDrawingSurfaceInterop = self.surface.cast()?;
        let mut offset = POINT::default();
        // SAFETY: the surface belongs to this thread's graphics device and `offset` is a valid out
        // pointer; every successful BeginDraw is paired with the EndDraw below.
        let context: ID2D1DeviceContext = unsafe { interop.BeginDraw(None, &raw mut offset) }?;
        let drawn = self.draw_content(glass, &context, offset, size, dpi);
        // SAFETY: BeginDraw succeeded above, so a draw is in progress on this surface.
        let ended = unsafe { interop.EndDraw() };
        drawn.and(ended)
    }

    fn draw_content(
        &self,
        glass: &Glass,
        context: &ID2D1DeviceContext,
        offset: POINT,
        size: Vector2,
        dpi: f32,
    ) -> Result<()> {
        let border_width = (dpi / STANDARD_DPI).round().max(1.0);
        let inset = border_width / 2.0;
        let outline = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: inset,
                top: inset,
                right: size.x - inset,
                bottom: size.y - inset,
            },
            radiusX: size.y / 2.0 - inset,
            radiusY: size.y / 2.0 - inset,
        };
        let label = glass.text.lay_out(&self.label, dpi)?;
        let origin = Vector2::new(
            ((size.x - label.width) / 2.0).round(),
            ((size.y - label.height) / 2.0).round(),
        );
        // SAFETY: `context` is the device context returned by BeginDraw and stays valid until
        // EndDraw; every pointer passed below refers to a local that outlives its call.
        unsafe {
            context.SetDpi(STANDARD_DPI, STANDARD_DPI);
        }
        let shift = Matrix3x2::translation(to_f32(offset.x), to_f32(offset.y));
        // SAFETY: as above, `context` is valid until EndDraw.
        unsafe { context.SetTransform(&raw const shift) };
        // SAFETY: as above, `context` is valid until EndDraw.
        unsafe { context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
        // SAFETY: as above, `context` is valid until EndDraw; clearing with no color clears to
        // transparent black.
        unsafe { context.Clear(None) };
        let border_color = BORDER;
        let label_color = LABEL;
        // SAFETY: as above, and the color is a local that outlives the call.
        let border = unsafe { context.CreateSolidColorBrush(&raw const border_color, None) }?;
        // SAFETY: as above, and the color is a local that outlives the call.
        let ink = unsafe { context.CreateSolidColorBrush(&raw const label_color, None) }?;
        // SAFETY: as above, `outline` outlives the call and no stroke style is used.
        unsafe { context.DrawRoundedRectangle(&raw const outline, &border, border_width, None) };
        // SAFETY: as above, the layout and brush are live COM objects.
        unsafe {
            context.DrawTextLayout(
                origin,
                &label.layout,
                &ink,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
        Ok(())
    }
}

fn filling_sprite(compositor: &Compositor) -> Result<SpriteVisual> {
    let sprite = compositor.CreateSpriteVisual()?;
    sprite.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
    Ok(sprite)
}

fn create_dispatcher_queue() -> Result<DispatcherQueueController> {
    let options = DispatcherQueueOptions {
        dwSize: u32::try_from(size_of::<DispatcherQueueOptions>())?,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_NONE,
    };
    // SAFETY: the options are fully initialized and the thread already joined an apartment.
    unsafe { CreateDispatcherQueueController(options) }
}

fn create_software_graphics_device(compositor: &Compositor) -> Result<CompositionGraphicsDevice> {
    let mut device: Option<ID3D11Device> = None;
    // SAFETY: no adapter or software module is needed for WARP, no feature levels are forced, and
    // `device` is a valid out pointer owned by this frame.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            None,
        )
    }?;
    let dxgi: IDXGIDevice = device.ok_or_else(Error::empty)?.cast()?;
    // SAFETY: creating a single-threaded Direct2D factory has no preconditions.
    let factory: ID2D1Factory1 =
        unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }?;
    // SAFETY: `dxgi` is a live DXGI device created above.
    let d2d: ID2D1Device = unsafe { factory.CreateDevice(&dxgi) }?;
    let interop: ICompositorInterop = compositor.cast()?;
    // SAFETY: the Direct2D device is live and owned by this thread, like the compositor.
    unsafe { interop.CreateGraphicsDevice(&d2d) }
}

fn to_f32(pixels: i32) -> f32 {
    f32::from(i16::try_from(pixels).unwrap_or(i16::MAX))
}

fn to_f32_dpi(dpi: u32) -> f32 {
    f32::from(u16::try_from(dpi).unwrap_or(u16::MAX))
}
