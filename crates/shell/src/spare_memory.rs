use windows::Win32::Graphics::Direct2D::ID2D1Device;
use windows::Win32::Graphics::Dxgi::IDXGIDevice3;
use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
use windows::Win32::System::SystemServices::{
    HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
};

/// Drawing a panel leaves caches and free heap pages that Windows only takes back when asked.
pub(crate) struct SpareMemory {
    drawing: ID2D1Device,
    graphics: IDXGIDevice3,
}

impl SpareMemory {
    pub(crate) const fn new(drawing: ID2D1Device, graphics: IDXGIDevice3) -> Self {
        Self { drawing, graphics }
    }

    pub(crate) fn give_back(&self) {
        // SAFETY: the device is live and only this thread draws with it, which it is not doing now.
        unsafe { self.drawing.ClearResources(0) };
        // SAFETY: the device is live.
        unsafe { self.graphics.Trim() };
        give_back_free_heap();
    }
}

fn give_back_free_heap() {
    let information = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
        Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
        Flags: 0,
    };
    // SAFETY: `information` is what this class expects and outlives the call; no heap means all.
    let _optimized = unsafe {
        HeapSetInformation(
            None,
            HeapOptimizeResources,
            Some((&raw const information).cast()),
            size_of_val(&information),
        )
    };
}
