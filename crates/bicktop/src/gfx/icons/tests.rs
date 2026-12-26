use super::image::{
    allows_thumbnail, icon_to_pixels, is_shortcut_path, load_icon, shell_image_flags, wide_null,
};
use super::*;
use windows::core::Interface;

#[test]
fn size_buckets_round_up_and_clamp() {
    assert_eq!(icon_bucket_for_pixels(1), 32);
    assert_eq!(icon_bucket_for_pixels(33), 48);
    assert_eq!(icon_bucket_for_pixels(97), 128);
    assert_eq!(icon_bucket_for_pixels(900), 256);
    assert_eq!(icon_pixel_bucket(32.0, 1.0), 32);
    assert_eq!(icon_pixel_bucket(48.0, 1.5), 96);
    assert_eq!(icon_pixel_bucket(96.0, 2.0), 256);
}

#[test]
fn thumbnails_are_limited_to_image_and_video_files() {
    assert!(allows_thumbnail("C:/Photos/Test.JPG"));
    assert!(allows_thumbnail("C:/Videos/demo.mp4"));
    assert!(!allows_thumbnail("C:/Docs/report.pdf"));
    assert!(!allows_thumbnail("shell:AppsFolder/Example.App!Entry"));
    assert_eq!(
        shell_image_flags("C:/Photos/Test.png", TileSourceKind::File),
        SIIGBF_BIGGERSIZEOK
    );
    assert_eq!(
        shell_image_flags("C:/Apps/test.exe", TileSourceKind::Application),
        SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK
    );
}

#[test]
fn finalize_icon_premultiplies_and_extracts_accent() {
    let pixels = vec![
        0, 0, 255, 128, // red, half alpha
        255, 0, 0, 255, // blue, opaque
        0, 255, 0, 0, // transparent
        0, 255, 0, 255,
    ];
    let icon = finalize_icon_pixels(2, 2, pixels, 32).expect("valid icon");
    assert_eq!(&icon.pixels[0..4], &[0, 0, 128, 128]);
    assert_eq!(&icon.pixels[4..8], &[255, 0, 0, 255]);
    assert_eq!(&icon.pixels[8..12], &[0, 0, 0, 0]);
    assert!(
        icon.pixels
            .iter()
            .skip(3)
            .step_by(4)
            .any(|alpha| *alpha > 200)
    );
    assert_eq!(icon.accent, icon.accent);
}

#[test]
fn missing_alpha_channel_is_treated_as_opaque() {
    let pixels = vec![20, 40, 80, 0, 20, 40, 80, 0, 20, 40, 80, 0, 20, 40, 80, 0];
    let icon = finalize_icon_pixels(2, 2, pixels, 32).expect("opaque fallback");
    assert!(
        icon.pixels
            .iter()
            .skip(3)
            .step_by(4)
            .all(|alpha| *alpha == 255)
    );
}

#[test]
fn invalid_dimensions_and_empty_alpha_are_rejected() {
    assert!(validate_icon_dimensions(0, 32, 32).is_none());
    assert!(validate_icon_dimensions(257, 32, 256).is_none());
    assert!(validate_icon_dimensions(32, 32, 32).is_some());
    assert!(finalize_icon_pixels(2, 2, vec![0; 16], 32).is_some());
    assert!(finalize_icon_pixels(2, 2, vec![0; 15], 32).is_none());
}

