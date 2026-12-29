//! Native in-process Win32 `"Start"` child-window subclasser for ExplorerPatcher
//! and classic Windows 10 taskbars.
//!
//! Runs directly on `Shell_TrayWnd`'s UI thread inside `explorer.exe`:
//! - Paints crisp 32-bit premultiplied BGRA icons via `WM_PAINT` / `WM_PRINTCLIENT`
//!   with zero floating overlay window and zero Z-order flashing.
//! - Uses `BitBlt(..., SRCCOPY)` when dimensions match so `alpha = 0` pixels
//!   preserve live DWM taskbar transparency/acrylic without black boxes or ghosting.
//! - Intercepts left-click / `BM_CLICK` / Space / Enter to toggle Bicktop while
//!   leaving right-click (`Win+X`) and ExplorerPatcher menus completely native.
//! - Automatically restores hidden `"Start"` buttons and cleans up on restore or
//!   owner process exit.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BeginPaint,
    BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, EndPaint,
    HDC, HGDIOBJ, InvalidateRect, PAINTSTRUCT, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW,
    RedrawWindow, SRCCOPY, SelectObject,
};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_RETURN,
    VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetClientRect, GetWindowRect,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, SW_SHOW, ShowWindow, WM_CAPTURECHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT, WM_PRINTCLIENT,
};
use windows::core::BOOL;

const CLASSIC_START_SUBCLASS_ID: usize = 0xB1C7_0002;
const BM_CLICK_MSG: u32 = 0x00F5;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const FLAG_CUSTOM_PAINT: u8 = 0x01;
const FLAG_INTERCEPT_CLICK: u8 = 0x02;
const FLAG_OPAQUE_BG: u8 = 0x04;
const MAX_BITMAP_DIM: u32 = 512;

#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(
        hwnd: HWND,
        pfn_subclass: Option<
            unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT,
        >,
        id_subclass: usize,
        ref_data: usize,
    ) -> i32;
    fn RemoveWindowSubclass(
        hwnd: HWND,
        pfn_subclass: Option<
            unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT,
        >,
        id_subclass: usize,
    ) -> i32;
    fn DefSubclassProc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
}

#[link(name = "msimg32")]
unsafe extern "system" {
    fn AlphaBlend(
        hdc_dest: HDC,
        xorigin_dest: i32,
        yorigin_dest: i32,
        w_dest: i32,
        h_dest: i32,
        hdc_src: HDC,
        xorigin_src: i32,
        yorigin_src: i32,
        w_src: i32,
        h_src: i32,
        ftn: BLENDFUNCTION,
    ) -> i32;
}

#[derive(Clone, Copy)]
struct ClassicSlot {
    hwnd: isize,
    hovered: bool,
    pressed: bool,
    tracking_leave: bool,
}

struct ClassicState {
    slots: Vec<ClassicSlot>,
    custom_paint: bool,
    intercept_click: bool,
    opaque_bg: bool,
    bg_rgb: [u8; 3],
    bmp_w: i32,
    bmp_h: i32,
    hbmp_normal: isize,
    hbmp_hover: isize,
    hbmp_press: isize,
}

impl ClassicState {
    fn new() -> Self {
        Self {
            slots: Vec::new(),
            custom_paint: false,
            intercept_click: false,
            opaque_bg: false,
            bg_rgb: [16, 16, 16],
            bmp_w: 0,
            bmp_h: 0,
            hbmp_normal: 0,
            hbmp_hover: 0,
            hbmp_press: 0,
        }
    }
}

static CLASSIC: Mutex<Option<ClassicState>> = Mutex::new(None);

fn with_classic<R>(f: impl FnOnce(&mut ClassicState) -> R) -> Option<R> {
    let mut guard = CLASSIC.lock().ok()?;
    let st = guard.get_or_insert_with(ClassicState::new);
    Some(f(st))
}

fn delete_bitmap(raw: isize) {
    if raw != 0 {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(raw as *mut c_void));
        }
    }
}

