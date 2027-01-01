use super::*;
use crate::backend::BackendKind;
use std::fs;

#[test]
fn missing_settings_do_not_create_a_home_or_enable_a_bridge() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    for dir in [&home, &home.join("local")] {
        assert_eq!(home_backend(&home)?, BackendKind::Native);
        assert_eq!(automas_port(&home)?, None);
        assert!(!dir.try_exists()?);
        fs::create_dir(dir)?;
    }
    assert_eq!(home_backend(&home)?, BackendKind::Native);
    assert_eq!(automas_port(&home)?, None);
    assert!(fs::read_dir(home.join("local"))?.next().is_none());
    Ok(())
}

#[test]
fn legacy_home_is_not_a_channel_override_or_a_migration() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let files = [
        (
            "local/targets.json",
            r#"{"demo":{"channel_id":"one","port":1234}}"#,
        ),
        ("local/patrol.json", "{ }\r\n"),
        ("local/tasks.json", "[ ]"),
        ("runs/rust-daily/pending.json", "{\"queue\":1}"),
        ("runs/journal/1.jsonl", "{}\n"),
    ];
    for (name, data) in files {
        let file = root.join(name);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, data)?;
    }
    let pref = root.join("local/desktop_session.json");
    for (value, expected) in [
        ("\"yomori\"\r\n", BackendKind::Yomori),
        ("\"native\"", BackendKind::Native),
    ] {
        fs::write(&pref, value)?;
        assert_eq!(home_backend(root)?, expected);
        assert_eq!(automas_port(root)?, None);
        assert_eq!(fs::read(&pref)?, value.as_bytes());
        let target = crate::targets::registered(root, 1234, "demo")?.unwrap();
        assert_eq!(target.channel_id, "one");
        assert!(crate::targets::registered(root, 4321, "demo").is_err());
    }
    assert!(!root.join("local/backends.json").try_exists()?);
    for (name, data) in files {
        assert_eq!(fs::read(root.join(name))?, data.as_bytes());
    }
    Ok(())
}

#[test]
fn invalid_home_never_selects_another_session_or_disables_a_configured_port() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("local"))?;
    let config = root.join("local/backends.json");
    let pref = root.join("local/desktop_session.json");
    for port in [1, u16::MAX] {
        let data = format!(r#"{{"format":1,"automas_port":{port}}}"#);
        fs::write(&config, &data)?;
        for bad in ["{", "null", "0", r#""multi""#, r#"{"native":null}"#] {
            fs::write(&pref, bad)?;
            assert!(home_backend(root).is_err());
            assert_eq!(automas_port(root)?, Some(port));
            assert_eq!(fs::read(&pref)?, bad.as_bytes());
        }
        assert_eq!(fs::read(&config)?, data.as_bytes());
    }
    fs::write(pref, format!("{:<64}", r#""native""#))?;
    assert!(home_backend(root).is_err());
    Ok(())
}

#[test]
fn malformed_or_ambiguous_bridge_settings_do_not_affect_home() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("local"))?;
    fs::write(root.join("local/desktop_session.json"), r#""yomori""#)?;
    let config = root.join("local/backends.json");
    for bad in [
        "{",
        "[1,1234]",
        r#"{"format":1}"#,
        r#"{"automas_port":1234}"#,
        r#"{"format":2,"automas_port":1234}"#,
        r#"{"format":1,"automas_port":null}"#,
        r#"{"format":1,"automas_port":true}"#,
        r#"{"format":1,"automas_port":"1234"}"#,
        r#"{"format":1,"automas_port":1.0}"#,
        r#"{"format":1,"automas_port":0}"#,
        r#"{"format":1,"automas_port":-1}"#,
        r#"{"format":1,"automas_port":65536}"#,
        r#"{"format":1,"automas_port":1234,"automas_port":4321}"#,
        r#"{"format":1,"automas_port":1234,"host":"localhost"}"#,
        r#"{"format":1,"automas_port":1234,"token":"private-marker"}"#,
        r#"{"format":1,"automas_port":1234,"home":"native"}"#,
    ] {
        fs::write(&config, bad)?;
        let error = automas_port(root).unwrap_err();
        assert!(!format!("{error:#}").contains("private-marker"));
        assert_eq!(home_backend(root)?, BackendKind::Yomori);
        assert_eq!(fs::read(&config)?, bad.as_bytes());
    }
    fs::write(
        &config,
        format!("{:<4097}", r#"{"format":1,"automas_port":1}"#),
    )?;
    assert!(automas_port(root).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn linked_directories_and_dangling_files_are_not_missing_settings() -> Result<()> {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let outside = tempfile::tempdir()?;
    let local = root.join("local");
    symlink(outside.path(), &local)?;
    assert!(home_backend(root).is_err());
    assert!(automas_port(root).is_err());
    fs::remove_file(&local)?;
    fs::create_dir(&local)?;
    symlink(outside.path().join("missing"), local.join("backends.json"))?;
    assert!(automas_port(root).is_err());
    assert_eq!(home_backend(root)?, BackendKind::Native);
    Ok(())
}
