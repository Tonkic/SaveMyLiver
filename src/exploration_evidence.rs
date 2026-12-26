//! Call-scoped projection. Never retain an RPC body, pixels, title or input text.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::VecDeque, sync::mpsc::SyncSender, time::Instant};

pub type Region = [u32; 4];
pub fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
thread_local! { static CAPTURE:RefCell<Option<Capture>>=const {RefCell::new(None)}; }
pub struct Capture {
    pub regions: Vec<Region>,
    pub generation: Value,
    pub origin: [u32; 2],
    pub remaining: u64,
    pub channel: String,
    pub reference: String,
    pub size: [u32; 2],
    pub deadline: Instant,
    pub tx: SyncSender<Value>,
    pub source: String,
    pub start: Instant,
    pub dropped: u64,
    pub count: u64,
    pub spent: u64,
    pub failed: bool,
    pub frames: VecDeque<Value>,
    pub current: Value,
    pub node: Value,
    pub closed: Value,
    pub context: Value,
    pub deferred: VecDeque<Value>,
}
pub fn active() -> bool {
    CAPTURE.with_borrow(|c| c.is_some())
}
pub fn install(c: Capture) {
    CAPTURE.with_borrow_mut(|s| *s = Some(c));
}
pub fn take() -> Capture {
    CAPTURE.with_borrow_mut(|s| s.take().expect("scoped evidence"))
}
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
thread_local! {static CANCEL:RefCell<Option<Arc<AtomicBool>>>=const {RefCell::new(None)};}
pub fn cancellable<T>(flag: Arc<AtomicBool>, run: impl FnOnce() -> T) -> T {
    CANCEL.with_borrow_mut(|v| *v = Some(flag));
    let result = run();
    CANCEL.with_borrow_mut(|v| *v = None);
    result
}
pub fn check() -> Result<()> {
    ensure!(
        !CANCEL.with_borrow(|s| s.as_ref().is_some_and(|flag| flag.load(Ordering::Acquire))),
        "host cancelled or disconnected"
    );
    CAPTURE.with_borrow(|s| {
        if let Some(c) = s {
            ensure!(
                !c.failed && c.dropped == 0 && Instant::now() < c.deadline,
                "exploration stopped; inspect evidence"
            );
        }
        Ok(())
    })
}
pub fn area() -> Option<Region> {
    CAPTURE.with_borrow(|c| {
        c.as_ref().and_then(|c| {
            c.regions
                .iter()
                .copied()
                .reduce(|[x, y, w, h], [a, b, u, v]| {
                    [
                        x.min(a),
                        y.min(b),
                        (x + w).max(a + u) - x.min(a),
                        (y + h).max(b + v) - y.min(b),
                    ]
                })
        })
    })
}
pub fn frame(meta: &Value, pixels: &image::RgbImage, area: Region) -> Result<()> {
    CAPTURE.with_borrow_mut(|slot| {
        let Some(c)=slot else {return Ok(())};
        ensure!(meta["sessionGeneration"]==c.generation && !c.generation.is_null(),"exploration generation changed");
        let seq=meta["sourceSeq"].as_u64().context("missing source sequence")?;
        let stream=hash(meta["stream"].as_str().context("missing stream")?.as_bytes());
        let mut samples=Vec::new();
        for &[x,y,w,h] in &c.regions {
            let digest=if x>=area[0] && y>=area[1] && x+w<=area[0]+area[2] && y+h<=area[1]+area[3] {
                let mut digest=Sha256::new();
                for row in y-area[1]..y-area[1]+h {
                    let i=((row*pixels.width()+x-area[0])*3) as usize;
                    digest.update(&pixels.as_raw()[i..i+(w*3) as usize]);
                }
                Some(format!("{:x}",digest.finalize()))
            }else {None};
            samples.push(digest);
        }
        if c.frames.back().is_some_and(|v|v["stream"]!=stream){c.frames.clear();}
        if c.frames.len()==2 { c.frames.pop_front(); }
        c.frames.push_back(json!({"stream":stream,"seq":seq,"captured_ms":meta["capturedAtMs"].as_u64(),"local_us":c.start.elapsed().as_micros(),"samples":samples}));
        Ok(())
    })
}
pub fn node(label: String) {
    CAPTURE.with_borrow_mut(|s| {
        if let Some(c) = s {
            c.node = json!(label)
        }
    });
}
pub fn safe_key(key: &str) -> bool {
    matches!(key, "esc" | "space" | "left" | "right" | "up" | "down")
}
pub fn stable(pair: &Value, index: usize) -> Option<&str> {
    let a = &pair[0];
    let b = &pair[1];
    let h = a["samples"][index].as_str()?;
    (a["stream"].is_string()
        && a["stream"] == b["stream"]
        && a["seq"].as_u64()? < b["seq"].as_u64()?
        && a["local_us"].as_u64()? < b["local_us"].as_u64()?
        && b["samples"][index] == h)
        .then_some(h)
}
fn held(row: &Value) -> bool {
    matches!(
        row["action"]["kind"].as_str(),
        Some("key_down" | "mouse_down")
    ) && row["released"] != true
}
impl Capture {
    pub fn flush(&mut self) {
        self.collect_row();
        self.failed |= self.deferred.iter().any(held);
        self.drain();
    }
    fn drain(&mut self) {
        while let Some(row) = self.deferred.pop_front() {
            if self.tx.try_send(row).is_err() {
                self.dropped += 1;
            }
        }
    }
    fn collect_row(&mut self) {
        if self.current.is_null() {
            return;
        }
        let mut row = self.current.take();
        row["after"] = json!(self.frames);
        if let (Some(a), Some(b)) = (stable(&row["before"], 0), stable(&row["after"], 0)) {
            row["screen_changed"] = json!(a != b);
        }
        self.count += 1;
        row["substep"] = json!(self.count);
        row["context"] = self.context.clone();
        self.deferred.push_back(row);
    }
    pub fn begin(&mut self, action: Value) {
        self.collect_row();
        if !self.deferred.iter().any(held) {
            self.drain();
        }
        self.current = json!({"action":action,"source":self.source,"node":self.node,"accepted":true,"request_us":self.start.elapsed().as_micros(),"before":self.frames,"dispatched":"unknown","released":"unknown","pressed_us":"unknown","released_us":"unknown","dispatch_us":"unknown","clock":"unknown","screen_changed":"unknown","goal_met":"unknown"});
        self.frames.clear();
    }
}
// Runs immediately before a new press/motion, never for release, renew or close.
pub fn request(v: &Value, stateless: bool) -> Result<()> {
    let kind = v["action"].as_str().unwrap_or_default();
    if !matches!(
        kind,
        "key"
            | "key_down"
            | "mouse_down"
            | "move"
            | "click"
            | "double_click"
            | "move_relative"
            | "drag"
            | "wheel"
    ) {
        return Ok(());
    }
    check()?;
    CAPTURE.with_borrow_mut(|s| {
        let Some(c) = s else { return Ok(()) };
        ensure!(c.deferred.len() < 32, "too many unresolved actions");
        let cost = if kind == "double_click" { 2 } else { 1 };
        ensure!(c.spent + cost <= c.remaining, "exploration action budget");
        let mut action = json!({"kind":kind,"hold_ms":v["hold_ms"].as_u64()});
        if let Some(k) = v["key"].as_str() {
            let key = k.to_ascii_lowercase();
            ensure!(safe_key(&key), "key outside recording scope");
            action["key"] = json!(key);
        }
        if let Some(keys) = v["keys"].as_array() {
            ensure!(
                keys.iter().all(|k| k
                    .as_str()
                    .is_some_and(|k| safe_key(&k.to_ascii_lowercase()))),
                "unsafe chord"
            );
            action["keys"] = json!(keys);
        }
        if let Some(b) = v["button"].as_str() {
            ensure!(matches!(b, "left" | "right" | "middle"), "unsafe button");
            action["button"] = json!(b);
        }
        for key in ["dx", "dy", "delta", "steps", "step_delay_ms"] {
            if let Some(n) = v[key].as_i64() {
                action[key] = json!(n);
            }
        }
        for (x, y, label) in [("x", "y", "point"), ("end_x", "end_y", "to")] {
            if let (Some(x), Some(y)) = (v[x].as_u64(), v[y].as_u64()) {
                let [a, b] = if stateless { c.origin } else { [0, 0] };
                let point = [x.saturating_sub(a.into()), y.saturating_sub(b.into())];
                ensure!(
                    c.regions
                        .iter()
                        .any(
                            |&[u, v, w, h]| (u as u64..(u + w) as u64).contains(&point[0])
                                && (v as u64..(v + h) as u64).contains(&point[1])
                        ),
                    "point outside authorized regions"
                );
                action[label] = json!(point);
            }
        }
        c.begin(action);
        c.spent += cost;
        ensure!(c.dropped == 0, "exploration writer unavailable");
        Ok(())
    })
}
pub fn lease_receipt(kind: &str, requested: &Value, reply: &Value) -> Result<()> {
    ensure!(
        reply["ok"] != false
            && reply["success"] != false
            && reply["error"].is_null()
            && reply["interrupted"] != true
            && reply["dispatched"] != false,
        "negative input receipt"
    );
    match kind {
        "key_up" | "mouse_up" => {
            let (down, field) = if kind == "key_up" {
                ("key_down", "key")
            } else {
                ("mouse_down", "button")
            };
            ensure!(
                reply["released"] == true && reply.get(field).is_none_or(|v| v == requested),
                "release unconfirmed"
            );
            CAPTURE.with_borrow_mut(|s| -> Result<()> {
                let Some(c) = s else { return Ok(()) };
                let row = std::iter::once(&mut c.current)
                    .chain(c.deferred.iter_mut().rev())
                    .find(|row| {
                        held(row)
                            && row["action"]["kind"] == down
                            && row["action"][field] == *requested
                    })
                    .context("unmatched release")?;
                row["released"] = json!(true);
                row["response_us"] = json!(c.start.elapsed().as_micros());
                Ok(())
            })?;
        }
        "close" => {
            ensure!(reply["closed"] == true, "lease close unconfirmed");
            receipt(kind, reply);
        }
        "mouse_down" | "key_down" | "move" => {
            ensure!(reply["dispatched"] == true, "dispatch unconfirmed");
            receipt(kind, reply);
        }
        _ => (),
    }
    Ok(())
}
pub fn receipt(kind: &str, reply: &Value) {
    CAPTURE.with_borrow_mut(|s| {
        let Some(c) = s else { return };
        if kind == "close" {
            c.closed = json!(true);
            return;
        }
        if c.current.is_null() {
            return;
        }
        match kind {
            "mouse_down" | "key_down" | "move" => c.current["dispatched"] = json!(true),
            "atomic" => {
                c.current["dispatched"] = json!(true);
                c.current["released"] = json!(true);
                c.current["clock"] = json!("qpc_100ns");
                for (out, key) in [
                    ("pressed_us", "pressed_at_us"),
                    ("released_us", "released_at_us"),
                    ("input_sequence", "input_sequence"),
                ] {
                    c.current[out] = json!(reply[key].as_u64());
                }
            }
            "stateless" => {
                let needs_release = !matches!(
                    c.current["action"]["kind"].as_str(),
                    Some("move" | "move_relative" | "wheel")
                ) || c.current["action"]["button"].is_string();
                c.failed |= reply["dispatched"] != true
                    || reply["interrupted"] == true
                    || reply["ok"] == false
                    || reply["success"] == false
                    || !reply["error"].is_null()
                    || (needs_release && reply["released"] != true);
                if needs_release && let Some(b) = reply["released"].as_bool() {
                    c.current["released"] = json!(b);
                }
                if let Some(b) = reply["dispatched"].as_bool() {
                    c.current["dispatched"] = json!(b);
                }
                if let Some(ms) = reply["executedAtMs"].as_u64() {
                    c.current["backend_ms"] = json!(ms);
                }
            }
            _ => return,
        }
        c.current["response_us"] = json!(c.start.elapsed().as_micros());
    });
}
pub fn verify(
    channel: &str,
    reference: Option<&str>,
    size: [u32; 2],
    origin: [u32; 2],
) -> Result<()> {
    CAPTURE.with_borrow(|s| {
        if let Some(c) = s {
            ensure!(
                c.channel == channel
                    && Some(c.reference.as_str()) == reference
                    && c.size == size
                    && c.origin == origin,
                "exploration window changed"
            );
        }
        Ok(())
    })
}
#[test]
fn cancellation_only_interrupts_new_work() {
    cancellable(Arc::new(AtomicBool::new(true)), || {
        assert!(request(&json!({"action":"key_down"}), false).is_err());
        for kind in ["key_up", "mouse_up", "close"] {
            assert!(request(&json!({"action":kind}), false).is_ok());
        }
    });
    assert!(check().is_ok());
}
