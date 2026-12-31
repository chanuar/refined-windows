use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use refined_windows_core::dock::{AppId, DockWindow, WindowId, WindowTraits};
use refined_windows_core::layout::Rect;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetClassNameW,
    GetForegroundWindow, GetLastActivePopup, GetWindow, GetWindowLongPtrW, GetWindowPlacement,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, SC_CLOSE,
    SC_MINIMIZE, SC_RESTORE, SHOW_WINDOW_CMD, SW_MINIMIZE, SW_RESTORE, SetForegroundWindow,
    ShowWindowAsync, WINDOWPLACEMENT, WM_CLOSE, WM_SYSCOMMAND, WPF_RESTORETOMAXIMIZED,
    WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

const SHELL_CLASSES: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];
const MAX_PATH_CHARACTERS: usize = 32_768;
const MAX_USER_MODEL_ID_CHARACTERS: usize = 131;
const EXPLORER_USER_MODEL_ID: &str = "Microsoft.Windows.Explorer";
const WINDOW_APP_PREFIX: &str = "window:";
const USUAL_PROPORTION: f32 = 16.0 / 9.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppSource {
    pub(crate) user_model_id: Option<String>,
    pub(crate) executable: Option<PathBuf>,
}

impl AppSource {
    pub(crate) fn app_id(&self) -> Option<AppId> {
        self.user_model_id.as_deref().map(AppId::new).or_else(|| {
            self.executable
                .as_deref()
                .and_then(|path| path.to_str())
                .map(AppId::new)
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct OpenWindow {
    pub(crate) dock: DockWindow,
    pub(crate) source: AppSource,
    pub(crate) monitor: Option<Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowState {
    id: WindowId,
    minimized: bool,
    monitor: Option<Rect>,
}

impl OpenWindow {
    pub(crate) const fn state(&self) -> WindowState {
        WindowState {
            id: self.dock.id,
            minimized: self.dock.minimized,
            monitor: self.monitor,
        }
    }
}

/// The program of a window never changes, and asking for it is most of the work of listing them.
#[derive(Default)]
pub(crate) struct KnownPrograms(HashMap<(WindowId, u32), WindowProcess>);

impl KnownPrograms {
    fn of(&mut self, window: WindowId, process: u32) -> WindowProcess {
        self.0.get(&(window, process)).cloned().unwrap_or_else(|| {
            let found = window_process(process);
            if found.executable.is_some() {
                self.0.insert((window, process), found.clone());
            }
            found
        })
    }

    fn forget_closed(&mut self, open: &[OpenWindow]) {
        self.0
            .retain(|(window, _), _| open.iter().any(|open| open.dock.id == *window));
    }
}

pub(crate) fn open_windows(known: &mut KnownPrograms) -> Vec<OpenWindow> {
    let open: Vec<OpenWindow> = taskbar_handles()
        .into_iter()
        .map(|window| describe(window, known))
        .collect();
    known.forget_closed(&open);
    open
}

pub(crate) fn window_states() -> Vec<WindowState> {
    let mut states: Vec<WindowState> = taskbar_handles()
        .into_iter()
        .map(|window| WindowState {
            id: id_of(window),
            minimized: is_minimized(window),
            monitor: monitor_of(window),
        })
        .collect();
    sort_states(&mut states);
    states
}

pub(crate) fn sort_states(states: &mut [WindowState]) {
    states.sort_unstable_by_key(|state| state.id.0);
}

fn taskbar_handles() -> Vec<HWND> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: `collect` only runs during this call and receives a pointer to `handles`, which
    // outlives it.
    let _listed = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut handles) as isize)) };
    let own_process = std::process::id();
    handles.retain(|&window| shows_in_taskbar(window, own_process));
    handles
}

pub(crate) fn foreground() -> Option<WindowId> {
    // SAFETY: GetForegroundWindow has no preconditions and may return a null handle.
    let window = unsafe { GetForegroundWindow() };
    (!window.is_invalid()).then(|| id_of(window_on_taskbar(window)))
}

/// A dialog has no button of its own on the taskbar; it counts as the window it belongs to.
fn window_on_taskbar(window: HWND) -> HWND {
    if traits_of(window).shows_in_taskbar() {
        return window;
    }
    // SAFETY: GetAncestor only reads from the handle.
    let owner = unsafe { GetAncestor(window, GA_ROOTOWNER) };
    if owner.is_invalid() { window } else { owner }
}

