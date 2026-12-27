//! Bounded local discovery. Never run a launcher, follow a shortcut or read account settings.
use super::*;
use std::{
    os::windows::ffi::OsStrExt,
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Storage::FileSystem::GetDriveTypeW, System::Registry::*};

#[derive(Default)]
pub(super) struct Found {
    // Ordinary application and shortcut names are shown only on exact directory matches.
    pub(super) hints: BTreeMap<String, Option<PathBuf>>,
    pub(super) library: BTreeMap<String, Option<PathBuf>>,
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

fn local(path: &Path) -> bool {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return false;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return false;
    };
    if parts.next() != Some(Component::RootDir)
        || !parts.all(|p| matches!(p,Component::Normal(n) if !n.to_string_lossy().contains(':')))
    {
        return false;
    }
    let drive = [letter as u16, 58, 92, 0];
    // SAFETY: a NUL-terminated drive root. DRIVE_FIXED is 3.
    if unsafe { GetDriveTypeW(drive.as_ptr()) } != 3 {
        return false;
    }
    let mut chain = path.ancestors().collect::<Vec<_>>();
    chain.reverse();
    chain.into_iter().all(|p| packs::plain(p).is_ok())
}

fn manifest(path: &Path) -> Option<String> {
    if !local(path) {
        return None;
    }
    let meta = packs::plain(path).ok()?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn files(dir: &Path) -> impl Iterator<Item = PathBuf> {
    local(dir)
        .then(|| fs::read_dir(dir).ok())
        .flatten()
        .into_iter()
        .flatten()
        .take(2048)
        .flatten()
        .map(|e| e.path())
}

fn extension(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|v| v.eq_ignore_ascii_case(ext))
}

fn add(map: &mut BTreeMap<String, Option<PathBuf>>, name: &str, icon: Option<PathBuf>) {
    let name = name.trim();
    if titles::valid_title(name) && map.len() < 4096 {
        let entry = map.entry(name.to_owned()).or_default();
        if entry.is_none() {
            *entry = icon;
        }
    }
}

