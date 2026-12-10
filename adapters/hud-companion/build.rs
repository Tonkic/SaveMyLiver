use std::env;
use std::fs;
use std::path::PathBuf;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RES_MEMORY_FLAGS: u16 = 0x1030; // MOVEABLE | PURE | DISCARDABLE
const RES_LANG_EN_US: u16 = 0x0409;

fn append_res_entry(
    out: &mut Vec<u8>,
    type_id: u16,
    name_id: u16,
    mem_flags: u16,
    lang_id: u16,
    data: &[u8],
) {
    let data_size = u32::try_from(data.len()).expect("resource payload exceeds u32::MAX");
    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&type_id.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&name_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&mem_flags.to_le_bytes());
    out.extend_from_slice(&lang_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn build_icon_res(ico: &[u8]) -> Result<Vec<u8>, String> {
    if ico.len() < 6 {
        return Err("assets/savemyliver.ico is truncated".into());
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let res_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    if reserved != 0 || res_type != 1 || count == 0 {
        return Err("assets/savemyliver.ico has an invalid ICO header".into());
    }
    let dir_end = 6usize
        .checked_add(usize::from(count) * 16)
        .ok_or_else(|| "ICO directory overflow".to_string())?;
    if ico.len() < dir_end {
        return Err("assets/savemyliver.ico directory is truncated".into());
    }

    let mut res = Vec::with_capacity(ico.len() + 512);
    // Mandatory 32-byte empty header for 32-bit Windows .res files.
    append_res_entry(&mut res, 0, 0, 0, 0, &[]);

    let mut group = Vec::with_capacity(6 + usize::from(count) * 14);
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&count.to_le_bytes());

    for i in 0..usize::from(count) {
        let off = 6 + i * 16;
        let entry = &ico[off..off + 16];
        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let image_offset =
            u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let image_end = image_offset
            .checked_add(bytes_in_res)
            .ok_or_else(|| "ICO entry offset overflow".to_string())?;
        if bytes_in_res == 0 || image_end > ico.len() {
            return Err(format!("ICO entry {} is out of bounds", i + 1));
        }

        let icon_id = u16::try_from(i + 1).map_err(|_| "too many ICO frames".to_string())?;
        append_res_entry(
            &mut res,
            RT_ICON,
            icon_id,
            RES_MEMORY_FLAGS,
            RES_LANG_EN_US,
            &ico[image_offset..image_end],
        );

        let planes = u16::from_le_bytes([entry[4], entry[5]]).max(1);
        let bpp = u16::from_le_bytes([entry[6], entry[7]]);
        group.extend_from_slice(&entry[0..4]);
        group.extend_from_slice(&planes.to_le_bytes());
        group.extend_from_slice(&bpp.to_le_bytes());
        group.extend_from_slice(&entry[8..12]);
        group.extend_from_slice(&icon_id.to_le_bytes());
    }

    append_res_entry(
        &mut res,
        RT_GROUP_ICON,
        1,
        RES_MEMORY_FLAGS,
        RES_LANG_EN_US,
        &group,
    );
    Ok(res)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/savemyliver.ico");

    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico_path = manifest_dir.join("assets").join("savemyliver.ico");
    let ico_bytes = fs::read(&ico_path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", ico_path.display()));
    let res_bytes = build_icon_res(&ico_bytes).expect("failed to build Windows .res icon");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_path = out_dir.join("savemyliver_icon.res");
    fs::write(&res_path, res_bytes)
        .unwrap_or_else(|err| panic!("failed to write {}: {err}", res_path.display()));

    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
