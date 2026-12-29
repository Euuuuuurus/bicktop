//! Lightweight Windows 11 XAML TAP & ExplorerPatcher classic Start DLL (`bicktop_tap.dll`).
//!
//! Loaded into `explorer.exe` via `InitializeXamlDiagnosticsEx` (Win11 XAML) or
//! `WH_CALLWNDPROC` (ExplorerPatcher/Win10 classic `Start` child window).

#![allow(non_snake_case)]

mod classic_start;
mod shell_hook;
mod tree;
mod xaml_abi;

use std::collections::HashSet;
use std::ffi::c_void;
use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicPtr, AtomicU32, Ordering};

use windows::Win32::Foundation::{HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, HWND_MESSAGE, KillTimer, PostMessageW,
    RegisterClassW, SetTimer, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_COPYDATA, WM_DESTROY,
    WM_TIMER, WNDCLASSW,
};
use windows::core::{BOOL, GUID, HRESULT, PCWSTR, w};

use tree::{
    StartSlot, apply_xaml_to_slot, remove_injected_from_slot, scan_root, set_native_icon_visible,
};
use xaml_abi::*;

const CTRL_CLASS: PCWSTR = w!("Bicktop.TaskbarTapCtrl.v8");
const CMD_APPLY_XAML: usize = 1;
const CMD_RESTORE: usize = 2;
const CMD_PING: usize = 3;
const CMD_SET_SHELL_INTERCEPT: usize = 4;
const CMD_PING_SHELL: usize = 5;
const CMD_SET_CLASSIC_START_BITMAP: usize = 6;
const PING_READY_NO_SLOT: isize = 0xB1C7;
const PING_READY_HOOKED: isize = 0xB1C8;
const PING_READY_CLASSIC: isize = 0xB1C9;
const TIMER_WATCHDOG: usize = 1;
const WATCHDOG_INTERVAL_MS: u32 = 2000;
const WM_APP_TAP_RESTORE: u32 = WM_APP + 42;
const DLL_PROCESS_ATTACH: u32 = 1;

static DLL_INSTANCE: AtomicIsize = AtomicIsize::new(0);
static CTRL_HWND: AtomicIsize = AtomicIsize::new(0);
static CLASSIC_HOOK_ATTACHED: AtomicBool = AtomicBool::new(false);

struct TapState {
    slots: Vec<StartSlot>,
    current_xaml: Option<String>,
    owner_pid: u32,
    class_registered: bool,
}

impl TapState {
    fn new() -> Self {
        Self {
            slots: Vec::new(),
            current_xaml: None,
            owner_pid: 0,
            class_registered: false,
        }
    }
}

static STATE: Mutex<Option<TapState>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut TapState) -> R) -> Option<R> {
    let mut guard = STATE.lock().ok()?;
    let st = guard.get_or_insert_with(TapState::new);
    Some(f(st))
}

#[repr(transparent)]
struct SyncVtbl<const N: usize>([*const c_void; N]);
unsafe impl<const N: usize> Sync for SyncVtbl<N> {}

#[repr(C)]
struct StaticCom {
    vtbl: *const *const c_void,
}
unsafe impl Sync for StaticCom {}

// ---------------------------------------------------------------------------
// Per-connection IObjectWithSite + IVisualTreeServiceCallback
// ---------------------------------------------------------------------------

#[repr(C)]
struct TapSite {
    vtbl: *const *const c_void,
    refs: AtomicU32,
    diag: AtomicPtr<c_void>,
    vts: AtomicPtr<c_void>,
    callback: *mut TapCallback,
}

#[repr(C)]
struct TapCallback {
    vtbl: *const *const c_void,
    refs: AtomicU32,
    site: *mut TapSite,
    scanned_roots: Mutex<Option<HashSet<u64>>>,
}

unsafe extern "system" fn cb_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *riid };
    if iid == IID_IUNKNOWN
        || iid == IID_IVISUAL_TREE_SERVICE_CALLBACK
        || iid == IID_IVISUAL_TREE_SERVICE_CALLBACK2
    {
        unsafe {
            cb_add_ref(this);
            *ppv = this;
        }
        return S_OK;
    }
    unsafe { *ppv = ptr::null_mut() };
    E_NOINTERFACE
}

