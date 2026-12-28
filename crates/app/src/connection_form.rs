use refined_windows_core::connections::{ConnectionsView, NetworkId};
use refined_windows_core::text_field::{TextEdit, TextField};

use crate::connections::ConnectionsReading;
use crate::wifi::WifiNetwork;
use crate::wifi_events::JoinProblem;
use crate::wifi_profile::Password;

const DOT: char = '\u{25CF}';

/// What the user is answering in the connections panel. It is forgotten when the view changes.
#[derive(Default)]
pub(crate) struct ConnectionForm {
    pub(crate) network: Option<WifiNetwork>,
    pub(crate) shows_text: bool,
    pub(crate) problem: Option<JoinProblem>,
    field: TextField,
}

impl ConnectionForm {
    pub(crate) fn for_network(network: WifiNetwork) -> Self {
        Self {
            network: Some(network),
            ..Self::default()
        }
    }

    pub(crate) fn edit(&mut self, edit: &TextEdit) {
        self.problem = None;
        self.field.edit(edit);
    }

    pub(crate) fn set_text(&mut self, text: &str) {
        self.problem = None;
        self.field.set(text);
    }

    pub(crate) fn text(&self) -> &str {
        self.field.text()
    }

    /// What the field shows, which are dots while the password is hidden.
    pub(crate) fn shown(&self) -> TextField {
        if self.shows_text {
            return self.field.clone();
        }
        self.field.with_each_character_as(DOT)
    }

    pub(crate) fn plain(&self) -> TextField {
        self.field.clone()
    }

    pub(crate) fn wants_password(&self) -> bool {
        self.network
            .as_ref()
            .is_some_and(|network| network.security.needs_password())
    }

    /// The network to join and its password, or why it is not worth trying.
    pub(crate) fn ready(&self) -> Option<Result<(NetworkId, Option<Password>), JoinProblem>> {
        let network = self.network.as_ref()?.id();
        if !self.wants_password() {
            return Some(Ok((network, None)));
        }
        Some(
            Password::new(self.text())
                .map(|password| (network, Some(password)))
                .ok_or(JoinProblem::ImpossiblePassword),
        )
    }

    /// The list takes over once the network works or the device is ready.
    pub(crate) fn view_after(
        &self,
        view: ConnectionsView,
        reading: &ConnectionsReading,
    ) -> ConnectionsView {
        let joined = |network: &WifiNetwork| reading.is_connected_to(&network.id());
        match view {
            ConnectionsView::Network if self.network.as_ref().is_some_and(joined) => {
                ConnectionsView::Wifi
            }
            ConnectionsView::NewDevices if reading.has_paired => ConnectionsView::Bluetooth,
            other => other,
        }
    }
}
