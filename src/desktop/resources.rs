//! Local read-only counters for the application processes in a channel's window summary.
use super::{BTreeMap, Instant, Receiver, Value, assistance, mpsc};
use windows::{
    Win32::{
        Foundation::FILETIME,
        System::{Performance::*, ProcessStatus::*, Threading::*},
    },
    core::{Owned, PCWSTR, PWSTR, w},
};

type Apps = BTreeMap<u32, String>;
type Groups = BTreeMap<String, Apps>;

#[derive(Clone, Copy, Default)]
pub(super) struct Usage {
    pub cpu: Option<f64>,
    pub memory: Option<u64>,
    pub dedicated: Option<u64>,
}

#[derive(Clone)]
struct Cpu {
    at: Instant,
    created: BTreeMap<u32, u64>,
    ticks: u64,
}

impl Cpu {
    fn percent(&self, prior: &Self, cores: u32) -> Option<f64> {
        let elapsed = self.at.checked_duration_since(prior.at)?.as_secs_f64();
        if self.created != prior.created || cores == 0 || !(0.1..=30.).contains(&elapsed) {
            return None;
        }
        let seconds = self.ticks.checked_sub(prior.ticks)? as f64 / 10_000_000.;
        Some((100. * seconds / (elapsed * f64::from(cores))).min(100.))
    }
}

#[derive(Default)]
struct Sample {
    usage: BTreeMap<String, Usage>,
    cpu: BTreeMap<String, Cpu>,
}

#[derive(Default)]
pub(super) struct Monitor {
    groups: Groups,
    sample: Sample,
    pending: Option<Receiver<Sample>>,
}

impl Monitor {
    pub(super) fn get(&self, id: &str) -> Usage {
        self.sample.usage.get(id).copied().unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn fixture(&mut self, id: &str, usage: Usage) {
        self.sample.usage.insert(id.to_owned(), usage);
    }

    pub(super) fn cancel(&mut self) {
        self.pending = None;
    }

    pub(super) fn refresh(&mut self, state: &Value) {
        let groups = groups(state);
        self.sample
            .usage
            .retain(|id, _| groups.contains_key(id) && groups.get(id) == self.groups.get(id));
        self.sample
            .cpu
            .retain(|id, _| self.sample.usage.contains_key(id));
        self.groups.clone_from(&groups);
        self.cancel();
        if groups.is_empty() {
            return;
        }
        let prior = self.sample.cpu.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(collect(groups, prior));
        });
    }

    pub(super) fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        self.sample = match rx.try_recv() {
            Ok(sample) => sample,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Sample::default(),
        };
        self.cancel();
    }
}

