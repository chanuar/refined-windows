use std::ffi::{CStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows::Win32::Foundation::{FILETIME, FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_FLAGS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{PCSTR, PCWSTR, w};

use refined_windows_core::system::{CpuTimes, Gpu, Memory, SystemUsage};
use refined_windows_core::usage::Percent;

pub(crate) struct SystemMonitor {
    previous_cpu: Option<CpuTimes>,
    nvml: Option<Nvml>,
}

impl SystemMonitor {
    pub(crate) fn new() -> Self {
        Self {
            previous_cpu: read_cpu_times(),
            nvml: Nvml::open(),
        }
    }

    pub(crate) fn sample(&mut self) -> SystemUsage {
        SystemUsage {
            cpu: self.sample_cpu(),
            memory: read_memory(),
            gpu: self.nvml.as_ref().map(Nvml::sample),
        }
    }

    fn sample_cpu(&mut self) -> Option<Percent> {
        let previous = std::mem::replace(&mut self.previous_cpu, read_cpu_times());
        self.previous_cpu?.busy_percent_since(previous?)
    }
}

fn read_cpu_times() -> Option<CpuTimes> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: the three pointers are to live, writable FILETIME values owned by this frame.
    unsafe {
        GetSystemTimes(
            Some(&raw mut idle),
            Some(&raw mut kernel),
            Some(&raw mut user),
        )
    }
    .ok()?;
    Some(CpuTimes {
        idle: ticks(idle),
        kernel: ticks(kernel),
        user: ticks(user),
    })
}

fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

fn read_memory() -> Option<Memory> {
    let mut status = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?,
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: `status` is live and writable, with `dwLength` set to its size as the API requires.
    unsafe { GlobalMemoryStatusEx(&raw mut status) }.ok()?;
    Some(Memory::from_total_and_available(
        status.ullTotalPhys,
        status.ullAvailPhys,
    ))
}

const NVML_SUCCESS: i32 = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;
const NVML_DEVICE_NAME_V2_BUFFER_SIZE: usize = 96;

#[repr(transparent)]
#[derive(Clone, Copy)]
struct NvmlDevice(*mut c_void);

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: u32,
    _memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    _free: u64,
    used: u64,
}

type RawSymbol = unsafe extern "system" fn() -> isize;
type InitFn = unsafe extern "C" fn() -> i32;
type ShutdownFn = unsafe extern "C" fn() -> i32;
type GetHandleByIndexFn = unsafe extern "C" fn(u32, *mut NvmlDevice) -> i32;
type GetTemperatureFn = unsafe extern "C" fn(NvmlDevice, u32, *mut u32) -> i32;
type GetUtilizationRatesFn = unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> i32;
type GetMemoryInfoFn = unsafe extern "C" fn(NvmlDevice, *mut NvmlMemory) -> i32;
type GetNameFn = unsafe extern "C" fn(NvmlDevice, *mut u8, u32) -> i32;

struct Library(HMODULE);

impl Library {
    fn load_nvml() -> Option<Self> {
        Self::load_from_system32().or_else(Self::load_from_nvsmi)
    }

    fn load_from_system32() -> Option<Self> {
        // SAFETY: a constant nul-terminated file name, searched only in System32.
        let module = unsafe { LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) };
        module.ok().map(Self)
    }

    fn load_from_nvsmi() -> Option<Self> {
        let path = nvsmi_dll_path()?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let search =
            LOAD_LIBRARY_FLAGS(LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR.0 | LOAD_LIBRARY_SEARCH_SYSTEM32.0);
        // SAFETY: `wide` is a nul-terminated absolute path that outlives the call.
        let module = unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, search) };
        module.ok().map(Self)
    }

    fn symbol(&self, name: &CStr) -> Option<RawSymbol> {
        // SAFETY: the module is loaded for the lifetime of `self` and `name` is nul-terminated.
        unsafe { GetProcAddress(self.0, PCSTR(name.as_ptr().cast())) }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the module was loaded by this wrapper and is freed only here.
        let _freed = unsafe { FreeLibrary(self.0) };
    }
}

fn nvsmi_dll_path() -> Option<PathBuf> {
    let program_files = std::env::var_os("ProgramFiles")?;
    Some(PathBuf::from(program_files).join(r"NVIDIA Corporation\NVSMI\nvml.dll"))
}

macro_rules! resolve {
    ($library:expr, $name:literal as $signature:ty) => {{
        let raw = $library.symbol($name)?;
        // SAFETY: `$signature` matches the declaration of this export in nvml.h.
        unsafe { std::mem::transmute::<RawSymbol, $signature>(raw) }
    }};
}

struct NvmlSession {
    shutdown: ShutdownFn,
    library: Library,
}

impl NvmlSession {
    fn start(library: Library) -> Option<Self> {
        let init = resolve!(library, c"nvmlInit_v2" as InitFn);
        let shutdown = resolve!(library, c"nvmlShutdown" as ShutdownFn);
        // SAFETY: `init` comes from the loaded NVML module and takes no arguments.
        let status = unsafe { init() };
        (status == NVML_SUCCESS).then_some(Self { shutdown, library })
    }
}

impl Drop for NvmlSession {
    fn drop(&mut self) {
        // SAFETY: NVML was initialized by `start` and is shut down once, before the module is freed.
        let _status = unsafe { (self.shutdown)() };
    }
}

struct Nvml {
    device: NvmlDevice,
    name: Option<String>,
    get_temperature: GetTemperatureFn,
    get_utilization_rates: GetUtilizationRatesFn,
    get_memory_info: GetMemoryInfoFn,
    _session: NvmlSession,
}

// SAFETY: NVML is thread-safe, and neither its device handles nor the module handle are tied to
// the thread that created them.
unsafe impl Send for Nvml {}