fn reg_string(hive: HKEY, sub: &str, field: &str) -> Option<String> {
    let mut data = [0u16; 1024];
    let mut size = std::mem::size_of_val(&data) as u32;
    // SAFETY: RegGetValueW checks the byte capacity and returns a terminated REG_SZ.
    let result = unsafe {
        RegGetValueW(
            hive,
            wide(sub.as_ref()).as_ptr(),
            wide(field.as_ref()).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != 0 {
        return None;
    }
    String::from_utf16(&data[..data.iter().position(|n| *n == 0)?]).ok()
}

fn applications(found: &mut Found, hive: HKEY, sub: &str) {
    let mut key = null_mut();
    // SAFETY: system hive, valid UTF-16 key, read-only handle closed below.
    if unsafe { RegOpenKeyExW(hive, wide(sub.as_ref()).as_ptr(), 0, KEY_READ, &mut key) } != 0 {
        return;
    }
    for i in 0..4096 {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // SAFETY: len is the capacity in UTF-16 units; optional outputs are unused.
        if unsafe {
            RegEnumKeyExW(
                key,
                i,
                buf.as_mut_ptr(),
                &mut len,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        } != 0
        {
            break;
        }
        let child = String::from_utf16_lossy(&buf[..len as usize]);
        let Some(name) = reg_string(key, &child, "DisplayName") else {
            continue;
        };
        let icon = reg_string(key, &child, "DisplayIcon").map(|s| {
            let raw = s
                .rsplit_once(',')
                .filter(|(_, i)| i.trim().parse::<i32>().is_ok())
                .map_or(s.as_str(), |(p, _)| p);
            PathBuf::from(raw.trim().trim_matches('"'))
        });
        add(&mut found.hints, &name, icon);
    }
    // SAFETY: key is owned by this call.
    unsafe {
        RegCloseKey(key);
    }
}

fn shortcuts(found: &mut Found, root: &Path, depth: u8, budget: &mut usize) {
    for p in files(root) {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        if extension(&p, "lnk") || extension(&p, "url") {
            if let Some(s) = p.file_stem().and_then(|s| s.to_str()) {
                add(&mut found.hints, s, None);
            }
        } else if depth > 0 && packs::plain(&p).is_ok_and(|m| m.is_dir()) {
            shortcuts(found, &p, depth - 1, budget);
        }
    }
}

fn vdf<'a>(body: &'a str, field: &'a str) -> impl Iterator<Item = String> + 'a {
    body.lines().filter_map(move |line| {
        let mut parts = line.trim().split('"');
        if !parts.next()?.is_empty()
            || !parts.next()?.eq_ignore_ascii_case(field)
            || !parts.next()?.trim().is_empty()
        {
            return None;
        }
        Some(parts.next()?.replace(r"\\", r"\"))
    })
}

fn steam(found: &mut Found, root: &Path) {
    let libraries = manifest(&root.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let paths = std::iter::once(root.to_owned())
        .chain(vdf(&libraries, "path").take(32).map(PathBuf::from))
        .collect::<std::collections::BTreeSet<_>>();
    for path in paths {
        let apps = path.join("steamapps");
        for p in files(&apps).filter(|p| {
            extension(p, "acf")
                && p.file_name()
                    .is_some_and(|s| s.to_string_lossy().starts_with("appmanifest_"))
        }) {
            let Some(body) = manifest(&p) else {
                continue;
            };
            let Some(name) = vdf(&body, "name").next() else {
                continue;
            };
            let Some(dir) = vdf(&body, "installdir").next() else {
                continue;
            };
            if !dir.is_empty()
                && !dir.contains(['/', '\\', ':'])
                && local(&apps.join("common").join(dir))
            {
                add(&mut found.library, &name, None);
            }
        }
    }
}

fn epic(found: &mut Found, dir: &Path) {
    for p in files(dir).filter(|p| extension(p, "item")) {
        let Some(data) = manifest(&p)
            .and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok())
        else {
            continue;
        };
        let (Some(name), Some(base), Some(exe)) = (
            data["DisplayName"].as_str(),
            data["InstallLocation"].as_str(),
            data["LaunchExecutable"].as_str(),
        ) else {
            continue;
        };
        let exe = Path::new(exe);
        if data["bIsIncompleteInstall"] == true || !exe.is_relative() || !extension(exe, "exe") {
            continue;
        }
        let path = Path::new(base).join(exe);
        if local(&path) {
            add(&mut found.library, name, Some(path));
        }
    }
}

pub(super) fn automatic() -> Found {
    let mut found = Found::default();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for sub in [
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ] {
            applications(&mut found, hive, sub);
        }
    }
    for (var, rel, depth) in [
        ("USERPROFILE", "Desktop", 0),
        ("PUBLIC", "Desktop", 0),
        ("APPDATA", r"Microsoft\Windows\Start Menu\Programs", 3),
        ("ProgramData", r"Microsoft\Windows\Start Menu\Programs", 3),
    ] {
        if let Some(base) = std::env::var_os(var) {
            shortcuts(&mut found, &PathBuf::from(base).join(rel), depth, &mut 2048);
        }
    }
    if let Some(path) =
        reg_string(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath").or_else(|| {
            reg_string(
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\WOW6432Node\Valve\Steam",
                "InstallPath",
            )
        })
    {
        steam(&mut found, Path::new(&path));
    }
    if let Some(base) = std::env::var_os("ProgramData") {
        epic(
            &mut found,
            &PathBuf::from(base).join(r"Epic\EpicGamesLauncher\Data\Manifests"),
        );
    }
    found
}

pub(super) fn folder(dir: &Path) -> Found {
    let mut found = Found::default();
    if dir.parent().is_none() || !local(dir) {
        return found;
    }
    for p in std::iter::once(dir.to_owned()).chain(
        files(dir)
            .filter(|p| packs::plain(p).is_ok_and(|m| m.is_dir()))
            .take(128),
    ) {
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(exe) = files(&p)
            .take(256)
            .find(|f| extension(f, "exe") && packs::plain(f).is_ok_and(|m| m.is_file()))
        else {
            continue;
        };
        add(&mut found.library, name, Some(exe));
    }
    found
}

/// Extract a local icon resource without invoking the executable or Shell link resolution.
pub(super) fn icon(path: &Path) -> Option<egui::ColorImage> {
    use windows_sys::Win32::{
        Graphics::Gdi::*,
        UI::{
            Shell::ExtractIconExW,
            WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx},
        },
    };
    if !(extension(path, "exe") || extension(path, "ico"))
        || !local(path)
        || !packs::plain(path).ok()?.is_file()
    {
        return None;
    }
    let mut handle = null_mut();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: 32,
            biHeight: -32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: All handles are thread-local, the 32x32 top-down DIB is copied before
    // deselection and deletion. No borrowed native pointer escapes this block.
    unsafe {
        if ExtractIconExW(
            wide(path.as_os_str()).as_ptr(),
            0,
            &mut handle,
            null_mut(),
            1,
        ) != 1
            || handle.is_null()
        {
            return None;
        }
        let dc = CreateCompatibleDC(null_mut());
        let mut image = None;
        if !dc.is_null() {
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if !bitmap.is_null() {
                let old = SelectObject(dc, bitmap);
                if !old.is_null() && !bits.is_null() {
                    let pixels = bits.cast::<u8>();
                    pixels.write_bytes(0, 4096);
                    if DrawIconEx(dc, 0, 0, handle, 32, 32, 0, null_mut(), DI_NORMAL) != 0
                        && GdiFlush() != 0
                    {
                        let rgba = std::slice::from_raw_parts_mut(pixels, 4096);
                        for px in rgba.as_chunks_mut::<4>().0 {
                            px.swap(0, 2);
                        }
                        if rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
                            image = Some(egui::ColorImage::from_rgba_premultiplied([32, 32], rgba));
                        }
                    }
                    SelectObject(dc, old);
                }
                DeleteObject(bitmap);
            }
            DeleteDC(dc);
        }
        DestroyIcon(handle);
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_only_fixture_and_remote_paths() -> Result<()> {
        assert!(!local(Path::new(r"\\server\share\test")));
        assert!(!local(Path::new(r"C:\games\..\test")));
        assert_eq!(
            vdf("  \"path\"\t\"D:\\\\Games\"", "path").next().as_deref(),
            Some(r"D:\Games")
        );
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let root = PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
        fs::create_dir_all(root.join("steamapps/common/Demo"))?;
        fs::write(
            root.join("steamapps/appmanifest_1.acf"),
            "\"name\" \"Demo Game\"\n\"installdir\" \"Demo\"",
        )?;
        let mut found = Found::default();
        steam(&mut found, &root);
        assert!(found.library.contains_key("Demo Game"));
        let game = root.join("Another");
        fs::create_dir(&game)?;
        fs::write(game.join("test.exe"), [])?;
        assert!(folder(&root).library.contains_key("Another"));
        fs::write(
            root.join("example.item"),
            json!({"DisplayName":"Example","InstallLocation":game,"LaunchExecutable":"test.exe"})
                .to_string(),
        )?;
        epic(&mut found, &root);
        assert!(found.library.contains_key("Example"));
        Ok(())
    }
}
