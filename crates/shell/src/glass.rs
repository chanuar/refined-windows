use std::time::{Duration, Instant};

use windows::Foundation::Numerics::{Matrix3x2, Vector2, Vector3};
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Graphics::SizeInt32;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionColorBrush, CompositionDrawingSurface, CompositionGraphicsDevice,
    CompositionNineGridBrush, CompositionObject, CompositionStretch, Compositor, ContainerVisual,
    RectangleClip, SpriteVisual,
};
use windows::Win32::Foundation::{HMODULE, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
    ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIDevice3};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorDesktopInterop, ICompositorInterop,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
    RO_INIT_SINGLETHREADED, RoInitialize,
};
use windows::core::{Error, Interface, Result};

use refined_windows_core::corners;
use refined_windows_core::dock_drag::Arrangement;
use refined_windows_core::highlight;
use refined_windows_core::layout::Dpi;
use refined_windows_core::scene::{Area, ColorMode, Point, Scene};

use crate::appearance::{self, Look};
use crate::border::draw_border;
use crate::chrome::Chrome;
use crate::motion::Glide;
use crate::paint::Painter;
use crate::pointer_light::PointerLight;
use crate::radial::RadialBrush;
use crate::reels::{ReelLayer, Stage, Strips};
use crate::saturation::saturated;
use crate::slide::{Slide, slide};
use crate::spare_memory::SpareMemory;
use crate::text::Text;
use crate::tiles::{Ground, MAKE_ROOM, TileLayer};

pub(crate) const STANDARD_DPI: f32 = 96.0;
const BACKDROP_SATURATION: f32 = 1.4;

pub(crate) struct Glass {
    pub(crate) compositor: Compositor,
    pub(crate) graphics: CompositionGraphicsDevice,
    pub(crate) blurred_backdrop: CompositionBrush,
    pub(crate) tint: CompositionColorBrush,
    pub(crate) solid_fill: CompositionColorBrush,
    pub(crate) edge: CompositionColorBrush,
    pub(crate) edge_shadow: CompositionColorBrush,
    pub(crate) divider: CompositionColorBrush,
    pub(crate) highlight: CompositionColorBrush,
    pub(crate) glow: RadialBrush,
    pub(crate) rim: RadialBrush,
    chrome: Chrome,
    text_percent: u32,
    text: Text,
    pub(crate) spare_memory: SpareMemory,
    pub(crate) strips: Strips,
    _queue: DispatcherQueueController,
}

