//! Lightweight native Win32 system hardware & process telemetry sampler for SaveMyLiver:
//! - System-wide CPU% (`GetSystemTimes`), RAM (`GlobalMemoryStatusEx`), and GPU VRAM
//!   (`dxgi.dll` 64-bit dedicated VRAM + `pdh.dll` `\GPU Adapter Memory(*)\Dedicated Usage`)
//! - Optional carrier process metrics (retained in MCP `hud_status` for compatibility)
//!
//! Zero third-party crates. Sampling runs on demand while the monitor dialog is open
//! and pauses completely when hidden.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct SystemMetrics {
    pub cpu_pct: f32,
    pub cpu_peak_pct: f32,
    pub mem_used_gb: f32,
    pub mem_total_gb: f32,
    pub mem_pct: f32,
    pub vram_available: bool,
    pub vram_used_gb: f32,
    pub vram_total_gb: f32,
    pub vram_pct: f32,
    pub gpu_name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct MonitorTarget {
    pub label: String,
    pub patterns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ServiceMetric {
    pub name: String,
    pub running: bool,
    pub process_count: u32,
    pub mem_mb: f32,
    pub cpu_pct: f32,
}

#[derive(Debug, Clone)]
pub struct ProcessSample {
    pub pid: u32,
    pub exe_name_lower: String,
    pub mem_bytes: u64,
    pub cpu_time_100ns: u64,
}

pub fn default_monitor_targets(extra_presets: &[(String, String)], custom: &[MonitorTarget]) -> Vec<MonitorTarget> {
    if !custom.is_empty() {
        return custom
            .iter()
            .take(5)
            .cloned()
            .collect();
    }

    let mut targets = vec![
        MonitorTarget {
            label: "Yomori".to_string(),
            patterns: vec!["yomori".to_string()],
        },
        MonitorTarget {
            label: "RustDeskMCP".to_string(),
            patterns: vec!["rustdesk-mcp".to_string(), "rustdeskmcp".to_string(), "rustdesk".to_string()],
        },
        MonitorTarget {
            label: "代肝酱 HUD".to_string(),
            patterns: vec!["savemyliver-hud".to_string()],
        },
    ];

    // Also include matching executable stems from companion.json presets (e.g. yomori/rustdesk/okww/sra)
    for (preset_name, exe_path) in extra_presets {
        let Some(stem) = Path::new(exe_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };

        // Ignore generic script runners so we don't accidentally attribute all python/cmd processes
        if matches!(
            stem.as_str(),
            "python" | "pythonw" | "uv" | "node" | "cmd" | "powershell" | "pwsh" | "conhost"
        ) {
            continue;
        }

        let preset_lower = preset_name.to_ascii_lowercase();
        if preset_lower.contains("yomori") || stem.contains("yomori") {
            if !targets[0].patterns.contains(&stem) {
                targets[0].patterns.push(stem);
            }
            continue;
        }
        if preset_lower.contains("rustdesk") || stem.contains("rustdesk") {
            if !targets[1].patterns.contains(&stem) {
                targets[1].patterns.push(stem);
            }
            continue;
        }

        if targets.len() < 4 && !targets.iter().any(|t| t.patterns.contains(&stem)) {
            targets.push(MonitorTarget {
                label: preset_name.clone(),
                patterns: vec![stem],
            });
        }
    }

    targets
}

#[derive(Debug)]
pub struct TelemetrySampler {
    prev_cpu_by_pid: BTreeMap<u32, u64>,
    prev_sample_at: Option<Instant>,
    logical_cpus: f64,
    last_metrics: Vec<ServiceMetric>,
    prev_sys_times: Option<(u64, u64, u64)>,
    cpu_peak_pct: f32,
    gpu_sampler: GpuVramSampler,
    last_system: SystemMetrics,
}

impl TelemetrySampler {
    pub fn new() -> Self {
        let gpu_sampler = GpuVramSampler::new();
        let prev_sys_times = query_system_cpu_times();
        let mut last_system = SystemMetrics::default();
        if let Some((used_gb, total_gb, pct)) = query_system_memory() {
            last_system.mem_used_gb = used_gb;
            last_system.mem_total_gb = total_gb;
            last_system.mem_pct = pct;
        }
        last_system.gpu_name = gpu_sampler.gpu_name().to_string();
        if let Some((used_gb, total_gb, pct)) = gpu_sampler.sample_vram() {
            last_system.vram_available = true;
            last_system.vram_used_gb = used_gb;
            last_system.vram_total_gb = total_gb;
            last_system.vram_pct = pct;
        }

        Self {
            prev_cpu_by_pid: BTreeMap::new(),
            prev_sample_at: None,
            logical_cpus: query_logical_cpu_count().max(1) as f64,
            last_metrics: Vec::new(),
            prev_sys_times,
            cpu_peak_pct: 0.0,
            gpu_sampler,
            last_system,
        }
    }

    pub fn cached(&self) -> &[ServiceMetric] {
        &self.last_metrics
    }

    pub fn cached_system(&self) -> &SystemMetrics {
        &self.last_system
    }

    pub fn sample_if_due(&mut self, targets: &[MonitorTarget], min_interval_ms: u64) -> &[ServiceMetric] {
        let now = Instant::now();
        if let Some(prev) = self.prev_sample_at {
            if !self.last_metrics.is_empty()
                && now.duration_since(prev).as_millis() < u128::from(min_interval_ms)
            {
                return &self.last_metrics;
            }
        }
        self.sample_now(targets)
    }

    pub fn sample_now(&mut self, targets: &[MonitorTarget]) -> &[ServiceMetric] {
        let now = Instant::now();
        let elapsed_100ns = self
            .prev_sample_at
            .map(|prev| (now.duration_since(prev).as_secs_f64() * 10_000_000.0).max(1.0));
        let samples = enumerate_matching_processes(targets);
        let metrics = aggregate_samples(
            targets,
            &samples,
            &self.prev_cpu_by_pid,
            elapsed_100ns,
            self.logical_cpus,
        );

        let mut next_prev = BTreeMap::new();
        for s in &samples {
            next_prev.insert(s.pid, s.cpu_time_100ns);
        }
        self.prev_cpu_by_pid = next_prev;
        self.prev_sample_at = Some(now);
        self.last_metrics = metrics;

        // Refresh real-time system CPU, RAM & GPU VRAM telemetry
        if let Some(curr_times) = query_system_cpu_times() {
            if let Some(prev_times) = self.prev_sys_times {
                let pct = compute_system_cpu_pct(prev_times, curr_times);
                self.last_system.cpu_pct = pct;
                if pct > self.cpu_peak_pct {
                    self.cpu_peak_pct = pct;
                }
                self.last_system.cpu_peak_pct = self.cpu_peak_pct;
            }
            self.prev_sys_times = Some(curr_times);
        }
        if let Some((used_gb, total_gb, pct)) = query_system_memory() {
            self.last_system.mem_used_gb = used_gb;
            self.last_system.mem_total_gb = total_gb;
            self.last_system.mem_pct = pct;
        }
        self.last_system.gpu_name = self.gpu_sampler.gpu_name().to_string();
        if let Some((used_gb, total_gb, pct)) = self.gpu_sampler.sample_vram() {
            self.last_system.vram_available = true;
            self.last_system.vram_used_gb = used_gb;
            self.last_system.vram_total_gb = total_gb;
            self.last_system.vram_pct = pct;
        }

        &self.last_metrics
    }
}

pub fn compute_system_cpu_pct(prev: (u64, u64, u64), curr: (u64, u64, u64)) -> f32 {
    let idle_d = curr.0.saturating_sub(prev.0);
    let kernel_d = curr.1.saturating_sub(prev.1);
    let user_d = curr.2.saturating_sub(prev.2);
    // On Windows GetSystemTimes, kernel time includes idle time
    let total = kernel_d.saturating_add(user_d);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(idle_d);
    let pct = ((busy as f64) / (total as f64) * 100.0).clamp(0.0, 100.0) as f32;
    (pct * 10.0).round() / 10.0
}

pub fn bytes_to_gb_rounded(bytes: u64) -> f32 {
    let gb = (bytes as f64) / (1024.0 * 1024.0 * 1024.0);
    ((gb * 10.0).round() / 10.0) as f32
}

fn matches_target(exe_lower: &str, target: &MonitorTarget) -> bool {
    let stem = exe_lower.strip_suffix(".exe").unwrap_or(exe_lower);
    target.patterns.iter().any(|pat| {
        let p = pat.trim().to_ascii_lowercase();
        !p.is_empty() && (stem == p || stem.contains(&p) || exe_lower.contains(&p))
    })
}

pub fn aggregate_samples(
    targets: &[MonitorTarget],
    samples: &[ProcessSample],
    prev_cpu_by_pid: &BTreeMap<u32, u64>,
    elapsed_100ns: Option<f64>,
    logical_cpus: f64,
) -> Vec<ServiceMetric> {
    let denom = elapsed_100ns.map(|e| (e * logical_cpus.max(1.0)).max(1.0));

    targets
        .iter()
        .map(|target| {
            let mut count = 0u32;
            let mut total_mem_bytes = 0u64;
            let mut total_cpu_delta = 0u64;

            for s in samples {
                if !matches_target(&s.exe_name_lower, target) {
                    continue;
                }
                count = count.saturating_add(1);
                total_mem_bytes = total_mem_bytes.saturating_add(s.mem_bytes);
                if let Some(&prev_time) = prev_cpu_by_pid.get(&s.pid) {
                    total_cpu_delta =
                        total_cpu_delta.saturating_add(s.cpu_time_100ns.saturating_sub(prev_time));
                }
            }

            let mem_mb = (total_mem_bytes as f64 / (1024.0 * 1024.0)) as f32;
            let cpu_pct = match denom {
                Some(d) if count > 0 => (((total_cpu_delta as f64) / d) * 100.0).clamp(0.0, 100.0) as f32,
                _ => 0.0,
            };

            ServiceMetric {
                name: target.label.clone(),
                running: count > 0,
                process_count: count,
                mem_mb: (mem_mb * 10.0).round() / 10.0,
                cpu_pct: (cpu_pct * 10.0).round() / 10.0,
            }
        })
        .collect()
}

#[cfg(windows)]
fn query_logical_cpu_count() -> u32 {
    #[repr(C)]
    struct SystemInfo {
        w_processor_architecture: u16,
        w_reserved: u16,
        dw_page_size: u32,
        lp_min_app_addr: *mut std::ffi::c_void,
        lp_max_app_addr: *mut std::ffi::c_void,
        dw_active_processor_mask: usize,
        dw_number_of_processors: u32,
        dw_processor_type: u32,
        dw_allocation_granularity: u32,
        w_processor_level: u16,
        w_processor_revision: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemInfo(lp_system_info: *mut SystemInfo);
    }
    unsafe {
        let mut info: SystemInfo = std::mem::zeroed();
        GetSystemInfo(&mut info);
        info.dw_number_of_processors.max(1)
    }
}

#[cfg(not(windows))]
fn query_logical_cpu_count() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1)
}