/// Windows hides the windows of other virtual desktops without closing them.
pub(crate) fn on_another_desktop(id: WindowId) -> bool {
    is_cloaked(window_of(id))
}

pub(crate) fn title(id: WindowId) -> String {
    let mut title = [0u16; 256];
    // SAFETY: `title` is a writable buffer whose length is passed through the slice; a closed
    // window reads as empty.
    let length = unsafe { GetWindowTextW(window_of(id), &mut title) };
    String::from_utf16_lossy(&title[..usize::try_from(length).unwrap_or_default()])
}

/// How wide a window is for its height, also while it is minimized.
pub(crate) fn proportion(id: WindowId) -> f32 {
    let window = window_of(id);
    let area = if is_minimized(window) {
        restored_area(window)
    } else {
        frame_of(window)
    };
    area.filter(|area| area.width() > 0 && area.height() > 0)
        .map_or(USUAL_PROPORTION, |area| {
            pixels(area.width()) / pixels(area.height())
        })
}

fn pixels(length: i32) -> f32 {
    f32::from(i16::try_from(length).unwrap_or(i16::MAX))
}

fn frame_of(window: HWND) -> Option<Rect> {
    let mut frame = RECT::default();
    // SAFETY: `frame` is a RECT, the type DWM writes for this attribute, and its size is passed.
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            u32::try_from(size_of::<RECT>()).ok()?,
        )
    }
    .ok()?;
    Some(rect_of(frame))
}

fn restored_area(window: HWND) -> Option<Rect> {
    let mut placement = WINDOWPLACEMENT {
        length: u32::try_from(size_of::<WINDOWPLACEMENT>()).ok()?,
        ..WINDOWPLACEMENT::default()
    };
    // SAFETY: `placement` has its size set and is a valid out pointer.
    unsafe { GetWindowPlacement(window, &raw mut placement) }.ok()?;
    if placement.flags.contains(WPF_RESTORETOMAXIMIZED) {
        return monitor_of(window);
    }
    Some(rect_of(placement.rcNormalPosition))
}

const fn rect_of(area: RECT) -> Rect {
    Rect {
        left: area.left,
        top: area.top,
        right: area.right,
        bottom: area.bottom,
    }
}

pub(crate) fn close(id: WindowId) {
    let window = window_of(id);
    // SAFETY: WM_CLOSE carries no pointers; a closed window makes the post fail.
    let posted = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    if posted.is_err() {
        ask_as_title_bar(window, SC_CLOSE);
    }
}

pub(crate) fn activate(id: WindowId) {
    let window = window_of(id);
    // SAFETY: IsIconic only reads from the handle.
    if unsafe { IsIconic(window) }.as_bool() {
        change_size(window, SW_RESTORE, SC_RESTORE);
    }
    // SAFETY: SetForegroundWindow only acts on the handle; a closed window makes it fail.
    let _activated = unsafe { SetForegroundWindow(window_taking_input(window)) };
}

/// A window waiting for one of its dialogs takes no input, but the dialog does.
fn window_taking_input(window: HWND) -> HWND {
    // SAFETY: IsWindowEnabled only reads from the handle.
    if unsafe { IsWindowEnabled(window) }.as_bool() {
        return window;
    }
    // SAFETY: GetLastActivePopup only reads from the handle.
    let dialog = unsafe { GetLastActivePopup(window) };
    if dialog.is_invalid() { window } else { dialog }
}

pub(crate) fn minimize(id: WindowId) {
    change_size(window_of(id), SW_MINIMIZE, SC_MINIMIZE);
}

fn change_size(window: HWND, command: SHOW_WINDOW_CMD, title_bar_command: u32) {
    // SAFETY: ShowWindowAsync only acts on the handle; a closed window makes it fail, and a
    // window that does not respond cannot block this thread.
    if !unsafe { ShowWindowAsync(window, command) }.as_bool() {
        ask_as_title_bar(window, title_bar_command);
    }
}

/// Windows of elevated programs refuse other requests from a program that is not elevated.
fn ask_as_title_bar(window: HWND, command: u32) {
    let Ok(command) = usize::try_from(command) else {
        return;
    };
    // SAFETY: the message carries a number by value; a closed window makes the post fail.
    let _posted = unsafe { PostMessageW(Some(window), WM_SYSCOMMAND, WPARAM(command), LPARAM(0)) };
}

pub(crate) extern "system" fn collect(window: HWND, handles: LPARAM) -> BOOL {
    // SAFETY: `handles` carries the pointer to the vector `open_windows` passed to EnumWindows,
    // which is alive and not otherwise borrowed while the enumeration runs.
    let handles = unsafe { &mut *(handles.0 as *mut Vec<HWND>) };
    handles.push(window);
    BOOL::from(true)
}

