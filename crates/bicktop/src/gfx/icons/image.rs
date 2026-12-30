use super::*;
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};

static SYSTEM_IMAGE_LIST_LOCK: Mutex<()> = Mutex::new(());

pub(super) fn load_icon(target: &str, kind: TileSourceKind, pixel_size: u16) -> Option<IconPixels> {
    load_icon_inner(target, kind, pixel_size, 0)
}

pub(super) fn load_icon_inner(
    target: &str,
    kind: TileSourceKind,
    pixel_size: u16,
    depth: u8,
) -> Option<IconPixels> {
    if is_shortcut_path(target) {
        return super::shortcut::load_shortcut_icon(target, pixel_size, depth);
    }
    if target.to_lowercase().starts_with("shell:") {
        return load_with_shell_item(target, kind, pixel_size);
    }
    if kind == TileSourceKind::Application {
        return load_with_system_icon_index(target, pixel_size)
            .or_else(|| load_with_shell_item(target, kind, pixel_size))
            .or_else(|| load_with_file_info(target, pixel_size));
    }
    load_with_shell_item(target, kind, pixel_size)
        .or_else(|| load_with_file_info(target, pixel_size))
}

pub(super) fn is_shortcut_path(target: &str) -> bool {
    super::shortcut::is_shortcut_or_link(target)
}

pub(super) fn load_with_shell_item(
    target: &str,
    kind: TileSourceKind,
    pixel_size: u16,
) -> Option<IconPixels> {
    let wide = wide_null(target);
    // SAFETY: `wide` is NUL-terminated for this call, COM is initialized on the
    // worker, and None requests the default bind context.
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>) }.ok()?;
    let size = SIZE {
        cx: i32::from(pixel_size),
        cy: i32::from(pixel_size),
    };
    let is_shell_uri = target.len() >= 6 && target[..6].eq_ignore_ascii_case("shell:");
    let flag_candidates: [SIIGBF; 3] = if is_shell_uri {
        // UWP/MSIX AppsFolder items fail with E_FAIL (0x80004005) when
        // SIIGBF_ICONONLY or SIIGBF_BIGGERSIZEOK is requested; SIIGBF_RESIZETOFIT
        // returns the real Start-Menu logo bitmap for virtually all Store apps.
        [
            SIIGBF_RESIZETOFIT,
            SIIGBF_BIGGERSIZEOK,
            SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
        ]
    } else {
        let primary = shell_image_flags(target, kind);
        [primary, SIIGBF_RESIZETOFIT, SIIGBF_BIGGERSIZEOK]
    };
    let mut last_tried: Option<SIIGBF> = None;
    for flags in flag_candidates {
        if last_tried == Some(flags) {
            continue;
        }
        last_tried = Some(flags);
        // SAFETY: The shell item factory is live and SIZE contains positive values.
        if let Ok(bitmap) = unsafe { factory.GetImage(size, flags) } {
            let guard = BitmapGuard(bitmap);
            if let Some(icon) = bitmap_to_icon(guard.0, pixel_size) {
                return Some(icon);
            }
        }
    }
    None
}

pub(super) fn load_with_system_icon_index(target: &str, pixel_size: u16) -> Option<IconPixels> {
    let _guard = SYSTEM_IMAGE_LIST_LOCK.lock().ok()?;
    let wide = wide_null(target);
    let mut info = SHFILEINFOW::default();
    // SAFETY: The path is NUL-terminated and `info` is a valid output buffer.
    // SYSICONINDEX returns the target icon index without shortcut overlay flags,
    // and SYSTEM_IMAGE_LIST_LOCK serializes access to the process-global image list.
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            Default::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        )
    };
    if result == 0 || info.iIcon < 0 {
        return None;
    }
    // Strip any upper overlay index bits so GetIcon never draws an overlay arrow.
    let base_index = info.iIcon & 0x00FF_FFFF;
    let candidates: &[u32] = if pixel_size <= 32 {
        &[SHIL_LARGE, SHIL_EXTRALARGE]
    } else if pixel_size <= 48 {
        &[SHIL_EXTRALARGE, SHIL_LARGE]
    } else {
        &[SHIL_JUMBO, SHIL_EXTRALARGE, SHIL_LARGE]
    };
    for &list_index in candidates {
        // SAFETY: SHGetImageList returns a shell-owned COM image list for a SHIL_* size.
        let Ok(image_list): Result<IImageList, _> = (unsafe { SHGetImageList(list_index as i32) })
        else {
            continue;
        };
        // SAFETY: `base_index` came from SHGetFileInfoW with overlay bits masked out.
        if let Ok(icon) = unsafe { image_list.GetIcon(base_index, ILD_TRANSPARENT.0) } {
            let icon_guard = IconGuard(icon);
            if let Some(pixels) = icon_to_pixels(icon_guard.0, pixel_size) {
                return Some(pixels);
            }
        }
    }
    None
}
pub(super) fn load_with_file_info(target: &str, pixel_size: u16) -> Option<IconPixels> {
    let wide = wide_null(target);
    let mut info = SHFILEINFOW::default();
    // SAFETY: The path is NUL-terminated and `info` is a valid writable output
    // buffer with the size passed in bytes.
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            Default::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if result == 0 || info.hIcon.is_invalid() {
        return None;
    }
    let icon_guard = IconGuard(info.hIcon);
    icon_to_pixels(icon_guard.0, pixel_size)
}