#[cfg(windows)]
fn enumerate_matching_processes(targets: &[MonitorTarget]) -> Vec<ProcessSample> {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};

    type HANDLE = *mut c_void;
    type BOOL = i32;

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    impl FileTime {
        fn as_u64(self) -> u64 {
            ((self.dw_high_date_time as u64) << 32) | (self.dw_low_date_time as u64)
        }
    }

    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> HANDLE;
        fn Process32FirstW(h_snapshot: HANDLE, lppe: *mut ProcessEntry32W) -> BOOL;
        fn Process32NextW(h_snapshot: HANDLE, lppe: *mut ProcessEntry32W) -> BOOL;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: BOOL, dw_process_id: u32) -> HANDLE;
        fn GetCurrentProcess() -> HANDLE;
        fn GetCurrentProcessId() -> u32;
        fn GetProcessTimes(
            h_process: HANDLE,
            lp_creation_time: *mut FileTime,
            lp_exit_time: *mut FileTime,
            lp_kernel_time: *mut FileTime,
            lp_user_time: *mut FileTime,
        ) -> BOOL;
        fn K32GetProcessMemoryInfo(
            process: HANDLE,
            ppsmem_counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> BOOL;
        fn CloseHandle(h_object: HANDLE) -> BOOL;
    }

    let mut out = Vec::new();
    if targets.is_empty() {
        return out;
    }

    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return out;
        }

        let self_pid = GetCurrentProcessId();
        let mut entry: ProcessEntry32W = zeroed();
        entry.dw_size = size_of::<ProcessEntry32W>() as u32;

        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let nul_pos = entry
                    .sz_exe_file
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.sz_exe_file.len());
                let exe_lower = String::from_utf16_lossy(&entry.sz_exe_file[..nul_pos])
                    .to_ascii_lowercase();

                if targets.iter().any(|t| matches_target(&exe_lower, t)) {
                    let pid = entry.th32_process_id;
                    let (handle, should_close) = if pid == self_pid {
                        (GetCurrentProcess(), false)
                    } else {
                        (OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid), true)
                    };

                    if !handle.is_null() {
                        let mut pmc = ProcessMemoryCountersEx {
                            cb: size_of::<ProcessMemoryCountersEx>() as u32,
                            ..Default::default()
                        };
                        let mem_bytes = if K32GetProcessMemoryInfo(handle, &mut pmc, pmc.cb) != 0 {
                            let bytes = if pmc.private_usage > 0 {
                                pmc.private_usage
                            } else {
                                pmc.working_set_size
                            };
                            bytes as u64
                        } else {
                            0
                        };

                        let mut ct = FileTime::default();
                        let mut et = FileTime::default();
                        let mut kt = FileTime::default();
                        let mut ut = FileTime::default();
                        let cpu_100ns =
                            if GetProcessTimes(handle, &mut ct, &mut et, &mut kt, &mut ut) != 0 {
                                kt.as_u64().saturating_add(ut.as_u64())
                            } else {
                                0
                            };

                        if should_close {
                            CloseHandle(handle);
                        }

                        out.push(ProcessSample {
                            pid,
                            exe_name_lower: exe_lower,
                            mem_bytes,
                            cpu_time_100ns: cpu_100ns,
                        });
                    }
                }

                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }

        CloseHandle(snap);
    }

    out
}

