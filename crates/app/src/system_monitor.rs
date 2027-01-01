use std::time::{Duration, Instant};

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_CLOSEADAPTER,
    D3DKMT_ENUMADAPTERS2, D3DKMT_QUERYADAPTERINFO, D3DKMT_QUERYSTATISTICS,
    D3DKMT_QUERYSTATISTICS_ADAPTER, D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT,
    D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMT_QUERYSTATISTICS_TYPE, D3DKMT_SEGMENTSIZEINFO,
    D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo, D3DKMTQueryStatistics,
    KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_ADAPTERTYPE,
    KMTQAITYPE_GETSEGMENTSIZE, KMTQUERYADAPTERINFOTYPE,
};
use windows::Win32::Foundation::{FILETIME, LUID};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

use refined_windows_core::system::{CpuTimes, Gpu, Memory, SystemUsage};
use refined_windows_core::usage::Percent;

const GPU_REOPEN_AFTER: Duration = Duration::from_secs(30);

pub(crate) struct SystemMonitor {
    previous_cpu: Option<CpuTimes>,
    gpu: Option<GpuAdapter>,
    /// Nothing until the first sample, because the user may not want the pill.
    gpu_opened_at: Option<Instant>,
}

impl SystemMonitor {
    pub(crate) fn new() -> Self {
        Self {
            previous_cpu: read_cpu_times(),
            gpu: None,
            gpu_opened_at: None,
        }
    }

    /// The load of the processor is an average since the last sample, so a pause starts it over.
    pub(crate) fn start_over(&mut self) {
        self.previous_cpu = read_cpu_times();
    }

    pub(crate) fn sample(&mut self) -> SystemUsage {
        SystemUsage {
            cpu: self.sample_cpu(),
            memory: read_memory(),
            gpu: self.sample_gpu(),
        }
    }

    fn sample_gpu(&mut self) -> Option<Gpu> {
        let sampled = self.gpu.as_ref().map(GpuAdapter::sample);
        let reports_temperature = self.gpu.as_ref().is_some_and(|gpu| gpu.reports_temperature);
        let is_lost = sampled
            .as_ref()
            .is_none_or(|gpu| has_lost_readings(gpu, reports_temperature));
        let was_opened_lately = self
            .gpu_opened_at
            .is_some_and(|at| at.elapsed() < GPU_REOPEN_AFTER);
        if !is_lost || was_opened_lately {
            return sampled;
        }
        self.gpu_opened_at = Some(Instant::now());
        self.gpu = GpuAdapter::open();
        self.gpu.as_ref().map(GpuAdapter::sample)
    }

    fn sample_cpu(&mut self) -> Option<Percent> {
        let previous = std::mem::replace(&mut self.previous_cpu, read_cpu_times());
        self.previous_cpu?.busy_percent_since(previous?)
    }
}

