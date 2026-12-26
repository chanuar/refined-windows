#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayGesture {
    Press,
    ShowMenu,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayCommand {
    pub icon: String,
    pub gesture: TrayGesture,
}