fn create_dib_from_bgra(w: i32, h: i32, bgra: &[u8]) -> Option<isize> {
    let expected = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if w <= 0 || h <= 0 || bgra.len() != expected {
        return None;
    }
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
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
    let mut bits: *mut c_void = ptr::null_mut();
    let res = unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) };
    unsafe {
        let _ = DeleteDC(dc);
    }
    let Ok(bmp) = res else {
        return None;
    };
    if bits.is_null() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        return None;
    }
    unsafe {
        ptr::copy_nonoverlapping(bgra.as_ptr(), bits.cast::<u8>(), expected);
    }
    Some(bmp.0 as isize)
}

unsafe extern "system" fn check_xaml_bridge_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let mut buf = [0_u16; 96];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len > 0 {
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if name == "Windows.UI.Composition.DesktopWindowContentBridge" {
            unsafe { *(lparam.0 as *mut bool) = true };
            return BOOL(0);
        }
    }
    BOOL(1)
}

fn tray_has_visible_xaml_bridge(tray: HWND) -> bool {
    let mut found = false;
    unsafe {
        let _ = EnumChildWindows(
            Some(tray),
            Some(check_xaml_bridge_proc),
            LPARAM((&mut found as *mut bool) as isize),
        );
    }
    found
}

struct EnumTraysCtx {
    self_pid: u32,
    self_tid: u32,
    trays: Vec<HWND>,
}

unsafe extern "system" fn enum_trays_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut buf = [0_u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return BOOL(1);
    }
    let name = String::from_utf16_lossy(&buf[..len as usize]);
    if name != "Shell_TrayWnd" && name != "Shell_SecondaryTrayWnd" {
        return BOOL(1);
    }
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumTraysCtx) };
    let mut pid = 0_u32;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == ctx.self_pid && tid == ctx.self_tid {
        ctx.trays.push(hwnd);
    }
    BOOL(1)
}

unsafe extern "system" fn enum_start_children_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut buf = [0_u16; 32];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len > 0 {
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if name.eq_ignore_ascii_case("Start") {
            let mut rc = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok()
                && (rc.right - rc.left) >= 16
                && (rc.bottom - rc.top) >= 16
            {
                let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
                out.push(hwnd);
            }
        }
    }
    BOOL(1)
}

fn find_classic_start_windows_on_current_thread() -> Vec<HWND> {
    let mut ctx = EnumTraysCtx {
        self_pid: unsafe { GetCurrentProcessId() },
        self_tid: unsafe { GetCurrentThreadId() },
        trays: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_trays_proc),
            LPARAM((&mut ctx as *mut EnumTraysCtx) as isize),
        );
    }
    let mut starts = Vec::new();
    for tray in ctx.trays {
        if tray_has_visible_xaml_bridge(tray) {
            continue;
        }
        unsafe {
            let _ = EnumChildWindows(
                Some(tray),
                Some(enum_start_children_proc),
                LPARAM((&mut starts as *mut Vec<HWND>) as isize),
            );
        }
    }
    starts
}

pub(crate) fn has_classic_start_candidate() -> bool {
    !find_classic_start_windows_on_current_thread().is_empty()
}

pub(crate) fn has_slots() -> bool {
    with_classic(|st| !st.slots.is_empty()).unwrap_or(false)
}

pub(crate) fn handle_copydata_command(bytes: &[u8]) -> (u32, bool) {
    if bytes.len() < 24 {
        return (0, false);
    }
    let pid = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let target = i64::from_le_bytes([
        bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11],
    ]);
    let w = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let h = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let flags = bytes[20];
    let bg_rgb = [bytes[21], bytes[22], bytes[23]];
    crate::shell_hook::set_target(pid, target as isize);
    let ok = apply_payload(w, h, flags, bg_rgb, &bytes[24..]);
    (pid, ok)
}