fn has_lost_readings(gpu: &Gpu, reports_temperature: bool) -> bool {
    gpu.memory_used_bytes.is_none() || (reports_temperature && gpu.temperature_celsius.is_none())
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

const ADAPTER_TYPE_RENDER_SUPPORTED: u32 = 1 << 0;
const ADAPTER_TYPE_SOFTWARE_DEVICE: u32 = 1 << 2;

struct Adapter(u32);

impl Drop for Adapter {
    fn drop(&mut self) {
        let close = D3DKMT_CLOSEADAPTER { hAdapter: self.0 };
        // SAFETY: the handle was opened by D3DKMTEnumAdapters2 and is closed only here.
        let _status = unsafe { D3DKMTCloseAdapter(&raw const close) };
    }
}

impl Adapter {
    fn enumerate() -> Vec<(Self, LUID)> {
        let mut request = D3DKMT_ENUMADAPTERS2::default();
        // SAFETY: with a null adapter array the call only writes the adapter count.
        if !unsafe { D3DKMTEnumAdapters2(&raw mut request) }.is_ok() {
            return Vec::new();
        }
        let Ok(count) = usize::try_from(request.NumAdapters) else {
            return Vec::new();
        };
        let mut adapters = vec![D3DKMT_ADAPTERINFO::default(); count];
        request.pAdapters = adapters.as_mut_ptr();
        // SAFETY: `adapters` holds `NumAdapters` writable entries and outlives the call.
        if !unsafe { D3DKMTEnumAdapters2(&raw mut request) }.is_ok() {
            return Vec::new();
        }
        let filled = usize::try_from(request.NumAdapters).map_or(0, |n| n.min(count));
        adapters
            .into_iter()
            .take(filled)
            .map(|info| (Self(info.hAdapter), info.AdapterLuid))
            .collect()
    }

    fn query<T: Copy + Default>(&self, kind: KMTQUERYADAPTERINFOTYPE) -> Option<T> {
        let mut value = T::default();
        self.query_into(kind, &mut value)?;
        Some(value)
    }

    fn query_into<T: Copy>(&self, kind: KMTQUERYADAPTERINFOTYPE, value: &mut T) -> Option<()> {
        let mut request = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: kind,
            pPrivateDriverData: (&raw mut *value).cast(),
            PrivateDriverDataSize: u32::try_from(size_of::<T>()).ok()?,
        };
        // SAFETY: the handle is open and the buffer is a live, writable `T` of the stated size;
        // callers pair each `kind` with its plain-integer D3DKMT structure.
        unsafe { D3DKMTQueryAdapterInfo(&raw mut request) }
            .is_ok()
            .then_some(())
    }

    fn is_hardware_renderer(&self) -> bool {
        self.query::<u32>(KMTQAITYPE_ADAPTERTYPE)
            .is_some_and(|flags| {
                flags & ADAPTER_TYPE_RENDER_SUPPORTED != 0
                    && flags & ADAPTER_TYPE_SOFTWARE_DEVICE == 0
            })
    }

    fn dedicated_video_memory(&self) -> Option<u64> {
        self.query::<D3DKMT_SEGMENTSIZEINFO>(KMTQAITYPE_GETSEGMENTSIZE)
            .map(|sizes| sizes.DedicatedVideoMemorySize)
    }

    fn name(&self) -> Option<String> {
        let info: D3DKMT_ADAPTERREGISTRYINFO = self.query(KMTQAITYPE_ADAPTERREGISTRYINFO)?;
        let name = wide_until_nul(&info.AdapterString);
        let name = name.trim();
        (!name.is_empty()).then(|| name.to_owned())
    }

    fn temperature_celsius(&self) -> Option<u32> {
        let mut perf = D3DKMT_ADAPTER_PERFDATA {
            PhysicalAdapterIndex: 0,
            ..D3DKMT_ADAPTER_PERFDATA::default()
        };
        self.query_into(KMTQAITYPE_ADAPTERPERFDATA, &mut perf)?;
        celsius_from_tenths(perf.Temperature)
    }
}

