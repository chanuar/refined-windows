#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preference {
    StartWithWindows,
    UsageAlerts,
    OwnTaskbar,
    ShowPill(usize),
}
