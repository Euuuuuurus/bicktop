//! Non-DRM behind-window live desktop capture via Windows `Magnification.dll`.
//!
//! Uses `MagSetWindowFilterList(..., MW_FILTERMODE_EXCLUDE)` to exclude Bicktop's
//! own HWND without setting any protected-content display affinity flag.
//! As a result, Bicktop remains 100% capturable by screenshot and screen-recording
//! tools (ShadowPlay, OBS, Snipping Tool) and never triggers "protected content".

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HMODULE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_WRITE, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DYNAMIC, ID3D11Device,
    ID3D11DeviceContext, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumWindows, GW_HWNDPREV, GWL_EXSTYLE, GetWindow,
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, LWA_ALPHA, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetLayeredWindowAttributes, SetWindowPos, ShowWindow, WS_CHILD, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};
use windows::core::{BOOL, GUID, s, w};

const MW_FILTERMODE_EXCLUDE: u32 = 0;
const CAPTURE_PAD_PX: i32 = 192;

#[repr(C)]
#[derive(Clone, Copy)]
struct MagImageHeader {
    width: u32,
    height: u32,
    format: GUID,
    stride: u32,
    offset: u32,
    cb_size: usize,
}

type MagImageScalingCallback = unsafe extern "system" fn(
    hwnd: HWND,
    srcdata: *mut c_void,
    srcheader: MagImageHeader,
    destdata: *mut c_void,
    destheader: MagImageHeader,
    unclipped: RECT,
    clipped: RECT,
    dirty: *mut c_void,
) -> i32;

type MagInitFn = unsafe extern "system" fn() -> i32;
type MagUninitFn = unsafe extern "system" fn() -> i32;
type MagSetSourceFn = unsafe extern "system" fn(hwnd: HWND, rect: RECT) -> i32;
type MagSetFilterFn =
    unsafe extern "system" fn(hwnd: HWND, mode: u32, count: i32, list: *const HWND) -> i32;
type MagSetCallbackFn =
    unsafe extern "system" fn(hwnd: HWND, cb: Option<MagImageScalingCallback>) -> i32;

struct MagFrameBuffer {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    received: bool,
}

impl MagFrameBuffer {
    const fn empty() -> Self {
        Self {
            width: 0,
            height: 0,
            pixels: Vec::new(),
            received: false,
        }
    }
}

thread_local! {
    static MAG_FRAME: RefCell<MagFrameBuffer> = const { RefCell::new(MagFrameBuffer::empty()) };
}

unsafe extern "system" fn mag_scaling_callback(
    _hwnd: HWND,
    srcdata: *mut c_void,
    srcheader: MagImageHeader,
    _destdata: *mut c_void,
    _destheader: MagImageHeader,
    _unclipped: RECT,
    _clipped: RECT,
    _dirty: *mut c_void,
) -> i32 {
    if srcdata.is_null() || srcheader.width == 0 || srcheader.height == 0 {
        return 1;
    }
    let row_bytes = match (srcheader.width as usize).checked_mul(4) {
        Some(n) => n,
        None => return 1,
    };
    let stride = srcheader.stride as usize;
    if stride < row_bytes {
        return 1;
    }
    let total = match row_bytes.checked_mul(srcheader.height as usize) {
        Some(n) => n,
        None => return 1,
    };
    let src_base = unsafe { srcdata.cast::<u8>().add(srcheader.offset as usize) };
    MAG_FRAME.with(|slot| {
        let mut buf = slot.borrow_mut();
        buf.pixels.resize(total, 0);
        for y in 0..srcheader.height as usize {
            unsafe {
                ptr::copy_nonoverlapping(
                    src_base.add(y * stride),
                    buf.pixels.as_mut_ptr().add(y * row_bytes),
                    row_bytes,
                );
            }
        }
        buf.width = srcheader.width;
        buf.height = srcheader.height;
        buf.received = true;
    });
    1
}

fn fast_bgra_hash(pixels: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let len = pixels.len();
    if len < 4 {
        return hash;
    }
    let px_count = len / 4;
    let step = (px_count / 256).max(1);
    let mut i = 0;
    while i < px_count {
        let off = i * 4;
        let word = u32::from_ne_bytes([
            pixels[off],
            pixels[off + 1],
            pixels[off + 2],
            pixels[off + 3],
        ]);
        hash ^= u64::from(word);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        i += step;
    }
    hash ^ (len as u64)
}

