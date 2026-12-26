//! Host percentages are independent of Yomori and never attributed to a channel.
use super::{BTreeMap, Duration, Instant, Receiver, mpsc};
use windows::{
    Win32::{
        Foundation::FILETIME,
        Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND, IDXGIFactory1,
        },
        System::{
            Performance::*,
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::{GetActiveProcessorGroupCount, GetSystemTimes},
        },
    },
    core::{Owned, PCWSTR, w},
};

#[derive(Default)]
struct Sample {
    cpu: Option<(u64, u64)>,
    memory: Option<u8>,
    dedicated: Option<u8>,
}

#[derive(Default)]
pub(super) struct Monitor {
    pub usage: [Option<u8>; 3],
    last: Option<Instant>,
    prior: Option<(u64, u64)>,
    pending: Option<Receiver<Sample>>,
}

impl Monitor {
    pub(super) fn tick(&mut self) {
        if let Some(rx) = &self.pending {
            let sample = match rx.try_recv() {
                Ok(sample) => sample,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Sample::default(),
            };
            self.pending = None;
            let cpu = self
                .prior
                .zip(sample.cpu)
                .and_then(|(old, new)| cpu_percent(old, new));
            self.usage = [cpu, sample.memory, sample.dedicated];
            self.prior = sample.cpu;
        }
        if let Some(last) = self.last {
            let age = last.elapsed();
            if age < Duration::from_secs(5) {
                return;
            }
            if age > Duration::from_secs(15) {
                self.prior = None;
                self.usage = [None; 3];
            }
        }
        self.last = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(Sample {
                cpu: cpu_times(),
                memory: memory_percent(),
                dedicated: gpu_percent(),
            });
        });
    }
}

fn percent(used: u64, total: u64) -> Option<u8> {
    (total != 0).then(|| (100. * used.min(total) as f64 / total as f64).round() as u8)
}

fn cpu_percent((idle, total): (u64, u64), (now_idle, now_total): (u64, u64)) -> Option<u8> {
    let elapsed = now_total.checked_sub(total)?;
    percent(elapsed.checked_sub(now_idle.checked_sub(idle)?)?, elapsed)
}

fn cpu_times() -> Option<(u64, u64)> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: all three outputs live through the call. GetSystemTimes covers only
    // the calling group on multi-group systems, not a machine-wide sample.
    unsafe {
        if GetActiveProcessorGroupCount() != 1 {
            return None;
        }
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some((ticks(idle), ticks(kernel).checked_add(ticks(user))?))
}

fn memory_percent() -> Option<u8> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: caller supplies the size and owns the entire output structure.
    unsafe { GlobalMemoryStatusEx(&mut status).ok()? };
    percent(
        status.ullTotalPhys.checked_sub(status.ullAvailPhys)?,
        status.ullTotalPhys,
    )
}

fn gpu_percent() -> Option<u8> {
    let used = dedicated_bytes()?;
    let mut capacities = BTreeMap::new();
    // SAFETY: these owned DXGI interfaces stay on this sampling thread.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for index in 0.. {
            let adapter = match factory.EnumAdapters1(index) {
                Ok(a) => a,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(_) => return None,
            };
            let d = adapter.GetDesc1().ok()?;
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 && d.DedicatedVideoMemory > 0 {
                capacities.insert(
                    (d.AdapterLuid.HighPart as u32, d.AdapterLuid.LowPart),
                    d.DedicatedVideoMemory as u64,
                );
            }
        }
    }
    combined_percent(&capacities, &used)
}

type Adapters = BTreeMap<(u32, u32), u64>;

fn combined_percent(capacities: &Adapters, used: &Adapters) -> Option<u8> {
    let (mut bytes, mut total) = (0_u64, 0_u64);
    for (id, capacity) in capacities {
        bytes = bytes.checked_add(*used.get(id)?)?;
        total = total.checked_add(*capacity)?;
    }
    percent(bytes, total)
}

fn adapter_id(instance: &str) -> Option<(u32, u32)> {
    let mut parts = instance.strip_prefix("luid_")?.split('_');
    let hex = |s: &str| u32::from_str_radix(s.strip_prefix("0x")?, 16).ok();
    Some((hex(parts.next()?)?, hex(parts.next()?)?))
}

fn dedicated_bytes() -> Option<Adapters> {
    // SAFETY: the query owns the wildcard counter. PDH writes aligned records
    // and their NUL-terminated names into the same byte-sized buffer; copy the
    // readings before releasing either the buffer or query.
    unsafe {
        let mut query = PDH_HQUERY::default();
        if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
            return None;
        }
        let query = Owned::new(query);
        let mut counter = PDH_HCOUNTER::default();
        if PdhAddEnglishCounterW(
            *query,
            w!(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            0,
            &mut counter,
        ) != 0
            || PdhCollectQueryData(*query) != 0
        {
            return None;
        }
        let (mut bytes, mut count) = (0, 0);
        if PdhGetRawCounterArrayW(counter, &mut bytes, &mut count, None) != PDH_MORE_DATA
            || !(1..=16_777_216).contains(&bytes)
        {
            return None;
        }
        let len = (bytes as usize).div_ceil(size_of::<PDH_RAW_COUNTER_ITEM_W>());
        let mut rows = vec![PDH_RAW_COUNTER_ITEM_W::default(); len];
        if PdhGetRawCounterArrayW(counter, &mut bytes, &mut count, Some(rows.as_mut_ptr())) != 0 {
            return None;
        }
        let mut totals = Adapters::new();
        for row in rows.get(..count as usize)? {
            if matches!(
                row.RawValue.CStatus,
                PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
            ) && !row.szName.is_null()
                && let Ok(name) = row.szName.to_string()
                && let Some(id) = adapter_id(&name)
                && let Ok(value) = u64::try_from(row.RawValue.FirstValue)
            {
                let sum = totals.entry(id).or_default();
                *sum = sum.checked_add(value)?;
            }
        }
        Some(totals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_counts_idle_once_and_rejects_bad_intervals() {
        assert_eq!(cpu_percent((100, 200), (175, 300)), Some(25));
        assert_eq!(cpu_percent((100, 200), (100, 200)), None);
        assert_eq!(cpu_percent((100, 200), (99, 300)), None);
        assert_eq!(cpu_percent((100, 200), (201, 300)), None);
    }

    #[test]
    fn gpu_matches_capacity_by_luid_not_by_order_or_average() {
        let a = adapter_id("luid_0x00000000_0x0000000a_phys_0").unwrap();
        assert_eq!(a, (0, 10));
        assert_eq!(adapter_id("_Total"), None);
        let capacities = Adapters::from([(a, 8), ((0, 2), 2)]);
        let mut used = Adapters::from([(a, 4), ((0, 9), 1)]);
        assert_eq!(combined_percent(&capacities, &used), None);
        used.insert((0, 2), 2);
        assert_eq!(combined_percent(&capacities, &used), Some(60));
        assert_eq!(percent(0, 0), None);
        assert_eq!(percent(0, 1), Some(0));
    }
}