fn shows_in_taskbar(window: HWND, own_process: u32) -> bool {
    traits_of(window).shows_in_taskbar()
        && !SHELL_CLASSES.contains(&class_of(window).as_str())
        && process_of(window) != own_process
}

fn is_minimized(window: HWND) -> bool {
    // SAFETY: IsIconic only reads from the handle.
    unsafe { IsIconic(window) }.as_bool()
}

fn describe(window: HWND, known: &mut KnownPrograms) -> OpenWindow {
    let id = id_of(window);
    let WindowProcess {
        executable,
        package_app,
    } = known.of(id, process_of(window));
    let source = AppSource {
        user_model_id: user_model_id(window)
            .or(package_app)
            .or_else(|| executable.as_deref().and_then(implicit_user_model_id)),
        executable,
    };
    OpenWindow {
        dock: DockWindow {
            id,
            app: source.app_id().unwrap_or_else(|| app_of_window(id)),
            minimized: is_minimized(window),
        },
        source,
        monitor: monitor_of(window),
    }
}

fn monitor_of(window: HWND) -> Option<Rect> {
    // SAFETY: MonitorFromWindow only reads from the handle; a minimized window reports the
    // monitor it will restore to.
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?,
        ..MONITORINFO::default()
    };
    // SAFETY: `monitor` was just returned by MonitorFromWindow and `info` has its size set.
    unsafe { GetMonitorInfoW(monitor, &raw mut info) }
        .ok()
        .ok()?;
    Some(rect_of(info.rcMonitor))
}

fn traits_of(window: HWND) -> WindowTraits {
    // SAFETY: GetWindowLongPtrW only reads from the handle.
    let extended = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) };
    let has = |flag: u32| u32::try_from(extended).is_ok_and(|style| style & flag == flag);
    WindowTraits {
        // SAFETY: IsWindowVisible only reads from the handle.
        visible: unsafe { IsWindowVisible(window) }.as_bool(),
        cloaked: is_cloaked(window),
        // SAFETY: GetWindow only reads from the handle.
        owned: unsafe { GetWindow(window, GW_OWNER) }.is_ok_and(|owner| !owner.is_invalid()),
        tool_window: has(WS_EX_TOOLWINDOW.0),
        app_window: has(WS_EX_APPWINDOW.0),
        no_activate: has(WS_EX_NOACTIVATE.0),
    }
}

fn is_cloaked(window: HWND) -> bool {
    let mut cloaked: u32 = 0;
    // SAFETY: `cloaked` is a DWORD, the type DWM writes for DWMWA_CLOAKED, and its size is
    // passed.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            u32::try_from(size_of::<u32>()).unwrap_or_default(),
        )
    };
    read.is_ok() && cloaked != 0
}

fn implicit_user_model_id(executable: &Path) -> Option<String> {
    let name = executable.file_name()?.to_str()?;
    name.eq_ignore_ascii_case("explorer.exe")
        .then(|| EXPLORER_USER_MODEL_ID.to_owned())
}

fn class_of(window: HWND) -> String {
    let mut class = [0u16; 64];
    // SAFETY: `class` is a writable buffer whose length is passed through the slice.
    let length = unsafe { GetClassNameW(window, &mut class) };
    String::from_utf16_lossy(&class[..usize::try_from(length).unwrap_or_default()])
}

pub(crate) fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
    process
}

fn user_model_id(window: HWND) -> Option<String> {
    // SAFETY: the handle comes from EnumWindows; a closed window makes the call fail.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(window) }.ok()?;
    stored_user_model_id(&store)
}

pub(crate) fn stored_user_model_id(store: &IPropertyStore) -> Option<String> {
    let key = PKEY_AppUserModel_ID;
    // SAFETY: `key` is a valid property key that outlives the call.
    let mut value = unsafe { store.GetValue(&raw const key) }.ok()?;
    // SAFETY: `value` was filled in by GetValue above.
    let text = unsafe { PropVariantToStringAlloc(&raw const value) }
        .ok()
        .and_then(take_co_task_string);
    // SAFETY: `value` is a PROPVARIANT owned by this frame and is not used afterwards.
    let _cleared = unsafe { PropVariantClear(&raw mut value) };
    text.filter(|text| !text.is_empty())
}

