use super::*;
use std::cell::Cell;

struct ReadOnly {
    status: Value,
    windows: Value,
    queries: Cell<usize>,
}

impl ReadOnly {
    fn new() -> Self {
        Self {
            status: json!({"channels":[{"id":"a","name":"alpha","width":1366,"height":768}]}),
            windows: json!({"channel_id":"a","windows":[
                {"visible":true,"process_exe":"other.exe","foreground":true,"bounds":[0,0,1200,900]},
                {"visible":true,"process_exe":"demo.exe","bounds":[0,0,1200,900]},
                {"visible":true,"process_exe":"DEMO.EXE","client_bounds":[10,20,650,500],"foreground":true,"pid":7,"window_ref":"original"}
            ]}),
            queries: Cell::new(0),
        }
    }
}
impl Inventory for ReadOnly {
    fn status(&self) -> Result<Value> {
        Ok(self.status.clone())
    }
    fn registration(&self, _: &Path, alias: &str) -> Result<Option<StoredTarget>> {
        if alias != "registered" {
            return Ok(None);
        }
        Ok(Some(serde_json::from_value(
            json!({"channel_id":"a","process_exe":"other.exe","size":[320,240],"approved":{"demo":"pin"}}),
        )?))
    }
    fn supports_windows(&self) -> Result<bool> {
        Ok(true)
    }
    fn list(&self, ch: &str, _: Option<&str>) -> Result<Value> {
        assert_eq!(ch, "a");
        self.queries.set(self.queries.get() + 1);
        Ok(self.windows.clone())
    }
}

#[test]
fn observation_cannot_connect_or_follow_a_reused_name() -> Result<()> {
    // ReadOnly deliberately has no Connection implementation.
    let root = Path::new(".");
    let mut source = ReadOnly::new();
    let args = json!({"process_exe":"demo.exe", "auto_connect":true});
    let target = observe(root, &source, &args, Some("a"))?;
    assert_eq!(target.channel_id, "a");
    assert_eq!(target.size, [640, 480]);
    assert_eq!(target.client_origin, [10, 20]);
    assert_eq!(target.window_ref.as_deref(), Some("original"));
    assert_eq!(target.alias, "a_demo_exe");
    assert!(target.approved.is_empty());
    source.status = json!({"channels":[{"id":"b","name":"a"}]});
    assert!(observe(root, &source, &args, Some("a")).is_err());
    assert!(observe(root, &source, &json!({"target":"registered"}), Some("b")).is_err());
    assert_eq!(source.queries.get(), 1);
    Ok(())
}

#[test]
fn registration_keeps_the_reviewed_size_and_rejects_foreign_or_expired_evidence() -> Result<()> {
    let root = Path::new(".");
    let mut source = ReadOnly::new();
    let args = json!({"target":"registered","process_exe":"demo.exe"});
    let target = observe(root, &source, &args, Some("a"))?;
    assert_eq!(target.size, [320, 240]);
    assert_eq!(target.client_origin, [10, 20]);
    assert_eq!(target.process_exe.as_deref(), Some("demo.exe"));
    assert_eq!(target.approved["demo"], "pin");
    source.windows["channel_id"] = json!("other");
    assert!(observe(root, &source, &args, None).is_err());
    source.windows["channel_id"] = json!("a");
    source.windows["windows"][2]["expires_in_ms"] = json!(0);
    assert!(observe(root, &source, &args, None).is_err());
    Ok(())
}

#[test]
fn connection_is_explicit_and_never_inferred_from_an_observation() -> Result<()> {
    struct Source(Cell<usize>);
    impl Inventory for Source {
        fn status(&self) -> Result<Value> {
            Ok(json!({"channels":[{"id":"a"}]}))
        }
        fn registration(&self, _: &Path, _: &str) -> Result<Option<StoredTarget>> {
            Ok(None)
        }
        fn supports_windows(&self) -> Result<bool> {
            Ok(false)
        }
        fn list(&self, _: &str, _: Option<&str>) -> Result<Value> {
            panic!("no v2 probe")
        }
    }
    impl Connection for Source {
        fn prepare(&self, ch: &str, _: bool) -> Result<()> {
            assert_eq!(ch, "a");
            self.0.set(self.0.get() + 1);
            Ok(())
        }
    }
    let source = Source(Cell::new(0));
    let root = Path::new(".");
    let requested = json!({"auto_connect":true,"target":"demo.exe"});
    let target = observe(root, &source, &requested, None)?;
    assert_eq!(target.size, [1920, 1080]);
    assert!(target.window_ref.is_none() && target.window_identity.is_none());
    resolve_target(root, &source, &json!({}), false)?;
    resolve_target(root, &source, &json!({"auto_connect":false}), true)?;
    assert_eq!(source.0.get(), 0);
    resolve_target(root, &source, &requested, false)?;
    resolve_target(root, &source, &json!({}), true)?;
    assert_eq!(source.0.get(), 2);
    Ok(())
}