unsafe extern "system" fn cb_add_ref(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let cb = unsafe { &*(this as *const TapCallback) };
    cb.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn cb_release(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let cb = unsafe { &*(this as *const TapCallback) };
    cb.refs.fetch_sub(1, Ordering::AcqRel).saturating_sub(1)
}

unsafe extern "system" fn cb_on_visual_tree_change(
    this: *mut c_void,
    relation: ParentChildRelation,
    element: VisualElement,
    mutation_type: i32,
) -> HRESULT {
    if this.is_null() {
        return S_OK;
    }
    let type_name = unsafe { bstr_to_string(element.element_type) };
    let name = unsafe { bstr_to_string(element.name) };
    unsafe {
        free_bstr(element.element_type);
        free_bstr(element.name);
        free_bstr(element.src_info.file_name);
        free_bstr(element.src_info.hash);
    }
    if mutation_type != MUTATION_ADD || element.handle == 0 {
        return S_OK;
    }
    let cb = unsafe { &*(this as *const TapCallback) };
    if cb.site.is_null() {
        return S_OK;
    }
    let site = unsafe { &*cb.site };
    let diag = site.diag.load(Ordering::Acquire);
    if diag.is_null() {
        return S_OK;
    }

    let is_candidate = type_name.contains("TaskbarFrame")
        || type_name.contains("ExperienceToggleButton")
        || name == "LaunchListButton"
        || name == "StartButton"
        || (type_name.ends_with("RootScrollViewer") && relation.parent != 0);
    if !is_candidate {
        return S_OK;
    }

    let should_scan = cb
        .scanned_roots
        .lock()
        .ok()
        .map(|mut guard| {
            guard
                .get_or_insert_with(HashSet::new)
                .insert(element.handle)
        })
        .unwrap_or(false);
    if should_scan {
        scan_handle_for_start_slots(diag, element.handle);
    }
    S_OK
}

unsafe extern "system" fn cb_on_element_state_changed(
    _this: *mut c_void,
    _element: u64,
    _state: i32,
    _context: *const u16,
) -> HRESULT {
    S_OK
}

static CB_VTBL: SyncVtbl<5> = SyncVtbl([
    cb_qi as *const c_void,
    cb_add_ref as *const c_void,
    cb_release as *const c_void,
    cb_on_visual_tree_change as *const c_void,
    cb_on_element_state_changed as *const c_void,
]);

unsafe extern "system" fn tap_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *riid };
    if iid == IID_IUNKNOWN || iid == IID_IOBJECT_WITH_SITE {
        unsafe {
            tap_add_ref(this);
            *ppv = this;
        }
        return S_OK;
    }
    unsafe { *ppv = ptr::null_mut() };
    E_NOINTERFACE
}