#[cfg(not(windows))]
fn enumerate_matching_processes(_targets: &[MonitorTarget]) -> Vec<ProcessSample> {
    Vec::new()
}

#[cfg(windows)]
fn query_system_cpu_times() -> Option<(u64, u64, u64)> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }
    impl FileTime {
        fn as_u64(self) -> u64 {
            ((self.dw_high_date_time as u64) << 32) | (self.dw_low_date_time as u64)
        }
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemTimes(
            lp_idle_time: *mut FileTime,
            lp_kernel_time: *mut FileTime,
            lp_user_time: *mut FileTime,
        ) -> i32;
    }
    unsafe {
        let mut idle = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
            Some((idle.as_u64(), kernel.as_u64(), user.as_u64()))
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
fn query_system_cpu_times() -> Option<(u64, u64, u64)> {
    None
}

#[cfg(windows)]
fn query_system_memory() -> Option<(f32, f32, f32)> {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }
    unsafe {
        let mut mem: MemoryStatusEx = std::mem::zeroed();
        mem.dw_length = std::mem::size_of::<MemoryStatusEx>() as u32;
        if GlobalMemoryStatusEx(&mut mem) == 0 || mem.ull_total_phys == 0 {
            return None;
        }
        let used = mem.ull_total_phys.saturating_sub(mem.ull_avail_phys);
        let pct = ((used as f64 / mem.ull_total_phys as f64) * 100.0).clamp(0.0, 100.0) as f32;
        Some((
            bytes_to_gb_rounded(used),
            bytes_to_gb_rounded(mem.ull_total_phys),
            (pct * 10.0).round() / 10.0,
        ))
    }
}

