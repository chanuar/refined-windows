use windows::Win32::UI::Accessibility::{
    HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent, WINEVENTPROC,
};
use windows::Win32::UI::WindowsAndMessaging::{WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS};

pub(crate) struct EventHook(HWINEVENTHOOK);

impl EventHook {
    pub(crate) fn install(event: u32, process: u32, callback: WINEVENTPROC) -> Option<Self> {
        Self::install_range(event, event, process, callback)
    }

    pub(crate) fn install_range(
        first: u32,
        last: u32,
        process: u32,
        callback: WINEVENTPROC,
    ) -> Option<Self> {
        // SAFETY: an out-of-context hook runs `callback` on this thread from its message loop,
        // and the hook is removed in Drop before the callback could be unloaded.
        let hook = unsafe {
            SetWinEventHook(
                first,
                last,
                None,
                callback,
                process,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        (!hook.is_invalid()).then_some(Self(hook))
    }
}

impl Drop for EventHook {
    fn drop(&mut self) {
        // SAFETY: the hook was installed by `install` and is removed only here.
        let _removed = unsafe { UnhookWinEvent(self.0) };
    }
}
