use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use refined_windows_core::connections::{ConnectionsCommand, ConnectionsView, RadioKind};
use refined_windows_core::slider::stepped;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use crate::bluetooth_audio::BluetoothAudio;
use crate::brightness::Screens;
use crate::network::Network;
use crate::radios::{self, Link, PairedDevice, RadioProblem};
use crate::wifi::{NearbyNetworks, WifiClient};

const READ_EVERY: Duration = Duration::from_secs(2);
const READ_EVERY_WHILE_LINKING: Duration = Duration::from_millis(500);
const SCAN_EVERY: Duration = Duration::from_secs(10);
/// Windows takes up to four seconds to complete a scan, and longer right after turning on.
const FIRST_SCAN: Duration = Duration::from_secs(8);
const LONGEST_LINK: Duration = Duration::from_secs(15);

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
}

impl ConnectionsReading {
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
}

impl Asked {
    fn forget_applied(&mut self, applied: u64) {
        self.radios.retain(|_, (number, _)| *number > applied);
        self.brightness.retain(|_, (number, _)| *number > applied);
        self.links.retain(|_, (number, _)| *number > applied);
    }

    fn put_on(&self, reading: &mut ConnectionsReading) {
        for (&kind, &(_, on)) in &self.radios {
            if let Some(shown) = reading.radio_mut(kind) {
                *shown = on;
            }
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
}

impl Connections {
    pub(crate) fn start(on_change: impl Fn() + Send + 'static) -> Option<Self> {
        let (requests, inbox) = mpsc::channel();
        let published = Shared::default();
        let shared = Arc::clone(&published);
        thread::Builder::new()
            .name("connections".to_owned())
            .spawn(move || {
                // SAFETY: COM is initialized once for this thread and uninitialized below, after
                // every COM object used here has been dropped.
                let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                Worker::new(shared, on_change).run(&inbox);
                if initialized {
                    // SAFETY: pairs with the successful CoInitializeEx above on this thread.
                    unsafe { CoUninitialize() };
                }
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
        }
    }

    pub(crate) fn reading(&mut self) -> ConnectionsReading {
        let mut reading = {
            let published = lock(&self.published);
            self.asked.forget_applied(published.applied);
            ConnectionsReading::clone(&published.reading)
        };
        self.asked.put_on(&mut reading);
        reading
    }

    pub(crate) fn view(&self) -> ConnectionsView {
        self.watched.unwrap_or_default()
    }

    pub(crate) fn run(&mut self, command: ConnectionsCommand) {
        match command {
            ConnectionsCommand::Toggle(kind) => self.toggle(kind),
            ConnectionsCommand::Show(view) => self.follow(Some(view)),
            ConnectionsCommand::Link { device, .. } if self.is_changing(device) => {}
            ConnectionsCommand::Link { device, connect } => {
                let number = self.send(Request::Link { device, connect });
                self.asked.links.insert(device, (number, connect));
            }
        }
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

struct Worker<F> {
    watching: Option<ConnectionsView>,
    screens: Screens,
    wifi: Option<WifiClient>,
    scanned_at: Option<Instant>,
    searching_since: Option<Instant>,
    links: HashMap<u64, LinkAttempt>,
    reading: ConnectionsReading,
    applied: u64,
    shared: Shared,
    on_change: F,
}

impl<F: Fn()> Worker<F> {
    fn new(shared: Shared, on_change: F) -> Self {
        Self {
            watching: None,
            screens: Screens::default(),
            wifi: None,
            scanned_at: None,
            searching_since: None,
            links: HashMap::new(),
            reading: ConnectionsReading::default(),
            applied: 0,
            shared,
            on_change,
        }
    }

    fn run(mut self, inbox: &Receiver<Numbered>) {
        self.read_connections();
        self.read_screens();
        self.publish(0);
        loop {
            let first = if self.watching.is_some() {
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

    fn read_every(&self) -> Duration {
        let changing = |device: &PairedDevice| matches!(device.link, Some(Link::Changing { .. }));
        if self.reading.devices.iter().any(changing) {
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
                    self.reading.problem =
                        radios::turn(kind, on).err().map(|problem| (kind, problem));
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
                Request::Watch(view) => {
                    if view.is_none() {
                        self.reading.problem = None;
                        self.links.clear();
                    }
                    opened |= self.watching.is_none() && view.is_some();
                    self.watching = view;
                    read |= view.is_some();
                }
            }
        }
        if read {
            self.read_connections();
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
        self.reading.devices = radios::paired_devices();
        self.read_links();
        radios::sort_devices(&mut self.reading.devices);
        self.read_networks();
    }

    fn ask_link(&mut self, device: u64, connect: bool) {
        let accepted = BluetoothAudio::find().is_ok_and(|audio| audio.ask(device, connect));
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
        if self.watching != Some(ConnectionsView::Wifi) || self.reading.wifi_on != Some(true) {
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
        if self
            .scanned_at
            .is_none_or(|scanned| scanned.elapsed() >= SCAN_EVERY)
        {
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
            kind: radios::DeviceKind::Headphones,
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