pub(super) fn shell_image_flags(target: &str, kind: TileSourceKind) -> SIIGBF {
    if kind == TileSourceKind::File && allows_thumbnail(target) {
        SIIGBF_BIGGERSIZEOK
    } else {
        SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK
    }
}

pub(super) fn allows_thumbnail(target: &str) -> bool {
    let extension = target
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .unwrap_or("")
        .trim_end_matches(['/', '\\'])
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "bmp"
            | "gif"
            | "heic"
            | "ico"
            | "jpeg"
            | "jpg"
            | "png"
            | "tif"
            | "tiff"
            | "webp"
            | "avi"
            | "m4v"
            | "mkv"
            | "mov"
            | "mp4"
            | "mpeg"
            | "mpg"
            | "webm"
            | "wmv"
    )
}

pub(super) fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

pub(super) fn bitmap_to_icon(
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    max_side: u16,
) -> Option<IconPixels> {
    let mut object = BITMAP::default();
    // SAFETY: `bitmap` is a live HBITMAP and `object` is a correctly sized out pointer.
    let copied = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            size_of::<BITMAP>() as i32,
            Some((&mut object as *mut BITMAP).cast()),
        )
    };
    if copied == 0 || object.bmWidth <= 0 || object.bmHeight <= 0 {
        return None;
    }
    let width = u32::try_from(object.bmWidth).ok()?;
    let height = u32::try_from(object.bmHeight).ok()?;
    validate_icon_dimensions(width, height, max_side)?;
    let byte_len = usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(BGRA_BYTES_PER_PIXEL)?;
    let mut pixels = vec![0_u8; byte_len];
    let mut info = top_down_bitmap_info(i32::try_from(width).ok()?, i32::try_from(height).ok()?);
    // SAFETY: `GetDIBits` requires a valid memory DC for DIB/HBITMAP conversion;
    // passing NULL (`HDC::default()`) fails with 0 scanlines on Windows Shell
    // UWP/MSIX bitmaps.
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    let dc_guard = DcGuard(dc);
    // SAFETY: `dc_guard.0` is live, `pixels` has enough storage for the validated
    // bitmap dimensions, and `info` describes top-down 32-bit BGRA.
    let scanlines = unsafe {
        GetDIBits(
            dc_guard.0,
            bitmap,
            0,
            height,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    drop(dc_guard);
    if scanlines != i32::try_from(height).ok()? {
        return None;
    }
    finalize_icon_pixels(width, height, pixels, max_side)
}

pub(super) fn icon_to_pixels(icon: HICON, pixel_size: u16) -> Option<IconPixels> {
    let side = i32::from(pixel_size);
    // SAFETY: A null compatible-DC request is valid and returns a private DC.
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    let dc_guard = DcGuard(dc);
    let mut bits: *mut c_void = ptr::null_mut();
    let info = top_down_bitmap_info(side, side);
    // SAFETY: The private DC is live and `bits` is a valid output pointer.
    let bitmap =
        unsafe { CreateDIBSection(Some(dc_guard.0), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
            .ok()?;
    if bits.is_null() {
        return None;
    }
    let bitmap_guard = BitmapGuard(bitmap);
    // SAFETY: Both handles are live and belong to the compatible DC.
    let previous = unsafe { SelectObject(dc_guard.0, HGDIOBJ(bitmap_guard.0.0)) };
    if previous.is_invalid() {
        return None;
    }
    let selection_guard = SelectionGuard {
        dc: dc_guard.0,
        previous,
    };
    // SAFETY: The DIB section is selected into the private DC, and `icon` is a
    // live HICON obtained from SHGetFileInfoW.
    unsafe {
        DrawIconEx(
            selection_guard.dc,
            0,
            0,
            icon,
            side,
            side,
            0,
            None,
            DI_NORMAL,
        )
    }
    .ok()?;
    let byte_len = usize::from(pixel_size)
        .checked_mul(usize::from(pixel_size))?
        .checked_mul(BGRA_BYTES_PER_PIXEL)?;
    let mut pixels = vec![0_u8; byte_len];
    // SAFETY: `CreateDIBSection` supplied at least `side * side * 4` writable
    // bytes and the DC/bitmap guards keep it alive through this copy.
    unsafe {
        ptr::copy_nonoverlapping(bits.cast::<u8>(), pixels.as_mut_ptr(), byte_len);
    }
    drop(selection_guard);
    drop(bitmap_guard);
    drop(dc_guard);
    if pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0)
        && !restore_mask_alpha(&mut pixels, u32::from(pixel_size), icon)
    {
        return None;
    }
    finalize_icon_pixels(
        u32::from(pixel_size),
        u32::from(pixel_size),
        pixels,
        pixel_size,
    )
}

fn restore_mask_alpha(pixels: &mut [u8], side: u32, icon: HICON) -> bool {
    let mut info = windows::Win32::UI::WindowsAndMessaging::ICONINFO::default();
    // SAFETY: icon is live and info is a valid ICONINFO output buffer.
    if unsafe { windows::Win32::UI::WindowsAndMessaging::GetIconInfo(icon, &mut info) }.is_err() {
        return false;
    }
    let mask_guard = (!info.hbmMask.is_invalid()).then_some(BitmapGuard(info.hbmMask));
    let color_guard = (!info.hbmColor.is_invalid()).then_some(BitmapGuard(info.hbmColor));
    let Some(mask) = mask_guard.as_ref().map(|guard| guard.0) else {
        return false;
    };
    let mut object = BITMAP::default();
    // SAFETY: mask is a live bitmap and object is a valid output buffer.
    let copied = unsafe {
        GetObjectW(
            HGDIOBJ(mask.0),
            size_of::<BITMAP>() as i32,
            Some((&mut object as *mut BITMAP).cast()),
        )
    };
    if copied == 0 || object.bmWidth <= 0 || object.bmHeight <= 0 {
        return false;
    }
    let width = object.bmWidth as u32;
    let full_height = object.bmHeight as u32;
    let height = if info.hbmColor.is_invalid() && full_height == width * 2 {
        width
    } else {
        full_height.min(width.max(side))
    };
    let len = match usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|count| count.checked_mul(4))
    {
        Some(len) if len > 0 => len,
        _ => return false,
    };
    let mut mask_pixels = vec![0_u8; len];
    let mut bitmap_info = top_down_bitmap_info(width as i32, height as i32);
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return false;
    }
    let dc_guard = DcGuard(dc);
    // SAFETY: dc_guard.0 is a live compatible DC, mask_pixels is large enough for
    // width * height * 4, and the source HBITMAP remains live through the call.
    let rows = unsafe {
        GetDIBits(
            dc_guard.0,
            mask,
            0,
            height,
            Some(mask_pixels.as_mut_ptr().cast()),
            &mut bitmap_info,
            DIB_RGB_COLORS,
        )
    };
    drop(dc_guard);
    if rows != height as i32 {
        return false;
    }
    for y in 0..side {
        let source_y = ((y as u64 * height as u64) / side as u64) as u32;
        for x in 0..side {
            let source_x = ((x as u64 * width as u64) / side as u64) as u32;
            let mask_index = ((source_y * width + source_x) * 4) as usize;
            let transparent = mask_pixels[mask_index] != 0
                || mask_pixels[mask_index + 1] != 0
                || mask_pixels[mask_index + 2] != 0;
            let index = ((y * side + x) * 4) as usize;
            pixels[index + 3] = if transparent { 0 } else { 255 };
        }
    }
    drop(color_guard);
    true
}