fn groups(state: &Value) -> Groups {
    let mut result = Groups::new();
    let mut owners = BTreeMap::new();
    let mut invalid = std::collections::BTreeSet::new();
    for c in state["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| assistance::is_channel_ready(c))
    {
        let Some(id) = c["id"].as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        if result.contains_key(id) {
            invalid.insert(id);
        }
        let mut apps = Apps::new();
        for w in c["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| w["shell"] != true)
        {
            let pid = w["pid"]
                .as_u64()
                .and_then(|p| u32::try_from(p).ok())
                .filter(|p| *p != 0);
            let Some(pid) = pid else {
                invalid.insert(id);
                continue;
            };
            if let Some(other) = owners.insert(pid, id)
                && other != id
            {
                invalid.extend([id, other]);
            }
            let exe = w["process_exe"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if exe.is_empty() || apps.get(&pid).is_some_and(|old| old != &exe) {
                invalid.insert(id);
            }
            apps.insert(pid, exe);
        }
        result.insert(id.to_owned(), apps);
    }
    result.retain(|id, apps| !apps.is_empty() && !invalid.contains(id.as_str()));
    result
}

fn collect(groups: Groups, prior: BTreeMap<String, Cpu>) -> Sample {
    let mut sample = Sample::default();
    let gpu = dedicated_bytes().unwrap_or_default();
    // SAFETY: the group selector is a constant, with no pointers or owned handles.
    let cores = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    for (id, apps) in groups {
        let mut cpu = Cpu {
            at: Instant::now(),
            created: BTreeMap::new(),
            ticks: 0,
        };
        let mut memory = Some(0_u64);
        let mut dedicated = None;
        for (&pid, exe) in &apps {
            let Some((start, ticks, working_set)) = process(pid, exe) else {
                break;
            };
            cpu.created.insert(pid, start);
            cpu.ticks += ticks;
            memory = memory.and_then(|total| total.checked_add(working_set?));
            if let Some(bytes) = gpu.get(&pid) {
                dedicated = Some(dedicated.unwrap_or(0_u64).saturating_add(*bytes));
            }
        }
        if cpu.created.len() == apps.len() {
            let percent = prior.get(&id).and_then(|old| cpu.percent(old, cores));
            sample.usage.insert(
                id.clone(),
                Usage {
                    cpu: percent,
                    memory,
                    dedicated,
                },
            );
            sample.cpu.insert(id, cpu);
        }
    }
    sample
}

fn process(pid: u32, exe: &str) -> Option<(u64, u64, Option<u64>)> {
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // SAFETY: own only the query handle returned by OpenProcess. All output buffers
    // remain live through the calls. No VM read, input or process control rights.
    unsafe {
        let handle = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut path = [0_u16; 1024];
        let mut len = path.len() as u32;
        QueryFullProcessImageNameW(
            *handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
        let path = String::from_utf16(&path[..len as usize]).ok()?;
        if !path.rsplit('\\').next()?.eq_ignore_ascii_case(exe) {
            return None;
        }
        let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        GetProcessTimes(*handle, &mut created, &mut exit, &mut kernel, &mut user).ok()?;
        let mut info = PROCESS_MEMORY_COUNTERS::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let memory = K32GetProcessMemoryInfo(*handle, &mut info, size)
            .as_bool()
            .then_some(info.WorkingSetSize as u64);
        Some((ticks(created), ticks(kernel) + ticks(user), memory))
    }
}

fn gpu_pid(instance: &str) -> Option<u32> {
    instance
        .strip_prefix("pid_")?
        .split_once("_luid_")?
        .0
        .parse()
        .ok()
}

fn dedicated_bytes() -> Option<BTreeMap<u32, u64>> {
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
            w!(r"\GPU Process Memory(*)\Dedicated Usage"),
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
        let mut totals = BTreeMap::<u32, u64>::new();
        for row in rows.get(..count as usize)? {
            if matches!(
                row.RawValue.CStatus,
                PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
            ) && !row.szName.is_null()
                && let Ok(name) = row.szName.to_string()
                && let Some(pid) = gpu_pid(&name)
                && let Ok(value) = u64::try_from(row.RawValue.FirstValue)
            {
                let sum = totals.entry(pid).or_default();
                *sum = sum.checked_add(value)?;
            }
        }
        Some(totals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn only_unique_ready_window_owners_count() {
        let app = json!({"pid":12,"process_exe":"demo.exe"});
        let mut state = json!({"channels":[
            {"id":"a","state":"Connected","online":true,"ready":true,"windows":[app, app, {"shell":true}]},
            {"id":"b","state":"Connected","online":true,"ready":false,"windows":[app]}
        ]});
        assert_eq!(groups(&state)["a"].len(), 1);
        state["channels"][1]["ready"] = json!(true);
        assert!(groups(&state).is_empty());
        state["channels"][1]["windows"][0]["pid"] = json!(123);
        assert_eq!(groups(&state).len(), 2);
        state["channels"][0]["windows"][0]["pid"] = Value::Null;
        assert!(!groups(&state).contains_key("a"));
        assert_eq!(
            gpu_pid("pid_123_luid_0x00000000_0x00000001_phys_0"),
            Some(123)
        );
        assert_eq!(gpu_pid("_Total"), None);
    }

    #[test]
    fn cpu_uses_machine_capacity_and_rejects_reused_pids() {
        let old = Cpu {
            at: Instant::now(),
            created: BTreeMap::from([(42, 7)]),
            ticks: 10,
        };
        let mut now = old.clone();
        now.at += Duration::from_secs(5);
        now.ticks += 50_000_000;
        assert_eq!(now.percent(&old, 4), Some(25.));
        now.created.insert(42, 8);
        assert_eq!(now.percent(&old, 4), None);
    }
}
