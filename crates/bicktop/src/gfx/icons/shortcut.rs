//! Shortcut and link icon resolution without Shell overlay arrows.
//!
//! Windows' `SHGFI_ICON` and `IShellItemImageFactory::GetImage` always composite
//! the shortcut overlay arrow (`↗`) onto `.lnk`, `.url`, `.appref-ms`, and
//! symlink files. This module resolves the underlying icon resource or target
//! executable first, and falls back only to the serialized, overlay-free
//! `SHGFI_SYSICONINDEX` + `SHGetImageList` path.

use std::fs;
use std::path::{Path, PathBuf};

use bicktop_core::TileSourceKind;
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, IShellLinkW, SHCreateItemFromIDList, SHDefExtractIconW,
    SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT, SLGP_RAWPATH, SLR_NO_UI,
    SLR_NOSEARCH, SLR_NOTRACK, SLR_NOUPDATE, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::core::{Interface, PCWSTR};

use super::image::{
    bitmap_to_icon, icon_to_pixels, load_icon_inner, load_with_system_icon_index, wide_null,
};
use super::{IconGuard, IconPixels};

const MAX_SHORTCUT_DEPTH: u8 = 3;

#[must_use]
pub(super) fn is_shortcut_or_link(target: &str) -> bool {
    let trimmed = target.trim_end_matches(['/', '\\']);
    if let Some((_, extension)) = trimmed.rsplit_once('.')
        && (extension.eq_ignore_ascii_case("lnk")
            || extension.eq_ignore_ascii_case("url")
            || extension.eq_ignore_ascii_case("appref-ms"))
    {
        return true;
    }
    fs::symlink_metadata(target).is_ok_and(|metadata| metadata.file_type().is_symlink())
}

pub(super) fn load_shortcut_icon(target: &str, pixel_size: u16, depth: u8) -> Option<IconPixels> {
    if depth >= MAX_SHORTCUT_DEPTH {
        return None;
    }
    let extension = target
        .trim_end_matches(['/', '\\'])
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase());

    match extension.as_deref() {
        Some("lnk") => load_lnk_icon(target, pixel_size, depth),
        Some("url") => load_url_icon(target, pixel_size, depth),
        Some("appref-ms") => load_with_system_icon_index(target, pixel_size),
        _ => load_symlink_icon(target, pixel_size, depth),
    }
}

fn load_lnk_icon(target: &str, pixel_size: u16, depth: u8) -> Option<IconPixels> {
    if let Some(icon) = try_load_lnk_via_com(target, pixel_size, depth) {
        return Some(icon);
    }
    load_with_system_icon_index(target, pixel_size)
}