#[cfg(not(windows))]
fn query_system_memory() -> Option<(f32, f32, f32)> {
    None
}

#[cfg(windows)]
#[derive(Debug)]
struct GpuVramSampler {
    gpu_name: String,
    luid_prefix_lower: Option<String>,
    vram_total_bytes: u64,
    pdh_query: usize,
    pdh_counter: usize,
}

#[cfg(windows)]
impl GpuVramSampler {
    fn new() -> Self {
        let (gpu_name, luid_prefix_lower, vram_total_bytes) =
            discover_primary_gpu_dxgi().unwrap_or_default();

        let (pdh_query, pdh_counter) = if vram_total_bytes > 0 {
            open_pdh_vram_query().unwrap_or((0, 0))
        } else {
            (0, 0)
        };

        Self {
            gpu_name,
            luid_prefix_lower,
            vram_total_bytes,
            pdh_query,
            pdh_counter,
        }
    }

    fn gpu_name(&self) -> &str {
        &self.gpu_name
    }

    fn sample_vram(&self) -> Option<(f32, f32, f32)> {
        if self.vram_total_bytes == 0 || self.pdh_query == 0 || self.pdh_counter == 0 {
            return None;
        }
        let used_bytes = collect_pdh_vram_bytes(
            self.pdh_query,
            self.pdh_counter,
            self.luid_prefix_lower.as_deref(),
        )?;
        let pct = ((used_bytes as f64 / self.vram_total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32;
        Some((
            bytes_to_gb_rounded(used_bytes),
            bytes_to_gb_rounded(self.vram_total_bytes),
            (pct * 10.0).round() / 10.0,
        ))
    }
}

#[cfg(windows)]
impl Drop for GpuVramSampler {
    fn drop(&mut self) {
        if self.pdh_query != 0 {
            #[link(name = "pdh")]
            extern "system" {
                fn PdhCloseQuery(h_query: *mut std::ffi::c_void) -> u32;
            }
            unsafe {
                PdhCloseQuery(self.pdh_query as *mut std::ffi::c_void);
            }
            self.pdh_query = 0;
            self.pdh_counter = 0;
        }
    }
}

#[cfg(windows)]
fn discover_primary_gpu_dxgi() -> Option<(String, Option<String>, u64)> {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct Luid {
        low_part: u32,
        high_part: i32,
    }

    #[repr(C)]
    struct DxgiAdapterDesc1 {
        description: [u16; 128],
        vendor_id: u32,
        device_id: u32,
        sub_sys_id: u32,
        revision: u32,
        dedicated_video_memory: usize,
        dedicated_system_memory: usize,
        shared_system_memory: usize,
        adapter_luid: Luid,
        flags: u32,
    }

    // IID_IDXGIFactory1 = {770aae78-f26f-4dba-a829-253c83d1b387}
    const IID_IDXGI_FACTORY1: Guid = Guid {
        data1: 0x770a_ae78,
        data2: 0xf26f,
        data3: 0x4dba,
        data4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
    };
    const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;

    #[link(name = "dxgi")]
    extern "system" {
        fn CreateDXGIFactory1(riid: *const Guid, pp_factory: *mut *mut c_void) -> i32;
    }

    unsafe {
        let mut factory: *mut c_void = null_mut();
        if CreateDXGIFactory1(&IID_IDXGI_FACTORY1, &mut factory) < 0 || factory.is_null() {
            return None;
        }

        let f_vtbl = *(factory as *const *const *const c_void);
        let enum_adapters1: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
            std::mem::transmute(*f_vtbl.add(12));
        let f_release: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*f_vtbl.add(2));

        let mut best: Option<(String, String, u64)> = None;
        for idx in 0..16u32 {
            let mut adapter: *mut c_void = null_mut();
            if enum_adapters1(factory, idx, &mut adapter) < 0 || adapter.is_null() {
                break;
            }
            let a_vtbl = *(adapter as *const *const *const c_void);
            let get_desc1: unsafe extern "system" fn(*mut c_void, *mut DxgiAdapterDesc1) -> i32 =
                std::mem::transmute(*a_vtbl.add(10));
            let a_release: unsafe extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*a_vtbl.add(2));

            let mut desc: DxgiAdapterDesc1 = std::mem::zeroed();
            if get_desc1(adapter, &mut desc) >= 0 && (desc.flags & DXGI_ADAPTER_FLAG_SOFTWARE) == 0 {
                let vram = desc.dedicated_video_memory as u64;
                if vram > 0 {
                    let nul = desc
                        .description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.description.len());
                    let name = String::from_utf16_lossy(&desc.description[..nul])
                        .trim()
                        .to_string();
                    let luid_prefix = format!(
                        "luid_0x{:08x}_0x{:08x}_",
                        desc.adapter_luid.high_part as u32, desc.adapter_luid.low_part
                    );
                    let replace = best.as_ref().map(|b| vram > b.2).unwrap_or(true);
                    if replace {
                        best = Some((name, luid_prefix, vram));
                    }
                }
            }
            a_release(adapter);
        }