pub(crate) fn apply_payload(
    width: u32,
    height: u32,
    flags: u8,
    bg_rgb: [u8; 3],
    pixel_data: &[u8],
) -> bool {
    let custom_paint = (flags & FLAG_CUSTOM_PAINT) != 0;
    let intercept_click = (flags & FLAG_INTERCEPT_CLICK) != 0;
    let opaque_bg = (flags & FLAG_OPAQUE_BG) != 0;

    let (new_norm, new_hover, new_press, new_w, new_h) = if custom_paint {
        if width == 0 || height == 0 || width > MAX_BITMAP_DIM || height > MAX_BITMAP_DIM {
            return false;
        }
        let Some(stride) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            return false;
        };
        if pixel_data.len() != stride * 3 {
            return false;
        }
        let w = width as i32;
        let h = height as i32;
        let Some(n) = create_dib_from_bgra(w, h, &pixel_data[0..stride]) else {
            return false;
        };
        let Some(hv) = create_dib_from_bgra(w, h, &pixel_data[stride..stride * 2]) else {
            delete_bitmap(n);
            return false;
        };
        let Some(pr) = create_dib_from_bgra(w, h, &pixel_data[stride * 2..stride * 3]) else {
            delete_bitmap(n);
            delete_bitmap(hv);
            return false;
        };
        (n, hv, pr, w, h)
    } else {
        (0, 0, 0, 0, 0)
    };

    let candidates = find_classic_start_windows_on_current_thread();
    let mut to_subclass = Vec::new();
    let mut old_bmps = [0_isize; 3];
    let mut active_hwnds = Vec::new();

    let _ = with_classic(|st| {
        st.slots
            .retain(|s| unsafe { IsWindow(Some(HWND(s.hwnd as *mut c_void))) }.as_bool());
        for hwnd in candidates {
            let raw = hwnd.0 as isize;
            if !st.slots.iter().any(|s| s.hwnd == raw) {
                st.slots.push(ClassicSlot {
                    hwnd: raw,
                    hovered: false,
                    pressed: false,
                    tracking_leave: false,
                });
                to_subclass.push(hwnd);
            }
        }
        old_bmps = [st.hbmp_normal, st.hbmp_hover, st.hbmp_press];
        st.custom_paint = custom_paint;
        st.intercept_click = intercept_click;
        st.opaque_bg = opaque_bg;
        st.bg_rgb = bg_rgb;
        st.bmp_w = new_w;
        st.bmp_h = new_h;
        st.hbmp_normal = new_norm;
        st.hbmp_hover = new_hover;
        st.hbmp_press = new_press;
        active_hwnds = st
            .slots
            .iter()
            .map(|s| HWND(s.hwnd as *mut c_void))
            .collect();
    });

    for raw in old_bmps {
        delete_bitmap(raw);
    }

    let mut failed = Vec::new();
    for hwnd in to_subclass {
        let ok = unsafe {
            SetWindowSubclass(
                hwnd,
                Some(classic_start_subclass_proc),
                CLASSIC_START_SUBCLASS_ID,
                0,
            )
        };
        if ok == 0 {
            failed.push(hwnd.0 as isize);
        }
    }
    if !failed.is_empty() {
        let _ = with_classic(|st| st.slots.retain(|s| !failed.contains(&s.hwnd)));
        active_hwnds.retain(|h| !failed.contains(&(h.0 as isize)));
    }

    for hwnd in &active_hwnds {
        if !unsafe { IsWindowVisible(*hwnd) }.as_bool() {
            unsafe {
                let _ = ShowWindow(*hwnd, SW_SHOW);
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(*hwnd), None, false);
            let _ = RedrawWindow(Some(*hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
        }
    }
    !active_hwnds.is_empty()
}

pub(crate) fn ensure_slots_visible() {
    let hwnds: Vec<HWND> = with_classic(|st| {
        st.slots
            .iter()
            .map(|s| HWND(s.hwnd as *mut c_void))
            .collect()
    })
    .unwrap_or_default();
    for hwnd in hwnds {
        if unsafe { IsWindow(Some(hwnd)) }.as_bool() && !unsafe { IsWindowVisible(hwnd) }.as_bool()
        {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

pub(crate) fn restore_all() {
    let (slots, old_bmps) = with_classic(|st| {
        let taken = std::mem::take(&mut st.slots);
        let bmps = [st.hbmp_normal, st.hbmp_hover, st.hbmp_press];
        st.custom_paint = false;
        st.intercept_click = false;
        st.opaque_bg = false;
        st.bmp_w = 0;
        st.bmp_h = 0;
        st.hbmp_normal = 0;
        st.hbmp_hover = 0;
        st.hbmp_press = 0;
        (taken, bmps)
    })
    .unwrap_or_default();

    for raw in old_bmps {
        delete_bitmap(raw);
    }
    for slot in slots {
        let hwnd = HWND(slot.hwnd as *mut c_void);
        if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            unsafe {
                let _ = RemoveWindowSubclass(
                    hwnd,
                    Some(classic_start_subclass_proc),
                    CLASSIC_START_SUBCLASS_ID,
                );
                if !IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                let _ = InvalidateRect(Some(hwnd), None, true);
                let _ = RedrawWindow(
                    Some(hwnd),
                    None,
                    None,
                    RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW,
                );
            }
        }
    }
}

fn paint_classic_start(hwnd: HWND, hdc: HDC, hovered: bool, pressed: bool) {
    let mut rc = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rc) }.is_err() {
        return;
    }
    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    if cw <= 0 || ch <= 0 {
        return;
    }
    let Some((hbmp, bw, bh, opaque_bg, bg_rgb)) = with_classic(|st| {
        let bmp = if pressed {
            st.hbmp_press
        } else if hovered {
            st.hbmp_hover
        } else {
            st.hbmp_normal
        };
        (bmp, st.bmp_w, st.bmp_h, st.opaque_bg, st.bg_rgb)
    }) else {
        return;
    };
    if hbmp == 0 || bw <= 0 || bh <= 0 {
        return;
    }

    let src_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
    if src_dc.is_invalid() {
        return;
    }
    let prev_src = unsafe { SelectObject(src_dc, HGDIOBJ(hbmp as *mut c_void)) };

    if !opaque_bg && bw == cw && bh == ch {
        // Direct 32-bit copy keeps alpha=0 outside icon/hover for live DWM acrylic/transparency.
        let _ = unsafe { BitBlt(hdc, 0, 0, cw, ch, Some(src_dc), 0, 0, SRCCOPY) };
    } else {
        let tmp_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
        if !tmp_dc.is_invalid() {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: cw,
                    biHeight: -ch,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..BITMAPINFOHEADER::default()
                },
                ..BITMAPINFO::default()
            };
            let mut bits: *mut c_void = ptr::null_mut();
            if let Ok(tmp_bmp) =
                unsafe { CreateDIBSection(Some(tmp_dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
            {
                let prev_tmp = unsafe { SelectObject(tmp_dc, HGDIOBJ(tmp_bmp.0)) };
                if !bits.is_null() {
                    let count = (cw as usize) * (ch as usize);
                    let slice =
                        unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), count * 4) };
                    if opaque_bg {
                        let [r, g, b] = bg_rgb;
                        for px in slice.as_chunks_mut::<4>().0 {
                            px[0] = b;
                            px[1] = g;
                            px[2] = r;
                            px[3] = 255;
                        }
                    } else {
                        slice.fill(0);
                    }
                }
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                unsafe {
                    let _ = AlphaBlend(tmp_dc, 0, 0, cw, ch, src_dc, 0, 0, bw, bh, blend);
                    let _ = BitBlt(hdc, 0, 0, cw, ch, Some(tmp_dc), 0, 0, SRCCOPY);
                    let _ = SelectObject(tmp_dc, prev_tmp);
                    let _ = DeleteObject(HGDIOBJ(tmp_bmp.0));
                }
            }
            unsafe {
                let _ = DeleteDC(tmp_dc);
            }
        }
    }

    unsafe {
        let _ = SelectObject(src_dc, prev_src);
        let _ = DeleteDC(src_dc);
    }
}