impl Glass {
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: called once on the UI thread before any WinRT object is created.
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }?;
        let queue = create_dispatcher_queue()?;
        let compositor = Compositor::new()?;
        let (graphics, spare_memory) = create_software_graphics_device(&compositor)?;
        let chrome = Chrome::for_mode(ColorMode::default());
        Ok(Self {
            blurred_backdrop: saturated(
                &compositor,
                &compositor.CreateHostBackdropBrush()?.cast()?,
                BACKDROP_SATURATION,
            )?,
            tint: compositor.CreateColorBrushWithColor(chrome.tint)?,
            solid_fill: compositor.CreateColorBrushWithColor(chrome.solid_fill)?,
            edge: compositor.CreateColorBrushWithColor(chrome.edge)?,
            edge_shadow: compositor.CreateColorBrushWithColor(chrome.edge_shadow)?,
            divider: compositor.CreateColorBrushWithColor(chrome.divider)?,
            highlight: compositor.CreateColorBrushWithColor(chrome.highlight)?,
            glow: RadialBrush::new(&compositor, chrome.glow)?,
            rim: RadialBrush::new(&compositor, chrome.rim)?,
            chrome,
            text_percent: appearance::text_percent(),
            text: Text::new()?,
            spare_memory,
            strips: Strips::default(),
            graphics,
            compositor,
            _queue: queue,
        })
    }

    pub(crate) const fn text(&self) -> &Text {
        &self.text
    }

    pub(crate) const fn chrome(&self) -> &Chrome {
        &self.chrome
    }

    pub(crate) fn enlarged_for_reading(&self, dpi: Dpi) -> Dpi {
        dpi.enlarged(self.text_percent)
    }

    pub(crate) const fn set_text_percent(&mut self, percent: u32) {
        self.text_percent = percent;
    }

    pub(crate) fn set_mode(&mut self, mode: ColorMode) -> Result<()> {
        self.chrome = Chrome::for_mode(mode);
        self.tint.SetColor(self.chrome.tint)?;
        self.solid_fill.SetColor(self.chrome.solid_fill)?;
        self.edge.SetColor(self.chrome.edge)?;
        self.edge_shadow.SetColor(self.chrome.edge_shadow)?;
        self.highlight.SetColor(self.chrome.highlight)?;
        self.glow.set_color(self.chrome.glow)?;
        self.rim.set_color(self.chrome.rim)?;
        self.divider.SetColor(self.chrome.divider)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PillShape {
    Round,
    Flat,
    Card,
    /// Only what its scene draws, without glass behind.
    Loose,
}

const HIGHLIGHT_APPEAR: Duration = Duration::from_millis(120);
const HIGHLIGHT_FADE: Duration = Duration::from_millis(160);

impl PillShape {
    pub(crate) const fn glass(self) -> highlight::Glass {
        match self {
            Self::Round | Self::Flat | Self::Loose => highlight::Glass::Capsule,
            Self::Card => highlight::Glass::Card {
                radius: corners::CARD,
            },
        }
    }

    const fn has_glass(self) -> bool {
        matches!(self, Self::Round | Self::Card)
    }

    pub(crate) fn corner_dips(self, height_dips: f32) -> f32 {
        match self {
            Self::Round => height_dips / 2.0,
            Self::Flat | Self::Loose => 0.0,
            Self::Card => corners::CARD,
        }
    }
}

/// The window can be wider than the pill while the pill shrinks.
#[derive(Clone, Copy)]
pub(crate) struct Fit {
    pub(crate) window_width: i32,
    pub(crate) pill_width: i32,
    pub(crate) height: i32,
    pub(crate) dpi: Dpi,
    pub(crate) moving: bool,
}

/// `body` hangs from the middle of the window, so what is inside stays still on the screen when
/// the window of the dock changes its width.
pub(crate) struct PillVisual {
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    body: ContainerVisual,
    stage: ContainerVisual,
    clip: RectangleClip,
    backdrop: SpriteVisual,
    tint: SpriteVisual,
    highlight: SpriteVisual,
    highlight_clip: RectangleClip,
    highlighted: Option<Highlight>,
    content: SpriteVisual,
    stretched: CompositionNineGridBrush,
    stretched_to: Option<(f32, Vector2)>,
    size: Vector2,
    light: Option<PointerLight>,
    tiles: Option<TileLayer>,
    reels: Option<ReelLayer>,
    surface: CompositionDrawingSurface,
    scene: Option<Scene>,
    hovered_layers: Vec<usize>,
    shape: PillShape,
}

impl PillVisual {
    pub(crate) fn new(glass: &Glass, window: HWND) -> Result<Self> {
        let interop: ICompositorDesktopInterop = glass.compositor.cast()?;
        // SAFETY: `window` is a live window owned by this thread, which also owns the compositor.
        let target = unsafe { interop.CreateDesktopWindowTarget(window, true) }?;
        let compositor = &glass.compositor;
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2::new(1.0, 1.0))?;
        target.SetRoot(&root)?;
        let body = compositor.CreateContainerVisual()?;
        body.SetRelativeOffsetAdjustment(Vector3::new(0.5, 0.0, 0.0))?;
        let clip = compositor.CreateRectangleClip()?;
        body.SetClip(&clip)?;
        root.Children()?.InsertAtTop(&body)?;
        let stage = compositor.CreateContainerVisual()?;

        let backdrop = filling_sprite(compositor)?;
        let tint = filling_sprite(compositor)?;
        tint.SetBrush(&glass.tint)?;
        let highlight = compositor.CreateSpriteVisual()?;
        highlight.SetBrush(&glass.highlight)?;
        highlight.SetOpacity(0.0)?;
        let highlight_clip = compositor.CreateRectangleClip()?;
        highlight.SetClip(&highlight_clip)?;
        let surface = new_surface(&glass.graphics)?;
        let content = compositor.CreateSpriteVisual()?;
        let picture = compositor.CreateSurfaceBrushWithSurface(&surface)?;
        picture.SetStretch(CompositionStretch::Fill)?;
        content.SetBrush(&picture)?;
        let stretched = compositor.CreateNineGridBrush()?;
        stretched.SetSource(&picture)?;

        let glass_layers = stage.Children()?;
        glass_layers.InsertAtTop(&backdrop)?;
        glass_layers.InsertAtTop(&tint)?;
        glass_layers.InsertAtTop(&highlight)?;
        let children = body.Children()?;
        children.InsertAtTop(&stage)?;
        children.InsertAtTop(&content)?;
        Ok(Self {
            _target: target,
            root,
            body,
            stage,
            clip,
            backdrop,
            tint,
            highlight,
            highlight_clip,
            highlighted: None,
            content,
            stretched,
            stretched_to: None,
            size: Vector2::new(0.0, 0.0),
            light: None,
            tiles: None,
            reels: None,
            surface,
            scene: None,
            hovered_layers: Vec::new(),
            shape: PillShape::Round,
        })
    }

    pub(crate) fn set_shape(&mut self, shape: PillShape) -> Result<()> {
        self.shape = shape;
        self.backdrop.SetIsVisible(shape.has_glass())?;
        self.tint.SetIsVisible(shape.has_glass())
    }

    pub(crate) fn slide(&self, glass: &Glass, distance: f32, direction: Slide, animate: bool) {
        if let Ok(visual) = self.root.cast() {
            let _slid = slide(glass, &visual, distance, direction, animate);
        }
    }

    pub(crate) fn highlight(&mut self, glass: &Glass, highlight: Option<Highlight>) {
        if highlight == self.highlighted {
            return;
        }
        let _shown = self.show_highlight(glass, highlight);
        self.highlighted = highlight;
    }

    pub(crate) fn darken(&mut self) {
        if self.highlighted.take().is_some() {
            let _stopped = self.highlight.StopAnimation(&"Opacity".into());
            let _dark = self.highlight.SetOpacity(0.0);
        }
    }

    fn show_highlight(&self, glass: &Glass, highlight: Option<Highlight>) -> Result<()> {
        let Some(highlight) = highlight else {
            return self.fade_highlight(glass, HIGHLIGHT_FADE, 0.0);
        };
        let size = Vector2::new(highlight.width, highlight.height);
        self.highlight
            .SetOffset(Vector3::new(highlight.left, highlight.top, 0.0))?;
        self.highlight.SetSize(size)?;
        self.highlight_clip.SetRight(size.x)?;
        self.highlight_clip.SetBottom(size.y)?;
        round_corners(&self.highlight_clip, highlight.radius)?;
        if self.highlighted.is_some() {
            return Ok(());
        }
        self.fade_highlight(glass, HIGHLIGHT_APPEAR, 1.0)
    }

    fn fade_highlight(&self, glass: &Glass, duration: Duration, opacity: f32) -> Result<()> {
        Glide::over(&glass.compositor, duration)?.number(
            &self.highlight.cast()?,
            "Opacity",
            opacity,
        )
    }

    pub(crate) fn set_opacity(&self, opacity: f32) {
        let _set = self.root.SetOpacity(opacity);
    }

    pub(crate) const fn shape(&self) -> PillShape {
        self.shape
    }

    pub(crate) const fn scene(&self) -> Option<&Scene> {
        self.scene.as_ref()
    }

    pub(crate) fn set_scene(&mut self, scene: Option<Scene>) {
        self.scene = scene;
        self.hovered_layers.clear();
    }

    pub(crate) fn set_hovered_layers(&mut self, layers: Vec<usize>) -> bool {
        if layers == self.hovered_layers {
            return false;
        }
        self.hovered_layers = layers;
        true
    }

    pub(crate) fn redraw(&mut self, glass: &Glass, dpi: Dpi) -> Result<()> {
        self.update_reels(glass, to_f32_dpi(dpi.value()))?;
        self.draw(glass, self.size, to_f32_dpi(dpi.value()))
    }

    pub(crate) fn apply_look(&self, glass: &Glass, look: Look) -> Result<()> {
        match look {
            Look::Glass => self.backdrop.SetBrush(&glass.blurred_backdrop)?,
            Look::Solid => self.backdrop.SetBrush(&glass.solid_fill)?,
        }
        self.tint
            .SetIsVisible(look == Look::Glass && self.shape.has_glass())
    }

    pub(crate) fn resize(&mut self, glass: &Glass, fit: Fit) -> Result<()> {
        let window = Vector2::new(to_f32(fit.window_width), to_f32(fit.height));
        self.size = Vector2::new(to_f32(fit.pill_width), window.y);
        let dpi = to_f32_dpi(fit.dpi.value());
        let scale = dpi / STANDARD_DPI;
        self.stage.SetSize(window)?;
        self.stage
            .SetOffset(Vector3::new(-window.x / 2.0, 0.0, 0.0))?;
        self.surface.Resize(SizeInt32 {
            Width: fit.pill_width,
            Height: fit.height,
        })?;
        self.stretch(glass, window.x, scale, fit.moving)?;
        self.update_tiles(glass, window, scale, fit.moving)?;
        self.update_reels(glass, dpi)?;
        self.draw(glass, self.size, dpi)
    }

    fn stretch(&mut self, glass: &Glass, window: f32, scale: f32, moving: bool) -> Result<()> {
        let size = self.size;
        let corner = self.shape.corner_dips(size.y / scale) * scale;
        let half = if self.shape.has_glass() {
            size.x
        } else {
            window
        } / 2.0;
        self.clip.SetBottom(size.y)?;
        round_corners(&self.clip, corner)?;
        if self.has_tiles() {
            self.stretched.SetLeftInset(corner)?;
            self.stretched.SetRightInset(corner)?;
            self.content.SetBrush(&self.stretched)?;
        }
        if self.stretched_to.replace((half, size)) == Some((half, size)) {
            return Ok(());
        }
        let left = Vector3::new(-size.x / 2.0, 0.0, 0.0);
        let clip: CompositionObject = self.clip.cast()?;
        let content: CompositionObject = self.content.cast()?;
        if moving {
            let glide = Glide::over(&glass.compositor, MAKE_ROOM)?;
            glide.number(&clip, "Left", -half)?;
            glide.number(&clip, "Right", half)?;
            glide.vector2(&content, "Size", size)?;
            return glide.vector(&content, "Offset", left);
        }
        clip.StopAnimation(&"Left".into())?;
        clip.StopAnimation(&"Right".into())?;
        content.StopAnimation(&"Size".into())?;
        content.StopAnimation(&"Offset".into())?;
        self.clip.SetLeft(-half)?;
        self.clip.SetRight(half)?;
        self.content.SetSize(size)?;
        self.content.SetOffset(left)
    }

    fn update_tiles(
        &mut self,
        glass: &Glass,
        window: Vector2,
        scale: f32,
        moving: bool,
    ) -> Result<()> {
        let Some(scene) = self.scene.as_ref().filter(|scene| !scene.tiles.is_empty()) else {
            return Ok(());
        };
        if self.light.is_none() {
            let light = PointerLight::along_outline(glass)?;
            self.stage.Children()?.InsertAtTop(light.visual())?;
            self.light = Some(light);
        }
        if self.tiles.is_none() {
            let tiles = TileLayer::new(glass)?;
            self.body.Children()?.InsertAtTop(tiles.visual())?;
            self.tiles = Some(tiles);
        }
        if let Some(light) = self.light.as_mut() {
            light.resize(glass, window, scale)?;
        }
        let Point { x, y } = centered(scene, self.size.x / scale, self.size.y / scale);
        let origin = Point {
            x: x - self.size.x / scale / 2.0,
            y,
        };
        match self.tiles.as_mut() {
            Some(tiles) => tiles.update(glass, &scene.tiles, Ground { origin, scale }, moving),
            None => Ok(()),
        }
    }

    fn update_reels(&mut self, glass: &Glass, dpi: f32) -> Result<()> {
        let Some(scene) = &self.scene else {
            return Ok(());
        };
        if self.reels.is_none() && !scene.reels.is_empty() {
            let reels = ReelLayer::new(glass)?;
            self.body.Children()?.InsertAtTop(reels.visual())?;
            self.reels = Some(reels);
        }
        let Some(reels) = &mut self.reels else {
            return Ok(());
        };
        let scale = dpi / STANDARD_DPI;
        let Point { x, y } = centered(scene, self.size.x / scale, self.size.y / scale);
        let origin = Point {
            x: x - self.size.x / scale / 2.0,
            y,
        };
        reels.update(glass, &scene.reels, Stage { origin, dpi }, None)
    }

    pub(crate) fn has_moving_reels(&self) -> bool {
        self.reels.as_ref().is_some_and(ReelLayer::moves)
    }

    pub(crate) fn move_reels(&self, glass: &Glass) {
        if let Some(reels) = &self.reels {
            reels.go_on(glass);
        }
    }

    pub(crate) fn look_at(&mut self, pointer: Option<Point>) {
        if let Some(reels) = &mut self.reels {
            reels.look_at(pointer);
        }
    }

    pub(crate) fn has_tiles(&self) -> bool {
        self.scene
            .as_ref()
            .is_some_and(|scene| !scene.tiles.is_empty())
    }

    pub(crate) fn hover_tile(&mut self, glass: &Glass, point: Option<Point>) {
        let id = point
            .and_then(|point| self.scene.as_ref()?.tile_at(point))
            .map(|tile| tile.id.as_str());
        if let Some(tiles) = self.tiles.as_mut() {
            let _hovered = tiles.hover(glass, id);
        }
    }

    pub(crate) fn press_tile(&mut self, glass: &Glass, id: Option<&str>) {
        if let Some(tiles) = self.tiles.as_mut() {
            let _pressed = tiles.press(glass, id);
        }
    }

    pub(crate) fn hop_tile(&mut self, glass: &Glass, id: &str) {
        if let Some(tiles) = self.tiles.as_mut() {
            let _hopping = tiles.hop(glass, id);
        }
    }

    pub(crate) fn arrange_tiles(&mut self, glass: &Glass, arrangement: &Arrangement) {
        if let (Some(scene), Some(layer)) = (&self.scene, self.tiles.as_mut()) {
            let _arranged = layer.arrange(glass, &scene.tiles, arrangement);
        }
    }

    pub(crate) fn return_tiles(&mut self, glass: &Glass) {
        if let (Some(scene), Some(layer)) = (&self.scene, self.tiles.as_mut()) {
            let _returned = layer.return_home(glass, &scene.tiles);
        }
    }

    pub(crate) fn forget_gone_tiles(&mut self) {
        if let Some(tiles) = self.tiles.as_mut() {
            let _forgotten = tiles.forget_gone(Instant::now());
        }
    }

    pub(crate) fn rest_tiles(&mut self) {
        if let Some(tiles) = self.tiles.as_mut() {
            let _rested = tiles.rest();
        }
        if let Some(light) = self.light.as_mut() {
            let _darkened = light.darken();
        }
    }

    pub(crate) fn aim_light(&mut self, glass: &Glass, target: Option<Vector2>) {
        let target = target.filter(|_| self.shape.has_glass());
        if let Some(light) = self.light.as_mut() {
            let _aimed = light.aim(glass, target);
        }
    }

    fn draw(&self, glass: &Glass, size: Vector2, dpi: f32) -> Result<()> {
        draw_on(&self.surface, dpi, |context| {
            self.draw_content(glass, context, size, dpi)
        })
    }

    fn draw_content(
        &self,
        glass: &Glass,
        context: &ID2D1DeviceContext,
        size: Vector2,
        dpi: f32,
    ) -> Result<()> {
        let scale = dpi / STANDARD_DPI;
        let width = size.x / scale;
        let height = size.y / scale;
        let line = scale.round().max(1.0) / scale;
        if self.shape.has_glass() {
            draw_border(
                context,
                Area::new(0.0, 0.0, width, height),
                self.shape.corner_dips(height),
                line,
                &glass.chrome.border,
            )?;
        }
        let Some(scene) = &self.scene else {
            return Ok(());
        };
        let origin = centered(scene, width, height);
        let painter = Painter::new(context, &glass.text)?;
        painter.paint(scene, origin)?;
        for layer in self
            .hovered_layers
            .iter()
            .filter_map(|&index| scene.hover_layers.get(index))
        {
            painter.paint_shapes(&layer.shapes, origin)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Highlight {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) radius: f32,
}

pub(crate) fn centered(scene: &Scene, width: f32, height: f32) -> Point {
    Point {
        x: ((width - scene.size.width) / 2.0).round(),
        y: ((height - scene.size.height) / 2.0).round(),
    }
}

pub(crate) fn new_surface(
    graphics: &CompositionGraphicsDevice,
) -> Result<CompositionDrawingSurface> {
    graphics.CreateDrawingSurface2(
        SizeInt32 {
            Width: 1,
            Height: 1,
        },
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        DirectXAlphaMode::Premultiplied,
    )
}

pub(crate) fn round_corners(clip: &RectangleClip, radius: f32) -> Result<()> {
    let radius = Vector2::new(radius, radius);
    clip.SetTopLeftRadius(radius)?;
    clip.SetTopRightRadius(radius)?;
    clip.SetBottomRightRadius(radius)?;
    clip.SetBottomLeftRadius(radius)
}

pub(crate) fn draw_on(
    surface: &CompositionDrawingSurface,
    dpi: f32,
    paint: impl FnOnce(&ID2D1DeviceContext) -> Result<()>,
) -> Result<()> {
    draw_part(surface, None, dpi, paint)
}

/// Paints from the corner of that part, in pixels, and leaves the rest as it is.
pub(crate) fn draw_part(
    surface: &CompositionDrawingSurface,
    part: Option<RECT>,
    dpi: f32,
    paint: impl FnOnce(&ID2D1DeviceContext) -> Result<()>,
) -> Result<()> {
    let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
    let mut offset = POINT::default();
    let part = part.as_ref().map(std::ptr::from_ref);
    // SAFETY: the surface belongs to this thread's graphics device, and `part` and `offset` outlive
    // the call; every successful BeginDraw is paired with the EndDraw below.
    let context: ID2D1DeviceContext = unsafe { interop.BeginDraw(part, &raw mut offset) }?;
    let scale = dpi / STANDARD_DPI;
    let shift = Matrix3x2::translation(to_f32(offset.x) / scale, to_f32(offset.y) / scale);
    // SAFETY: `context` was returned by BeginDraw and stays valid until EndDraw.
    unsafe { context.SetDpi(dpi, dpi) };
    // SAFETY: as above, and `shift` is a local that outlives the call.
    unsafe { context.SetTransform(&raw const shift) };
    // SAFETY: as above, `context` is valid until EndDraw.
    unsafe { context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
    // SAFETY: as above; clearing with no color clears to transparent black.
    unsafe { context.Clear(None) };
    let drawn = paint(&context);
    // SAFETY: BeginDraw succeeded above, so a draw is in progress on this surface.
    let ended = unsafe { interop.EndDraw() };
    drawn.and(ended)
}

pub(crate) fn filling_sprite(compositor: &Compositor) -> Result<SpriteVisual> {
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

fn create_software_graphics_device(
    compositor: &Compositor,
) -> Result<(CompositionGraphicsDevice, SpareMemory)> {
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
    let graphics = unsafe { interop.CreateGraphicsDevice(&d2d) }?;
    Ok((
        graphics,
        SpareMemory::new(d2d, dxgi.cast::<IDXGIDevice3>()?),
    ))
}

pub(crate) fn to_f32(pixels: i32) -> f32 {
    f32::from(i16::try_from(pixels).unwrap_or(i16::MAX))
}

pub(crate) fn to_f32_dpi(dpi: u32) -> f32 {
    f32::from(u16::try_from(dpi).unwrap_or(u16::MAX))
}