struct EnumExcludeCtx {
    pid: u32,
    hwnds: Vec<HWND>,
}

unsafe extern "system" fn enum_process_windows(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumExcludeCtx) };
    if unsafe { IsWindowVisible(hwnd).as_bool() } {
        let mut win_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
        }
        if win_pid == ctx.pid {
            ctx.hwnds.push(hwnd);
        }
    }
    BOOL(1)
}

fn collect_process_exclude_hwnds(excluded_hwnd: HWND, host_hwnd: HWND) -> Vec<HWND> {
    let mut ctx = EnumExcludeCtx {
        pid: unsafe { GetCurrentProcessId() },
        hwnds: vec![excluded_hwnd, host_hwnd],
    };
    let _ = unsafe {
        EnumWindows(
            Some(enum_process_windows),
            LPARAM((&mut ctx as *mut EnumExcludeCtx) as isize),
        )
    };
    ctx.hwnds.sort_by_key(|h| h.0 as isize);
    ctx.hwnds.dedup_by_key(|h| h.0 as isize);
    ctx.hwnds
}

pub(super) struct MagBackdropCapturer {
    _module: HMODULE,
    mag_uninit: MagUninitFn,
    mag_set_source: MagSetSourceFn,
    mag_set_filter: MagSetFilterFn,
    mag_set_callback: MagSetCallbackFn,
    excluded_hwnd: HWND,
    host_hwnd: HWND,
    mag_hwnd: HWND,
    last_filter_hwnds: Vec<isize>,
    last_excluded_visible: bool,
    capture_rect: RECT,
    current_size: (i32, i32),
    last_capture_at: Option<Instant>,
    last_hash: u64,
    has_frame: bool,
    active: bool,
}

impl MagBackdropCapturer {
    pub(super) fn new(excluded_hwnd: HWND) -> Result<Self, String> {
        let module = unsafe { LoadLibraryW(w!("Magnification.dll")) }
            .map_err(|e| format!("无法加载 Magnification.dll：{e}"))?;
        let load = |name| {
            unsafe { GetProcAddress(module, name) }
                .ok_or_else(|| "Magnification.dll 缺少必要导出".to_owned())
        };
        let mag_init: MagInitFn = unsafe { std::mem::transmute(load(s!("MagInitialize"))?) };
        let mag_uninit: MagUninitFn = unsafe { std::mem::transmute(load(s!("MagUninitialize"))?) };
        let mag_set_source: MagSetSourceFn =
            unsafe { std::mem::transmute(load(s!("MagSetWindowSource"))?) };
        let mag_set_filter: MagSetFilterFn =
            unsafe { std::mem::transmute(load(s!("MagSetWindowFilterList"))?) };
        let mag_set_callback: MagSetCallbackFn =
            unsafe { std::mem::transmute(load(s!("MagSetImageScalingCallback"))?) };

        if unsafe { mag_init() } == 0 {
            return Err("MagInitialize 失败".to_owned());
        }
        let hinst = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
        let ex_style =
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let host_hwnd = match unsafe {
            CreateWindowExW(
                ex_style,
                w!("Static"),
                w!("BicktopMagHost"),
                WS_POPUP,
                0,
                0,
                64,
                64,
                None,
                None,
                Some(HINSTANCE(hinst.0)),
                None,
            )
        } {
            Ok(h) => h,
            Err(e) => {
                unsafe {
                    let _ = mag_uninit();
                }
                return Err(format!("创建放大镜宿主窗口失败：{e}"));
            }
        };
        let _ = unsafe { SetLayeredWindowAttributes(host_hwnd, COLORREF(0), 0, LWA_ALPHA) };
        let mag_hwnd = match unsafe {
            CreateWindowExW(
                Default::default(),
                w!("Magnifier"),
                w!("BicktopMagChild"),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                64,
                64,
                Some(host_hwnd),
                None,
                Some(HINSTANCE(hinst.0)),
                None,
            )
        } {
            Ok(h) => h,
            Err(e) => {
                unsafe {
                    let _ = DestroyWindow(host_hwnd);
                    let _ = mag_uninit();
                }
                return Err(format!("创建放大镜控件失败：{e}"));
            }
        };
        if unsafe { mag_set_callback(mag_hwnd, Some(mag_scaling_callback)) } == 0 {
            unsafe {
                let _ = DestroyWindow(mag_hwnd);
                let _ = DestroyWindow(host_hwnd);
                let _ = mag_uninit();
            }
            return Err("MagSetImageScalingCallback 注册失败".to_owned());
        }

        let mut capturer = Self {
            _module: module,
            mag_uninit,
            mag_set_source,
            mag_set_filter,
            mag_set_callback,
            excluded_hwnd,
            host_hwnd,
            mag_hwnd,
            last_filter_hwnds: Vec::new(),
            last_excluded_visible: false,
            capture_rect: RECT::default(),
            current_size: (64, 64),
            last_capture_at: None,
            last_hash: 0,
            has_frame: false,
            active: false,
        };
        if !capturer.refresh_exclude_filter() {
            return Err("MagSetWindowFilterList 排除自身窗口失败".to_owned());
        }
        Ok(capturer)
    }