unsafe extern "system" fn tap_add_ref(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let site = unsafe { &*(this as *const TapSite) };
    site.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn tap_release(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let site = unsafe { &*(this as *const TapSite) };
    site.refs.fetch_sub(1, Ordering::AcqRel).saturating_sub(1)
}

unsafe extern "system" fn tap_set_site(this: *mut c_void, punk_site: *mut c_void) -> HRESULT {
    if this.is_null() {
        return E_POINTER;
    }
    let site = unsafe { &*(this as *const TapSite) };
    if punk_site.is_null() {
        let old_vts = site.vts.swap(ptr::null_mut(), Ordering::AcqRel);
        let old_diag = site.diag.swap(ptr::null_mut(), Ordering::AcqRel);
        let ctrl = CTRL_HWND.load(Ordering::Acquire);
        if ctrl != 0 {
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(ctrl as *mut c_void)),
                    WM_APP_TAP_RESTORE,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
        if !old_vts.is_null() {
            if !site.callback.is_null() {
                let _ = unsafe { vts_unadvise(old_vts, site.callback.cast()) };
            }
            unsafe { com_release(old_vts) };
        }
        if !old_diag.is_null() {
            unsafe { com_release(old_diag) };
        }
        return S_OK;
    }

    let Some(diag) = (unsafe { com_query_interface(punk_site, &IID_IXAML_DIAGNOSTICS) }) else {
        return E_NOINTERFACE;
    };
    let vts_opt = (unsafe { com_query_interface(punk_site, &IID_IVISUAL_TREE_SERVICE3) })
        .or_else(|| unsafe { com_query_interface(punk_site, &IID_IVISUAL_TREE_SERVICE) });
    let Some(vts) = vts_opt else {
        unsafe { com_release(diag) };
        return E_NOINTERFACE;
    };

    let prev_vts = site.vts.swap(vts, Ordering::AcqRel);
    let prev_diag = site.diag.swap(diag, Ordering::AcqRel);
    if !prev_vts.is_null() {
        unsafe { com_release(prev_vts) };
    }
    if !prev_diag.is_null() {
        unsafe { com_release(prev_diag) };
    }
    if site.callback.is_null() {
        return E_POINTER;
    }
    // AdviseVisualTreeChange must run on a separate thread after SetSite returns
    // so Windows.UI.Xaml marshals full DesktopWindowXamlSource island enumeration.
    unsafe {
        com_add_ref(vts);
        cb_add_ref(site.callback.cast());
    }
    let vts_addr = vts as usize;
    let cb_addr = site.callback as usize;
    std::thread::spawn(move || {
        let vts_ptr = vts_addr as *mut c_void;
        let cb_ptr = cb_addr as *mut c_void;
        let _ = unsafe { vts_advise(vts_ptr, cb_ptr) };
        unsafe {
            cb_release(cb_ptr);
            com_release(vts_ptr);
        }
    });
    S_OK
}

unsafe extern "system" fn tap_get_site(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if this.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    unsafe { *ppv = ptr::null_mut() };
    let site = unsafe { &*(this as *const TapSite) };
    let diag = site.diag.load(Ordering::Acquire);
    if diag.is_null() {
        return E_NOINTERFACE;
    }
    if let Some(out) = unsafe { com_query_interface(diag, &*riid) } {
        unsafe { *ppv = out };
        S_OK
    } else {
        E_NOINTERFACE
    }
}

static TAP_VTBL: SyncVtbl<5> = SyncVtbl([
    tap_qi as *const c_void,
    tap_add_ref as *const c_void,
    tap_release as *const c_void,
    tap_set_site as *const c_void,
    tap_get_site as *const c_void,
]);

// ---------------------------------------------------------------------------
// IClassFactory singleton
// ---------------------------------------------------------------------------
unsafe extern "system" fn cf_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *riid };
    if iid == IID_IUNKNOWN || iid == IID_ICLASS_FACTORY {
        unsafe { *ppv = this };
        return S_OK;
    }
    unsafe { *ppv = ptr::null_mut() };
    E_NOINTERFACE
}
unsafe extern "system" fn singleton_add_ref(_this: *mut c_void) -> u32 {
    1
}
unsafe extern "system" fn singleton_release(_this: *mut c_void) -> u32 {
    1
}
unsafe extern "system" fn cf_lock_server(_this: *mut c_void, _lock: BOOL) -> HRESULT {
    S_OK
}
unsafe extern "system" fn cf_create_instance(
    _this: *mut c_void,
    outer: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if !outer.is_null() {
        return HRESULT(0x8004_0110_u32 as i32); // CLASS_E_NOAGGREGATION
    }
    let site = Box::into_raw(Box::new(TapSite {
        vtbl: TAP_VTBL.0.as_ptr(),
        refs: AtomicU32::new(1),
        diag: AtomicPtr::new(ptr::null_mut()),
        vts: AtomicPtr::new(ptr::null_mut()),
        callback: ptr::null_mut(),
    }));
    let cb = Box::into_raw(Box::new(TapCallback {
        vtbl: CB_VTBL.0.as_ptr(),
        refs: AtomicU32::new(1),
        site,
        scanned_roots: Mutex::new(None),
    }));
    unsafe { (*site).callback = cb };
    let hr = unsafe { tap_qi(site.cast(), riid, ppv) };
    let _ = unsafe { tap_release(site.cast()) };
    hr
}
static CF_VTBL: SyncVtbl<5> = SyncVtbl([
    cf_qi as *const c_void,
    singleton_add_ref as *const c_void,
    singleton_release as *const c_void,
    cf_create_instance as *const c_void,
    cf_lock_server as *const c_void,
]);
static CF_OBJ: StaticCom = StaticCom {
    vtbl: CF_VTBL.0.as_ptr(),
};

// ---------------------------------------------------------------------------
// Slot registration, apply, restore, and owner PID watchdog
// ---------------------------------------------------------------------------

fn scan_handle_for_start_slots(diag: *mut c_void, root_handle: u64) {
    let found = scan_root(diag, root_handle);
    if found.is_empty() {
        return;
    }
    let mut apply_list: Vec<(StartSlot, String)> = Vec::new();
    let _ = with_state(|st| {
        for slot in found {
            if st
                .slots
                .iter()
                .any(|s| s.icon_identity == slot.icon_identity)
            {
                unsafe {
                    com_release(slot.panel_ptr as *mut c_void);
                    if let Some(b) = slot.border_ptr {
                        com_release(b as *mut c_void);
                    }
                    com_release(slot.icon_ptr as *mut c_void);
                }
                continue;
            }
            st.slots.push(slot);
            if let Some(xaml) = st.current_xaml.clone() {
                apply_list.push((slot, xaml));
            }
        }
    });
    // Create the HWND_MESSAGE control window only once we genuinely hooked StartButton.
    ensure_ctrl_window();

    for (slot, xaml) in apply_list {
        let (new_inj, in_border) = apply_xaml_to_slot(&slot, &xaml);
        let _ = with_state(|st| {
            if let Some(s) = st
                .slots
                .iter_mut()
                .find(|s| s.icon_identity == slot.icon_identity)
            {
                s.injected_ui = new_inj;
                s.injected_in_border = in_border;
            }
        });
    }
}

