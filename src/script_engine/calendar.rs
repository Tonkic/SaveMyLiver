//! Per-weekday ordered task pins only. Never persist a session or consent.
use super::{Store, files};
use anyhow::{Result, ensure};
use serde_json::Value;

#[cfg(windows)]
pub(crate) fn today() -> usize {
    // SAFETY: GetLocalTime fills its own SYSTEMTIME. Sunday is zero.
    let local = unsafe { ::windows::Win32::System::SystemInformation::GetLocalTime() };
    (usize::from(local.wDayOfWeek) + 6) % 7
}

impl Store {
    fn day_file(&self, day: usize) -> Result<std::path::PathBuf> {
        ensure!(day < 7, "invalid weekday");
        Ok(self.root.join(format!("weekday-{}.json", day + 1)))
    }
    pub(crate) fn save_day(&self, day: usize, items: &Value) -> Result<()> {
        let path = self.day_file(day)?;
        let _guard = self.lock()?;
        if !files::absent(&path)? {
            files::read(&path, 8192)?;
        }
        if items.as_array().is_some_and(Vec::is_empty) {
            if !files::absent(&path)? {
                std::fs::remove_file(path)?;
            }
            return Ok(());
        }
        crate::queue::reviewed_items(items)?;
        for item in items.as_array().unwrap() {
            self.enabled(
                crate::queue::id(&item["task_id"])?,
                item["digest"].as_str().unwrap(),
            )?;
        }
        crate::local_paths::atomic(&path, &serde_json::to_vec(items)?)
    }
    pub(crate) fn day(&self, day: usize, approved: &[Value]) -> Result<Vec<Value>> {
        let path = self.day_file(day)?;
        let _guard = self.lock()?;
        if files::absent(&path)? {
            return Ok(Vec::new());
        }
        let (_, bytes) = files::read(&path, 8192)?;
        let list: Value = serde_json::from_slice(&bytes)?;
        crate::queue::reviewed_items(&list)?;
        let items = list.as_array().unwrap();
        for item in items {
            ensure!(
                approved
                    .iter()
                    .filter(|t| t["task_id"] == item["task_id"])
                    .eq(std::iter::once(item)),
                "任务已变化或未获本次分身核准"
            );
            self.enabled(
                crate::queue::id(&item["task_id"])?,
                item["digest"].as_str().unwrap(),
            )?;
        }
        Ok(items.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn missing_day_bad_revision_and_unapproved_items_never_return_a_partial_plan() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::at(dir.path())?;
        let a = json!({"task_id":"one","digest":"a".repeat(64)});
        let b = json!({"task_id":"two","digest":"b".repeat(64)});
        let items = json!([b, a]);
        assert!(store.day(0, &[])?.is_empty());
        assert!(store.day(7, &[]).is_err());
        assert!(store.save_day(0, &items).is_err());
        let entries = json!([{"task_id":"one","version":1,"digest":a["digest"],"enabled":true},{"task_id":"two","version":1,"digest":b["digest"],"enabled":true}]);
        std::fs::write(store.root.join("catalog.json"), entries.to_string())?;
        store.save_day(0, &items)?;
        assert!(store.day(1, &[])?.is_empty());
        assert!(store.day(0, std::slice::from_ref(&b)).is_err());
        let mut changed = a.clone();
        changed["digest"] = json!("c".repeat(64));
        assert!(store.day(0, &[changed, b.clone()]).is_err());
        assert_eq!(store.day(0, &[a.clone(), b.clone()])?, [b, a]);
        assert!(store.save_day(0, &json!([{"command":"bad"}])).is_err());
        store.save_day(0, &json!([]))?;
        assert!(store.day(0, &[])?.is_empty());
        Ok(())
    }
}
