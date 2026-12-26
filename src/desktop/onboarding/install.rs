//! Optional, pinned companion install. Never replace an existing controller or its config.
use super::*;
use anyhow::{Context, ensure};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Seek},
    path::Path,
};

const HASH: &str = "9ddff66f2d38a7d544a40f6b5955eef31fcb406a41265ec235aa8e5842875d4d";
const FOLDER: &str = "Yomori-winui3-2.6.5-x64";
const MIRRORS: [&str; 2] = [
    "https://gitee.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip",
    "https://github.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip",
];

fn destination(root: &Path) -> Result<std::path::PathBuf> {
    ensure!(root.is_absolute(), "用户目录无效");
    for dir in root.ancestors() {
        ensure!(packs::plain(dir)?.is_dir(), "用户目录含无效链接");
    }
    let dest = root.join("Yomori");
    ensure!(
        !dest.try_exists()?,
        "已存在 Yomori 目录，请检查原安装或手动启动，未覆盖任何文件"
    );
    Ok(dest)
}

fn fetch(client: &reqwest::blocking::Client, url: &str, root: &Path) -> Result<fs::File> {
    let response = client.get(url).send()?.error_for_status()?;
    let mut zip = tempfile::tempfile_in(root)?;
    const MAX: u64 = 512 * 1024 * 1024;
    ensure!(
        std::io::copy(&mut response.take(MAX + 1), &mut zip)? <= MAX,
        "安装包过大"
    );
    zip.rewind()?;
    let mut digest = Sha256::new();
    std::io::copy(&mut zip, &mut digest)?;
    ensure!(
        format!("{:x}", digest.finalize()) == HASH,
        "Yomori 安装包校验失败"
    );
    zip.rewind()?;
    Ok(zip)
}

pub(super) fn install() -> Result<Value> {
    let root = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").context("缺少用户目录")?);
    ensure!(
        crate::yomori::discover_yomori_exe().is_none(),
        "已找到 Yomori，请重新检测"
    );
    let dest = destination(&root)?;
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .user_agent("SaveMyLiver-Setup")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .build()?;
    let zip = fetch(&client, MIRRORS[0], &root).or_else(|_| fetch(&client, MIRRORS[1], &root))?;
    let staging = tempfile::tempdir_in(&root)?;
    zip::ZipArchive::new(zip)?.extract(staging.path())?;
    let folder = staging.path().join(FOLDER);
    for file in ["Yomori.exe", "agent-rust/Yomori.Agent.exe", "LICENSE.txt"] {
        ensure!(packs::plain(&folder.join(file))?.is_file(), "安装包不完整");
    }
    destination(&root)?;
    fs::rename(folder, dest)?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pins_match_setup_and_existing_config_is_never_replaced() -> Result<()> {
        let setup = include_str!("../../../tools/installer/SaveMyLiver.iss");
        for value in [MIRRORS[0], MIRRORS[1], HASH, FOLDER] {
            assert!(setup.contains(value));
        }
        let temp = tempfile::tempdir()?;
        let dest = destination(temp.path())?;
        fs::create_dir(dest)?;
        assert!(destination(temp.path()).is_err());
        Ok(())
    }
}
