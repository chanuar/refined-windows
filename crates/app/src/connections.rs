use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use refined_windows_core::connections::{
    ConnectionsCommand, ConnectionsView, NetworkId, RadioKind,
};
use refined_windows_core::slider::stepped;
use refined_windows_core::text_field::TextEdit;
use refined_windows_shell::start_com_thread;
use windows::Win32::System::Com::COINIT_MULTITHREADED;

use crate::bluetooth_audio::BluetoothAudio;
use crate::brightness::Screens;
use crate::connection_form::ConnectionForm;
use crate::error_log::Incidents;
use crate::network::Network;
use crate::new_devices::{Finder, NewDevice, PairProblem, Pairing, PairingStep};
use crate::radios::{self, Link, PairedDevice, RadioProblem};
use crate::wifi::{Joining, NearbyNetworks, WifiClient, WifiNetwork};
use crate::wifi_events::JoinProblem;
use crate::wifi_profile::Password;

const LOG_NAME: &str = "Connections";
const READ_EVERY: Duration = Duration::from_secs(2);
const READ_EVERY_WHILE_LINKING: Duration = Duration::from_millis(500);
const SCAN_EVERY: Duration = Duration::from_secs(10);
/// Windows takes up to four seconds to complete a scan, and longer right after turning on.
const FIRST_SCAN: Duration = Duration::from_secs(8);
const LONGEST_LINK: Duration = Duration::from_secs(15);
const LONGEST_JOIN: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Join {
    pub(crate) network: NetworkId,
    pub(crate) state: JoinState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JoinState {
    Trying,
    Failed(JoinProblem),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ConnectionsReading {
    pub(crate) wifi_on: Option<bool>,
    pub(crate) bluetooth_on: Option<bool>,
    pub(crate) wired: bool,
    pub(crate) wifi_name: Option<String>,
    pub(crate) networks: NearbyNetworks,
    pub(crate) devices: Vec<PairedDevice>,
    pub(crate) screens: Vec<Screen>,
    pub(crate) problem: Option<(RadioKind, RadioProblem)>,
    pub(crate) join: Option<Join>,
    pub(crate) new_devices: Vec<NewDevice>,
    pub(crate) pairing: Option<(NewDevice, PairingStep)>,
    /// The device that was being added is ready.
    pub(crate) has_paired: bool,
}

impl ConnectionsReading {
    pub(crate) fn network(&self, id: &NetworkId) -> Option<&WifiNetwork> {
        let NearbyNetworks::Found(networks) = &self.networks else {
            return None;
        };
        networks.iter().find(|network| network.id() == *id)
    }

    pub(crate) fn is_connected_to(&self, id: &NetworkId) -> bool {
        self.network(id).is_some_and(|network| network.connected)
    }

    pub(crate) fn join_of(&self, id: &NetworkId) -> Option<JoinState> {
        let join = self.join.as_ref().filter(|join| join.network == *id)?;
        Some(join.state)
    }

    pub(crate) const fn radio(&self, kind: RadioKind) -> Option<bool> {
        match kind {
            RadioKind::Wifi => self.wifi_on,
            RadioKind::Bluetooth => self.bluetooth_on,
        }
    }

    const fn radio_mut(&mut self, kind: RadioKind) -> &mut Option<bool> {
        match kind {
            RadioKind::Wifi => &mut self.wifi_on,
            RadioKind::Bluetooth => &mut self.bluetooth_on,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Screen {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) percent: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Request {
    Turn(RadioKind, bool),
    SetBrightness(String, u8),
    Link { device: u64, connect: bool },
    Join(NetworkId, Option<Password>),
    Leave(NetworkId),
    Pair(String),
    AnswerPairing { accept: bool, code: String },
    Watch(Option<ConnectionsView>),
}

struct Numbered {
    number: u64,
    request: Request,
}

#[derive(Default)]
struct Published {
    /// The last request that the reading already includes.
    applied: u64,
    reading: Arc<ConnectionsReading>,
}

type Shared = Arc<Mutex<Published>>;

/// What the user just asked for, shown at once and until Windows confirms it.
#[derive(Default)]
struct Asked {
    radios: HashMap<RadioKind, (u64, bool)>,
    brightness: HashMap<String, (u64, u8)>,
    links: HashMap<u64, (u64, bool)>,
    join: Option<(u64, NetworkId)>,
}

impl Asked {
    fn forget_applied(&mut self, applied: u64) {
        self.radios.retain(|_, (number, _)| *number > applied);
        self.brightness.retain(|_, (number, _)| *number > applied);
        self.links.retain(|_, (number, _)| *number > applied);
        self.join.take_if(|(number, _)| *number <= applied);
    }

    fn put_on(&self, reading: &mut ConnectionsReading) {
        for (&kind, &(_, on)) in &self.radios {
            if let Some(shown) = reading.radio_mut(kind) {
                *shown = on;
            }
        }
        if let Some((_, network)) = &self.join {
            reading.join = Some(Join {
                network: network.clone(),
                state: JoinState::Trying,
            });
        }
        for device in &mut reading.devices {
            if let Some(&(_, connect)) = self.links.get(&device.address) {
                device.link = Some(Link::Changing { connect });
            }
        }
        for screen in &mut reading.screens {
            if let Some(&(_, percent)) = self.brightness.get(&screen.id) {
                screen.percent = percent;
            }
        }
    }
}

pub(crate) struct Connections {
    requests: Sender<Numbered>,
    published: Shared,
    asked: Asked,
    sent: u64,
    watched: Option<ConnectionsView>,
    form: ConnectionForm,
}

impl Connections {
    pub(crate) fn start(
        incidents: Incidents,
        on_change: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let (requests, inbox) = mpsc::channel();
        let published = Shared::default();
        let shared = Arc::clone(&published);
        start_com_thread("connections", COINIT_MULTITHREADED, move || {
            Worker::new(shared, incidents, on_change).run(&inbox);
        })
        .ok()?;
        Some(Self::new(requests, published))
    }

    fn new(requests: Sender<Numbered>, published: Shared) -> Self {
        Self {
            requests,
            published,
            asked: Asked::default(),
            sent: 0,
            watched: None,
            form: ConnectionForm::default(),
        }
    }

    pub(crate) fn reading(&mut self) -> ConnectionsReading {
        let mut reading = {
            let published = lock(&self.published);
            self.asked.forget_applied(published.applied);
            ConnectionsReading::clone(&published.reading)
        };
        self.asked.put_on(&mut reading);
        if let Some(view) = self.watched {
            self.follow(Some(self.form.view_after(view, &reading)));
        }
        reading
    }

    pub(crate) fn view(&self) -> ConnectionsView {
        self.watched.unwrap_or_default()
    }

    pub(crate) const fn form(&self) -> &ConnectionForm {
        &self.form
    }

    pub(crate) fn typed(&mut self, edit: &TextEdit) {
        self.form.edit(edit);
    }

    pub(crate) fn run(&mut self, command: ConnectionsCommand) {
        match command {
            ConnectionsCommand::Toggle(kind) => self.toggle(kind),
            ConnectionsCommand::Show(view) | ConnectionsCommand::GoBack(view) => {
                self.follow(Some(view));
            }
            ConnectionsCommand::Choose(network) => self.choose(&network),
            ConnectionsCommand::Submit => self.submit(),
            ConnectionsCommand::Leave(network) => {
                self.send(Request::Leave(network));
            }
            ConnectionsCommand::EditText => {}
            ConnectionsCommand::SetText(text) => self.form.set_text(&text),
            ConnectionsCommand::ToggleHiddenText => self.form.shows_text = !self.form.shows_text,
            ConnectionsCommand::Pair(device) => {
                self.send(Request::Pair(device));
            }
            ConnectionsCommand::AnswerPairing { accept } => self.answer_pairing(accept),
            ConnectionsCommand::Link { device, .. } if self.is_changing(device) => {}
            ConnectionsCommand::Link { device, connect } => {
                let number = self.send(Request::Link { device, connect });
                self.asked.links.insert(device, (number, connect));
            }
        }
    }

    /// A network that Windows remembers is joined at once, unless its password stopped working.
    fn choose(&mut self, id: &NetworkId) {
        let reading = self.reading();
        let Some(network) = reading.network(id) else {
            return;
        };
        let join = reading.join_of(id);
        if join == Some(JoinState::Trying) {
            return;
        }
        if network.saved_as.is_some() && join != Some(JoinState::Failed(JoinProblem::WrongPassword))
        {
            self.join(id.clone(), None);
        } else {
            self.follow(Some(ConnectionsView::Network));
            self.form = ConnectionForm::for_network(network.clone());
        }
    }

    fn submit(&mut self) {
        if self.view() == ConnectionsView::NewDevices {
            self.answer_pairing(true);
            return;
        }
        match self.form.ready() {
            Some(Ok((network, password))) => self.join(network, password),
            Some(Err(problem)) => self.form.problem = Some(problem),
            None => {}
        }
    }

    fn join(&mut self, network: NetworkId, password: Option<Password>) {
        if self.reading().join_of(&network) != Some(JoinState::Trying) {
            let number = self.send(Request::Join(network.clone(), password));
            self.asked.join = Some((number, network));
        }
    }

    fn answer_pairing(&mut self, accept: bool) {
        let code = self.form.text().to_owned();
        self.form = ConnectionForm::default();
        self.send(Request::AnswerPairing { accept, code });
    }

    fn is_changing(&mut self, address: u64) -> bool {
        self.reading().devices.iter().any(|device| {
            device.address == address && matches!(device.link, Some(Link::Changing { .. }))
        })
    }

    fn toggle(&mut self, kind: RadioKind) {
        if let Some(on) = self.reading().radio(kind) {
            let number = self.send(Request::Turn(kind, !on));
            self.asked.radios.insert(kind, (number, !on));
        }
    }

    pub(crate) fn set_brightness(&mut self, screen: &str, percent: u8) {
        let number = self.send(Request::SetBrightness(screen.to_owned(), percent));
        self.asked
            .brightness
            .insert(screen.to_owned(), (number, percent));
    }

    pub(crate) fn step_brightness(&mut self, screen: &str, step: i8) {
        let reading = self.reading();
        if let Some(shown) = reading.screens.iter().find(|shown| shown.id == screen) {
            self.set_brightness(screen, stepped(shown.percent, step));
        }
    }

    pub(crate) fn watch(&mut self, shown: bool) {
        self.follow(shown.then(ConnectionsView::default));
    }

    fn follow(&mut self, view: Option<ConnectionsView>) {
        if self.watched != view {
            self.form = ConnectionForm::default();
            self.watched = view;
            self.send(Request::Watch(view));
        }
    }

    fn send(&mut self, request: Request) -> u64 {
        self.sent += 1;
        let _sent = self.requests.send(Numbered {
            number: self.sent,
            request,
        });
        self.sent
    }
}

fn lock(published: &Mutex<Published>) -> MutexGuard<'_, Published> {
    published.lock().unwrap_or_else(PoisonError::into_inner)
}

struct LinkAttempt {
    connect: bool,
    until: Instant,
}

impl LinkAttempt {
    fn state(&self, connected: bool, now: Instant) -> Option<Link> {
        let connect = self.connect;
        if connected == connect {
            None
        } else if now < self.until {
            Some(Link::Changing { connect })
        } else {
            Some(Link::Failed { connect })
        }
    }
}

struct JoinAttempt {
    network: NetworkId,
    joining: Joining,
    until: Instant,
}

struct Worker<F> {
    watching: Option<ConnectionsView>,
    screens: Screens,
    wifi: Option<WifiClient>,
    join: Option<JoinAttempt>,
    finder: Option<Finder>,
    pairing: Option<Pairing>,
    scanned_at: Option<Instant>,
    searching_since: Option<Instant>,
    devices_read_at: Option<Instant>,
    links: HashMap<u64, LinkAttempt>,
    reading: ConnectionsReading,
    applied: u64,
    shared: Shared,
    incidents: Incidents,
    on_change: F,
}

impl<F: Fn()> Worker<F> {
    fn new(shared: Shared, incidents: Incidents, on_change: F) -> Self {
        Self {
            watching: None,
            screens: Screens::default(),
            wifi: None,
            join: None,
            finder: None,
            pairing: None,
            scanned_at: None,
            searching_since: None,
            devices_read_at: None,
            links: HashMap::new(),
            reading: ConnectionsReading::default(),
            applied: 0,
            shared,
            incidents,
            on_change,
        }
    }

    fn run(mut self, inbox: &Receiver<Numbered>) {
        self.read_connections();
        self.read_screens();
        self.publish(0);
        loop {
            let first = if self.watching.is_some() || self.join.is_some() {
                match inbox.recv_timeout(self.read_every()) {
                    Ok(request) => Some(request),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match inbox.recv() {
                    Ok(request) => Some(request),
                    Err(_) => return,
                }
            };
            self.answer(first.into_iter().chain(inbox.try_iter()).collect());
        }
    }

    fn is_linking(&self) -> bool {
        let changing = |device: &PairedDevice| matches!(device.link, Some(Link::Changing { .. }));
        self.reading.devices.iter().any(changing)
    }

    /// Joining a network is followed closely, and Windows takes its time to list the devices.
    fn are_devices_due(&self) -> bool {
        let is_old = || {
            self.devices_read_at
                .is_none_or(|at| at.elapsed() >= READ_EVERY)
        };
        self.join.is_none() || self.is_linking() || (self.watching.is_some() && is_old())
    }

    fn read_every(&self) -> Duration {
        if self.join.is_some()
            || self.watching == Some(ConnectionsView::NewDevices)
            || self.is_linking()
        {
            READ_EVERY_WHILE_LINKING
        } else {
            READ_EVERY
        }
    }

    fn answer(&mut self, batch: Vec<Numbered>) {
        let applied = batch
            .iter()
            .map(|request| request.number)
            .fold(self.applied, u64::max);
        let mut read = batch.is_empty();
        let mut opened = false;
        for request in without_repeated_levels(batch) {
            match request {
                Request::Turn(kind, on) => {
                    let turned = radios::turn(kind, on);
                    if let Err(problem) = &turned {
                        self.incidents
                            .write(LOG_NAME, format!("{kind:?} could not change: {problem:?}"));
                    }
                    self.reading.problem = turned.err().map(|problem| (kind, problem));
                    self.scanned_at = None;
                    self.searching_since = None;
                    read = true;
                }
                Request::SetBrightness(screen, percent) => {
                    self.screens.set_percent(&screen, percent);
                    self.list_screens();
                }
                Request::Link { device, connect } => {
                    self.ask_link(device, connect);
                    read = true;
                }
                Request::Join(network, password) => {
                    self.ask_join(network, password.as_ref());
                    read = true;
                }
                Request::Leave(network) => {
                    if let Some(wifi) = &self.wifi {
                        wifi.leave(&network);
                    }
                    read = true;
                }
                Request::Pair(device) => {
                    let is_pairing = |pairing: &Pairing| pairing.device.id == device;
                    if self.pairing.as_ref().is_some_and(is_pairing) {
                        continue;
                    }
                    self.reading.pairing = None;
                    self.pairing = None;
                    self.pairing = self.finder.as_ref().and_then(|finder| finder.pair(&device));
                    read = true;
                }
                Request::AnswerPairing { accept, code } => {
                    self.answer_pairing(accept, &code);
                    read = true;
                }
                Request::Watch(view) => {
                    if view.is_none() {
                        self.reading.problem = None;
                        self.links.clear();
                    }
                    if self.join.is_none() {
                        self.reading.join = None;
                    }
                    self.reading.has_paired = false;
                    opened |= self.watching.is_none() && view.is_some();
                    self.watching = view;
                    read |= view.is_some();
                }
            }
        }
        if read {
            self.read_connections();
        } else if self.watching.is_none() {
            self.read_networks();
            self.read_new_devices();
        }
        self.publish(applied);
        if opened || (self.watching.is_some() && self.screens.have_changed()) {
            self.read_screens();
            self.publish(applied);
        }
    }

    fn read_connections(&mut self) {
        self.reading.wifi_on = radios::is_on(RadioKind::Wifi);
        self.reading.bluetooth_on = radios::is_on(RadioKind::Bluetooth);
        self.reading.wired = Network::current() == Network::Wired;
        self.reading.wifi_name = radios::connected_wifi();
        if self.are_devices_due() {
            self.reading.devices = radios::paired_devices();
            self.devices_read_at = Some(Instant::now());
        }
        self.read_links();
        radios::sort_devices(&mut self.reading.devices);
        self.read_networks();
        self.read_join();
        self.read_new_devices();
    }

    fn ask_join(&mut self, network: NetworkId, password: Option<&Password>) {
        self.join = None;
        let asked = self
            .wifi
            .as_ref()
            .map_or(Err(JoinProblem::NoAnswer), |wifi| {
                wifi.join(&network, password)
            });
        if let Err(problem) = &asked {
            self.log_join(*problem);
        }
        self.reading.join = Some(Join {
            network: network.clone(),
            state: asked
                .as_ref()
                .err()
                .map_or(JoinState::Trying, |problem| JoinState::Failed(*problem)),
        });
        self.join = asked.ok().map(|joining| JoinAttempt {
            network,
            joining,
            until: Instant::now() + LONGEST_JOIN,
        });
    }

    fn read_join(&mut self) {
        let (Some(attempt), Some(wifi)) = (&self.join, &self.wifi) else {
            return;
        };
        let late = Instant::now() >= attempt.until;
        let outcome = wifi
            .outcome(&attempt.joining)
            .or_else(|| late.then_some(Err(JoinProblem::NoAnswer)));
        let Some(outcome) = outcome else {
            return;
        };
        if let Err(problem) = &outcome {
            self.log_join(*problem);
        }
        self.reading.join = outcome.err().map(|problem| Join {
            network: attempt.network.clone(),
            state: JoinState::Failed(problem),
        });
        self.join = None;
        self.reading.wifi_name = radios::connected_wifi();
        self.read_networks();
    }

    /// The name of the network stays out of the log.
    fn log_join(&self, problem: JoinProblem) {
        self.incidents.write(
            LOG_NAME,
            format!("a network could not be joined: {problem:?}"),
        );
    }

    fn read_new_devices(&mut self) {
        if self.watching != Some(ConnectionsView::NewDevices)
            || self.reading.bluetooth_on != Some(true)
        {
            self.pairing = None;
            self.finder = None;
            self.reading.pairing = None;
            self.reading.new_devices.clear();
            return;
        }
        if self.finder.is_none() {
            self.finder = Finder::start().ok();
        }
        self.read_pairing();
        self.reading.new_devices = self.finder.as_ref().map_or_else(Vec::new, Finder::devices);
    }

    fn read_pairing(&mut self) {
        let Some(pairing) = &self.pairing else {
            return;
        };
        let step = match pairing.outcome() {
            None => Some(pairing.step()),
            Some(Ok(())) => None,
            Some(Err(problem)) => {
                self.incidents.write(
                    LOG_NAME,
                    format!("a device could not be paired: {problem:?}"),
                );
                Some(PairingStep::Failed(problem))
            }
        };
        self.reading.has_paired = step.is_none();
        let is_over = matches!(step, None | Some(PairingStep::Failed(_)));
        self.reading.pairing = step.map(|step| (pairing.device.clone(), step));
        if is_over {
            self.pairing = None;
        }
    }

    fn answer_pairing(&mut self, accept: bool, code: &str) {
        let Some(pairing) = &self.pairing else {
            self.reading.pairing = None;
            return;
        };
        pairing.answer(accept, code);
        if !accept {
            let refused = PairingStep::Failed(PairProblem::Refused);
            self.reading.pairing = Some((pairing.device.clone(), refused));
            self.pairing = None;
        }
    }

    fn ask_link(&mut self, device: u64, connect: bool) {
        let accepted = BluetoothAudio::find().is_ok_and(|audio| audio.ask(device, connect));
        if !accepted {
            self.incidents
                .write(LOG_NAME, "a Bluetooth device did not take the request");
        }
        let patience = if accepted {
            LONGEST_LINK
        } else {
            Duration::ZERO
        };
        let until = Instant::now() + patience;
        self.links.insert(device, LinkAttempt { connect, until });
    }

    fn read_links(&mut self) {
        let Ok(audio) = BluetoothAudio::find() else {
            return;
        };
        let now = Instant::now();
        for device in &mut self.reading.devices {
            let Some(playable) = audio.is_playable(device.address) else {
                continue;
            };
            device.connected = playable;
            let attempt = self
                .links
                .get(&device.address)
                .and_then(|attempt| attempt.state(device.connected, now));
            if attempt.is_none() {
                self.links.remove(&device.address);
            }
            device.link = attempt.or(Some(Link::Available));
        }
    }

    fn read_networks(&mut self) {
        let in_use = self.join.is_some()
            || matches!(
                self.watching,
                Some(ConnectionsView::Wifi | ConnectionsView::Network)
            );
        if !in_use || self.reading.wifi_on != Some(true) {
            if self.join.take().is_some() {
                self.reading.join = None;
            }
            self.wifi = None;
            self.scanned_at = None;
            self.searching_since = None;
            self.reading.networks = NearbyNetworks::default();
            return;
        }
        if self.wifi.is_none() {
            self.wifi = WifiClient::open();
        }
        let Some(wifi) = &self.wifi else {
            self.reading.networks = NearbyNetworks::Unavailable;
            return;
        };
        let scan_is_old = self
            .scanned_at
            .is_none_or(|scanned| scanned.elapsed() >= SCAN_EVERY);
        if self.join.is_none() && scan_is_old {
            wifi.scan();
            self.scanned_at = Some(Instant::now());
        }
        let since = *self.searching_since.get_or_insert_with(Instant::now);
        self.reading.networks = match wifi.nearby() {
            NearbyNetworks::NoneInRange | NearbyNetworks::Unavailable
                if since.elapsed() < FIRST_SCAN =>
            {
                NearbyNetworks::Searching
            }
            networks => networks,
        };
    }

    fn read_screens(&mut self) {
        self.screens = Screens::find();
        self.list_screens();
    }

    fn list_screens(&mut self) {
        self.reading.screens = self
            .screens
            .iter()
            .map(|screen| Screen {
                id: screen.id.clone(),
                name: screen.name.clone(),
                percent: screen.percent,
            })
            .collect();
    }

    fn publish(&mut self, applied: u64) {
        let mut published = lock(&self.shared);
        let changed = *published.reading != self.reading;
        if !changed && published.applied == applied {
            return;
        }
        if changed {
            published.reading = Arc::new(self.reading.clone());
        }
        published.applied = applied;
        drop(published);
        self.applied = applied;
        (self.on_change)();
    }
}

fn without_repeated_levels(batch: Vec<Numbered>) -> Vec<Request> {
    let mut requests: Vec<Request> = Vec::new();
    for Numbered { request, .. } in batch {
        if let Request::SetBrightness(screen, percent) = &request
            && let Some(Request::SetBrightness(last, waiting)) = requests.last_mut()
            && last == screen
        {
            *waiting = *percent;
            continue;
        }
        requests.push(request);
    }
    requests
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radios::DeviceKind;
    use crate::wifi::tests::{joining, network};

    fn connections(reading: ConnectionsReading) -> (Connections, Receiver<Numbered>) {
        let (requests, inbox) = mpsc::channel();
        let published = Arc::new(Mutex::new(Published {
            applied: 0,
            reading: Arc::new(reading),
        }));
        (Connections::new(requests, published), inbox)
    }

    fn reading() -> ConnectionsReading {
        ConnectionsReading {
            wifi_on: Some(false),
            screens: vec![Screen {
                id: "one".to_owned(),
                name: "Screen".to_owned(),
                percent: 60,
            }],
            ..ConnectionsReading::default()
        }
    }

    #[test]
    fn a_switch_moves_at_once_and_goes_back_if_windows_refuses() {
        let (mut connections, inbox) = connections(reading());
        connections.toggle(RadioKind::Wifi);
        assert_eq!(connections.reading().wifi_on, Some(true));
        assert_eq!(
            inbox.try_recv().map(|sent| sent.request),
            Ok(Request::Turn(RadioKind::Wifi, true))
        );
        lock(&connections.published).applied = 1;
        assert_eq!(connections.reading().wifi_on, Some(false));
    }

    #[test]
    fn closing_the_panel_ends_the_search_for_new_devices() {
        let shared = Arc::new(Mutex::new(Published {
            applied: 0,
            reading: Arc::new(reading()),
        }));
        let mut worker = Worker::new(shared, Incidents::default(), || {});
        worker.watching = Some(ConnectionsView::NewDevices);
        worker.reading.new_devices = vec![NewDevice {
            id: "one".to_owned(),
            name: "Headphones".to_owned(),
            kind: DeviceKind::Headphones,
        }];
        worker.answer(vec![Numbered {
            number: 1,
            request: Request::Watch(None),
        }]);
        assert_eq!(worker.reading.new_devices, []);
    }

    #[test]
    fn joining_a_network_does_not_list_the_devices_over_and_over() {
        let mut worker = Worker::new(Shared::default(), Incidents::default(), || {});
        worker.devices_read_at = Some(Instant::now());
        assert!(worker.are_devices_due());
        worker.join = Some(JoinAttempt {
            network: network("Home", 50).id(),
            joining: joining(),
            until: Instant::now() + LONGEST_JOIN,
        });
        worker.watching = Some(ConnectionsView::Network);
        assert!(!worker.are_devices_due());
        worker.devices_read_at = None;
        assert!(worker.are_devices_due());
        worker.watching = None;
        assert!(!worker.are_devices_due());
    }

    #[test]
    fn a_pc_without_the_radio_gets_no_switch() {
        let (mut connections, inbox) = connections(reading());
        connections.toggle(RadioKind::Bluetooth);
        assert_eq!(connections.reading().bluetooth_on, None);
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn the_screen_only_gets_the_last_of_many_levels() {
        let (mut connections, inbox) = connections(reading());
        for _ in 0..4 {
            connections.step_brightness("one", -2);
        }
        assert_eq!(connections.reading().screens[0].percent, 52);
        assert_eq!(
            without_repeated_levels(inbox.try_iter().collect()),
            [Request::SetBrightness("one".to_owned(), 52)]
        );
        connections.step_brightness("gone", 2);
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn a_device_says_it_is_connecting_until_it_does_or_time_runs_out() {
        let now = Instant::now();
        let attempt = LinkAttempt {
            connect: true,
            until: now + LONGEST_LINK,
        };
        assert_eq!(
            attempt.state(false, now),
            Some(Link::Changing { connect: true })
        );
        assert_eq!(attempt.state(true, now), None);
        assert_eq!(
            attempt.state(false, now + LONGEST_LINK),
            Some(Link::Failed { connect: true })
        );
    }

    #[test]
    fn a_click_on_a_device_shows_at_once() {
        let headphones = PairedDevice {
            address: 7,
            name: "Buds".to_owned(),
            kind: DeviceKind::Headphones,
            connected: false,
            link: Some(Link::Available),
        };
        let (mut connections, inbox) = connections(ConnectionsReading {
            devices: vec![headphones],
            ..reading()
        });
        connections.run(ConnectionsCommand::Link {
            device: 7,
            connect: true,
        });
        assert_eq!(
            connections.reading().devices[0].link,
            Some(Link::Changing { connect: true })
        );
        assert_eq!(
            inbox.try_recv().map(|sent| sent.request),
            Ok(Request::Link {
                device: 7,
                connect: true
            })
        );
        connections.run(ConnectionsCommand::Link {
            device: 7,
            connect: true,
        });
        assert!(inbox.try_recv().is_err());
        lock(&connections.published).applied = 1;
        assert_eq!(connections.reading().devices[0].link, Some(Link::Available));
    }

    fn nearby(networks: Vec<WifiNetwork>) -> ConnectionsReading {
        ConnectionsReading {
            wifi_on: Some(true),
            networks: NearbyNetworks::Found(networks),
            ..ConnectionsReading::default()
        }
    }

    #[test]
    fn a_new_network_asks_for_its_password_before_joining() {
        let cafe = network("Cafe", 60);
        let (mut connections, inbox) = connections(nearby(vec![cafe.clone()]));
        connections.run(ConnectionsCommand::Show(ConnectionsView::Wifi));
        connections.run(ConnectionsCommand::Choose(cafe.id()));
        assert_eq!(connections.view(), ConnectionsView::Network);
        connections.run(ConnectionsCommand::SetText("short".to_owned()));
        connections.run(ConnectionsCommand::Submit);
        assert_eq!(
            connections.form().problem,
            Some(JoinProblem::ImpossiblePassword)
        );
        connections.run(ConnectionsCommand::SetText("long enough".to_owned()));
        connections.run(ConnectionsCommand::Submit);
        connections.run(ConnectionsCommand::Submit);
        assert_eq!(
            connections.reading().join_of(&cafe.id()),
            Some(JoinState::Trying)
        );
        let joins = inbox
            .try_iter()
            .map(|sent| sent.request)
            .filter(|request| *request == Request::Join(cafe.id(), Password::new("long enough")));
        assert_eq!(joins.count(), 1);
    }

    #[test]
    fn a_saved_network_joins_at_once_until_its_password_fails() {
        let home = WifiNetwork {
            saved_as: Some("Home".to_owned()),
            ..network("Home", 90)
        };
        let (mut connections, inbox) = connections(nearby(vec![home.clone()]));
        connections.run(ConnectionsCommand::Show(ConnectionsView::Wifi));
        connections.run(ConnectionsCommand::Choose(home.id()));
        assert_eq!(connections.view(), ConnectionsView::Wifi);
        let last = inbox.try_iter().last().map(|sent| sent.request);
        assert_eq!(last, Some(Request::Join(home.id(), None)));
        *lock(&connections.published) = Published {
            applied: 2,
            reading: Arc::new(ConnectionsReading {
                join: Some(Join {
                    network: home.id(),
                    state: JoinState::Failed(JoinProblem::WrongPassword),
                }),
                ..nearby(vec![home.clone()])
            }),
        };
        connections.run(ConnectionsCommand::Choose(home.id()));
        assert_eq!(connections.view(), ConnectionsView::Network);
    }

    #[test]
    fn the_list_comes_back_when_the_network_works() {
        let cafe = network("Cafe", 60);
        let (mut connections, _inbox) = connections(nearby(vec![cafe.clone()]));
        connections.run(ConnectionsCommand::Show(ConnectionsView::Wifi));
        connections.run(ConnectionsCommand::Choose(cafe.id()));
        connections.run(ConnectionsCommand::SetText("long enough".to_owned()));
        let joined = WifiNetwork {
            connected: true,
            ..cafe
        };
        lock(&connections.published).reading = Arc::new(nearby(vec![joined]));
        let _reading = connections.reading();
        assert_eq!(connections.view(), ConnectionsView::Wifi);
        assert_eq!(connections.form().text(), "");
    }

    #[test]
    fn closing_the_panel_returns_to_the_first_view() {
        let (mut connections, _inbox) = connections(reading());
        connections.watch(true);
        connections.run(ConnectionsCommand::Show(ConnectionsView::Wifi));
        assert_eq!(connections.view(), ConnectionsView::Wifi);
        connections.watch(false);
        assert_eq!(connections.view(), ConnectionsView::Main);
    }
}
