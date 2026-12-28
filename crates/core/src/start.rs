use crate::dock_drag::DropSpot;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartCommand {
    EditSearch,
    SetSearch(String),
    ShowPinned,
    ShowAllApps,
    OpenApp(String),
    OpenFile(String),
    ShowMenu(StartMenu),
    /// The menu of an app, where the pointer is.
    ShowMenuAt(String, (i32, i32)),
    CloseMenu,
    Pin(String),
    Unpin(String),
    MovePin(DropSpot),
    PinToTaskbar(String),
    ShowInFolder(String),
    OpenInstalledApps,
    OpenWindowsSearch,
    OpenWindowsSettings,
    Power(PowerCommand),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartMenu {
    App(String),
    Power,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerCommand {
    Lock,
    SignOut,
    Sleep,
    Restart,
    ShutDown,
}

impl StartCommand {
    /// What leaves the menu for something else.
    pub const fn closes_the_panel(&self) -> bool {
        matches!(
            self,
            Self::OpenApp(_)
                | Self::OpenFile(_)
                | Self::ShowInFolder(_)
                | Self::OpenInstalledApps
                | Self::OpenWindowsSearch
                | Self::OpenWindowsSettings
                | Self::Power(_)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_something_closes_the_menu_and_arranging_it_does_not() {
        let id = || "editor".to_owned();
        assert!(StartCommand::OpenApp(id()).closes_the_panel());
        assert!(StartCommand::Power(PowerCommand::Lock).closes_the_panel());
        for command in [
            StartCommand::Pin(id()),
            StartCommand::Unpin(id()),
            StartCommand::PinToTaskbar(id()),
            StartCommand::ShowMenu(StartMenu::Power),
            StartCommand::ShowAllApps,
        ] {
            assert!(!command.closes_the_panel(), "{command:?}");
        }
    }
}
