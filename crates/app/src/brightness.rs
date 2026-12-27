use std::collections::HashMap;

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DestroyPhysicalMonitors,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, GetMonitorBrightness,
    GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig, SetMonitorBrightness,
};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::core::BOOL;

const DONE: i32 = 0;

#[derive(Default)]
pub(crate) struct Screens {
    screens: Vec<ScreenControl>,
    arrangement: Vec<Connected>,
}

#[derive(PartialEq, Eq)]
struct Connected {
    monitor: isize,
    name: Option<String>,
}

pub(crate) struct ScreenControl {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) percent: u8,
    monitors: Vec<PHYSICAL_MONITOR>,
    answering: usize,
    range: Range,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Range {
    lowest: u32,
    highest: u32,
}

impl Range {
    fn percent_of(self, value: u32) -> u8 {
        let span = u64::from(self.highest - self.lowest);
        let above = u64::from(value.clamp(self.lowest, self.highest) - self.lowest);
        u8::try_from((above * 100 + span / 2) / span).unwrap_or(100)
    }

    fn value_of(self, percent: u8) -> u32 {
        let span = u64::from(self.highest - self.lowest);
        let above = (span * u64::from(percent.min(100)) + 50) / 100;
        self.lowest + u32::try_from(above).unwrap_or_default()
    }
}

impl Screens {
    /// Only the screens that answer; each one takes tens of milliseconds.
    pub(crate) fn find() -> Self {
        let names = friendly_names();
        Self {
            arrangement: arrangement(&names),
            screens: display_monitors()
                .into_iter()
                .filter_map(|monitor| ScreenControl::of(monitor, &names))
                .collect(),
        }
    }

    /// Only asks Windows which monitors there are, not the monitors.
    pub(crate) fn have_changed(&self) -> bool {
        self.arrangement != arrangement(&friendly_names())
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &ScreenControl> {
        self.screens.iter()
    }

    pub(crate) fn set_percent(&mut self, id: &str, percent: u8) {
        if let Some(screen) = self.screens.iter_mut().find(|screen| screen.id == id) {
            screen.set_percent(percent);
        }
    }
}

impl ScreenControl {
    fn of(monitor: HMONITOR, names: &HashMap<String, String>) -> Option<Self> {
        let id = device_name(monitor)?;
        let mut screen = Self {
            name: names.get(&id).cloned().unwrap_or_default(),
            id,
            percent: 0,
            monitors: physical_monitors(monitor),
            answering: 0,
            range: Range {
                lowest: 0,
                highest: 0,
            },
        };
        let (answering, range, value) =
            screen
                .monitors
                .iter()
                .enumerate()
                .find_map(|(index, monitor)| {
                    brightness(monitor).map(|(range, now)| (index, range, now))
                })?;
        screen.answering = answering;
        screen.range = range;
        screen.percent = range.percent_of(value);
        Some(screen)
    }

    fn set_percent(&mut self, percent: u8) {
        let Some(monitor) = self.monitors.get(self.answering) else {
            return;
        };
        let handle = monitor.hPhysicalMonitor;
        // SAFETY: the handle stays open until this value is dropped.
        let set = unsafe { SetMonitorBrightness(handle, self.range.value_of(percent)) };
        if set != 0 {
            self.percent = percent;
        }
    }
}

impl Drop for ScreenControl {
    fn drop(&mut self) {
        // SAFETY: the handles were opened by this value and are closed only here.
        let _closed = unsafe { DestroyPhysicalMonitors(&self.monitors) };
    }
}

fn brightness(monitor: &PHYSICAL_MONITOR) -> Option<(Range, u32)> {
    let (mut lowest, mut now, mut highest) = (0, 0, 0);
    let handle = monitor.hPhysicalMonitor;
    // SAFETY: the handle is open and the three out pointers belong to this frame.
    let read =
        unsafe { GetMonitorBrightness(handle, &raw mut lowest, &raw mut now, &raw mut highest) };
    (read != 0 && highest > lowest).then_some((Range { lowest, highest }, now))
}

fn physical_monitors(monitor: HMONITOR) -> Vec<PHYSICAL_MONITOR> {
    let mut count = 0;
    // SAFETY: `count` is a valid out pointer; a stale monitor only makes the call fail.
    let counted = unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &raw mut count) };
    if counted.is_err() {
        return Vec::new();
    }
    let mut monitors =
        vec![PHYSICAL_MONITOR::default(); usize::try_from(count).unwrap_or_default()];
    // SAFETY: the buffer has room for the monitors that were just counted.
    let opened = unsafe { GetPhysicalMonitorsFromHMONITOR(monitor, &mut monitors) };
    if opened.is_err() {
        monitors.clear();
    }
    monitors
}