fn apply_all_slots(owner_pid: u32, xaml: &str) {
    let snapshot = with_state(|st| {
        st.owner_pid = owner_pid;
        st.current_xaml = Some(xaml.to_owned());
        st.slots.clone()
    })
    .unwrap_or_default();
    for slot in snapshot {
        let (new_inj, in_border) = apply_xaml_to_slot(&slot, xaml);
        let _ = with_state(|st| {
            if let Some(s) = st
                .slots
                .iter_mut()
                .find(|s| s.icon_identity == slot.icon_identity)
            {
                s.injected_ui = new_inj;
                s.injected_in_border = in_border;
            }
        });
    }
}

fn restore_icon_slots_only() {
    let snapshot = with_state(|st| {
        st.current_xaml = None;
        let out = st.slots.clone();
        for s in &mut st.slots {
            s.injected_ui = None;
            s.injected_in_border = false;
        }
        out
    })
    .unwrap_or_default();
    for slot in snapshot {
        if let Some(old_ptr) = slot.injected_ui {
            let raw = old_ptr as *mut c_void;
            remove_injected_from_slot(&slot, raw);
            unsafe { com_release(raw) };
        }
        set_native_icon_visible(slot.icon_ptr as *mut c_void, true);
    }
}

fn restore_all_slots() {
    shell_hook::remove_hooks();
    classic_start::restore_all();
    let _ = with_state(|st| {
        st.owner_pid = 0;
    });
    restore_icon_slots_only();
}

// ---------------------------------------------------------------------------
// Hidden HWND_MESSAGE control window on the taskbar XAML UI thread
// ---------------------------------------------------------------------------

fn ensure_ctrl_window() {
    if CTRL_HWND.load(Ordering::Acquire) != 0 {
        return;
    }
    let raw_inst = DLL_INSTANCE.load(Ordering::Acquire);
    let hinst = HINSTANCE(raw_inst as *mut c_void);
    let need_reg = with_state(|st| {
        if st.class_registered {
            false
        } else {
            st.class_registered = true;
            true
        }
    })
    .unwrap_or(false);
    if need_reg {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(ctrl_wnd_proc),
            hInstance: hinst,
            lpszClassName: CTRL_CLASS,
            ..WNDCLASSW::default()
        };
        unsafe { RegisterClassW(&wc) };
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CTRL_CLASS,
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinst),
            None,
        )
    };
    if let Ok(hwnd) = hwnd {
        CTRL_HWND.store(hwnd.0 as isize, Ordering::Release);
        let _ = unsafe { SetTimer(Some(hwnd), TIMER_WATCHDOG, WATCHDOG_INTERVAL_MS, None) };
    }
}

