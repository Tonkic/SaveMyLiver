use super::*;
use crate::backend::BackendKind;
use std::fs;

#[test]
fn missing_settings_do_not_create_a_home_or_choose_a_legacy_channel() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    for dir in [&home, &home.join("local")] {
        assert_eq!(home_backend(&home)?, BackendKind::Native);
        assert!(!dir.try_exists()?);
        fs::create_dir(dir)?;
    }
    assert_eq!(home_backend(&home)?, BackendKind::Native);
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
        ("local/backends.json", "unreadable legacy data"),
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
        ("\"multi\"", BackendKind::Multi),
    ] {
        fs::write(&pref, value)?;
        assert_eq!(home_backend(root)?, expected);
        assert_eq!(fs::read(&pref)?, value.as_bytes());
        let target = crate::targets::registered(root, 1234, "demo")?.unwrap();
        assert_eq!(target.channel_id, "one");
        assert!(crate::targets::registered(root, 4321, "demo").is_err());
    }
    for (name, data) in files {
        assert_eq!(fs::read(root.join(name))?, data.as_bytes());
    }
    Ok(())
}

#[test]
fn invalid_home_never_selects_another_session_or_rewrites_settings() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("local"))?;
    let pref = root.join("local/desktop_session.json");
    for bad in ["{", "null", "0", r#""other""#, r#"{"native":null}"#] {
        fs::write(&pref, bad)?;
        assert!(home_backend(root).is_err());
        assert_eq!(fs::read(&pref)?, bad.as_bytes());
    }
    fs::write(pref, format!("{:<64}", r#""native""#))?;
    assert!(home_backend(root).is_err());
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
    fs::remove_file(&local)?;
    fs::create_dir(&local)?;
    symlink(
        outside.path().join("missing"),
        local.join("desktop_session.json"),
    )?;
    assert!(home_backend(root).is_err());
    Ok(())
}
