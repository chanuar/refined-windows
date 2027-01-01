use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use windows::Win32::NetworkManagement::WiFi::{
    L2_NOTIFICATION_DATA, WLAN_CONNECTION_NOTIFICATION_DATA, WLAN_NOTIFICATION_ACM,
    WLAN_NOTIFICATION_SOURCE_ACM, WLAN_REASON_CODE_MSMSEC_KEY_START_TIMEOUT,
    WLAN_REASON_CODE_MSMSEC_KEY_SUCCESS_TIMEOUT, WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED,
    WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE, WLAN_REASON_CODE_NO_VISIBLE_AP,
    WLAN_REASON_CODE_SUCCESS, wlan_notification_acm_connection_attempt_fail,
    wlan_notification_acm_connection_complete,
};
use windows::core::GUID;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JoinProblem {
    /// No network could have this password, so it was not tried.
    ImpossiblePassword,
    WrongPassword,
    OutOfRange,
    NoAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Event {
    adapter: GUID,
    ssid: Vec<u8>,
    reason: u32,
    is_last: bool,
}

/// What Windows says about the attempts to join a network, from a thread of its own.
#[derive(Default)]
pub(crate) struct WifiEvents(Mutex<Vec<Event>>);

impl WifiEvents {
    pub(crate) fn forget(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// `None` while Windows keeps trying.
    pub(crate) fn outcome(&self, adapter: GUID, ssid: &[u8]) -> Option<Result<(), JoinProblem>> {
        let events = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_ours = |event: &&Event| event.adapter == adapter && event.ssid == ssid;
        let ours = || events.iter().filter(is_ours);
        let last = ours().rfind(|event| event.is_last)?;
        if last.reason == WLAN_REASON_CODE_SUCCESS {
            return Some(Ok(()));
        }
        let problem = ours()
            .map(|event| problem_of(event.reason))
            .find(|problem| *problem != JoinProblem::NoAnswer);
        Some(Err(problem.unwrap_or(JoinProblem::NoAnswer)))
    }
}

const fn problem_of(reason: u32) -> JoinProblem {
    match reason {
        WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED
        | WLAN_REASON_CODE_MSMSEC_KEY_START_TIMEOUT
        | WLAN_REASON_CODE_MSMSEC_KEY_SUCCESS_TIMEOUT => JoinProblem::WrongPassword,
        WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE | WLAN_REASON_CODE_NO_VISIBLE_AP => {
            JoinProblem::OutOfRange
        }
        _ => JoinProblem::NoAnswer,
    }
}

/// `context` is the `WifiEvents` of a client, which closes its handle before it goes.
pub(crate) unsafe extern "system" fn note(
    notification: *mut L2_NOTIFICATION_DATA,
    context: *mut c_void,
) {
    // SAFETY: Windows passes a notification that is valid during the call, or null.
    let notification = unsafe { notification.as_ref() };
    // SAFETY: see above; the events outlive every call.
    let events = unsafe { context.cast::<WifiEvents>().as_ref() };
    if let (Some(notification), Some(events)) = (notification, events)
        && let Some(event) = event_in(notification)
    {
        events
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event);
    }
}

fn event_in(notification: &L2_NOTIFICATION_DATA) -> Option<Event> {
    let code = WLAN_NOTIFICATION_ACM(notification.NotificationCode.cast_signed());
    let is_last = code == wlan_notification_acm_connection_complete;
    let is_join = is_last || code == wlan_notification_acm_connection_attempt_fail;
    let size = usize::try_from(notification.dwDataSize).ok()?;
    let is_whole = size >= size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>();
    if notification.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM || !is_join || !is_whole {
        return None;
    }
    // SAFETY: these two codes carry this structure, and its size was checked above.
    let data = unsafe {
        notification
            .pData
            .cast::<WLAN_CONNECTION_NOTIFICATION_DATA>()
            .as_ref()
    }?;
    let length = usize::try_from(data.dot11Ssid.uSSIDLength).ok()?;
    Some(Event {
        adapter: notification.InterfaceGuid,
        ssid: data.dot11Ssid.ucSSID.get(..length)?.to_vec(),
        reason: data.wlanReasonCode,
        is_last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADAPTER: GUID = GUID::from_u128(1);

    fn events(happened: &[(&[u8], u32, bool)]) -> WifiEvents {
        let events = happened.iter().map(|(ssid, reason, is_last)| Event {
            adapter: ADAPTER,
            ssid: ssid.to_vec(),
            reason: *reason,
            is_last: *is_last,
        });
        WifiEvents(Mutex::new(events.collect()))
    }

    #[test]
    fn an_attempt_ends_when_windows_says_so() {
        let home = b"Home".as_slice();
        assert_eq!(events(&[]).outcome(ADAPTER, home), None);
        assert_eq!(events(&[(home, 7, false)]).outcome(ADAPTER, home), None);
        assert_eq!(events(&[(b"Cafe", 0, true)]).outcome(ADAPTER, home), None);
        let joined = events(&[(home, 0, true)]);
        assert_eq!(joined.outcome(ADAPTER, home), Some(Ok(())));
        assert_eq!(joined.outcome(GUID::from_u128(2), home), None);
    }

    #[test]
    fn a_wrong_password_is_told_even_if_the_last_reason_is_vague() {
        let home = b"Home".as_slice();
        let mismatch = WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED;
        let outcome = events(&[(home, mismatch, false), (home, 7, true)]).outcome(ADAPTER, home);
        assert_eq!(outcome, Some(Err(JoinProblem::WrongPassword)));
        let vague = events(&[(home, 7, true)]).outcome(ADAPTER, home);
        assert_eq!(vague, Some(Err(JoinProblem::NoAnswer)));
    }
}
