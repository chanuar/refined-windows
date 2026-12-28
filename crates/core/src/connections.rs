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
    /// One network that needs a password or a confirmation before joining it.
    Network,
    Bluetooth,
    NewDevices,
}

/// An open network and a protected one can share their name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NetworkId {
    pub name: String,
    pub secured: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionsCommand {
    Toggle(RadioKind),
    Show(ConnectionsView),
    GoBack(ConnectionsView),
    Link {
        device: u64,
        connect: bool,
    },
    Choose(NetworkId),
    /// Uses what is written in the field.
    Submit,
    Leave(NetworkId),
    /// The field for the password of a network or the code of a device.
    EditText,
    SetText(String),
    ToggleHiddenText,
    Pair(String),
    AnswerPairing {
        accept: bool,
    },
}