fn display_monitors() -> Vec<HMONITOR> {
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: `collect_monitor` only runs during this call and gets a pointer to `monitors`.
    let _listed = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM((&raw mut monitors) as isize),
        )
    };
    monitors
}

extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _context: HDC,
    _area: *mut RECT,
    monitors: LPARAM,
) -> BOOL {
    // SAFETY: `monitors` is the vector that `display_monitors` keeps alive during the call.
    let monitors = unsafe { &mut *(monitors.0 as *mut Vec<HMONITOR>) };
    monitors.push(monitor);
    true.into()
}

fn arrangement(names: &HashMap<String, String>) -> Vec<Connected> {
    display_monitors()
        .into_iter()
        .map(|monitor| Connected {
            monitor: monitor.0 as isize,
            name: device_name(monitor).and_then(|id| names.get(&id).cloned()),
        })
        .collect()
}

fn device_name(monitor: HMONITOR) -> Option<String> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = u32::try_from(size_of::<MONITORINFOEXW>()).ok()?;
    let start = (&raw mut info).cast::<MONITORINFO>();
    // SAFETY: `info` has its size set, so Windows writes the longer structure that it is.
    unsafe { GetMonitorInfoW(monitor, start) }.ok().ok()?;
    Some(text_of(&info.szDevice))
}

fn friendly_names() -> HashMap<String, String> {
    active_paths()
        .iter()
        .filter_map(|path| Some((source_name(path)?, target_name(path)?)))
        .collect()
}

fn active_paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    let (mut path_count, mut mode_count) = (0, 0);
    // SAFETY: both counts are valid out pointers.
    let sized = unsafe {
        GetDisplayConfigBufferSizes(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut path_count,
            &raw mut mode_count,
        )
    };
    if sized.is_err() {
        return Vec::new();
    }
    let mut paths =
        vec![DISPLAYCONFIG_PATH_INFO::default(); usize::try_from(path_count).unwrap_or_default()];
    let mut modes =
        vec![DISPLAYCONFIG_MODE_INFO::default(); usize::try_from(mode_count).unwrap_or_default()];
    // SAFETY: both buffers have the lengths that the counts announce.
    let read = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &raw mut path_count,
            paths.as_mut_ptr(),
            &raw mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if read.is_err() {
        return Vec::new();
    }
    paths.truncate(usize::try_from(path_count).unwrap_or_default());
    paths
}

fn source_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: u32::try_from(size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>()).ok()?,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: the header announces the size and type of the structure it starts.
    let read = unsafe { DisplayConfigGetDeviceInfo((&raw mut name).cast()) };
    (read == DONE).then(|| text_of(&name.viewGdiDeviceName))
}

fn target_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: u32::try_from(size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>()).ok()?,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: the header announces the size and type of the structure it starts.
    let read = unsafe { DisplayConfigGetDeviceInfo((&raw mut name).cast()) };
    (read == DONE).then(|| text_of(&name.monitorFriendlyDeviceName))
}

fn text_of(units: &[u16]) -> String {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percents_cover_the_range_of_the_screen() {
        let narrow = Range {
            lowest: 20,
            highest: 70,
        };
        assert_eq!(narrow.value_of(0), 20);
        assert_eq!(narrow.value_of(50), 45);
        assert_eq!(narrow.value_of(100), 70);
        assert_eq!(narrow.percent_of(45), 50);
        assert_eq!(narrow.percent_of(5), 0);
        assert_eq!(narrow.percent_of(900), 100);
        let usual = Range {
            lowest: 0,
            highest: 100,
        };
        for percent in 0..=100 {
            assert_eq!(usual.percent_of(usual.value_of(percent)), percent);
        }
    }
}
