use super::*;
use std::{cell::Cell, fs, path::Path, rc::Rc};

fn pin() -> SessionKey {
    SessionKey {
        backend: BackendKind::Native,
        session_id: Id::Number(9),
        session_generation: Id::Token("a".repeat(32)),
    }
}

// Deliberately not a runnable image. No executable or OS process is used by these tests.
fn fixture(dir: &Path, version: u64) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut image = [0u8; 128];
    image[..2].copy_from_slice(b"MZ");
    image[60] = 64;
    image[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    image[86] = 2;
    fs::write(dir.join("runner.exe"), image)?;
    fs::write(dir.join("config.json"), br#"{"mode":"private-value"}"#)?;
    fs::write(
        dir.join("task.json"),
        format!(r#"{{"task_id":"demo","name":"Daily","version":{version}}}"#),
    )?;
    Ok(())
}

#[test]
fn config_proposal_preserves_runner_and_requires_new_gui_review() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let source = tmp.path().join("source");
    fixture(&source, 1)?;
    fs::write(
        source.join("config.json"),
        br#"{"enabled":false,"runs":2,"mode":"private-value"}"#,
    )?;
    let store = Store::at(tmp.path())?;
    let old = inspect(&source)?;
    store.install(&source, &old.digest, None)?;
    let patch = serde_json::json!({"enabled":true,"runs":1});
    let propose = |delta: &serde_json::Value, pin: Option<&str>| {
        store.config_variant("demo", &old.digest, delta, pin)
    };
    for invalid in [
        serde_json::json!({"unknown":true}),
        serde_json::json!({"runs":false}),
        serde_json::json!({"mode":"changed"}),
    ] {
        assert!(propose(&invalid, None).is_err());
    }
    let new = propose(&patch, None)?;
    assert_eq!(old.program_sha256, new.program_sha256);
    assert_eq!(new.version, 2);
    assert_ne!(old.digest, new.digest);
    assert!(propose(&patch, Some(&old.digest)).is_err());
    assert_eq!(propose(&patch, Some(&new.digest))?, new);
    assert_eq!(store.list()?, vec![old.clone()]);
    let dir = store.root.join("config-drafts").join(&new.digest);
    assert_eq!(inspect(&dir)?, new);
    store.install(&dir, &new.digest, Some(&old.digest))?;
    assert!(
        store
            .reviewed("demo", &new.digest, std::slice::from_ref(&old))
            .is_err()
    );
    assert!(propose(&patch, None).is_err());
    Ok(())
}

#[test]
fn exact_review_upgrade_and_revocation() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let source = tmp.path().join("source");
    let store = Store::at(tmp.path())?;
    fixture(&source, 1)?;
    let first = inspect(&source)?;
    assert!(!serde_json::to_string(&first)?.contains("private-value"));
    assert!(store.list()?.is_empty());
    fs::write(source.join("config.json"), b"{}")?;
    assert!(store.install(&source, &first.digest, None).is_err());
    fixture(&source, 1)?;
    store.install(&source, &first.digest, None)?;
    assert_eq!(store.list()?, vec![first.clone()]);
    assert!(
        store
            .reviewed("Demo", &first.digest, std::slice::from_ref(&first))
            .is_err()
    );
    assert!(store.reviewed("demo", &first.digest, &[]).is_err());
    assert!(
        store
            .reviewed("demo", "", std::slice::from_ref(&first))
            .is_err()
    );
    let package = store.reviewed("demo", &first.digest, std::slice::from_ref(&first))?;
    assert!(!package.linked && package.args.is_empty());
    assert_eq!(package.exe, store.object(&first.digest).join("runner.exe"));
    drop(package);
    fixture(&source, 2)?;
    let next = inspect(&source)?;
    assert_ne!(first.digest, next.digest);
    assert!(store.install(&source, &next.digest, None).is_err());
    store.install(&source, &next.digest, Some(&first.digest))?;
    assert!(
        store
            .reviewed("demo", &next.digest, std::slice::from_ref(&first))
            .is_err()
    );
    fixture(&source, 1)?;
    assert!(
        store
            .install(&source, &first.digest, Some(&next.digest))
            .is_err()
    );
    assert!(store.disable("demo", &first.digest).is_err());
    store.disable("demo", &next.digest)?;
    let installed = store.installed_digest("demo")?;
    assert_eq!(installed.as_ref(), Some(&next.digest));
    assert!(store.installed_digest("other")?.is_none());
    fixture(&source, 2)?;
    store.install(&source, &next.digest, installed.as_deref())?;
    assert_eq!(store.list()?, vec![next.clone()]);
    store.disable("demo", &next.digest)?;
    assert!(store.list()?.is_empty());
    assert!(
        store
            .reviewed("demo", &next.digest, std::slice::from_ref(&next))
            .is_err()
    );
    Ok(())
}

