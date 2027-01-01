//! One registry transaction: backup + exact provider value + volatile restart fence.
use super::{Direction, NATIVE, ORIGINAL, Phase, Profile};
use anyhow::{Context, Result, ensure};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{CommitTransaction, CreateTransaction},
    System::Registry::*,
};

const PARAMETERS: &str = r"SYSTEM\CurrentControlSet\Services\TermService\Parameters";
const PROVIDER: &str = "ServiceDll";
const BACKUP: &str = "SaveMyLiver.Original.v1";
const PENDING: &str = "SaveMyLiver.PendingRestart.v1";
const OWNER: &str = "Operation";

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}
fn data(value: &str) -> Vec<u8> {
    wide(value).into_iter().flat_map(u16::to_le_bytes).collect()
}
fn success(code: u32) -> Result<()> {
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32).into());
    }
    Ok(())
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

impl Key {
    fn value(&self, name: &str, expected_type: u32) -> Result<Option<Vec<u8>>> {
        let mut kind = 0;
        let mut bytes = vec![0u8; 4096];
        let mut size = bytes.len() as u32;
        let code = unsafe {
            RegQueryValueExW(
                self.0,
                wide(name).as_ptr(),
                null(),
                &mut kind,
                bytes.as_mut_ptr(),
                &mut size,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        success(code)?;
        if kind != expected_type {
            return Ok(Some(Vec::new()));
        }
        bytes.truncate(size as usize);
        Ok(Some(bytes))
    }

    fn profile(&self, pending: bool) -> Result<Profile> {
        let setting = match self.value(PROVIDER, REG_EXPAND_SZ)? {
            Some(bytes) if bytes == data(ORIGINAL) => Some(Direction::Restore),
            Some(bytes) if bytes == data(NATIVE) => Some(Direction::Native),
            _ => None,
        };
        Ok(Profile {
            setting,
            backup: self.value(BACKUP, REG_BINARY)?,
            pending,
        })
    }

    fn set(&self, name: &str, kind: u32, bytes: &[u8]) -> Result<()> {
        success(unsafe {
            RegSetValueExW(
                self.0,
                wide(name).as_ptr(),
                0,
                kind,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        })
    }
}

#[derive(Clone)]
struct Store {
    root: HKEY,
    key: Vec<u16>,
}

impl Store {
    fn system() -> Self {
        Self {
            root: HKEY_LOCAL_MACHINE,
            key: wide(PARAMETERS),
        }
    }

    fn read(&self) -> Result<Profile> {
        Ok(self.inspect()?.0)
    }

    fn inspect(&self) -> Result<(Profile, Option<Vec<u8>>)> {
        let mut raw = null_mut();
        success(unsafe {
            RegOpenKeyExW(self.root, self.key.as_ptr(), 0, KEY_QUERY_VALUE, &mut raw)
        })?;
        let key = Key(raw);
        let mut pending = null_mut();
        let result = unsafe {
            RegOpenKeyExW(
                key.0,
                wide(PENDING).as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut pending,
            )
        };
        if result == ERROR_FILE_NOT_FOUND {
            return Ok((key.profile(false)?, None));
        }
        success(result)?;
        let marker = Key(pending);
        Ok((key.profile(true)?, marker.value(OWNER, REG_BINARY)?))
    }

    // A retry may finish the exact pending change. It must never back up the
    // already switched provider as if it were the original configuration.
    fn resume(&self, action: Direction) -> Result<Receipt> {
        let (current, owner) = self.inspect()?;
        let id = owner
            .filter(|bytes| matches!(bytes.len(), 16 | 48))
            .context("切换记录已变化，请刷新后再试")?;
        let mut saved = current.clone();
        saved.pending = false;
        ensure!(
            current.setting == Some(action)
                && matches!(saved.phase(), Phase::Original | Phase::BackedUp),
            "分身设置已变化，未覆盖现有配置"
        );
        Ok(Receipt {
            store: self.clone(),
            id,
            original: None,
            current,
        })
    }

    fn commit(
        &self,
        before: &Profile,
        action: Direction,
        digest: &[u8; 32],
        immediate: bool,
        final_check: impl FnOnce() -> Result<()>,
    ) -> Result<Option<Receipt>> {
        let after = before.next(action, digest)?;
        // Keep the approved files bound to the operation even after restoration
        // removes BACKUP. Older 16-byte operation IDs still support finalization.
        let owner = immediate.then(|| {
            [
                uuid::Uuid::new_v4().as_bytes().as_slice(),
                digest.as_slice(),
            ]
            .concat()
        });
        self.transaction(|tx| {
            self.stage(tx, before, &after, owner.as_deref())?;
            final_check()
        })?;
        let (actual, tag) = self.inspect().context("暂时读不到切换结果，请刷新后重试")?;
        ensure!(
            actual == after && tag == owner,
            "切换期间设置有变化，请刷新后重试"
        );
        Ok(owner.map(|id| Receipt {
            store: self.clone(),
            id,
            original: Some(before.clone()),
            current: after,
        }))
    }

    fn transaction(&self, run: impl FnOnce(HANDLE) -> Result<()>) -> Result<()> {
        // The last transaction handle closing without a commit rolls back staging.
        let raw = unsafe { CreateTransaction(null_mut(), null_mut(), 0, 0, 0, 15000, null()) };
        if raw == INVALID_HANDLE_VALUE || raw.is_null() {
            return Err(io::Error::last_os_error()).context("系统不支持本次事务，未切换");
        }
        let tx = unsafe { OwnedHandle::from_raw_handle(raw) };
        run(tx.as_raw_handle())?;
        if unsafe { CommitTransaction(tx.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error()).context("未能确认设置已保存，请刷新后重试");
        }
        Ok(())
    }

    fn open_tx(&self, tx: HANDLE) -> Result<Key> {
        let mut raw = null_mut();
        let rights = KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_CREATE_SUB_KEY;
        success(unsafe {
            RegOpenKeyTransactedW(
                self.root,
                self.key.as_ptr(),
                0,
                rights,
                &mut raw,
                tx,
                null(),
            )
        })
        .context("无法在事务中打开远程桌面配置")?;
        Ok(Key(raw))
    }

    fn stage(
        &self,
        tx: HANDLE,
        before: &Profile,
        after: &Profile,
        owner: Option<&[u8]>,
    ) -> Result<()> {
        let key = self.open_tx(tx)?;
        ensure!(
            key.profile(false)? == *before,
            "确认后配置或备份已变化，未切换"
        );
        let mut disposition = 0;
        let mut pending = null_mut();
        success(unsafe {
            RegCreateKeyTransactedW(
                key.0,
                wide(PENDING).as_ptr(),
                0,
                null(),
                REG_OPTION_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                null(),
                &mut pending,
                &mut disposition,
                tx,
                null(),
            )
        })
        .context("无法创建待重启标记，未切换")?;
        let marker = Key(pending);
        ensure!(disposition == REG_CREATED_NEW_KEY, "已有变更待重启，未切换");
        if let Some(id) = owner {
            marker.set(OWNER, REG_BINARY, id)?;
        }
        Self::write(&key, after)
    }

    fn write(key: &Key, after: &Profile) -> Result<()> {
        // Bytes from the backup are compared, never interpreted as a path.
        match (after.setting, &after.backup) {
            (Some(Direction::Native), Some(saved)) => {
                key.set(BACKUP, REG_BINARY, saved)?;
                ensure!(
                    key.value(BACKUP, REG_BINARY)?.as_ref() == Some(saved),
                    "备份回读失败"
                );
                key.set(PROVIDER, REG_EXPAND_SZ, &data(NATIVE))?;
            }
            (Some(Direction::Restore), None) => {
                key.set(PROVIDER, REG_EXPAND_SZ, &data(ORIGINAL))?;
                success(unsafe { RegDeleteValueW(key.0, wide(BACKUP).as_ptr()) })?;
            }
            _ => anyhow::bail!("无效的切换方向"),
        }
        ensure!(key.profile(true)? == *after, "事务内回读不一致，未提交");
        Ok(())
    }
}

pub(super) struct Receipt {
    store: Store,
    id: Vec<u8>,
    original: Option<Profile>,
    current: Profile,
}

impl Receipt {
    // Only called when the opposite provider is still running. Rebuild the
    // rollback profile without writing the configured target a second time.
    pub(super) fn prepare_retry(&mut self, digest: &[u8; 32]) -> Result<()> {
        let mut configured = self.current.clone();
        configured.pending = false;
        let previous = match configured.setting {
            Some(Direction::Native) => Direction::Restore,
            Some(Direction::Restore) => Direction::Native,
            None => anyhow::bail!("当前配置无法识别"),
        };
        if self.id.len() != 16 || previous == Direction::Native {
            ensure!(
                self.id.get(16..) == Some(digest.as_slice()),
                "原多开文件已变更或缺少校验信息，未重启服务"
            );
        }
        self.original = Some(configured.next(previous, digest)?);
        Ok(())
    }

    pub(super) fn verify(&self) -> Result<()> {
        let (profile, id) = self.store.inspect()?;
        ensure!(
            profile == self.current && id.as_deref() == Some(self.id.as_slice()),
            "切换记录或服务配置已变化，请由管理员核对"
        );
        Ok(())
    }

    fn checked_key(&self, tx: HANDLE) -> Result<Key> {
        let key = self.store.open_tx(tx)?;
        let mut raw = null_mut();
        success(unsafe {
            RegOpenKeyTransactedW(
                key.0,
                wide(PENDING).as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut raw,
                tx,
                null(),
            )
        })?;
        let marker = Key(raw);
        ensure!(
            marker.value(OWNER, REG_BINARY)?.as_deref() == Some(self.id.as_slice())
                && key.profile(true)? == self.current,
            "环境已变化，不覆盖外部设置"
        );
        Ok(key)
    }

    pub(super) fn revert(&mut self) -> Result<()> {
        let mut prior = self.original.clone().context("没有可回滚的本次变更")?;
        prior.pending = true;
        self.store.transaction(|tx| {
            let key = self.checked_key(tx)?;
            Store::write(&key, &prior)
        })?;
        self.current = prior;
        self.verify()
    }

    pub(super) fn finish(&self) -> Result<()> {
        self.store.transaction(|tx| {
            let key = self.checked_key(tx)?;
            success(unsafe {
                RegDeleteKeyTransactedW(key.0, wide(PENDING).as_ptr(), 0, 0, tx, null())
            })
        })?;
        let mut expected = self.current.clone();
        expected.pending = false;
        ensure!(self.store.read()? == expected, "环境切换最终回读不一致");
        Ok(())
    }
}

pub(super) fn phase() -> Result<Phase> {
    let (profile, owner) = Store::system().inspect()?;
    Ok(if owner.is_some() {
        Phase::Review
    } else {
        profile.phase()
    })
}

pub(super) fn resume(action: Direction) -> Result<Receipt> {
    Store::system().resume(action)
}

pub(super) fn read() -> Result<Profile> {
    Store::system().read()
}
pub(super) fn commit(
    before: &Profile,
    action: Direction,
    digest: &[u8; 32],
    immediate: bool,
    check: impl FnOnce() -> Result<()>,
) -> Result<Option<Receipt>> {
    Store::system().commit(before, action, digest, immediate, check)
}

#[cfg(test)]
#[test]
fn temporary_user_key_rolls_back_then_round_trips() -> Result<()> {
    let store = Store {
        root: HKEY_CURRENT_USER,
        key: wide(&format!(r"Software\SML-Test-{}", uuid::Uuid::new_v4())),
    };
    let mut raw = null_mut();
    let mut new = 0;
    success(unsafe {
        RegCreateKeyExW(
            store.root,
            store.key.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_ALL_ACCESS,
            null(),
            &mut raw,
            &mut new,
        )
    })?;
    let key = Key(raw);
    ensure!(new == REG_CREATED_NEW_KEY);
    let result = (|| -> Result<()> {
        key.set(PROVIDER, REG_EXPAND_SZ, &data(ORIGINAL))?;
        let before = store.read()?;
        let digest = [42; 32];
        let err = store
            .commit(&before, Direction::Native, &digest, false, || {
                anyhow::bail!("late refusal")
            })
            .err()
            .context("expected late refusal")?;
        ensure!(err.to_string() == "late refusal", "{err:#}");
        assert!(store.read()? == before);
        let mut receipt = store
            .commit(&before, Direction::Native, &digest, true, || Ok(()))?
            .unwrap();
        receipt.verify()?;
        assert!(store.read()?.pending);
        let interrupted = store.resume(Direction::Native)?;
        assert!(store.resume(Direction::Restore).is_err());
        key.set(PROVIDER, REG_EXPAND_SZ, &data("external"))?;
        assert!(receipt.revert().is_err());
        assert!(receipt.finish().is_err());
        assert_eq!(key.value(PROVIDER, REG_EXPAND_SZ)?, Some(data("external")));
        key.set(PROVIDER, REG_EXPAND_SZ, &data(NATIVE))?;
        receipt.revert()?;
        receipt.finish()?;
        assert!(store.read()? == before);
        let active = store
            .commit(&before, Direction::Native, &digest, true, || Ok(()))?
            .unwrap();
        assert!(receipt.finish().is_err());
        active.verify()?;
        assert!(interrupted.finish().is_err());
        let mut resumed = store.resume(Direction::Native)?;
        assert!(resumed.revert().is_err());
        assert!(resumed.prepare_retry(&[0; 32]).is_err());
        resumed.prepare_retry(&digest)?;
        // Simulate the old manager exiting after the service already changed.
        let mut marker = null_mut();
        success(unsafe {
            RegOpenKeyExW(key.0, wide(PENDING).as_ptr(), 0, KEY_SET_VALUE, &mut marker)
        })?;
        let marker = Key(marker);
        marker.set(OWNER, REG_BINARY, &resumed.id[..16])?;
        drop(marker);
        assert!(resumed.finish().is_err());
        store.resume(Direction::Native)?.finish()?;
        assert!(store.resume(Direction::Native).is_err());
        assert_eq!(store.read()?.backup, Some(super::encode(&digest)));
        let current = store.read()?;
        let restored = store
            .commit(&current, Direction::Restore, &digest, true, || Ok(()))?
            .unwrap();
        restored.verify()?;
        let mut retry = store.resume(Direction::Restore)?;
        assert!(retry.prepare_retry(&[0; 32]).is_err());
        retry.prepare_retry(&digest)?;
        retry.finish()?;
        assert!(store.read()? == before);
        store.commit(&before, Direction::Native, &digest, false, || Ok(()))?;
        assert!(store.read()?.pending);
        assert!(store.resume(Direction::Native).is_err());
        // A full reboot removes the volatile marker. Simulate that ONLY in HKCU.
        success(unsafe { RegDeleteKeyW(key.0, wide(PENDING).as_ptr()) })?;
        let native = store.read()?;
        assert!(
            store
                .commit(&native, Direction::Restore, &[0; 32], false, || Ok(()))
                .is_err()
        );
        assert!(store.read()? == native);
        store.commit(&native, Direction::Restore, &digest, false, || Ok(()))?;
        success(unsafe { RegDeleteKeyW(key.0, wide(PENDING).as_ptr()) })?;
        assert!(store.read()? == before);
        Ok(())
    })();
    drop(key);
    success(unsafe { RegDeleteTreeW(store.root, store.key.as_ptr()) })?;
    result
}