pub(super) fn top_down_bitmap_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [RGBQUAD::default()],
    }
}

pub(super) fn validate_icon_dimensions(width: u32, height: u32, max_side: u16) -> Option<()> {
    let max_side = u32::from(max_side.max(*ICON_SIZE_BUCKETS.last()?));
    if width == 0 || height == 0 || width > max_side || height > max_side {
        return None;
    }
    let expected = usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(BGRA_BYTES_PER_PIXEL)?;
    if expected == 0 || expected % BGRA_BYTES_PER_PIXEL != 0 {
        return None;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
        SHGetKnownFolderItem, SIGDN_DESKTOPABSOLUTEPARSING,
    };

    #[test]
    fn apps_folder_uwp_shell_item_loads_real_icon() {
        let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let folder: IShellItem =
            unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) }
                .expect("FOLDERID_AppsFolder should be available");
        let enumerator: IEnumShellItems = unsafe { folder.BindToHandler(None, &BHID_EnumItems) }
            .expect("BHID_EnumItems should succeed");
        let mut tested = 0_usize;
        let mut batch: [Option<IShellItem>; 1] = Default::default();
        let mut fetched = 0_u32;
        while tested < 5
            && unsafe { enumerator.Next(&mut batch, Some(&mut fetched)) }.is_ok()
            && fetched == 1
        {
            let Some(item) = batch[0].take() else {
                continue;
            };
            let Ok(pwstr) = (unsafe { item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) }) else {
                continue;
            };
            let parsing = unsafe { pwstr.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(pwstr.0.cast())) };
            if !parsing.contains('!') {
                continue;
            }
            let target = format!("shell:AppsFolder\\{parsing}");
            let icon = load_icon(&target, TileSourceKind::Application, 48)
                .unwrap_or_else(|| panic!("expected real icon for UWP app {target}"));
            let opaque = icon
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 16)
                .count();
            assert!(
                opaque > 0,
                "UWP app {target} icon should have opaque pixels"
            );
            tested += 1;
        }
        if com_ok {
            unsafe { CoUninitialize() };
        }
        assert!(tested > 0, "expected at least one UWP app in AppsFolder");
    }
}