#[test]
fn rejects_escapes_links_extra_libraries_and_tampering() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let source = tmp.path().join("source");
    fixture(&source, 1)?;
    let store = Store::at(tmp.path())?;
    let task = inspect(&source)?;
    store.install(&source, &task.digest, None)?;
    for id in ["..", "../a", "A:B", "a\\b", "a.b", "", "DEMO"] {
        fs::write(
            source.join("task.json"),
            format!(r#"{{"task_id":"{id}","name":"D","version":1}}"#),
        )?;
        assert!(inspect(&source).is_err());
    }
    fixture(&source, 1)?;
    fs::hard_link(source.join("runner.exe"), tmp.path().join("alias"))?;
    assert!(inspect(&source).is_err());
    fs::remove_file(tmp.path().join("alias"))?;
    #[cfg(unix)]
    {
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&source, &link)?;
        assert!(inspect(&link).is_err());
    }
    let installed = store.object(&task.digest);
    let extra = installed.join("unreviewed.dll");
    fs::write(&extra, [])?;
    assert!(store.list().is_err());
    fs::remove_file(extra)?;
    fs::write(installed.join("config.json"), b"{}")?;
    assert!(
        store
            .reviewed("demo", &task.digest, std::slice::from_ref(&task))
            .is_err()
    );
    fs::copy(source.join("config.json"), installed.join("config.json"))?;
    fs::write(installed.join("runner.exe"), b"MZ")?;
    assert!(store.list().is_err());
    store.disable("demo", &task.digest)?;
    Ok(())
}

#[test]
fn native_pin_requires_real_child_and_fresh_generation() {
    let key = pin();
    let child = "0123456789abcdef#1";
    assert!(validate_child(&key, 9, 1, child, true).is_ok());
    for (id, console, name, active) in [
        (9, 9, child, true),
        (8, 1, child, true),
        (9, 0, child, true),
        (9, 1, "RDP-Tcp#1", true),
        (9, 1, child, false),
    ] {
        assert!(validate_child(&key, id, console, name, active).is_err());
    }
    let mut changed = key.clone();
    changed.session_generation = Id::Token(String::new());
    assert!(validate_child(&changed, 9, 1, child, true).is_err());
    changed.session_generation = Id::Token("b".repeat(32));
    assert!(check_owner(&key, &changed, "one", "one").is_err());
    assert!(check_owner(&key, &key, "one", "two").is_err());
    assert!(check_owner(&key, &key, "", "").is_err());
}

#[derive(Default)]
struct Fake {
    stops: Rc<Cell<u32>>,
    lost: bool,
    exited: Option<u32>,
}
impl Process for Fake {
    fn resume(&mut self) -> bool {
        !self.lost
    }
    fn stop(&mut self) -> bool {
        self.stops.set(self.stops.get() + 1);
        !self.lost
    }
    fn exit(&self) -> Result<Option<u32>> {
        Ok(self.exited)
    }
}