fn try_load_lnk_via_com(target: &str, pixel_size: u16, depth: u8) -> Option<IconPixels> {
    // SAFETY: COM is initialized on the icon worker thread (and in unit tests).
    let link: IShellLinkW = unsafe {
        CoCreateInstance(
            &ShellLink,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
    .ok()?;
    let persist: IPersistFile = link.cast().ok()?;
    let wide_lnk = wide_null(target);
    // SAFETY: `wide_lnk` is NUL-terminated and opened read-only.
    unsafe { persist.Load(PCWSTR(wide_lnk.as_ptr()), STGM_READ) }.ok()?;

    // 1. Explicit IconLocation on the shortcut (never carries an overlay arrow).
    let mut icon_buf = vec![0_u16; 1024];
    let mut icon_index: i32 = 0;
    // SAFETY: `icon_buf` is a live writable UTF-16 buffer and `icon_index` is valid.
    if unsafe { link.GetIconLocation(&mut icon_buf, &mut icon_index) }.is_ok()
        && let Some(raw_icon_path) = utf16_z_to_string(&icon_buf)
    {
        let expanded = expand_env_vars(&raw_icon_path);
        let icon_path = Path::new(&expanded);
        if !expanded.is_empty() && icon_path.is_file() {
            if let Some(icon) = extract_icon_resource(&expanded, icon_index, pixel_size) {
                return Some(icon);
            }
            if icon_index == 0
                && !is_shortcut_or_link(&expanded)
                && let Some(icon) = load_icon_inner(
                    &expanded,
                    TileSourceKind::Application,
                    pixel_size,
                    depth + 1,
                )
            {
                return Some(icon);
            }
        }
    }

    // 2. Underlying target executable/file path (avoids .lnk entirely).
    // SAFETY: SLR_NO_UI|SLR_NOUPDATE|SLR_NOSEARCH|SLR_NOTRACK prevents UI prompts or disk writes.
    let _ = unsafe {
        link.Resolve(
            HWND::default(),
            (SLR_NO_UI | SLR_NOUPDATE | SLR_NOSEARCH | SLR_NOTRACK).0 as u32,
        )
    };
    let mut path_buf = vec![0_u16; 1024];
    // SAFETY: `path_buf` is a live writable UTF-16 buffer; null WIN32_FIND_DATAW is permitted.
    if unsafe { link.GetPath(&mut path_buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32) }.is_ok()
        && let Some(raw_target) = utf16_z_to_string(&path_buf)
    {
        let expanded = expand_env_vars(&raw_target);
        if !expanded.is_empty()
            && Path::new(&expanded).exists()
            && !is_shortcut_or_link(&expanded)
            && let Some(icon) = load_icon_inner(
                &expanded,
                TileSourceKind::Application,
                pixel_size,
                depth + 1,
            )
        {
            return Some(icon);
        }
    }

    // 3. Virtual/UWP/MSI advertised links where GetPath is empty: query target PIDL directly.
    // SAFETY: Returns an owned PIDL allocated via CoTaskMemAlloc or null.
    if let Ok(pidl) = unsafe { link.GetIDList() }
        && !pidl.is_null()
    {
        let result = (|| {
            // SAFETY: `pidl` is valid and non-null until CoTaskMemFree below.
            let factory: IShellItemImageFactory = unsafe { SHCreateItemFromIDList(pidl) }.ok()?;
            let size = SIZE {
                cx: i32::from(pixel_size),
                cy: i32::from(pixel_size),
            };
            // SAFETY: `factory` is live and pixel_size is positive.
            let bitmap = unsafe { factory.GetImage(size, SIIGBF_RESIZETOFIT) }
                .or_else(|_| unsafe {
                    factory.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
                })
                .ok()?;
            let guard = super::BitmapGuard(bitmap);
            bitmap_to_icon(guard.0, pixel_size)
        })();
        // SAFETY: Matches the PIDL allocation returned by GetIDList.
        unsafe { CoTaskMemFree(Some(pidl.cast())) };
        if result.is_some() {
            return result;
        }
    }

    None
}

fn load_url_icon(target: &str, pixel_size: u16, depth: u8) -> Option<IconPixels> {
    if let Ok(bytes) = fs::read(target)
        && let Some((icon_file, icon_index)) = parse_url_icon_location(&bytes)
    {
        let expanded = expand_env_vars(&icon_file);
        if !expanded.is_empty() && Path::new(&expanded).is_file() {
            if let Some(icon) = extract_icon_resource(&expanded, icon_index, pixel_size) {
                return Some(icon);
            }
            if icon_index == 0
                && !is_shortcut_or_link(&expanded)
                && let Some(icon) = load_icon_inner(
                    &expanded,
                    TileSourceKind::Application,
                    pixel_size,
                    depth + 1,
                )
            {
                return Some(icon);
            }
        }
    }
    load_with_system_icon_index(target, pixel_size)
}

fn load_symlink_icon(target: &str, pixel_size: u16, depth: u8) -> Option<IconPixels> {
    if let Ok(canonical) = fs::canonicalize(target) {
        let resolved = strip_extended_prefix(canonical);
        let resolved_str = resolved.to_string_lossy();
        if resolved_str.as_ref() != target
            && !is_shortcut_or_link(resolved_str.as_ref())
            && let Some(icon) = load_icon_inner(
                resolved_str.as_ref(),
                TileSourceKind::File,
                pixel_size,
                depth + 1,
            )
        {
            return Some(icon);
        }
    }
    load_with_system_icon_index(target, pixel_size)
}

fn strip_extended_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(stripped) = text.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path
    }
}

pub(super) fn extract_icon_resource(
    path: &str,
    icon_index: i32,
    pixel_size: u16,
) -> Option<IconPixels> {
    let wide = wide_null(path);
    let mut large_icon = HICON::default();
    // SAFETY: `wide` is NUL-terminated and `large_icon` is a valid out pointer.
    let hr = unsafe {
        SHDefExtractIconW(
            PCWSTR(wide.as_ptr()),
            icon_index,
            0,
            Some(&mut large_icon),
            None,
            u32::from(pixel_size),
        )
    };
    if hr.is_ok() && !large_icon.is_invalid() {
        let guard = IconGuard(large_icon);
        return icon_to_pixels(guard.0, pixel_size);
    }
    None
}

fn utf16_z_to_string(buf: &[u16]) -> Option<String> {
    let len = buf.iter().position(|&ch| ch == 0).unwrap_or(buf.len());
    if len == 0 {
        None
    } else {
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

pub(super) fn parse_url_icon_location(bytes: &[u8]) -> Option<(String, i32)> {
    let text = if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let mut in_section = false;
    let mut icon_file: Option<String> = None;
    let mut icon_index: i32 = 0;
    for raw_line in text.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line.eq_ignore_ascii_case("[InternetShortcut]");
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let value = value.trim();
            if key.eq_ignore_ascii_case("IconFile") && !value.is_empty() {
                icon_file = Some(value.to_owned());
            } else if key.eq_ignore_ascii_case("IconIndex")
                && let Ok(parsed) = value.parse::<i32>()
            {
                icon_index = parsed;
            }
        }
    }
    icon_file.map(|file| (file, icon_index))
}

pub(super) fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%'
            && let Some(end_offset) = chars[i + 1..].iter().position(|&c| c == '%')
        {
            let name: String = chars[i + 1..i + 1 + end_offset].iter().collect();
            if !name.is_empty()
                && let Ok(value) = std::env::var(&name)
            {
                out.push_str(&value);
                i += end_offset + 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}
