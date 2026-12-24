//! Embed PAgent's application icon into Windows executables.
//!
//! The resource is written directly as a Win32 `.res` file so the build needs
//! neither `rc.exe`/`windres` on Windows nor extra LLVM tools when cross-compiling
//! with `cargo xwin` from macOS/Linux. Both `link.exe` and `lld-link` accept
//! `.res` inputs directly.

use std::env;
use std::fs;
use std::path::PathBuf;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const LANG_EN_US: u16 = 0x0409;
const MEMORY_FLAGS: u16 = 0x1030; // MOVEABLE | PURE | DISCARDABLE

struct IconEntry {
    width: u8,
    height: u8,
    color_count: u8,
    planes: u16,
    bit_count: u16,
    data: Vec<u8>,
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let icon_path = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../../resources/pagent.ico");
    println!("cargo:rerun-if-changed={}", icon_path.display());

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env != "msvc" {
        println!(
            "cargo:warning=嵌入 Windows 图标仅支持 MSVC 目标，当前 target env 为 {target_env:?}，已跳过"
        );
        return;
    }

    let ico = fs::read(&icon_path)
        .unwrap_or_else(|err| panic!("读取 Windows 图标失败 {}: {err}", icon_path.display()));
    let entries =
        parse_ico(&ico).unwrap_or_else(|err| panic!("解析 {} 失败: {err}", icon_path.display()));
    let res = build_resource(&entries).unwrap_or_else(|err| panic!("生成图标资源失败: {err}"));

    let out_path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("pagent_icon.res");
    fs::write(&out_path, res).unwrap_or_else(|err| panic!("写入资源文件失败: {err}"));
    println!("cargo:rustc-link-arg-bin=pagent={}", out_path.display());
}

fn parse_ico(data: &[u8]) -> Result<Vec<IconEntry>, String> {
    if data.len() < 6 {
        return Err("ICO 文件过短".into());
    }
    let reserved = u16::from_le_bytes([data[0], data[1]]);
    let kind = u16::from_le_bytes([data[2], data[3]]);
    let count = u16::from_le_bytes([data[4], data[5]]);
    if reserved != 0 || kind != 1 || count == 0 {
        return Err(format!(
            "不是有效的 ICO 目录（reserved={reserved}, type={kind}, count={count}）"
        ));
    }

    let mut entries = Vec::with_capacity(usize::from(count));
    for index in 0..usize::from(count) {
        let offset = 6 + index * 16;
        let raw = data
            .get(offset..offset + 16)
            .ok_or_else(|| format!("ICO 第 {index} 个目录项被截断"))?;
        let bytes = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
        let image_offset = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]) as usize;
        let image = data
            .get(image_offset..image_offset.saturating_add(bytes))
            .ok_or_else(|| format!("ICO 第 {index} 个图像数据越界"))?;
        if image.is_empty() {
            return Err(format!("ICO 第 {index} 个图像为空"));
        }
        entries.push(IconEntry {
            width: raw[0],
            height: raw[1],
            color_count: raw[2],
            planes: u16::from_le_bytes([raw[4], raw[5]]),
            bit_count: u16::from_le_bytes([raw[6], raw[7]]),
            data: image.to_vec(),
        });
    }
    Ok(entries)
}

fn group_icon_data(entries: &[IconEntry]) -> Result<Vec<u8>, String> {
    let count = u16::try_from(entries.len()).map_err(|_| "ICO 图像数量过多".to_string())?;
    let mut group = Vec::with_capacity(6 + entries.len() * 14);
    group.extend_from_slice(&0u16.to_le_bytes()); // reserved
    group.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    group.extend_from_slice(&count.to_le_bytes());
    for (index, entry) in entries.iter().enumerate() {
        let id = u16::try_from(index + 1).map_err(|_| "ICO 图像数量过多".to_string())?;
        let bytes = u32::try_from(entry.data.len()).map_err(|_| "ICO 图像过大".to_string())?;
        group.push(entry.width);
        group.push(entry.height);
        group.push(entry.color_count);
        group.push(0);
        group.extend_from_slice(&entry.planes.to_le_bytes());
        group.extend_from_slice(&entry.bit_count.to_le_bytes());
        group.extend_from_slice(&bytes.to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    Ok(group)
}

fn write_res_id(out: &mut Vec<u8>, id: u16) {
    out.extend_from_slice(&0xffffu16.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
}

fn pad4(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn write_resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let mut header = Vec::with_capacity(32);
    header.extend_from_slice(&[0; 8]); // DataSize + HeaderSize, filled below
    write_res_id(&mut header, kind);
    write_res_id(&mut header, id);
    pad4(&mut header);
    header.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    header.extend_from_slice(&MEMORY_FLAGS.to_le_bytes());
    header.extend_from_slice(&LANG_EN_US.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes()); // Version
    header.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    let data_size = u32::try_from(data.len()).expect("resource data fits in u32");
    let header_size = u32::try_from(header.len()).expect("resource header fits in u32");
    header[0..4].copy_from_slice(&data_size.to_le_bytes());
    header[4..8].copy_from_slice(&header_size.to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(data);
    pad4(out);
}

fn build_resource(entries: &[IconEntry]) -> Result<Vec<u8>, String> {
    let group = group_icon_data(entries)?;
    let mut out = Vec::new();
    // A well-formed Win32 .res starts with an empty 32-byte record (type 0, name 0).
    out.extend_from_slice(&0u32.to_le_bytes()); // DataSize
    out.extend_from_slice(&0x20u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // TYPE ordinal marker
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // NAME ordinal marker
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // DataVersion, flags, language, Version, Characteristics

    // Icon image resources are numbered 1..=N and referenced by the group resource.
    for (index, entry) in entries.iter().enumerate() {
        let id = u16::try_from(index + 1).map_err(|_| "ICO 图像数量过多".to_string())?;
        write_resource(&mut out, RT_ICON, id, &entry.data);
    }
    write_resource(&mut out, RT_GROUP_ICON, 1, &group);
    Ok(out)
}