impl Nvml {
    fn open() -> Option<Self> {
        let session = NvmlSession::start(Library::load_nvml()?)?;
        let library = &session.library;
        let get_handle_by_index = resolve!(
            library,
            c"nvmlDeviceGetHandleByIndex_v2" as GetHandleByIndexFn
        );
        let get_name = resolve!(library, c"nvmlDeviceGetName" as GetNameFn);
        let get_temperature = resolve!(library, c"nvmlDeviceGetTemperature" as GetTemperatureFn);
        let get_utilization_rates = resolve!(
            library,
            c"nvmlDeviceGetUtilizationRates" as GetUtilizationRatesFn
        );
        let get_memory_info = resolve!(library, c"nvmlDeviceGetMemoryInfo" as GetMemoryInfoFn);
        let device = first_device(get_handle_by_index)?;
        Some(Self {
            device,
            name: device_name(get_name, device),
            get_temperature,
            get_utilization_rates,
            get_memory_info,
            _session: session,
        })
    }

    fn sample(&self) -> Gpu {
        let memory = self.memory();
        Gpu {
            name: self.name.clone(),
            temperature_celsius: self.temperature(),
            usage: self.usage(),
            memory_used_bytes: memory.as_ref().map(|memory| memory.used),
            memory_total_bytes: memory.as_ref().map(|memory| memory.total),
        }
    }

    fn temperature(&self) -> Option<u32> {
        let mut celsius = 0;
        // SAFETY: the device belongs to the live NVML session and `celsius` is writable.
        let status =
            unsafe { (self.get_temperature)(self.device, NVML_TEMPERATURE_GPU, &raw mut celsius) };
        (status == NVML_SUCCESS).then_some(celsius)
    }

    fn usage(&self) -> Option<Percent> {
        let mut utilization = NvmlUtilization::default();
        // SAFETY: the device belongs to the live NVML session and `utilization` is writable.
        let status = unsafe { (self.get_utilization_rates)(self.device, &raw mut utilization) };
        (status == NVML_SUCCESS)
            .then(|| Percent::new(f64::from(utilization.gpu)))
            .flatten()
    }

    fn memory(&self) -> Option<NvmlMemory> {
        let mut memory = NvmlMemory::default();
        // SAFETY: the device belongs to the live NVML session and `memory` is writable.
        let status = unsafe { (self.get_memory_info)(self.device, &raw mut memory) };
        (status == NVML_SUCCESS).then_some(memory)
    }
}

fn first_device(get_handle_by_index: GetHandleByIndexFn) -> Option<NvmlDevice> {
    let mut device = NvmlDevice(std::ptr::null_mut());
    // SAFETY: NVML is initialized and `device` is writable.
    let status = unsafe { get_handle_by_index(0, &raw mut device) };
    (status == NVML_SUCCESS).then_some(device)
}

fn device_name(get_name: GetNameFn, device: NvmlDevice) -> Option<String> {
    let mut buffer = [0_u8; NVML_DEVICE_NAME_V2_BUFFER_SIZE];
    let length = u32::try_from(buffer.len()).ok()?;
    // SAFETY: the device belongs to the live NVML session and `buffer` holds `length` bytes.
    let status = unsafe { get_name(device, buffer.as_mut_ptr(), length) };
    if status != NVML_SUCCESS {
        return None;
    }
    let name = CStr::from_bytes_until_nul(&buffer)
        .ok()?
        .to_str()
        .ok()?
        .trim();
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    use super::*;

    #[test]
    fn filetime_halves_join_into_ticks() {
        let time = FILETIME {
            dwLowDateTime: 0x0000_0002,
            dwHighDateTime: 0x0000_0001,
        };
        assert_eq!(ticks(time), 0x0000_0001_0000_0002);
    }

    #[test]
    fn memory_reports_a_total_above_used() {
        let memory = read_memory().expect("memory status");
        assert!(memory.total_bytes > 0);
        assert!(memory.used_bytes <= memory.total_bytes);
    }

    #[test]
    fn cpu_times_include_idle_in_kernel() {
        let times = read_cpu_times().expect("system times");
        assert!(times.kernel >= times.idle);
    }

    #[test]
    #[ignore = "prints live readings from this machine"]
    fn live_samples() {
        let mut monitor = SystemMonitor::new();
        std::thread::sleep(Duration::from_millis(500));
        println!("first: {:?}", monitor.sample());
        std::thread::sleep(Duration::from_millis(500));
        println!("second: {:?}", monitor.sample());

        let calls = 100;
        let started = Instant::now();
        for _ in 0..calls {
            let _usage = monitor.sample();
        }
        println!("sample(): {:?} per call", started.elapsed() / calls);
    }

    #[test]
    #[ignore = "measures this process; run alone"]
    fn nvml_private_memory_cost() {
        let before = private_bytes();
        let started = Instant::now();
        let nvml = Nvml::open();
        let opened_in = started.elapsed();
        let first = nvml.as_ref().map(Nvml::sample);
        let after = private_bytes();
        println!("nvml loaded: {}, opened in {opened_in:?}", nvml.is_some());
        println!("first gpu sample: {first:?}");
        println!(
            "private bytes: {before} -> {after} (+{} KiB)",
            after.saturating_sub(before) / 1024
        );
        drop(nvml);
        println!("after drop: {}", private_bytes());
    }

    fn private_bytes() -> usize {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).expect("small struct");
        // SAFETY: returns a pseudo handle that needs no closing.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: `counters` is writable and `size` bytes long.
        unsafe {
            GetProcessMemoryInfo(
                process,
                (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            )
        }
        .expect("process memory");
        counters.PrivateUsage
    }
}