unsafe extern "system" fn ctrl_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COPYDATA => {
            if lparam.0 == 0 {
                return LRESULT(0);
            }
            let cds = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            match cds.dwData {
                CMD_APPLY_XAML => {
                    if cds.lpData.is_null() || cds.cbData < 4 {
                        return LRESULT(0);
                    }
                    let bytes = unsafe {
                        std::slice::from_raw_parts(cds.lpData.cast::<u8>(), cds.cbData as usize)
                    };
                    let pid = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    let Some(xaml_bytes) = bytes.get(4..) else {
                        return LRESULT(0);
                    };
                    if let Ok(xaml) = std::str::from_utf8(xaml_bytes) {
                        apply_all_slots(pid, xaml);
                        return LRESULT(1);
                    }
                    LRESULT(0)
                }
                CMD_RESTORE => {
                    classic_start::restore_all();
                    restore_icon_slots_only();
                    LRESULT(1)
                }
                CMD_PING => {
                    let has_slot = with_state(|st| !st.slots.is_empty()).unwrap_or(false);
                    if has_slot {
                        LRESULT(PING_READY_HOOKED)
                    } else if classic_start::has_slots()
                        || classic_start::has_classic_start_candidate()
                    {
                        LRESULT(PING_READY_CLASSIC)
                    } else {
                        LRESULT(PING_READY_NO_SLOT)
                    }
                }
                CMD_SET_SHELL_INTERCEPT => {
                    if cds.lpData.is_null() || cds.cbData < 14 {
                        return LRESULT(0);
                    }
                    let bytes = unsafe {
                        std::slice::from_raw_parts(cds.lpData.cast::<u8>(), cds.cbData as usize)
                    };
                    let pid = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    let target = i64::from_le_bytes([
                        bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9], bytes[10],
                        bytes[11],
                    ]);
                    let intercept_win = bytes[12] != 0;
                    let intercept_search = bytes[13] != 0;
                    let _ = with_state(|st| {
                        if pid != 0 {
                            st.owner_pid = pid;
                        }
                    });
                    let hinst = HINSTANCE(DLL_INSTANCE.load(Ordering::Acquire) as *mut c_void);
                    shell_hook::set_intercept(
                        hinst,
                        pid,
                        target as isize,
                        intercept_win,
                        intercept_search,
                    );
                    LRESULT(1)
                }
                CMD_PING_SHELL => {
                    let mut bits = shell_hook::status_bits();
                    if with_state(|st| !st.slots.is_empty()).unwrap_or(false) {
                        bits |= 1;
                    }
                    if classic_start::has_slots() {
                        bits |= 1 << 3;
                    }
                    LRESULT(bits)
                }
                CMD_SET_CLASSIC_START_BITMAP => {
                    if cds.lpData.is_null() || cds.cbData < 24 {
                        return LRESULT(0);
                    }
                    let bytes = unsafe {
                        std::slice::from_raw_parts(cds.lpData.cast::<u8>(), cds.cbData as usize)
                    };
                    let (pid, ok) = classic_start::handle_copydata_command(bytes);
                    let _ = with_state(|st| {
                        if pid != 0 {
                            st.owner_pid = pid;
                        }
                    });
                    LRESULT(isize::from(ok))
                }
                _ => LRESULT(0),
            }
        }
        WM_APP_TAP_RESTORE => {
            restore_all_slots();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_WATCHDOG => {
            let (pid, active_slots) = with_state(|st| {
                let slots = if st.current_xaml.is_some() {
                    st.slots.clone()
                } else {
                    Vec::new()
                };
                (st.owner_pid, slots)
            })
            .unwrap_or((0, Vec::new()));
            if pid != 0 && !shell_hook::is_pid_alive(pid) {
                restore_all_slots();
            } else {
                classic_start::ensure_slots_visible();
                for slot in active_slots {
                    // Only hide the native icon when our replacement XAML is actually mounted.
                    if slot.injected_ui.is_some() {
                        set_native_icon_visible(slot.icon_ptr as *mut c_void, false);
                    } else {
                        set_native_icon_visible(slot.icon_ptr as *mut c_void, true);
                    }
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            shell_hook::remove_hooks();
            classic_start::restore_all();
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_WATCHDOG) };
            CTRL_HWND.store(0, Ordering::Release);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// ---------------------------------------------------------------------------
// Standard DLL / COM exports
// ---------------------------------------------------------------------------

/// # Safety
/// Standard Win32 DLL entry point called by the Windows loader.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(
    hinst: HINSTANCE,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        DLL_INSTANCE.store(hinst.0 as isize, Ordering::Release);
        let _ = unsafe { DisableThreadLibraryCalls(HMODULE(hinst.0)) };
    }
    BOOL(1)
}

/// # Safety
/// Standard COM class factory export. Callers must pass valid pointers for
/// `rclsid`, `riid`, and `ppv` (null pointers are rejected with `E_POINTER`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    if unsafe { *rclsid } != CLSID_BICKTOP_TAP {
        unsafe { *ppv = ptr::null_mut() };
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let cf_ptr = (&CF_OBJ as *const StaticCom).cast_mut().cast::<c_void>();
    unsafe { cf_qi(cf_ptr, riid, ppv) }
}

/// # Safety
/// Standard Win32 `WH_CALLWNDPROC` hook used once to bootstrap the control
/// window on `Shell_TrayWnd`'s UI thread inside `explorer.exe`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BicktopClassicHookProc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if CLASSIC_HOOK_ATTACHED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        let mut pinned = HMODULE::default();
        let _ = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                PCWSTR(BicktopClassicHookProc as *const () as *const u16),
                &mut pinned,
            )
        };
        ensure_ctrl_window();
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// # Safety
/// Standard COM unload query export. Always returns `S_FALSE` to keep static
/// vtables mapped while attached to `explorer.exe`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
