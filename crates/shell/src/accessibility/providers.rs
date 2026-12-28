#![expect(
    clippy::inline_always,
    reason = "the windows implement macro marks its generated conversions inline(always)"
)]
#![expect(
    non_upper_case_globals,
    reason = "the ids keep the names Windows gives them"
)]

use std::sync::Arc;

use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{
    IInvokeProvider, IInvokeProvider_Impl, IRangeValueProvider, IRangeValueProvider_Impl,
    IRawElementProviderFragment, IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple,
    IRawElementProviderSimple_Impl, IToggleProvider, IToggleProvider_Impl, IValueProvider,
    IValueProvider_Impl, NavigateDirection, NavigateDirection_FirstChild,
    NavigateDirection_LastChild, NavigateDirection_NextSibling, NavigateDirection_Parent,
    NavigateDirection_PreviousSibling, ProviderOptions, ProviderOptions_ServerSideProvider,
    ToggleState, ToggleState_Off, ToggleState_On, UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID,
    UIA_ControlTypePropertyId, UIA_E_ELEMENTNOTAVAILABLE, UIA_EditControlTypeId,
    UIA_GroupControlTypeId, UIA_HasKeyboardFocusPropertyId, UIA_HyperlinkControlTypeId,
    UIA_InvokePatternId, UIA_IsEnabledPropertyId, UIA_IsKeyboardFocusablePropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_LocalizedControlTypePropertyId,
    UIA_NamePropertyId, UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_PaneControlTypeId,
    UIA_RangeValuePatternId, UIA_SliderControlTypeId, UIA_TextControlTypeId, UIA_TogglePatternId,
    UIA_ValuePatternId, UIA_ValueValuePropertyId, UiaAppendRuntimeId, UiaHostProviderFromHwnd,
    UiaRect,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};
use windows::core::{BOOL, BSTR, Error, HRESULT, IUnknown, Interface, PCWSTR, Result, implement};

use refined_windows_core::accessibility::{Element, Role};
use refined_windows_core::scene::{Action, Area, Point};
use refined_windows_core::slider::{LARGE_STEP, SMALL_STEP};

use super::{Described, Focus, Kind, Press};

const FULL_PERCENT: f64 = 100.0;

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider
)]
pub(super) struct WindowProvider {
    window: Arc<Described>,
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IToggleProvider,
    IRangeValueProvider,
    IValueProvider
)]
pub(super) struct ElementProvider {
    window: Arc<Described>,
    index: usize,
    element: Element,
}

impl WindowProvider {
    pub(super) fn simple(window: &Arc<Described>) -> IRawElementProviderSimple {
        Self::of(window).into()
    }

    fn of(window: &Arc<Described>) -> Self {
        Self {
            window: Arc::clone(window),
        }
    }
}

impl ElementProvider {
    pub(super) fn at(window: &Arc<Described>, index: usize) -> Option<IRawElementProviderSimple> {
        Some(Self::found(window, index)?.into())
    }

    pub(super) fn focused(window: &Arc<Described>) -> Option<IRawElementProviderSimple> {
        Self::at(window, focused_index(window)?)
    }

    fn found(window: &Arc<Described>, index: usize) -> Option<Self> {
        let element = window.snapshot().elements.get(index)?.clone();
        Some(Self {
            window: Arc::clone(window),
            index,
            element,
        })
    }

    fn fragment(window: &Arc<Described>, index: usize) -> Result<IRawElementProviderFragment> {
        Self::found(window, index)
            .map(Into::into)
            .ok_or_else(Error::empty)
    }

    fn current(&self) -> Result<Element> {
        self.window
            .snapshot()
            .elements
            .get(self.index)
            .filter(|element| element.is_same_control(&self.element))
            .cloned()
            .ok_or_else(gone)
    }

    fn press(&self) -> Result<()> {
        let action = self.current()?.action.ok_or_else(gone)?;
        self.window.press(Press::Action(action));
        Ok(())
    }
}

impl IRawElementProviderSimple_Impl for WindowProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        if pattern == UIA_InvokePatternId && self.window.kind == Kind::Pill {
            let invoke: IInvokeProvider = WindowProvider::of(&self.window).into();
            return invoke.cast();
        }
        Err(Error::empty())
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match property {
            UIA_NamePropertyId => self.window.snapshot().name.as_str().into(),
            UIA_ControlTypePropertyId => match self.window.kind {
                Kind::Panel => UIA_PaneControlTypeId.0.into(),
                Kind::Pill => UIA_ButtonControlTypeId.0.into(),
                Kind::Group => UIA_GroupControlTypeId.0.into(),
            },
            UIA_IsKeyboardFocusablePropertyId => (self.window.kind == Kind::Panel).into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: the handle is only looked up; a closed window makes the call fail.
        unsafe { UiaHostProviderFromHwnd(self.window.window()) }
    }
}

