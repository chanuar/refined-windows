#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RadioKind {
    Wifi,
    Bluetooth,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConnectionsView {
    #[default]
    Main,
    Wifi,
    Bluetooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionsCommand {
    Toggle(RadioKind),
    Show(ConnectionsView),
    Link { device: u64, connect: bool },
}