    fn refresh_exclude_filter(&mut self) -> bool {
        let excluded_visible = unsafe { IsWindowVisible(self.excluded_hwnd).as_bool() };
        let list = collect_process_exclude_hwnds(self.excluded_hwnd, self.host_hwnd);
        let raw_keys: Vec<isize> = list.iter().map(|h| h.0 as isize).collect();
        if !self.last_filter_hwnds.is_empty()
            && raw_keys == self.last_filter_hwnds
            && excluded_visible == self.last_excluded_visible
        {
            return true;
        }
        if excluded_visible && !self.last_excluded_visible {
            let _ = unsafe {
                SetWindowPos(
                    self.host_hwnd,
                    Some(self.excluded_hwnd),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
        }
        let ok = unsafe {
            (self.mag_set_filter)(
                self.mag_hwnd,
                MW_FILTERMODE_EXCLUDE,
                list.len() as i32,
                list.as_ptr(),
            )
        } != 0;
        if ok {
            self.last_filter_hwnds = raw_keys;
            self.last_excluded_visible = excluded_visible;
        }
        ok
    }

    fn ensure_z_order_below_excluded(&self) {
        let ex_style = unsafe { GetWindowLongW(self.host_hwnd, GWL_EXSTYLE) } as u32;
        let lost_topmost = (ex_style & WS_EX_TOPMOST.0) == 0;
        let mut above_excluded = false;
        let mut cursor = self.excluded_hwnd;
        for _ in 0..16 {
            let Ok(prev) = (unsafe { GetWindow(cursor, GW_HWNDPREV) }) else {
                break;
            };
            if prev.0.is_null() {
                break;
            }
            if prev == self.host_hwnd {
                above_excluded = true;
                break;
            }
            cursor = prev;
        }
        if lost_topmost || above_excluded {
            let _ = unsafe {
                SetWindowPos(
                    self.host_hwnd,
                    Some(self.excluded_hwnd),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
        }
    }

    pub(super) fn compute_capture_rect(
        hwnd: HWND,
        panel_insets: (i32, i32),
        width: u32,
        height: u32,
    ) -> Option<RECT> {
        let mut win_rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut win_rect) }.is_err() {
            return None;
        }
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { !GetMonitorInfoW(monitor, &mut mi).as_bool() } {
            return None;
        }
        let pl = win_rect.left + panel_insets.0;
        let pt = win_rect.top + panel_insets.1;
        let pr = pl + width as i32;
        let pb = pt + height as i32;
        let m = mi.rcMonitor;
        let left = (pl - CAPTURE_PAD_PX).max(m.left);
        let top = (pt - CAPTURE_PAD_PX).max(m.top);
        let right = (pr + CAPTURE_PAD_PX).min(m.right);
        let bottom = (pb + CAPTURE_PAD_PX).min(m.bottom);
        (right > left && bottom > top).then_some(RECT {
            left,
            top,
            right,
            bottom,
        })
    }

    pub(super) fn capture_region(
        &mut self,
        rect: RECT,
        min_interval_ms: u64,
    ) -> Result<(bool, bool), String> {
        let same_rect = rect.left == self.capture_rect.left
            && rect.top == self.capture_rect.top
            && rect.right == self.capture_rect.right
            && rect.bottom == self.capture_rect.bottom;
        if self.has_frame
            && same_rect
            && self
                .last_capture_at
                .is_some_and(|last| last.elapsed() < Duration::from_millis(min_interval_ms))
        {
            return Ok((true, false));
        }

        let w = (rect.right - rect.left).max(1);
        let h = (rect.bottom - rect.top).max(1);
        if !self.active || self.current_size != (w, h) || !same_rect {
            unsafe {
                let _ = SetWindowPos(
                    self.host_hwnd,
                    Some(self.excluded_hwnd),
                    rect.left,
                    rect.top,
                    w,
                    h,
                    SWP_NOACTIVATE,
                );
                let _ = SetWindowPos(
                    self.mag_hwnd,
                    None,
                    0,
                    0,
                    w,
                    h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                if !self.active {
                    let _ = ShowWindow(self.host_hwnd, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        self.host_hwnd,
                        Some(self.excluded_hwnd),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
            self.last_filter_hwnds.clear();
            self.current_size = (w, h);
            self.capture_rect = rect;
            self.active = true;
        }
        self.ensure_z_order_below_excluded();
        if !self.refresh_exclude_filter() {
            return Err("MagSetWindowFilterList 刷新排除列表失败".to_owned());
        }

        MAG_FRAME.with(|slot| slot.borrow_mut().received = false);
        let ok = unsafe { (self.mag_set_source)(self.mag_hwnd, rect) } != 0;
        self.last_capture_at = Some(Instant::now());
        if !ok {
            return Ok((self.has_frame, false));
        }
        let hash_opt = MAG_FRAME.with(|slot| {
            let buf = slot.borrow();
            buf.received.then(|| fast_bgra_hash(&buf.pixels))
        });
        let Some(hash) = hash_opt else {
            return Ok((self.has_frame, false));
        };
        let changed = !self.has_frame || !same_rect || hash != self.last_hash;
        self.last_hash = hash;
        self.has_frame = true;
        Ok((true, changed))
    }

    pub(super) fn upload_to_d3d(
        &self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        tex_slot: &mut Option<ID3D11Texture2D>,
        srv_slot: &mut Option<ID3D11ShaderResourceView>,
    ) -> Result<(), String> {
        MAG_FRAME.with(|slot| {
            let buf = slot.borrow();
            if !buf.received || buf.width == 0 || buf.height == 0 {
                return Err("放大镜尚未采集到有效帧".to_owned());
            }
            let recreate = tex_slot.as_ref().is_none_or(|tex| {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                unsafe { tex.GetDesc(&mut desc) };
                desc.Width != buf.width || desc.Height != buf.height
            });
            if recreate {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: buf.width,
                    Height: buf.height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    MiscFlags: 0,
                };
                let mut tex = None;
                unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex)) }
                    .map_err(|e| format!("创建桌面动态纹理失败：{e}"))?;
                let tex = tex.ok_or_else(|| "CreateTexture2D 未返回纹理".to_owned())?;
                let mut srv = None;
                unsafe { device.CreateShaderResourceView(&tex, None, Some(&mut srv)) }
                    .map_err(|e| format!("创建桌面 SRV 失败：{e}"))?;
                *tex_slot = Some(tex);
                *srv_slot = srv;
            }
            let Some(tex) = tex_slot.as_ref() else {
                return Err("桌面纹理不可用".to_owned());
            };
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            unsafe { context.Map(tex, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) }
                .map_err(|e| format!("映射桌面纹理失败：{e}"))?;
            let row_bytes = buf.width as usize * 4;
            let pitch = mapped.RowPitch as usize;
            let dst = mapped.pData.cast::<u8>();
            for y in 0..buf.height as usize {
                unsafe {
                    ptr::copy_nonoverlapping(
                        buf.pixels.as_ptr().add(y * row_bytes),
                        dst.add(y * pitch),
                        row_bytes,
                    );
                }
            }
            unsafe { context.Unmap(tex, 0) };
            Ok(())
        })
    }

    pub(super) fn deactivate(&mut self) {
        if self.active {
            let _ = unsafe { ShowWindow(self.host_hwnd, SW_HIDE) };
            self.active = false;
        }
        self.has_frame = false;
        self.last_capture_at = None;
        self.last_hash = 0;
        self.last_filter_hwnds.clear();
        self.last_excluded_visible = false;
        MAG_FRAME.with(|slot| {
            let mut buf = slot.borrow_mut();
            buf.pixels.clear();
            buf.pixels.shrink_to_fit();
            buf.width = 0;
            buf.height = 0;
            buf.received = false;
        });
    }
}

impl Drop for MagBackdropCapturer {
    fn drop(&mut self) {
        self.deactivate();
        unsafe {
            let _ = (self.mag_set_callback)(self.mag_hwnd, None);
            let _ = DestroyWindow(self.mag_hwnd);
            let _ = DestroyWindow(self.host_hwnd);
            let _ = (self.mag_uninit)();
        }
    }
}
