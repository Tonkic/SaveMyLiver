//! One reviewed lane, one ordered submission. No controller protocol or filesystem here.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub channel: String,
    pub channel_name: String,
    pub game: String,
    pub name: String,
    pub label: String,
    pub id: String,
    pub blocked: Option<&'static str>,
    pub task_digest: String,
    // Includes the provider instance, preset and binding, not just the display name.
    pub pin: String,
}

pub(crate) trait Connection {
    fn require_ready(&self, channel: &str) -> Result<()>;
    fn confirm_idle(&self, channel: &str) -> Result<()>;
}

pub(crate) trait Tasks {
    type Permit;
    fn reserve(&self, channel: &str) -> Result<Self::Permit>;
    fn inventory(&self) -> Result<Vec<Item>>;
    fn confirm_tasks(&self, channel: &str, review: &[Item], ids: &BTreeSet<&str>) -> Result<()>;
    fn submit_once(&self, permit: Self::Permit, channel: &str, ids: &[&str]) -> Result<Value>;
}

pub(crate) fn launch(
    source: &(impl Connection + Tasks),
    review: &[Item],
    limit: usize,
) -> Result<Value> {
    ensure!((1..=limit).contains(&review.len()), "请核对任务数量");
    let ch = &review[0].channel;
    let mut ids = BTreeSet::new();
    ensure!(
        review
            .iter()
            .all(|t| t.channel == *ch && t.blocked.is_none() && ids.insert(t.id.as_str())),
        "请核对同一分身的任务"
    );
    let permit = source.reserve(ch)?;
    let latest = source.inventory().context("未能复核任务，未启动")?;
    ensure!(
        latest
            .iter()
            .filter(|t| ids.contains(t.id.as_str()))
            .eq(review.iter()),
        "任务、分身或顺序已变化，请重新检查"
    );
    source.require_ready(ch)?;
    source.confirm_tasks(ch, review, &ids)?;
    source.confirm_idle(ch)?;
    let ordered: Vec<_> = review.iter().map(|item| item.id.as_str()).collect();
    let batch = source.submit_once(permit, ch, &ordered)?;
    Ok(json!({"channel_id":ch,"submitted":ordered.len(),"batch_id":batch,"rewards_verified":false}))
}

#[cfg(test)]
impl Item {
    pub(crate) fn example(id: &str, game: &str) -> Self {
        Self {
            channel: "ch1".into(),
            channel_name: "分身 1".into(),
            game: game.into(),
            name: "每日任务".into(),
            label: "完成日常后退出".into(),
            id: id.into(),
            blocked: None,
            pin: "fixture".into(),
            task_digest: "fixture".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Fake {
        calls: RefCell<Vec<&'static str>>,
        items: Vec<Item>,
        idle: bool,
    }
    impl Connection for Fake {
        fn require_ready(&self, _: &str) -> Result<()> {
            self.calls.borrow_mut().push("ready");
            Ok(())
        }
        fn confirm_idle(&self, _: &str) -> Result<()> {
            self.calls.borrow_mut().push("idle");
            ensure!(self.idle, "busy");
            Ok(())
        }
    }
    impl Tasks for Fake {
        type Permit = String;
        fn reserve(&self, ch: &str) -> Result<String> {
            self.calls.borrow_mut().push("lock");
            Ok(ch.into())
        }
        fn inventory(&self) -> Result<Vec<Item>> {
            self.calls.borrow_mut().push("read");
            Ok(self.items.clone())
        }
        fn confirm_tasks(&self, _: &str, _: &[Item], _: &BTreeSet<&str>) -> Result<()> {
            self.calls.borrow_mut().push("tasks");
            Ok(())
        }
        fn submit_once(&self, permit: String, ch: &str, ids: &[&str]) -> Result<Value> {
            assert_eq!(permit, ch);
            assert_eq!(ids, ["z", "a"]);
            self.calls.borrow_mut().push("start");
            Ok(json!("batch"))
        }
    }
    #[test]
    fn lock_then_revalidate_and_submit_only_the_reviewed_order() -> Result<()> {
        let rows = vec![Item::example("z", "demo"), Item::example("a", "demo")];
        let mut fake = Fake {
            calls: RefCell::default(),
            items: rows.clone(),
            idle: false,
        };
        assert!(launch(&fake, &[], 16).is_err());
        assert!(launch(&fake, &rows, 1).is_err());
        assert!(fake.calls.borrow().is_empty());
        assert!(launch(&fake, &rows, 16).is_err());
        assert_eq!(
            fake.calls.take(),
            ["lock", "read", "ready", "tasks", "idle"]
        );
        fake.idle = true;
        fake.items[0].pin = "changed".into();
        assert!(launch(&fake, &rows, 16).is_err());
        assert_eq!(fake.calls.take(), ["lock", "read"]);
        fake.items = rows.clone();
        let out = launch(&fake, &rows, 16)?;
        assert_eq!(
            fake.calls.take(),
            ["lock", "read", "ready", "tasks", "idle", "start"]
        );
        assert_eq!(out["rewards_verified"], false);
        Ok(())
    }
}