#[test]
fn unknown_receipts_never_replay_or_confirm_release() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::at(tmp.path())?;
    let key = pin();
    let fake = Fake {
        lost: true,
        ..Default::default()
    };
    let stops = fake.stops.clone();
    let mut run = Run::begin(fake, store.reserve(&key, "demo", &"d".repeat(64))?);
    assert_eq!(run.report.state, State::Unknown);
    run.observe(true);
    run.observe(true);
    assert_eq!(stops.get(), 1);
    assert_eq!(run.report.state, State::Unknown);
    run.process.exited = Some(0);
    run.observe(false);
    assert_eq!(run.report.state, State::Unknown);
    assert_eq!(run.report.exit_code, Some(0));
    assert!(run.settle(|| panic!("unknown cannot settle")).is_err());
    assert!(store.reserve(&key, "demo", &"d".repeat(64)).is_err());
    drop(run);
    let mut other = key.clone();
    other.session_generation = Id::Token("e".repeat(32));
    assert!(store.reserve(&other, "demo", &"d".repeat(64)).is_err());
    Ok(())
}

#[test]
fn stop_is_sticky_and_even_confirmed_exit_needs_external_settlement() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::at(tmp.path())?;
    let key = pin();
    let digest = "d".repeat(64);
    let mut run = Run::begin(Fake::default(), store.reserve(&key, "demo", &digest)?);
    let id = run.report.run_id.clone();
    assert_eq!(run.report.state, State::Running);
    fs::write(tmp.path().join("STOP"), [])?;
    run.observe(store.ready().is_err());
    run.observe(true);
    assert_eq!(run.report.state, State::Stopping);
    assert_eq!(run.process.stops.get(), 1);
    assert!(run.settle(|| Ok(())).is_err());
    run.process.exited = Some(7);
    run.observe(false);
    assert_eq!(run.report.state, State::Stopped);
    assert_eq!(run.report.exit_code, Some(7));
    assert!(run.settle(|| anyhow::bail!("not released")).is_err());
    assert!(store.reserve(&key, "demo", &digest).is_err());
    fs::remove_file(tmp.path().join("STOP"))?;
    run.settle(|| Ok(()))?;
    drop(run);
    let mut later = Run::begin(Fake::default(), store.reserve(&key, "demo", &digest)?);
    assert_ne!(later.report.run_id, id);
    later.process.exited = Some(0);
    later.observe(false);
    assert_eq!(later.report.state, State::Exited);
    assert!(store.reserve(&key, "demo", &digest).is_err());
    Ok(())
}

#[test]
fn malformed_catalog_and_pending_evidence_fail_closed() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let store = Store::at(tmp.path())?;
    let lock = store.lock()?;
    assert!(store.lock().is_err());
    drop(lock);
    let index = store.root.join("catalog.json");
    fs::write(&index, [])?;
    assert!(store.list().is_err());
    fs::write(
        &index,
        br#"[{"task_id":"demo","version":1,"enabled":true,"digest":"../fake"}]"#,
    )?;
    assert!(store.list().is_err());
    let pending = store.root.join("native-9.pending");
    for content in ["", r#"{"state":"exited","exit_code":0}"#] {
        fs::write(&pending, content)?;
        assert!(store.reserve(&pin(), "demo", &"e".repeat(64)).is_err());
        assert_eq!(fs::read_to_string(&pending)?, content);
    }
    Ok(())
}