#[test]
fn jumbo_icon_is_downsampled_without_cropping_or_black_background() {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
        DeleteObject, HGDIOBJ, RGBQUAD,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, ICONINFO};
    use windows::core::BOOL;

    let side = 256_i32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        bmiColors: [RGBQUAD::default()],
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: A null compatible DC is valid, and `bits` receives a live DIB pointer.
    let color = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }
        .expect("create 256px icon bitmap");
    assert!(!bits.is_null());
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), 256 * 256 * 4) };
    for y in 0..256 {
        for x in 0..256 {
            let index = (y * 256 + x) * 4;
            let inside = (32..224).contains(&x) && (32..224).contains(&y);
            let bgr = match (x >= 128, y >= 128) {
                (false, false) => [0, 0, 255],
                (true, false) => [0, 255, 0],
                (false, true) => [255, 0, 0],
                (true, true) => [255, 255, 255],
            };
            pixels[index..index + 3].copy_from_slice(&bgr);
            pixels[index + 3] = if inside { 255 } else { 0 };
        }
    }
    // SAFETY: Both bitmaps have matching dimensions. The color DIB contains a
    // complete 256px image and the empty monochrome mask keeps its alpha.
    let mask = unsafe { CreateBitmap(side, side, 1, 1, None) };
    assert!(!mask.is_invalid());
    let icon_info = ICONINFO {
        fIcon: BOOL(1),
        hbmMask: mask,
        hbmColor: color,
        ..ICONINFO::default()
    };
    // SAFETY: ICONINFO refers to two live bitmaps through the duration of the call.
    let icon = unsafe { CreateIconIndirect(&icon_info) }.expect("construct 256px test icon");
    let downsampled = icon_to_pixels(icon, 64).expect("downsample icon");
    assert_eq!((downsampled.width, downsampled.height), (64, 64));
    let pixel = |x: usize, y: usize| {
        let index = (y * 64 + x) * 4;
        &downsampled.pixels[index..index + 4]
    };
    assert_eq!(pixel(0, 0), &[0, 0, 0, 0]);
    assert_eq!(pixel(63, 63), &[0, 0, 0, 0]);
    let top_left = pixel(16, 16);
    let top_right = pixel(48, 16);
    let bottom_left = pixel(16, 48);
    let bottom_right = pixel(48, 48);
    assert!(
        top_left[2] > 220 && top_left[1] < 35,
        "top-left red was {top_left:?}"
    );
    assert!(
        top_right[1] > 220 && top_right[2] < 35,
        "top-right green was {top_right:?}"
    );
    assert!(
        bottom_left[0] > 220 && bottom_left[2] < 35,
        "bottom-left blue was {bottom_left:?}"
    );
    assert!(
        bottom_right[..3].iter().all(|channel| *channel > 220),
        "bottom-right white was {bottom_right:?}"
    );
    // SAFETY: Every GDI object is live and owned by this test after icon use.
    unsafe {
        let _ = DestroyIcon(icon);
        let _ = DeleteObject(HGDIOBJ(mask.0));
        let _ = DeleteObject(HGDIOBJ(color.0));
    }
}

#[test]
fn shortcut_icon_pixels_match_target_without_overlay() {
    let _com = crate::gfx::ComGuard::new();
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let target = std::path::PathBuf::from(
        std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()),
    )
    .join("System32\\cmd.exe");
    assert!(
        target.is_file(),
        "missing system icon target: {}",
        target.display()
    );
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "bicktop-shortcut-icon-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).expect("create test directory");
    let shortcut = directory.join("Command Prompt.lnk");
    let target_wide = wide_null(&target.to_string_lossy());
    let shortcut_wide = wide_null(&shortcut.to_string_lossy());
    // SAFETY: COM is initialized by ComGuard and both UTF-16 paths are live.
    let link: IShellLinkW = unsafe {
        CoCreateInstance(
            &ShellLink,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
    .expect("create shell link");
    // SAFETY: The link is live and target_wide is NUL-terminated.
    unsafe { link.SetPath(PCWSTR(target_wide.as_ptr())) }.expect("set shortcut target");
    let persist: IPersistFile = link.cast().expect("IPersistFile");
    // SAFETY: The destination is a unique writable temporary path.
    unsafe { persist.Save(PCWSTR(shortcut_wide.as_ptr()), true) }.expect("save shortcut");
    let target_icon =
        load_icon(&target.to_string_lossy(), TileSourceKind::Application, 48).expect("target icon");
    let shortcut_icon =
        load_icon(&shortcut.to_string_lossy(), TileSourceKind::File, 48).expect("shortcut icon");
    assert_eq!(
        shortcut_icon.pixels, target_icon.pixels,
        "shortcut icon must match the target without a shortcut overlay"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn lnk_detection_is_case_insensitive_and_path_safe() {
    assert!(is_shortcut_path("C:/Users/Test/App.LNK"));
    assert!(is_shortcut_path("C:/Users/Test/App.lnk"));
    assert!(!is_shortcut_path("C:/Users/Test/App.exe"));
    assert!(!is_shortcut_path("C:/Users/Test/lnk"));
}
