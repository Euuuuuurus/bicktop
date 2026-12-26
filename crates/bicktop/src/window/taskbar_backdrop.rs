//! Seamless backdrop reconstruction and native icon detection for Win11 XAML taskbars.
//!
//! Windows 11 renders the taskbar Start button inside a cross-process XAML
//! `DesktopWindowContentBridge` with no hideable Win32 child window. Rather than
//! injecting a DLL into `explorer.exe` or painting an opaque fallback box, this
//! module:
//! 1. Measures the real native Start icon's bounding box and center once via a
//!    one-time screen capture before the overlay is shown.
//! 2. Reconstructs the taskbar patch strictly underneath the native icon using a
//!    smooth Coons-patch interpolation of the clean border ring right outside the
//!    icon, matching gradients, translucency, and subtle acrylic grain seamlessly.

use std::mem::size_of;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DetectedIconGeometry {
    pub cx: f32,
    pub cy: f32,
    pub side: f32,
    /// Inclusive pixel bounds `(x0, y0, x1, y1)` covering the native icon + AA fringe.
    pub erase: (u32, u32, u32, u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BackdropPatch {
    pub width: u32,
    pub height: u32,
    pub signature: u64,
    /// Premultiplied BGRA buffer of size `width * height * 4`.
    pub bgra: Vec<u8>,
}

/// Captures a screen rectangle into a top-down 32-bit BGRA buffer.
pub(super) fn capture_screen_rect_bgra(rect: RECT) -> Option<Vec<u8>> {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w <= 0 || h <= 0 {
        return None;
    }
    let screen_dc = unsafe { GetDC(None) };
    if screen_dc.is_invalid() {
        return None;
    }
    let mem_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
    if mem_dc.is_invalid() {
        unsafe {
            let _ = ReleaseDC(None, screen_dc);
        }
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let Ok(bitmap) =
        (unsafe { CreateDIBSection(Some(mem_dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) })
    else {
        unsafe {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
        }
        return None;
    };
    let prev = unsafe { SelectObject(mem_dc, HGDIOBJ(bitmap.0)) };
    let ok = unsafe {
        BitBlt(
            mem_dc,
            0,
            0,
            w,
            h,
            Some(screen_dc),
            rect.left,
            rect.top,
            SRCCOPY,
        )
    }
    .is_ok();
    let len = (w as usize) * (h as usize) * 4;
    let out = if ok && !bits.is_null() {
        let mut buf = vec![0_u8; len];
        unsafe {
            std::ptr::copy_nonoverlapping(bits.cast::<u8>(), buf.as_mut_ptr(), len);
        }
        Some(buf)
    } else {
        None
    };
    unsafe {
        let _ = SelectObject(mem_dc, prev);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
    }
    out
}

#[inline]
fn px_rgb(bgra: &[u8], w: u32, x: u32, y: u32) -> [f32; 3] {
    let i = ((y as usize) * (w as usize) + (x as usize)) * 4;
    [
        f32::from(bgra[i + 2]),
        f32::from(bgra[i + 1]),
        f32::from(bgra[i]),
    ]
}

fn median_u8(mut vals: Vec<u8>) -> u8 {
    if vals.is_empty() {
        return 0;
    }
    vals.sort_unstable();
    vals[vals.len() / 2]
}

/// Computes the fallback geometry when no clean icon silhouette is visible.
pub(super) fn fallback_icon_geometry(rect: RECT, tray_rect: RECT) -> DetectedIconGeometry {
    let w = (rect.right - rect.left).max(1) as u32;
    let h = (rect.bottom - rect.top).max(1) as u32;
    let wf = w as f32;
    let hf = h as f32;
    // Win11 left-aligned StartButton includes extra left edge padding so the icon
    // sits roughly half a taskbar height inward from the right edge of the button.
    let cx = if w > h + 6 && (rect.left - tray_rect.left).abs() <= 4 {
        (wf - hf * 0.5).clamp(hf * 0.5, wf - 8.0)
    } else {
        wf * 0.5
    };
    let cy = hf * 0.5;
    let side = (hf * 0.48).max(16.0);
    let half = (side * 0.62).ceil();
    let max_x = w.saturating_sub(4);
    let max_y = h.saturating_sub(4);
    let x0 = ((cx - half).floor().max(3.0) as u32).min(max_x);
    let y0 = ((cy - half).floor().max(3.0) as u32).min(max_y);
    let x1 = ((cx + half).ceil().min(max_x as f32) as u32).max(x0);
    let y1 = ((cy + half).ceil().min(max_y as f32) as u32).max(y0);
    DetectedIconGeometry {
        cx,
        cy,
        side,
        erase: (x0, y0, x1, y1),
    }
}

/// Measures the native Start icon's bounding box, visual center, and side length.
pub(super) fn detect_native_icon_geometry(
    bgra: &[u8],
    w: u32,
    h: u32,
    rect: RECT,
    tray_rect: RECT,
) -> DetectedIconGeometry {
    let expected = (w as usize) * (h as usize) * 4;
    if w < 20 || h < 20 || bgra.len() < expected {
        return fallback_icon_geometry(rect, tray_rect);
    }

    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    for y in 4..h.saturating_sub(4) {
        for x in 4..w.saturating_sub(4) {
            let near_edge =
                x < 10 || x >= w.saturating_sub(10) || y < 10 || y >= h.saturating_sub(10);
            if near_edge {
                let i = ((y as usize) * (w as usize) + (x as usize)) * 4;
                bs.push(bgra[i]);
                gs.push(bgra[i + 1]);
                rs.push(bgra[i + 2]);
            }
        }
    }
    let bg_r = i32::from(median_u8(rs));
    let bg_g = i32::from(median_u8(gs));
    let bg_b = i32::from(median_u8(bs));

    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0_u32;
    let mut max_y = 0_u32;
    let mut count = 0_u32;
    for y in 3..h.saturating_sub(3) {
        for x in 3..w.saturating_sub(3) {
            let i = ((y as usize) * (w as usize) + (x as usize)) * 4;
            let diff = (i32::from(bgra[i + 2]) - bg_r).abs()
                + (i32::from(bgra[i + 1]) - bg_g).abs()
                + (i32::from(bgra[i]) - bg_b).abs();
            if diff > 30 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                count += 1;
            }
        }
    }

    let max_side = (w.min(h) * 3) / 4;
    if count >= 48 && max_x >= min_x && max_y >= min_y {
        let box_w = max_x - min_x + 1;
        let box_h = max_y - min_y + 1;
        if (10..=max_side).contains(&box_w) && (10..=max_side).contains(&box_h) {
            let cx = (min_x + max_x + 1) as f32 * 0.5;
            let cy = (min_y + max_y + 1) as f32 * 0.5;
            let side = box_w.max(box_h) as f32;
            let pad = 3_u32;
            let lim_x = w.saturating_sub(4);
            let lim_y = h.saturating_sub(4);
            let ex0 = min_x.saturating_sub(pad).max(3).min(lim_x);
            let ey0 = min_y.saturating_sub(pad).max(3).min(lim_y);
            let ex1 = (max_x + pad).min(lim_x).max(ex0);
            let ey1 = (max_y + pad).min(lim_y).max(ey0);
            return DetectedIconGeometry {
                cx,
                cy,
                side,
                erase: (ex0, ey0, ex1, ey1),
            };
        }
    }

    fallback_icon_geometry(rect, tray_rect)
}

#[inline]
fn hash_rgb(hash: &mut u64, rgb: [f32; 3]) {
    for c in rgb {
        let q = (c.clamp(0.0, 255.0) as u64) / 2;
        *hash ^= q;
        *hash = hash.wrapping_mul(0x100_0000_01b3);
    }
}

#[inline]
fn grain(x: u32, y: u32, amp: f32) -> f32 {
    if amp <= 0.05 {
        return 0.0;
    }
    let mut h = x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    let norm = ((h & 0xFF) as f32 / 127.5) - 1.0;
    norm * amp
}

/// Computes the inclusive clickable hover-pill bounds `(x0, y0, x1, y1)` centered at `(cx, cy)`.
pub(crate) fn pill_bounds_for(geom: DetectedIconGeometry, w: u32, h: u32) -> (u32, u32, u32, u32) {
    let wf = w as f32;
    let hf = h as f32;
    let pw = (hf * 0.86).min((wf - 4.0).max(8.0));
    let ph = (hf - 8.0).max(16.0);
    let mut left = geom.cx - pw * 0.5;
    let mut top = geom.cy - ph * 0.5;
    if left < 2.0 {
        left = 2.0;
    }
    if left + pw > wf - 2.0 {
        left = (wf - 2.0 - pw).max(0.0);
    }
    if top < 4.0 {
        top = 4.0;
    }
    if top + ph > hf - 4.0 {
        top = (hf - 4.0 - ph).max(0.0);
    }
    let x0 = (left.floor() as u32).min(w.saturating_sub(1));
    let y0 = (top.floor() as u32).min(h.saturating_sub(1));
    let x1 = ((left + pw).ceil() as u32).min(w.saturating_sub(1)).max(x0);
    let y1 = ((top + ph).ceil() as u32).min(h.saturating_sub(1)).max(y0);
    (x0, y0, x1, y1)
}

/// Reconstructs a seamless feathered taskbar patch covering `geom.erase` using
/// Coons-patch interpolation sampled strictly from the clean outer border ring.
/// Returns `None` if the border is heavily occluded (e.g., popup/tooltip over taskbar).
pub(super) fn build_seamless_backdrop(
    screen_bgra: &[u8],
    w: u32,
    h: u32,
    geom: DetectedIconGeometry,
    pill: (u32, u32, u32, u32),
) -> Option<BackdropPatch> {
    let expected = (w as usize) * (h as usize) * 4;
    if w < 16 || h < 16 || screen_bgra.len() < expected {
        return None;
    }
    let feather = 3_u32;
    let (ex0, ey0, ex1, ey1) = geom.erase;
    let px0 = ex0.saturating_sub(feather).max(3);
    let py0 = ey0.saturating_sub(feather).max(3);
    let px1 = (ex1 + feather).min(w.saturating_sub(4));
    let py1 = (ey1 + feather).min(h.saturating_sub(4));
    if px1 <= px0 + 2 || py1 <= py0 + 2 {
        return None;
    }
    let pw = (px1 - px0 + 1) as usize;
    let ph = (py1 - py0 + 1) as usize;

    let mut top_row = vec![[0.0_f32; 3]; pw];
    let mut bot_row = vec![[0.0_f32; 3]; pw];
    let mut left_col = vec![[0.0_f32; 3]; ph];
    let mut right_col = vec![[0.0_f32; 3]; ph];

    let mut samples = Vec::with_capacity((pw + ph) * 6);
    let ty0 = py0.saturating_sub(3).max(2);
    for (i, dst) in top_row.iter_mut().enumerate() {
        let x = px0 + i as u32;
        let mut acc = [0.0_f32; 3];
        let mut n = 0.0_f32;
        for y in ty0..py0 {
            let c = px_rgb(screen_bgra, w, x, y);
            samples.push(c);
            acc[0] += c[0];
            acc[1] += c[1];
            acc[2] += c[2];
            n += 1.0;
        }
        *dst = if n > 0.0 {
            [acc[0] / n, acc[1] / n, acc[2] / n]
        } else {
            px_rgb(screen_bgra, w, x, py0.saturating_sub(1))
        };
    }

    let by1 = (py1 + 3).min(h.saturating_sub(2));
    for (i, dst) in bot_row.iter_mut().enumerate() {
        let x = px0 + i as u32;
        let mut acc = [0.0_f32; 3];
        let mut n = 0.0_f32;
        for y in (py1 + 1)..=by1 {
            let c = px_rgb(screen_bgra, w, x, y);
            samples.push(c);
            acc[0] += c[0];
            acc[1] += c[1];
            acc[2] += c[2];
            n += 1.0;
        }
        *dst = if n > 0.0 {
            [acc[0] / n, acc[1] / n, acc[2] / n]
        } else {
            px_rgb(screen_bgra, w, x, (py1 + 1).min(h - 1))
        };
    }

    let lx0 = px0.saturating_sub(3).max(1);
    for (j, dst) in left_col.iter_mut().enumerate() {
        let y = py0 + j as u32;
        let mut acc = [0.0_f32; 3];
        let mut n = 0.0_f32;
        for x in lx0..px0 {
            let c = px_rgb(screen_bgra, w, x, y);
            samples.push(c);
            acc[0] += c[0];
            acc[1] += c[1];
            acc[2] += c[2];
            n += 1.0;
        }
        *dst = if n > 0.0 {
            [acc[0] / n, acc[1] / n, acc[2] / n]
        } else {
            px_rgb(screen_bgra, w, px0.saturating_sub(1), y)
        };
    }

    let rx1 = (px1 + 3).min(w.saturating_sub(2));
    for (j, dst) in right_col.iter_mut().enumerate() {
        let y = py0 + j as u32;
        let mut acc = [0.0_f32; 3];
        let mut n = 0.0_f32;
        for x in (px1 + 1)..=rx1 {
            let c = px_rgb(screen_bgra, w, x, y);
            samples.push(c);
            acc[0] += c[0];
            acc[1] += c[1];
            acc[2] += c[2];
            n += 1.0;
        }
        *dst = if n > 0.0 {
            [acc[0] / n, acc[1] / n, acc[2] / n]
        } else {
            px_rgb(screen_bgra, w, (px1 + 1).min(w - 1), y)
        };
    }

    if samples.is_empty() {
        return None;
    }
    let inv_n = 1.0 / (samples.len() as f32);
    let mut mean = [0.0_f32; 3];
    for s in &samples {
        mean[0] += s[0];
        mean[1] += s[1];
        mean[2] += s[2];
    }
    mean = [mean[0] * inv_n, mean[1] * inv_n, mean[2] * inv_n];
    let mut var = 0.0_f32;
    for s in &samples {
        for c in 0..3 {
            let d = s[c] - mean[c];
            var += d * d;
        }
    }
    let std_dev = (var * inv_n / 3.0).sqrt();
    if std_dev > 48.0 {
        return None;
    }

    let c00 = [
        (top_row[0][0] + left_col[0][0]) * 0.5,
        (top_row[0][1] + left_col[0][1]) * 0.5,
        (top_row[0][2] + left_col[0][2]) * 0.5,
    ];
    let c10 = [
        (top_row[pw - 1][0] + right_col[0][0]) * 0.5,
        (top_row[pw - 1][1] + right_col[0][1]) * 0.5,
        (top_row[pw - 1][2] + right_col[0][2]) * 0.5,
    ];
    let c01 = [
        (bot_row[0][0] + left_col[ph - 1][0]) * 0.5,
        (bot_row[0][1] + left_col[ph - 1][1]) * 0.5,
        (bot_row[0][2] + left_col[ph - 1][2]) * 0.5,
    ];
    let c11 = [
        (bot_row[pw - 1][0] + right_col[ph - 1][0]) * 0.5,
        (bot_row[pw - 1][1] + right_col[ph - 1][1]) * 0.5,
        (bot_row[pw - 1][2] + right_col[ph - 1][2]) * 0.5,
    ];

    let mut signature = 0xcbf2_9ce4_8422_2325_u64;
    hash_rgb(&mut signature, mean);
    hash_rgb(&mut signature, c00);
    hash_rgb(&mut signature, c10);
    hash_rgb(&mut signature, c01);
    hash_rgb(&mut signature, c11);

    let _ = pill;
    let grain_amp = std_dev.clamp(0.0, 2.5);
    let mut bgra = vec![0_u8; expected];
    // Invisible hit-catcher across the entire button rect (including far-left margin).
    for px in bgra.as_chunks_mut::<4>().0 {
        px[3] = 1;
    }

    let inv_pw = 1.0 / ((pw - 1) as f32);
    let inv_ph = 1.0 / ((ph - 1) as f32);
    let f_span = feather as f32;
    for j in 0..ph {
        let y = py0 + j as u32;
        let v = j as f32 * inv_ph;
        let dy_out = if y < ey0 {
            (ey0 - y) as f32
        } else if y > ey1 {
            (y - ey1) as f32
        } else {
            0.0
        };
        for i in 0..pw {
            let x = px0 + i as u32;
            let u = i as f32 * inv_pw;
            let dx_out = if x < ex0 {
                (ex0 - x) as f32
            } else if x > ex1 {
                (x - ex1) as f32
            } else {
                0.0
            };
            let dist = dx_out.max(dy_out);
            let alpha_f = (1.0 - dist / (f_span + 0.5)).clamp(0.0, 1.0);
            let alpha_smooth = alpha_f * alpha_f * (3.0 - 2.0 * alpha_f);
            let alpha = (alpha_smooth * 255.0).round().clamp(0.0, 255.0) as u32;
            let a_out = alpha.max(1);
            let n = grain(x, y, grain_amp);
            let mut rgb = [0.0_f32; 3];
            for c in 0..3 {
                let horiz = (1.0 - v) * top_row[i][c] + v * bot_row[i][c];
                let vert = (1.0 - u) * left_col[j][c] + u * right_col[j][c];
                let bilin = (1.0 - u) * (1.0 - v) * c00[c]
                    + u * (1.0 - v) * c10[c]
                    + (1.0 - u) * v * c01[c]
                    + u * v * c11[c];
                rgb[c] = (horiz + vert - bilin + n).clamp(0.0, 255.0);
            }
            let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
            bgra[idx] = ((rgb[2] * a_out as f32) / 255.0).round() as u8;
            bgra[idx + 1] = ((rgb[1] * a_out as f32) / 255.0).round() as u8;
            bgra[idx + 2] = ((rgb[0] * a_out as f32) / 255.0).round() as u8;
            bgra[idx + 3] = a_out as u8;
        }
    }

    Some(BackdropPatch {
        width: w,
        height: h,
        signature,
        bgra,
    })
}

/// Premultiplied BGRA `SRC_OVER` compositing of `src` onto `dst`.
pub(crate) fn composite_src_over(dst: &mut [u8], src: &[u8]) {
    for (d, s) in dst
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0)
    {
        let sa = u32::from(s[3]);
        if sa == 0 {
            continue;
        }
        if sa == 255 {
            *d = *s;
            continue;
        }
        let inv = 255 - sa;
        for c in 0..4 {
            d[c] = (u32::from(s[c]) + (u32::from(d[c]) * inv + 127) / 255).min(255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_win11_icon_bbox_and_offset_center() {
        let (w, h) = (83_u32, 72_u32);
        let mut buf = vec![0_u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let inside = (31..=65).contains(&x) && (19..=53).contains(&y);
                let (r, g, b) = if inside { (40, 175, 250) } else { (39, 35, 30) };
                buf[i] = b;
                buf[i + 1] = g;
                buf[i + 2] = r;
                buf[i + 3] = 255;
            }
        }
        let rect = RECT {
            left: 0,
            top: 1528,
            right: 83,
            bottom: 1600,
        };
        let tray = RECT {
            left: 0,
            top: 1528,
            right: 2560,
            bottom: 1600,
        };
        let geom = detect_native_icon_geometry(&buf, w, h, rect, tray);
        assert!((geom.cx - 48.5).abs() < 0.01);
        assert!((geom.cy - 36.5).abs() < 0.01);
        assert!((geom.side - 35.0).abs() < 0.01);
        assert!(geom.erase.0 <= 31 && geom.erase.2 >= 65);
        assert!(geom.erase.1 <= 19 && geom.erase.3 >= 53);
    }

    #[test]
    fn seamless_backdrop_removes_blue_icon_and_matches_gradient() {
        let (w, h) = (83_u32, 72_u32);
        let mut buf = vec![0_u8; (w * h * 4) as usize];
        let grad = |x: u32, y: u32| -> (u8, u8, u8) {
            ((28 + x / 3) as u8, (30 + y / 4) as u8, (34 + x / 4) as u8)
        };
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let inside = (31..=65).contains(&x) && (19..=53).contains(&y);
                let (r, g, b) = if inside { (0, 150, 255) } else { grad(x, y) };
                buf[i] = b;
                buf[i + 1] = g;
                buf[i + 2] = r;
                buf[i + 3] = 255;
            }
        }
        let rect = RECT {
            left: 0,
            top: 1528,
            right: 83,
            bottom: 1600,
        };
        let geom = detect_native_icon_geometry(&buf, w, h, rect, rect);
        let pill = pill_bounds_for(geom, w, h);
        let patch = build_seamless_backdrop(&buf, w, h, geom, pill).expect("patch");
        let center_i = ((36 * w + 48) * 4) as usize;
        let (er, eg, eb) = grad(48, 36);
        assert_eq!(patch.bgra[center_i + 3], 255);
        assert!((i32::from(patch.bgra[center_i + 2]) - i32::from(er)).abs() <= 3);
        assert!((i32::from(patch.bgra[center_i + 1]) - i32::from(eg)).abs() <= 3);
        assert!((i32::from(patch.bgra[center_i]) - i32::from(eb)).abs() <= 3);
        let corner_i = (4 * 4) as usize;
        assert!(patch.bgra[corner_i + 3] <= 1);
    }
}
