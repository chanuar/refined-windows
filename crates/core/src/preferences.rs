#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preference {
    StartWithWindows,
    UsageAlerts,
    OwnTaskbar,
    TaskbarIslands,
    CountNotifications,
    WindowsKeyOpensStart,
    ShowRecentFiles,
    CheckForUpdates,
    Language,
    ShowPill(usize),
}