        f_release(factory);
        best.map(|(name, luid, total)| (name, Some(luid), total))
    }
}

#[cfg(windows)]
fn open_pdh_vram_query() -> Option<(usize, usize)> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    #[link(name = "pdh")]
    extern "system" {
        fn PdhOpenQueryW(
            sz_data_source: *const u16,
            dw_user_data: usize,
            ph_query: *mut *mut c_void,
        ) -> u32;
        fn PdhAddEnglishCounterW(
            h_query: *mut c_void,
            sz_full_counter_path: *const u16,
            dw_user_data: usize,
            ph_counter: *mut *mut c_void,
        ) -> u32;
        fn PdhCloseQuery(h_query: *mut c_void) -> u32;
    }

    let path: Vec<u16> = "\\GPU Adapter Memory(*)\\Dedicated Usage"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut query: *mut c_void = null_mut();
        if PdhOpenQueryW(null(), 0, &mut query) != 0 || query.is_null() {
            return None;
        }
        let mut counter: *mut c_void = null_mut();
        if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != 0 || counter.is_null() {
            PdhCloseQuery(query);
            return None;
        }
        Some((query as usize, counter as usize))
    }
}

#[cfg(windows)]
fn collect_pdh_vram_bytes(
    query_raw: usize,
    counter_raw: usize,
    luid_prefix_lower: Option<&str>,
) -> Option<u64> {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
    const PDH_MORE_DATA: u32 = 0x8000_07D2;

    #[repr(C)]
    struct PdhFmtCounterValue {
        c_status: u32,
        double_value: f64,
    }

    #[repr(C)]
    struct PdhFmtCounterValueItemW {
        sz_name: *mut u16,
        fmt_value: PdhFmtCounterValue,
    }

    #[link(name = "pdh")]
    extern "system" {
        fn PdhCollectQueryData(h_query: *mut c_void) -> u32;
        fn PdhGetFormattedCounterArrayW(
            h_counter: *mut c_void,
            dw_format: u32,
            lpdw_buffer_size: *mut u32,
            lpdw_item_count: *mut u32,
            item_buffer: *mut c_void,
        ) -> u32;
    }

    unsafe {
        let query = query_raw as *mut c_void;
        let counter = counter_raw as *mut c_void;
        if PdhCollectQueryData(query) != 0 {
            return None;
        }

        let mut buf_size: u32 = 0;
        let mut item_count: u32 = 0;
        let st1 = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            null_mut(),
        );
        if (st1 != PDH_MORE_DATA && st1 != 0) || buf_size == 0 || item_count == 0 {
            return None;
        }

        let mut aligned_buf = vec![0u64; (buf_size as usize).div_ceil(8)];
        let st2 = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            aligned_buf.as_mut_ptr().cast::<c_void>(),
        );
        if st2 != 0 || item_count == 0 {
            return None;
        }

        let items = std::slice::from_raw_parts(
            aligned_buf.as_ptr().cast::<PdhFmtCounterValueItemW>(),
            item_count as usize,
        );

        let mut matched_sum: u64 = 0;
        let mut matched_any = false;
        let mut fallback_max: u64 = 0;

        for item in items {
            if item.fmt_value.c_status != 0 && item.fmt_value.c_status != 1 {
                continue;
            }
            let val = item.fmt_value.double_value;
            if !val.is_finite() || val < 0.0 {
                continue;
            }
            let bytes = val.round() as u64;
            if bytes > fallback_max {
                fallback_max = bytes;
            }
            if let Some(prefix) = luid_prefix_lower {
                if !item.sz_name.is_null() {
                    let mut len = 0usize;
                    while len < 256 && *item.sz_name.add(len) != 0 {
                        len += 1;
                    }
                    let name = String::from_utf16_lossy(std::slice::from_raw_parts(item.sz_name, len))
                        .to_ascii_lowercase();
                    if name.starts_with(prefix) {
                        matched_sum = matched_sum.saturating_add(bytes);
                        matched_any = true;
                    }
                }
            }
        }

        if matched_any {
            Some(matched_sum)
        } else {
            Some(fallback_max)
        }
    }
}