#[test]
fn linked_program_is_not_copied_or_authorized_by_its_name() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let source = tmp.path().join("program files");
    fixture(&source, 1)?;
    let exe = source.join("helper app.exe");
    fs::rename(source.join("runner.exe"), &exe)?;
    let store = Store::at(tmp.path())?;
    let first = store.preview_program(&exe, "-t 1 -e")?;
    assert!(store.list()?.is_empty());
    let different = store.preview_program(&exe, "-t 2 -e")?;
    assert_ne!(first.task.digest, different.task.digest);
    assert!(store.preview_program(&exe, "-t 1 & exit").is_err());
    assert!(store.preview_program(&exe, "main\nnext").is_err());
    let task = first.task.clone();
    store.register_program(&first)?;
    assert!(!store.object(&task.digest).exists());
    assert!(store.register_program(&different).is_err());
    assert!(store.reviewed(&task.task_id, &task.digest, &[]).is_err());
    let approved = store.list()?;
    assert_eq!(approved, std::slice::from_ref(&task));
    let wire = serde_json::to_string(&approved)?;
    assert!(!wire.contains("program files") && !wire.contains("-t 1"));
    let bound = store.reviewed(&task.task_id, &task.digest, &approved)?;
    assert_eq!(bound.exe, exe);
    assert_eq!(bound.args, ["-t", "1", "-e"]);
    assert!(bound.linked && !bound.pins.is_empty());
    drop(bound);
    fs::write(&exe, b"not the reviewed program")?;
    assert!(
        store
            .reviewed(&task.task_id, &task.digest, &approved)
            .is_err()
    );
    store.disable(&task.task_id, &task.digest)?;
    assert!(store.list()?.is_empty());
    Ok(())
}

#[test]
fn program_parameters_never_become_a_shell_command() {
    for bad in [
        "/c dir",
        "--name=\"a b\"",
        "@file",
        "--path %TEMP%",
        "a|b",
        "x\0y",
        "-e > log",
    ] {
        assert!(catalog::arguments(bad).is_err());
    }
    assert_eq!(catalog::arguments(" -o  -c ").unwrap(), ["-o", "-c"]);
    assert!(catalog::arguments("").unwrap().is_empty());
}

#[test]
fn program_reapproval_checks_change_stop_and_catalog_binding() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("assistant");
    fixture(&src, 1)?;
    let exe = src.join("runner.exe");
    let store = Store::at(tmp.path())?;
    let first = store.preview_program(&exe, "main")?;
    fs::write(tmp.path().join("STOP"), b"stop")?;
    assert!(store.register_program(&first).is_err());
    fs::remove_file(tmp.path().join("STOP"))?;
    store.register_program(&first)?;
    let approved = store.list()?;
    let changed = store.preview_program(&exe, "-o -c")?;
    assert_eq!(changed.task.task_id, first.task.task_id);
    assert_eq!(changed.task.version, 2);
    store.register_program(&changed)?;
    let task = &changed.task;
    assert!(
        store
            .reviewed(&task.task_id, &first.task.digest, &approved)
            .is_err()
    );
    assert!(
        store
            .reviewed(&task.task_id, &task.digest, &approved)
            .is_err()
    );
    let new = store.list()?;
    let path = store.root.join("catalog.json");
    let mut index: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    index[0]["program"]["args"] = serde_json::json!(["other"]);
    fs::write(path, serde_json::to_vec(&index)?)?;
    assert!(store.list().is_err());
    assert!(store.reviewed(&task.task_id, &task.digest, &new).is_err());
    Ok(())
}

#[test]
fn disabling_a_program_invalidates_preview_and_consent() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("helper");
    fixture(&dir, 1)?;
    let store = Store::at(tmp.path())?;
    let preview = || store.preview_program(&dir.join("runner.exe"), "main");
    store.register_program(&preview()?)?;
    let approved = store.list()?;
    let stale = preview()?;
    let task = &stale.task;
    store.disable(&task.task_id, &task.digest)?;
    assert!(store.register_program(&stale).is_err());
    assert!(store.list()?.is_empty());
    let fresh = preview()?;
    assert_ne!(fresh.task.digest, task.digest);
    store.register_program(&fresh)?;
    assert!(
        store
            .reviewed(&task.task_id, &fresh.task.digest, &approved)
            .is_err()
    );
    Ok(())
}