pub(crate) fn take_co_task_string(text: PWSTR) -> Option<String> {
    // SAFETY: `text` is a null-terminated string allocated by the system with CoTaskMemAlloc.
    let owned = unsafe { text.to_string() }.ok();
    // SAFETY: the string is freed once, here, and not read afterwards.
    unsafe { CoTaskMemFree(Some(text.0.cast_const().cast())) };
    owned
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct WindowProcess {
    pub(crate) executable: Option<PathBuf>,
    pub(crate) package_app: Option<String>,
}

pub(crate) fn window_process(process: u32) -> WindowProcess {
    // SAFETY: OpenProcess only reads its arguments; the handle is closed below.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) })
    else {
        return WindowProcess::default();
    };
    let found = WindowProcess {
        executable: executable(handle),
        package_app: package_app(handle),
    };
    // SAFETY: `handle` is open and is not used after this call.
    let _closed = unsafe { CloseHandle(handle) };
    found
}

fn package_app(process: HANDLE) -> Option<String> {
    let mut id = [0u16; MAX_USER_MODEL_ID_CHARACTERS];
    let mut length = u32::try_from(id.len()).unwrap_or_default();
    // SAFETY: `process` is open and `id` is writable for `length` characters.
    let status = unsafe {
        GetApplicationUserModelId(process, &raw mut length, Some(PWSTR(id.as_mut_ptr())))
    };
    status.ok().ok()?;
    let length = usize::try_from(length).ok()?.saturating_sub(1);
    Some(String::from_utf16_lossy(id.get(..length)?))
}

fn executable(process: HANDLE) -> Option<PathBuf> {
    let mut buffer = vec![0u16; MAX_PATH_CHARACTERS];
    let mut length = u32::try_from(buffer.len()).unwrap_or_default();
    // SAFETY: `buffer` is writable for `length` characters and `length` is a valid in/out pointer.
    let read = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &raw mut length,
        )
    };
    read.ok()?;
    buffer.truncate(usize::try_from(length).unwrap_or_default());
    Some(PathBuf::from(String::from_utf16_lossy(&buffer)))
}

pub(crate) fn app_of_window(id: WindowId) -> AppId {
    AppId::new(&format!("{WINDOW_APP_PREFIX}{}", id.0))
}

pub(crate) fn window_of_app(app: &AppId) -> Option<WindowId> {
    app.as_str()
        .strip_prefix(WINDOW_APP_PREFIX)?
        .parse()
        .ok()
        .map(WindowId)
}

pub(crate) fn id_of(window: HWND) -> WindowId {
    WindowId(window.0 as usize as u64)
}

pub(crate) fn window_of(id: WindowId) -> HWND {
    HWND(usize::try_from(id.0).unwrap_or_default() as *mut c_void)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_of_a_window_is_asked_for_once_and_forgotten_when_it_closes() {
        let own = std::process::id();
        let mut known = KnownPrograms::default();
        assert_eq!(known.of(WindowId(1), own), window_process(own));
        let remembered = WindowProcess {
            executable: Some(PathBuf::from(r"C:\Apps\Remembered.exe")),
            package_app: None,
        };
        known.0.insert((WindowId(1), own), remembered.clone());
        assert_eq!(known.of(WindowId(1), own), remembered);
        assert_eq!(known.of(WindowId(2), own), window_process(own));
        known.forget_closed(&[]);
        assert!(known.0.is_empty());
    }

    #[test]
    fn a_program_that_could_not_be_read_is_asked_for_again() {
        let mut known = KnownPrograms::default();
        assert_eq!(known.of(WindowId(1), 0), WindowProcess::default());
        assert!(known.0.is_empty());
    }

    #[test]
    fn a_window_without_an_app_gets_its_own_id() {
        let app = app_of_window(WindowId(4242));
        assert_eq!(window_of_app(&app), Some(WindowId(4242)));
    }

    #[test]
    fn real_apps_are_not_mistaken_for_windows() {
        assert_eq!(
            window_of_app(&AppId::new("Microsoft.Windows.Explorer")),
            None
        );
        assert_eq!(window_of_app(&AppId::new(r"C:\Apps\window:7.exe")), None);
    }

    #[test]
    fn explorer_windows_take_the_explorer_app_id() {
        assert_eq!(
            implicit_user_model_id(Path::new(r"C:\Windows\EXPLORER.EXE")).as_deref(),
            Some(EXPLORER_USER_MODEL_ID)
        );
        assert_eq!(
            implicit_user_model_id(Path::new(r"C:\Apps\editor.exe")),
            None
        );
    }
}