#[cfg(not(windows))]
#[derive(Debug)]
struct GpuVramSampler;

#[cfg(not(windows))]
impl GpuVramSampler {
    fn new() -> Self {
        Self
    }
    fn gpu_name(&self) -> &str {
        ""
    }
    fn sample_vram(&self) -> Option<(f32, f32, f32)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregate_sums_multi_process_memory_and_cpu_delta() {
        let targets = default_monitor_targets(
            &[
                ("yomori".into(), "C:\\Tools\\Yomori.App.exe".into()),
                ("okww".into(), "C:\\Tools\\ok-ww.exe".into()),
            ],
            &[],
        );
        assert_eq!(targets.len(), 4);
        assert_eq!(targets[0].label, "Yomori");
        assert_eq!(targets[1].label, "RustDeskMCP");
        assert_eq!(targets[2].label, "代肝酱 HUD");
        assert_eq!(targets[3].label, "okww");

        let mut prev = BTreeMap::new();
        prev.insert(101, 10_000_000); // 1.0s
        prev.insert(102, 20_000_000); // 2.0s

        let samples = vec![
            ProcessSample {
                pid: 101,
                exe_name_lower: "yomori.app.exe".into(),
                mem_bytes: 120 * 1024 * 1024,
                cpu_time_100ns: 14_000_000, // +0.4s
            },
            ProcessSample {
                pid: 102,
                exe_name_lower: "yomori.worker.exe".into(),
                mem_bytes: 30 * 1024 * 1024,
                cpu_time_100ns: 24_000_000, // +0.4s
            },
        ];

        // Elapsed = 2.0s (20_000_000 * 100ns), 8 logical CPUs => 0.8s / 16s = 5.0%
        let metrics = aggregate_samples(&targets, &samples, &prev, Some(20_000_000.0), 8.0);
        assert!(metrics[0].running);
        assert_eq!(metrics[0].process_count, 2);
        assert!((metrics[0].mem_mb - 150.0).abs() < 0.2);
        assert!((metrics[0].cpu_pct - 5.0).abs() < 0.2);
        assert!(!metrics[1].running);
        assert_eq!(metrics[1].mem_mb, 0.0);
    }

    #[test]
    fn system_cpu_and_byte_helpers_compute_accurate_values() {
        // kernel delta = 100 (includes idle delta 75), user delta = 25 => total = 125, busy = 50 => 40.0%
        let pct = compute_system_cpu_pct((1000, 2000, 500), (1075, 2100, 525));
        assert!((pct - 40.0).abs() < 0.05);
        assert_eq!(compute_system_cpu_pct((100, 200, 300), (100, 200, 300)), 0.0);
        assert!((bytes_to_gb_rounded(16 * 1024 * 1024 * 1024) - 16.0).abs() < 0.01);
        assert!((bytes_to_gb_rounded(8_589_934_592) - 8.0).abs() < 0.01);
    }
}
