//! Hold every directory component without delete sharing on Windows. Never
//! follow a reparse point, even when it appears after the metadata check.
use anyhow::{Result, ensure};
#[cfg(windows)]
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Component, Path},
};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::*;

#[cfg(windows)]
fn check(file: &File, directory: bool) -> Result<()> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    ensure!(
        unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0
            && info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) == directory
            && (directory || info.nNumberOfLinks == 1),
        "不支持链接或特殊文件"
    );
    Ok(())
}

pub(super) fn directories(path: &Path, create: bool) -> Result<Vec<File>> {
    ensure!(
        path.is_absolute() && !path.components().any(|c| matches!(c, Component::ParentDir)),
        "目录必须为规范的本地路径"
    );
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            anyhow::bail!("需要本地磁盘")
        };
        let Prefix::Disk(letter) = prefix.kind() else {
            anyhow::bail!("不支持网络和设备路径")
        };
        let root = [letter as u16, 58, 92, 0];
        ensure!(
            unsafe { GetDriveTypeW(root.as_ptr()) } == 3,
            "仅允许本地固定磁盘"
        );
        for part in path.components() {
            if let Component::Normal(name) = part {
                let text = name.to_string_lossy();
                ensure!(
                    !text.contains([':', '"']) && !text.ends_with(['.', ' ']),
                    "无效目录名"
                );
            }
        }
    }
    let mut pins = Vec::new();
    for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if create
            && absent(dir)?
            && let Err(e) = fs::create_dir(dir)
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        ensure!(crate::local_paths::plain(dir)?.is_dir(), "需要普通目录");
        #[cfg(windows)]
        {
            if dir.parent().is_none() {
                continue;
            }
            let handle = File::options()
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
                .open(dir)?;
            check(&handle, true)?;
            pins.push(handle);
        }
        #[cfg(not(windows))]
        pins.push(File::open(dir)?);
    }
    Ok(pins)
}

pub(super) fn open(path: &Path, options: &mut OpenOptions) -> Result<File> {
    #[cfg(windows)]
    options
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    let file = options.open(path)?;
    ensure!(file.metadata()?.is_file(), "需要普通文件");
    #[cfg(windows)]
    check(&file, false)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(file.metadata()?.nlink() == 1, "不支持硬链接");
    }
    Ok(file)
}

pub(super) fn read(path: &Path, max: u64) -> Result<(File, Vec<u8>)> {
    ensure!(crate::local_paths::plain(path)?.is_file(), "需要普通文件");
    let file = open(path, File::options().read(true))?;
    let len = file.metadata()?.len();
    ensure!((1..=max).contains(&len), "文件大小超限或为空");
    let mut bytes = Vec::with_capacity(len as usize);
    (&file).take(max + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == len, "读取期间文件变化");
    Ok((file, bytes))
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> Result<File> {
    let mut file = open(
        path,
        File::options().create_new(true).read(true).write(true),
    )?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(file)
}

pub(super) fn absent(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e.into()),
    }
}