unsafe extern "system" fn classic_start_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id_subclass: usize,
    _ref_data: usize,
) -> LRESULT {
    let raw = hwnd.0 as isize;
    if msg == WM_NCDESTROY {
        let _ = with_classic(|st| st.slots.retain(|s| s.hwnd != raw));
        unsafe {
            let _ = RemoveWindowSubclass(
                hwnd,
                Some(classic_start_subclass_proc),
                CLASSIC_START_SUBCLASS_ID,
            );
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
    }

    let (custom_paint, intercept_click, hovered, pressed) = with_classic(|st| {
        let (hv, pr) = st
            .slots
            .iter()
            .find(|s| s.hwnd == raw)
            .map_or((false, false), |s| (s.hovered, s.pressed));
        (st.custom_paint, st.intercept_click, hv, pr)
    })
    .unwrap_or((false, false, false, false));

    match msg {
        WM_ERASEBKGND if custom_paint => LRESULT(1),
        WM_PAINT if custom_paint => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !hdc.is_invalid() {
                paint_classic_start(hwnd, hdc, hovered, pressed);
            }
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_PRINTCLIENT if custom_paint => {
            paint_classic_start(hwnd, HDC(wparam.0 as *mut c_void), hovered, pressed);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (need_track, changed) = with_classic(|st| {
                let Some(slot) = st.slots.iter_mut().find(|s| s.hwnd == raw) else {
                    return (false, false);
                };
                let ch = !slot.hovered;
                slot.hovered = true;
                let tr = !slot.tracking_leave;
                slot.tracking_leave = true;
                (tr, ch)
            })
            .unwrap_or((false, false));
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut tme) };
            }
            if changed && custom_paint {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            if custom_paint {
                return LRESULT(0);
            }
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSELEAVE_MSG => {
            let _ = with_classic(|st| {
                if let Some(slot) = st.slots.iter_mut().find(|s| s.hwnd == raw) {
                    slot.hovered = false;
                    slot.pressed = false;
                    slot.tracking_leave = false;
                }
            });
            if custom_paint {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return LRESULT(0);
            }
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if intercept_click => {
            let _ = with_classic(|st| {
                if let Some(slot) = st.slots.iter_mut().find(|s| s.hwnd == raw) {
                    slot.pressed = true;
                }
            });
            unsafe {
                let _ = SetCapture(hwnd);
                if custom_paint {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if intercept_click => {
            let was_pressed = with_classic(|st| {
                if let Some(slot) = st.slots.iter_mut().find(|s| s.hwnd == raw) {
                    let prev = slot.pressed;
                    slot.pressed = false;
                    prev
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if unsafe { GetCapture() } == hwnd {
                let _ = unsafe { ReleaseCapture() };
            }
            if custom_paint {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut rc = RECT::default();
            if was_pressed
                && unsafe { GetClientRect(hwnd, &mut rc) }.is_ok()
                && x >= rc.left
                && x < rc.right
                && y >= rc.top
                && y < rc.bottom
            {
                crate::shell_hook::trigger_start_toggle();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let changed = with_classic(|st| {
                if let Some(slot) = st.slots.iter_mut().find(|s| s.hwnd == raw) {
                    let prev = slot.pressed;
                    slot.pressed = false;
                    prev
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if changed && custom_paint {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            if custom_paint {
                return LRESULT(0);
            }
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
        BM_CLICK_MSG if intercept_click => {
            crate::shell_hook::trigger_start_toggle();
            LRESULT(0)
        }
        WM_KEYDOWN | WM_KEYUP
            if intercept_click
                && (wparam.0 == usize::from(VK_SPACE.0)
                    || wparam.0 == usize::from(VK_RETURN.0)) =>
        {
            if msg == WM_KEYUP {
                crate::shell_hook::trigger_start_toggle();
            }
            LRESULT(0)
        }
        _ => unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    }
}
