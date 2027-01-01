use super::{
    Report, Run, SessionKey, Store, Task, check_owner,
    windows::{Job, Site},
};
use crate::backend::{Operation, ScriptProvider::Builtin};
use anyhow::{Context, Result, ensure};
use std::{
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

type Check = dyn Fn(&SessionKey, Operation) -> Result<()> + Send + Sync;

struct Authority {
    pin: SessionKey,
    site: Site,
    store: Store,
    check: Box<Check>,
}
impl Authority {
    fn authorize(&self, pin: &SessionKey, op: Operation) -> Result<()> {
        ensure!(
            &self.pin == pin && Site::current(pin)? == self.site,
            "分身已变化"
        );
        (self.check)(pin, op)
    }

    fn continuing(&self, id: &str, digest: &str) -> Result<()> {
        self.store.ready()?;
        self.store.enabled(id, digest)?;
        self.authorize(&self.pin, Operation::Run(Builtin))
    }
}

type Slot = Mutex<Option<Run<Job>>>;

/// One instance per authenticated agent generation. Dropping it closes its
/// kill-on-close job but never settles the durable pending marker.
pub(crate) struct Engine {
    authority: Arc<Authority>,
    approved: Vec<Task>,
    slot: Arc<Slot>,
}

impl Engine {
    /// Supply only cards explicitly approved by the local user for this pin.
    /// The nonblocking, non-reentrant callback checks continuing local consent,
    /// exact endpoint generation and lease, including from the watchdog. It must
    /// not borrow the transient IPC request or try to acquire the dispatch lock.
    pub(crate) fn new(
        pin: &SessionKey,
        approved: Vec<Task>,
        check: impl Fn(&SessionKey, Operation) -> Result<()> + Send + Sync + 'static,
    ) -> Result<Self> {
        let site = Site::current(pin)?;
        check(pin, Operation::TaskList(Builtin))?;
        let mut ids = std::collections::BTreeSet::new();
        ensure!(
            !approved.is_empty() && approved.iter().all(|t| ids.insert(&t.task_id)),
            "缺少唯一的本机任务核准"
        );
        let authority = Arc::new(Authority {
            pin: pin.clone(),
            site,
            store: Store::open()?,
            check: Box::new(check),
        });
        let slot = Arc::new(Mutex::new(None::<Run<Job>>));
        let weak = Arc::downgrade(&slot);
        let watch = Arc::clone(&authority);
        thread::Builder::new()
            .name("builtin-watch".into())
            .spawn(move || {
                loop {
                    thread::sleep(Duration::from_millis(200));
                    let Some(slot) = weak.upgrade() else { break };
                    let mut owner = slot.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(run) = owner.as_mut()
                        && run.report.exit_code.is_none()
                    {
                        let valid = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            watch
                                .continuing(&run.report.task_id, &run.report.digest)
                                .is_ok()
                        }))
                        .unwrap_or(false);
                        run.observe(!valid || slot.is_poisoned());
                    }
                }
            })?;
        Ok(Self {
            authority,
            approved,
            slot,
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, Option<Run<Job>>>> {
        self.slot
            .lock()
            .map_err(|_| anyhow::anyhow!("运行状态未知"))
    }

    pub(crate) fn tasks(&self, pin: &SessionKey) -> Result<Vec<Task>> {
        self.authority
            .authorize(pin, Operation::TaskList(Builtin))?;
        Ok(self
            .authority
            .store
            .list()?
            .into_iter()
            .filter(|t| self.approved.contains(t))
            .collect())
    }

    /// Hold the outer dispatch/lease guard across this call. recheck() verifies
    /// the live IPC ticket, queue and control owner immediately before resume.
    /// Err means no resume attempted; State::Unknown must never be replayed.
    pub(crate) fn start(
        &mut self,
        pin: &SessionKey,
        id: &str,
        digest: &str,
        recheck: impl Fn() -> Result<()>,
    ) -> Result<Report> {
        let mut slot = self.lock()?;
        ensure!(slot.is_none(), "原实例尚未核销");
        let auth = &self.authority;
        auth.authorize(pin, Operation::Run(Builtin))?;
        let store = &auth.store;
        let _catalog = store.lock()?;
        store.ready()?;
        let pins = store.reviewed(id, digest, &self.approved)?;
        ensure!(
            crate::system_resources::Guard::default().check()["guard_ok"] == true,
            "内存不足或未能采样"
        );
        recheck()?;
        auth.continuing(id, digest)?;
        let mut reservation = store.reserve(pin, id, digest)?;
        let job = match Job::suspended(&store.object(digest), pins, &auth.site) {
            Ok(job) => job,
            Err(error) => {
                // Never reached ResumeThread. A failed cleanup still fences the slot.
                reservation.clear()?;
                return Err(error);
            }
        };
        if let Err(e) = auth
            .continuing(id, digest)
            .and_then(|_| recheck())
            .and_then(|_| store.ready())
        {
            drop(job);
            reservation.clear()?;
            return Err(e);
        }
        let run = Run::begin(job, reservation);
        let report = run.report.clone();
        *slot = Some(run);
        Ok(report)
    }

    pub(crate) fn track(&self, pin: &SessionKey, run_id: &str) -> Result<Report> {
        let mut slot = self.lock()?;
        let run = slot.as_mut().context("未找到受管实例")?;
        check_owner(&self.authority.pin, pin, &run.report.run_id, run_id)?;
        self.authority.authorize(pin, Operation::Track(Builtin))?;
        run.observe(self.authority.store.ready().is_err());
        Ok(run.report.clone())
    }

    pub(crate) fn stop(
        &mut self,
        pin: &SessionKey,
        run_id: &str,
        recheck: impl FnOnce() -> Result<()>,
    ) -> Result<Report> {
        let mut slot = self.lock()?;
        let run = slot.as_mut().context("未找到受管实例")?;
        check_owner(&self.authority.pin, pin, &run.report.run_id, run_id)?;
        self.authority.authorize(pin, Operation::Stop(Builtin))?;
        recheck()?;
        run.observe(true);
        Ok(run.report.clone())
    }

    /// Local handoff only, not a wire operation. Verify original run, queue,
    /// receipts and release under the outer lock; no inference from exit code.
    pub(crate) fn settle(
        &mut self,
        pin: &SessionKey,
        run_id: &str,
        verify_release: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let mut slot = self.lock()?;
        let run = slot.as_mut().context("未找到受管实例")?;
        check_owner(&self.authority.pin, pin, &run.report.run_id, run_id)?;
        self.authority.authorize(pin, Operation::Track(Builtin))?;
        run.settle(verify_release)?;
        *slot = None;
        Ok(())
    }
}
