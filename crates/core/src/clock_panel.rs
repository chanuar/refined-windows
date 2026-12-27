#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockPanelCommand {
    MoveMonths(i32),
    ShowThisMonth,
    ToggleCalendar,
    ToggleApp(String),
    Scroll(i32),
}