impl IRawElementProviderFragment_Impl for WindowProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let count = self.window.snapshot().elements.len();
        let index = match direction {
            NavigateDirection_FirstChild => Some(0),
            NavigateDirection_LastChild => count.checked_sub(1),
            _ => None,
        };
        ElementProvider::fragment(&self.window, index.ok_or_else(Error::empty)?)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let rect = window_rect(&self.window)?;
        Ok(UiaRect {
            left: f64::from(rect.left),
            top: f64::from(rect.top),
            width: f64::from(rect.right - rect.left),
            height: f64::from(rect.bottom - rect.top),
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(WindowProvider::of(&self.window).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for WindowProvider_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let point = scene_point(&self.window, x, y)?;
        let index = self
            .window
            .snapshot()
            .elements
            .iter()
            .enumerate()
            .filter(|(_, element)| element.area.contains(point))
            .min_by(|(_, first), (_, second)| {
                first.area.surface().total_cmp(&second.area.surface())
            })
            .map(|(index, _)| index);
        match index {
            Some(index) => ElementProvider::fragment(&self.window, index),
            None => Ok(WindowProvider::of(&self.window).into()),
        }
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let index = focused_index(&self.window).ok_or_else(Error::empty)?;
        ElementProvider::fragment(&self.window, index)
    }
}

impl IInvokeProvider_Impl for WindowProvider_Impl {
    fn Invoke(&self) -> Result<()> {
        self.window.press(Press::Window);
        Ok(())
    }
}

impl IRawElementProviderSimple_Impl for ElementProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let element = self.current()?;
        let provider = ElementProvider {
            window: Arc::clone(&self.window),
            index: self.index,
            element,
        };
        match (pattern, provider.element.role) {
            (UIA_TogglePatternId, Role::Switch { .. }) => {
                let toggle: IToggleProvider = provider.into();
                toggle.cast()
            }
            (UIA_RangeValuePatternId, Role::Slider { .. }) => {
                let range: IRangeValueProvider = provider.into();
                range.cast()
            }
            (UIA_ValuePatternId, Role::Field { .. }) => {
                let value: IValueProvider = provider.into();
                value.cast()
            }
            (UIA_InvokePatternId, Role::Button | Role::Link) => {
                let invoke: IInvokeProvider = provider.into();
                invoke.cast()
            }
            _ => Err(Error::empty()),
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let element = self.current()?;
        Ok(match property {
            UIA_NamePropertyId => element.name.as_str().into(),
            UIA_ControlTypePropertyId => control_type(element.role).0.into(),
            UIA_ValueValuePropertyId if matches!(element.role, Role::Field { .. }) => {
                element.value.unwrap_or_default().as_str().into()
            }
            UIA_IsPasswordPropertyId => (element.role == Role::Field { is_password: true }).into(),
            UIA_LocalizedControlTypePropertyId if matches!(element.role, Role::Switch { .. }) => {
                self.window.snapshot().switch_name.into()
            }
            UIA_IsKeyboardFocusablePropertyId => {
                (self.window.kind == Kind::Panel && element.action.is_some()).into()
            }
            UIA_HasKeyboardFocusPropertyId => {
                (focused_index(&self.window) == Some(self.index)).into()
            }
            UIA_IsEnabledPropertyId => true.into(),
            UIA_IsOffscreenPropertyId => (!is_visible(&self.window)).into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for ElementProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let index = match direction {
            NavigateDirection_Parent => return Ok(WindowProvider::of(&self.window).into()),
            NavigateDirection_NextSibling => self.index.checked_add(1),
            NavigateDirection_PreviousSibling => self.index.checked_sub(1),
            _ => None,
        };
        ElementProvider::fragment(&self.window, index.ok_or_else(Error::empty)?)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let ids = [
            UiaAppendRuntimeId.cast_signed(),
            i32::try_from(self.index).unwrap_or(i32::MAX),
        ];
        integers(&ids)
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        screen_rect(&self.window, self.current()?.area)
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        let element = self.current()?;
        if let (Some(hit), Some(action)) = (element.hit, element.action)
            && self.window.kind == Kind::Panel
        {
            self.window.focus(Focus { hit, action });
        }
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(WindowProvider::of(&self.window).into())
    }
}

impl IInvokeProvider_Impl for ElementProvider_Impl {
    fn Invoke(&self) -> Result<()> {
        self.press()
    }
}

impl IToggleProvider_Impl for ElementProvider_Impl {
    fn Toggle(&self) -> Result<()> {
        self.press()
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        match self.current()?.role {
            Role::Switch { on } => Ok(toggle_state(on)),
            _ => Err(gone()),
        }
    }
}

impl IRangeValueProvider_Impl for ElementProvider_Impl {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is clamped to a percent before the cast"
    )]
    fn SetValue(&self, value: f64) -> Result<()> {
        let Some(Action::Slide(level)) = self.current()?.action else {
            return Err(gone());
        };
        let percent = value.clamp(0.0, FULL_PERCENT).round() as u8;
        self.window
            .press(Press::Action(Action::SetLevel(level, percent)));
        Ok(())
    }

    fn Value(&self) -> Result<f64> {
        match self.current()?.role {
            Role::Slider { percent } => Ok(f64::from(percent)),
            _ => Err(gone()),
        }
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn Maximum(&self) -> Result<f64> {
        Ok(FULL_PERCENT)
    }

    fn Minimum(&self) -> Result<f64> {
        Ok(0.0)
    }

    fn LargeChange(&self) -> Result<f64> {
        Ok(f64::from(LARGE_STEP))
    }

    fn SmallChange(&self) -> Result<f64> {
        Ok(f64::from(SMALL_STEP))
    }
}

impl IValueProvider_Impl for ElementProvider_Impl {
    fn SetValue(&self, value: &PCWSTR) -> Result<()> {
        let field = self.current()?.action.ok_or_else(gone)?;
        if value.is_null() {
            return Err(gone());
        }
        // SAFETY: the caller passes a text that ends in a nul and outlives the call.
        let text = unsafe { value.to_string() }?;
        let written = field.with_text(text).ok_or_else(gone)?;
        self.window.press(Press::Action(written));
        Ok(())
    }

    fn Value(&self) -> Result<BSTR> {
        let value = self.current()?.value.ok_or_else(gone)?;
        Ok(BSTR::from(value))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
}

pub(super) const fn toggle_state(on: bool) -> ToggleState {
    if on { ToggleState_On } else { ToggleState_Off }
}

const fn control_type(role: Role) -> UIA_CONTROLTYPE_ID {
    match role {
        Role::Button | Role::Switch { .. } => UIA_ButtonControlTypeId,
        Role::Slider { .. } => UIA_SliderControlTypeId,
        Role::Link => UIA_HyperlinkControlTypeId,
        Role::Text => UIA_TextControlTypeId,
        Role::Field { .. } => UIA_EditControlTypeId,
    }
}

fn focused_index(window: &Described) -> Option<usize> {
    let snapshot = window.snapshot();
    let focused = snapshot.focused.as_ref()?.hit;
    snapshot
        .elements
        .iter()
        .position(|element| element.hit == Some(focused))
}

fn screen_rect(window: &Described, area: Area) -> Result<UiaRect> {
    let rect = window_rect(window)?;
    let snapshot = window.snapshot();
    let scale = f64::from(snapshot.scale);
    Ok(UiaRect {
        left: f64::from(rect.left) + f64::from(snapshot.origin.0) + f64::from(area.left) * scale,
        top: f64::from(rect.top) + f64::from(snapshot.origin.1) + f64::from(area.top) * scale,
        width: f64::from(area.width) * scale,
        height: f64::from(area.height) * scale,
    })
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "positions inside a window are a few thousand pixels at most"
)]
fn scene_point(window: &Described, x: f64, y: f64) -> Result<Point> {
    let rect = window_rect(window)?;
    let snapshot = window.snapshot();
    if snapshot.scale <= 0.0 {
        return Err(gone());
    }
    Ok(Point {
        x: ((x - f64::from(rect.left)) as f32 - snapshot.origin.0) / snapshot.scale,
        y: ((y - f64::from(rect.top)) as f32 - snapshot.origin.1) / snapshot.scale,
    })
}

fn window_rect(window: &Described) -> Result<RECT> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer; a closed window makes the call fail.
    unsafe { GetWindowRect(window.window(), &raw mut rect) }?;
    Ok(rect)
}

fn is_visible(window: &Described) -> bool {
    // SAFETY: this only reads the state of the handle.
    unsafe { IsWindowVisible(window.window()) }.as_bool()
}

fn integers(values: &[i32]) -> Result<*mut SAFEARRAY> {
    let count = u32::try_from(values.len()).unwrap_or(u32::MAX);
    // SAFETY: plain allocation of a vector of 32 bit integers.
    let array = unsafe { SafeArrayCreateVector(VT_I4, 0, count) };
    if array.is_null() {
        return Err(Error::from_thread());
    }
    for (index, value) in (0i32..).zip(values) {
        // SAFETY: `index` is within the vector and `value` has the type of its elements.
        unsafe { SafeArrayPutElement(array, &raw const index, std::ptr::from_ref(value).cast()) }?;
    }
    Ok(array)
}

fn gone() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE.cast_signed()))
}