fn wide_until_nul(text: &[u16]) -> String {
    let end = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

fn celsius_from_tenths(tenths: u32) -> Option<u32> {
    (tenths > 0).then(|| tenths.saturating_add(5) / 10)
}

struct GpuAdapter {
    luid: LUID,
    name: Option<String>,
    dedicated_bytes: u64,
    segment_count: Option<u32>,
    reports_temperature: bool,
    adapter: Adapter,
}

impl GpuAdapter {
    fn open() -> Option<Self> {
        let (dedicated_bytes, adapter, luid) = Adapter::enumerate()
            .into_iter()
            .filter(|(adapter, _)| adapter.is_hardware_renderer())
            .filter_map(|(adapter, luid)| Some((adapter.dedicated_video_memory()?, adapter, luid)))
            .max_by_key(|(dedicated_bytes, _, _)| *dedicated_bytes)?;
        Some(Self {
            luid,
            name: adapter.name(),
            dedicated_bytes,
            segment_count: segment_count(luid),
            reports_temperature: adapter.temperature_celsius().is_some(),
            adapter,
        })
    }

    fn sample(&self) -> Gpu {
        Gpu {
            name: self.name.clone(),
            temperature_celsius: self.adapter.temperature_celsius(),
            usage: None,
            memory_used_bytes: self.dedicated_bytes_resident(),
            memory_total_bytes: (self.dedicated_bytes > 0).then_some(self.dedicated_bytes),
        }
    }

    fn dedicated_bytes_resident(&self) -> Option<u64> {
        let mut resident = 0_u64;
        for segment_id in 0..self.segment_count? {
            let segment = segment_statistics(self.luid, segment_id)?;
            if segment.aperture == 0 {
                resident = resident.saturating_add(segment.bytes_resident);
            }
        }
        Some(resident)
    }
}

struct SegmentStatistics {
    bytes_resident: u64,
    aperture: u32,
}

fn query_statistics(
    luid: LUID,
    kind: D3DKMT_QUERYSTATISTICS_TYPE,
    segment_id: u32,
) -> Option<D3DKMT_QUERYSTATISTICS> {
    let mut request = D3DKMT_QUERYSTATISTICS {
        Type: kind,
        AdapterLuid: luid,
        ..D3DKMT_QUERYSTATISTICS::default()
    };
    request.Anonymous.QuerySegment = D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT {
        SegmentId: segment_id,
    };
    // SAFETY: `request` is live for the call; the kernel writes the result into its
    // `QueryResult` field, so the pointer comes from a mutable borrow.
    let status = unsafe { D3DKMTQueryStatistics((&raw mut request).cast_const()) };
    status.is_ok().then_some(request)
}

fn segment_count(luid: LUID) -> Option<u32> {
    let result = query_statistics(luid, D3DKMT_QUERYSTATISTICS_ADAPTER, 0)?;
    // SAFETY: an adapter query fills the `AdapterInformation` variant.
    Some(unsafe { result.QueryResult.AdapterInformation }.NbSegments)
}

fn segment_statistics(luid: LUID, segment_id: u32) -> Option<SegmentStatistics> {
    let result = query_statistics(luid, D3DKMT_QUERYSTATISTICS_SEGMENT, segment_id)?;
    // SAFETY: a segment query fills the `SegmentInformation` variant.
    let segment = unsafe { result.QueryResult.SegmentInformation };
    Some(SegmentStatistics {
        bytes_resident: segment.BytesResident,
        aperture: segment.Aperture,
    })
}

#[cfg(test)]
mod tests {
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
    fn temperature_tenths_round_to_whole_degrees() {
        assert_eq!(celsius_from_tenths(294), Some(29));
        assert_eq!(celsius_from_tenths(295), Some(30));
        assert_eq!(celsius_from_tenths(1), Some(0));
    }

    #[test]
    fn temperature_of_zero_means_not_reported() {
        assert_eq!(celsius_from_tenths(0), None);
    }

    #[test]
    fn a_gpu_that_stops_answering_has_lost_its_readings() {
        let gpu = |temperature_celsius, memory_used_bytes| Gpu {
            temperature_celsius,
            memory_used_bytes,
            ..Gpu::default()
        };
        assert!(!has_lost_readings(&gpu(Some(40), Some(1)), true));
        assert!(!has_lost_readings(&gpu(None, Some(1)), false));
        assert!(has_lost_readings(&gpu(None, Some(1)), true));
        assert!(has_lost_readings(&gpu(None, None), false));
    }

    #[test]
    fn an_adapter_opened_a_moment_ago_is_not_opened_again() {
        let mut monitor = SystemMonitor::new();
        let opened_at = Some(Instant::now());
        monitor.gpu_opened_at = opened_at;
        assert_eq!(monitor.sample().gpu, None);
        assert_eq!(monitor.gpu_opened_at, opened_at);
    }

    #[test]
    fn the_gpu_is_left_alone_until_the_first_sample() {
        let mut monitor = SystemMonitor::new();
        assert!(monitor.gpu.is_none() && monitor.gpu_opened_at.is_none());
        monitor.sample();
        assert!(monitor.gpu_opened_at.is_some());
    }

    #[test]
    fn wide_names_stop_at_the_first_nul() {
        let mut text = [0_u16; 8];
        for (unit, letter) in text.iter_mut().zip("GPU".encode_utf16()) {
            *unit = letter;
        }
        assert_eq!(wide_until_nul(&text), "GPU");
        assert_eq!(wide_until_nul(&[0x41, 0x42]), "AB");
    }

    #[test]
    fn enumerated_adapters_close_on_drop() {
        let adapters = Adapter::enumerate();
        assert!(!adapters.is_empty());
        drop(adapters);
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
    fn gpu_adapter_private_memory_cost() {
        let before = private_bytes();
        let started = Instant::now();
        let gpu = GpuAdapter::open();
        let opened_in = started.elapsed();
        let first = gpu.as_ref().map(GpuAdapter::sample);
        let after = private_bytes();
        println!("adapter opened: {}, in {opened_in:?}", gpu.is_some());
        println!("first gpu sample: {first:?}");
        println!(
            "private bytes: {before} -> {after} (+{} KiB)",
            after.saturating_sub(before) / 1024
        );
        drop(gpu);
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