#[test]
fn delegated_registration_is_pinned_private_and_not_consent() -> Result<()> {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let tmp = tempfile::tempdir()?;
    let store = Store::at(tmp.path())?;
    let dir = tmp.path().join("private folder");
    fixture(&dir, 1)?;
    let exe = dir.join("runner.exe");
    let hash = format!("{:x}", Sha256::digest(fs::read(&exe)?));
    let mut req = json!({"program":{"exe":exe,"args":["--private"],"sha256":hash}});
    let preview = store.configure_program(&req, None, || Ok(()))?;
    assert_eq!(preview["change"], "add");
    assert!(store.list()?.is_empty());
    assert!(!preview.to_string().contains("private"));
    let digest = preview["digest"].as_str().unwrap();
    let pin = Some(("absent", digest));
    let pending = store.root.join("native-1.pending");
    fs::write(&pending, b"held")?;
    assert!(store.configure_program(&req, pin, || Ok(())).is_err());
    fs::remove_file(pending)?;
    let checked = Cell::new(false);
    assert!(
        store
            .configure_program(&req, pin, || {
                anyhow::ensure!(!checked.replace(true), "revoked");
                Ok(())
            })
            .is_err()
    );
    assert!(store.list()?.is_empty());
    let saved = store.configure_program(&req, pin, || Ok(()))?;
    assert_eq!(saved["registered"], true);
    assert_eq!(saved["input_authorized"], false);
    assert_eq!(saved["started"], false);
    assert_eq!(
        store.configure_program(&req, None, || Ok(()))?["change"],
        "none"
    );
    assert!(store.configure_program(&req, pin, || Ok(())).is_err());
    let approved = store.list()?;
    req["program"]["args"] = json!(["--new"]);
    let next = store.configure_program(&req, None, || Ok(()))?;
    assert_eq!(next["change"], "update");
    let updated = next["digest"].as_str().unwrap();
    store.configure_program(&req, Some((digest, updated)), || Ok(()))?;
    let id = &approved[0].task_id;
    assert!(store.reviewed(id, updated, &approved).is_err());
    store.disable(id, updated)?;
    assert!(store.configure_program(&req, None, || Ok(())).is_err());
    Ok(())
}

#[test]
fn local_program_proposal_is_content_addressed_and_strict() -> Result<()> {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let tmp = tempfile::tempdir()?;
    let store = Store::at(tmp.path())?;
    let src = tmp.path().join("source");
    fixture(&src, 1)?;
    let exe = src.join("runner.exe");
    let mut p =
        json!({"exe":exe,"args":[],"sha256":format!("{:x}",Sha256::digest(fs::read(&exe)?))});
    let bytes = serde_json::to_vec(&p)?;
    let hash = format!("{:x}", Sha256::digest(&bytes));
    let dir = tmp.path().join("local/program-proposals");
    fs::create_dir(&dir)?;
    let path = dir.join(format!("{hash}.json"));
    fs::write(&path, &bytes)?;
    let preview = |v: &serde_json::Value| store.configure_program(v, None, || Ok(()));
    let request = json!({"draft_id":hash});
    assert_eq!(preview(&request)?, preview(&json!({"program":p}))?);
    fs::write(path, b"{}")?;
    assert!(preview(&request).is_err());
    assert!(preview(&json!({"draft_id":"../other"})).is_err());
    for (k, v) in [
        ("args", json!(["two tokens"])),
        ("sha256", json!("0".repeat(64))),
        ("command", json!("bad")),
    ] {
        let mut bad = p.clone();
        bad[k] = v;
        assert!(preview(&json!({"program":bad})).is_err());
    }
    p["args"] = json!(["-s"]);
    let req = json!({"program":p});
    let card = preview(&req)?;
    fs::write(exe, b"replaced")?;
    assert!(
        store
            .configure_program(
                &req,
                Some(("absent", card["digest"].as_str().unwrap())),
                || Ok(())
            )
            .is_err()
    );
    assert!(store.list()?.is_empty());
    Ok(())
}
