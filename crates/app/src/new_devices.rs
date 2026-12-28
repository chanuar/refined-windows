use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DeviceInformationKind,
    DeviceInformationUpdate, DevicePairingKinds, DevicePairingRequestedEventArgs,
    DevicePairingResult, DevicePairingResultStatus, DeviceWatcher,
};
use windows::Foundation::{Deferral, IPropertyValue, TypedEventHandler};
use windows::core::{HSTRING, Interface, Result};
use windows_collections::IIterable;
use windows_future::{AsyncStatus, IAsyncOperation};

use crate::radios::{DeviceKind, kind_of_appearance, kind_of_class};

const CLASS_MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const CLASS_MINOR: &str = "System.Devices.Aep.Bluetooth.Cod.Minor";
const CATEGORY: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Category";
const SUBCATEGORY: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Subcategory";
const LOW_ENERGY_ID: &str = "BluetoothLE#";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewDevice {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: DeviceKind,
}

impl NewDevice {
    fn is_low_energy(&self) -> bool {
        self.id.starts_with(LOW_ENERGY_ID)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PairProblem {
    NoAnswer,
    WrongCode,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PairingStep {
    Working,
    /// The user writes this code on the device.
    ShowCode(String),
    /// The user says whether the device shows this same code.
    CompareCode(String),
    /// The user writes here the code of the device.
    AskCode,
    Failed(PairProblem),
}

type Found = Arc<Mutex<Vec<DeviceInformation>>>;

/// Looks for devices nearby until it is dropped.
pub(crate) struct Finder {
    watcher: DeviceWatcher,
    found: Found,
}

impl Finder {
    pub(crate) fn start() -> Result<Self> {
        let classic = BluetoothDevice::GetDeviceSelectorFromPairingState(false)?.to_string_lossy();
        let low_energy =
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(false)?.to_string_lossy();
        let details = [CLASS_MAJOR, CLASS_MINOR, CATEGORY, SUBCATEGORY].map(HSTRING::from);
        let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
            &HSTRING::from(format!("({classic}) OR ({low_energy})")),
            &IIterable::from(details.to_vec()),
            DeviceInformationKind::AssociationEndpoint,
        )?;
        let found = Found::default();
        let adding = Arc::clone(&found);
        watcher.Added(&TypedEventHandler::<_, DeviceInformation>::new(
            move |_, device| {
                if let Some(device) = device.as_ref() {
                    lock(&adding).push(device.clone());
                }
                Ok(())
            },
        ))?;
        let updating = Arc::clone(&found);
        watcher.Updated(&TypedEventHandler::<_, DeviceInformationUpdate>::new(
            move |_, update| {
                if let Some(update) = update.as_ref() {
                    let id = update.Id()?;
                    if let Some(device) = with_id(&lock(&updating), &id) {
                        device.Update(update)?;
                    }
                }
                Ok(())
            },
        ))?;
        let removing = Arc::clone(&found);
        watcher.Removed(&TypedEventHandler::<_, DeviceInformationUpdate>::new(
            move |_, update| {
                if let Some(update) = update.as_ref() {
                    let gone = update.Id()?;
                    lock(&removing).retain(|device| device.Id().as_ref() != Ok(&gone));
                }
                Ok(())
            },
        ))?;
        watcher.Start()?;
        Ok(Self { watcher, found })
    }

    pub(crate) fn devices(&self) -> Vec<NewDevice> {
        let found = lock(&self.found).clone();
        without_twins(
            found
                .iter()
                .filter_map(|device| described(device).ok().flatten()),
        )
    }

    pub(crate) fn pair(&self, id: &str) -> Option<Pairing> {
        let device = with_id(&lock(&self.found), &HSTRING::from(id))?;
        let shown = described(&device).ok().flatten()?;
        Pairing::start(&device, shown).ok()
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        let _stopped = self.watcher.Stop();
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn with_id(devices: &[DeviceInformation], id: &HSTRING) -> Option<DeviceInformation> {
    let is_wanted = |device: &&DeviceInformation| device.Id().as_ref() == Ok(id);
    devices.iter().find(is_wanted).cloned()
}

fn described(device: &DeviceInformation) -> Result<Option<NewDevice>> {
    let name = device.Name()?.to_string_lossy();
    let pairing = device.Pairing()?;
    if name.trim().is_empty() || pairing.IsPaired()? || !pairing.CanPair()? {
        return Ok(None);
    }
    let number = |property| number_of(device, property).ok();
    let kind = match (number(CLASS_MAJOR), number(CATEGORY)) {
        (Some(major), _) => {
            let minor = number(CLASS_MINOR).unwrap_or_default();
            kind_of_class(u32::from(major) << 8 | u32::from(minor) << 2)
        }
        (None, Some(category)) => {
            kind_of_appearance(category, number(SUBCATEGORY).unwrap_or_default())
        }
        (None, None) => DeviceKind::Other,
    };
    Ok(Some(NewDevice {
        id: device.Id()?.to_string_lossy(),
        name,
        kind,
    }))
}

fn number_of(device: &DeviceInformation, property: &str) -> Result<u16> {
    let value = device.Properties()?.Lookup(&HSTRING::from(property))?;
    value.cast::<IPropertyValue>()?.GetUInt16()
}

/// Many devices announce themselves twice. The classic one also carries their sound.
fn without_twins(devices: impl Iterator<Item = NewDevice>) -> Vec<NewDevice> {
    let devices: Vec<NewDevice> = devices.collect();
    let has_classic_twin = |device: &NewDevice| {
        device.is_low_energy()
            && devices
                .iter()
                .any(|other| !other.is_low_energy() && other.name == device.name)
    };
    devices
        .iter()
        .filter(|device| !has_classic_twin(device))
        .cloned()
        .collect()
}

struct Question {
    request: DevicePairingRequestedEventArgs,
    waiting: Deferral,
}

struct Conversation {
    step: PairingStep,
    question: Option<Question>,
}

pub(crate) struct Pairing {
    pub(crate) device: NewDevice,
    conversation: Arc<Mutex<Conversation>>,
    custom: DeviceInformationCustomPairing,
    handler: i64,
    operation: IAsyncOperation<DevicePairingResult>,
}

impl Pairing {
    fn start(device: &DeviceInformation, shown: NewDevice) -> Result<Self> {
        let conversation = Arc::new(Mutex::new(Conversation {
            step: PairingStep::Working,
            question: None,
        }));
        let custom = device.Pairing()?.Custom()?;
        let asked = Arc::clone(&conversation);
        let handler = custom.PairingRequested(&TypedEventHandler::<
            _,
            DevicePairingRequestedEventArgs,
        >::new(move |_, request| {
            request
                .as_ref()
                .map_or(Ok(()), |request| ask(&asked, request))
        }))?;
        let kinds = DevicePairingKinds::ConfirmOnly
            | DevicePairingKinds::DisplayPin
            | DevicePairingKinds::ConfirmPinMatch
            | DevicePairingKinds::ProvidePin;
        let operation = custom.PairAsync(kinds)?;
        Ok(Self {
            device: shown,
            conversation,
            custom,
            handler,
            operation,
        })
    }

    pub(crate) fn step(&self) -> PairingStep {
        lock(&self.conversation).step.clone()
    }

    /// `None` while it goes on.
    pub(crate) fn outcome(&self) -> Option<std::result::Result<(), PairProblem>> {
        if self.operation.Status() == Ok(AsyncStatus::Started) {
            return None;
        }
        let result = self.operation.GetResults();
        let status = result.and_then(|result| result.Status()).ok();
        Some(match status {
            Some(DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired) => {
                Ok(())
            }
            Some(status) => Err(problem_of(status)),
            None => Err(PairProblem::NoAnswer),
        })
    }

    pub(crate) fn answer(&self, accept: bool, code: &str) {
        let question = {
            let mut conversation = lock(&self.conversation);
            conversation.step = PairingStep::Working;
            conversation.question.take()
        };
        if let Some(Question { request, waiting }) = question {
            if accept {
                let _accepted = if request.PairingKind() == Ok(DevicePairingKinds::ProvidePin) {
                    request.AcceptWithPin(&HSTRING::from(code.trim()))
                } else {
                    request.Accept()
                };
            }
            let _answered = waiting.Complete();
        }
    }
}

impl Drop for Pairing {
    fn drop(&mut self) {
        self.answer(false, "");
        let _cancelled = self.operation.Cancel();
        let _forgotten = self.custom.RemovePairingRequested(self.handler);
    }
}

fn ask(
    conversation: &Mutex<Conversation>,
    request: &DevicePairingRequestedEventArgs,
) -> Result<()> {
    let code = || request.Pin().map(|pin| pin.to_string_lossy());
    let step = match request.PairingKind()? {
        DevicePairingKinds::ConfirmOnly => return request.Accept(),
        DevicePairingKinds::DisplayPin => {
            request.Accept()?;
            lock(conversation).step = PairingStep::ShowCode(code()?);
            return Ok(());
        }
        DevicePairingKinds::ConfirmPinMatch => PairingStep::CompareCode(code()?),
        DevicePairingKinds::ProvidePin => PairingStep::AskCode,
        _ => return Ok(()),
    };
    let question = Question {
        request: request.clone(),
        waiting: request.GetDeferral()?,
    };
    let mut conversation = lock(conversation);
    conversation.step = step;
    conversation.question = Some(question);
    Ok(())
}

const fn problem_of(status: DevicePairingResultStatus) -> PairProblem {
    match status {
        DevicePairingResultStatus::AuthenticationFailure
        | DevicePairingResultStatus::InvalidCeremonyData => PairProblem::WrongCode,
        DevicePairingResultStatus::ConnectionRejected
        | DevicePairingResultStatus::AuthenticationNotAllowed
        | DevicePairingResultStatus::AccessDenied
        | DevicePairingResultStatus::RejectedByHandler
        | DevicePairingResultStatus::PairingCanceled => PairProblem::Refused,
        _ => PairProblem::NoAnswer,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn new_device(id: &str, name: &str) -> NewDevice {
        NewDevice {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: DeviceKind::Headphones,
        }
    }

    #[test]
    fn a_device_that_announces_itself_twice_has_one_row() {
        let classic = new_device("Bluetooth#1", "Buds");
        let twin = new_device("BluetoothLE#2", "Buds");
        let mouse = new_device("BluetoothLE#3", "Mouse");
        let shown = without_twins([twin, classic.clone(), mouse.clone()].into_iter());
        assert_eq!(shown, [classic, mouse]);
    }

    #[test]
    fn a_wrong_code_is_not_a_refusal() {
        let problem = |status| problem_of(status);
        assert_eq!(
            problem(DevicePairingResultStatus::AuthenticationFailure),
            PairProblem::WrongCode
        );
        assert_eq!(
            problem(DevicePairingResultStatus::RejectedByHandler),
            PairProblem::Refused
        );
        assert_eq!(
            problem(DevicePairingResultStatus::AuthenticationTimeout),
            PairProblem::NoAnswer
        );
    }

    #[test]
    #[ignore = "looks for real Bluetooth devices for ten seconds"]
    fn devices_nearby_are_found() {
        let finder = Finder::start().unwrap();
        for second in [1, 3, 6, 10] {
            let last = if second == 1 { 0 } else { second - 3 };
            std::thread::sleep(std::time::Duration::from_secs(second - last));
            let announced = lock(&finder.found).len();
            let kinds: Vec<_> = finder.devices().iter().map(|found| found.kind).collect();
            println!("{second} s: {announced} announced, {kinds:?}");
        }
    }
}
