//! Raw COM/WinRT ABI definitions for Windows 11 XAML Diagnostics (`xamlOM.h`).
//!
//! All IIDs and vtable slot indices match Windows SDK `10.0.26100.0`.
//! Every helper returns `Result`/`Option`/`HRESULT` and never panics.

#![allow(non_snake_case, dead_code)]

use std::ffi::c_void;
use std::ptr;

use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::core::{GUID, HRESULT, HSTRING};

/// Shared CLSID used by `bicktop.exe` when calling `InitializeXamlDiagnosticsEx`.
pub const CLSID_BICKTOP_TAP: GUID = GUID::from_u128(0x7B51_F2A8_4C3E_49E1_B8C2_9A4E_1D60_F311);

pub const IID_IUNKNOWN: GUID = GUID::from_u128(0x0000_0000_0000_0000_C000_0000_0000_0046);
pub const IID_ICLASS_FACTORY: GUID = GUID::from_u128(0x0000_0001_0000_0000_C000_0000_0000_0046);
pub const IID_IOBJECT_WITH_SITE: GUID = GUID::from_u128(0xFC48_01A3_2BA9_11CF_A229_00AA_003D_7352);

pub const IID_IVISUAL_TREE_SERVICE_CALLBACK: GUID =
    GUID::from_u128(0xAA7A_8931_80E4_4FEC_8F3B_553F_87B4_966E);
pub const IID_IVISUAL_TREE_SERVICE_CALLBACK2: GUID =
    GUID::from_u128(0xBAD9_EB88_AE77_4397_B948_5FA2_DB0A_19EA);
pub const IID_IVISUAL_TREE_SERVICE: GUID =
    GUID::from_u128(0xA593_B11A_D17F_48BB_8F66_8391_0731_C8A5);
pub const IID_IVISUAL_TREE_SERVICE3: GUID =
    GUID::from_u128(0x0E79_C6E0_85A0_4BE8_B41A_655C_F1FD_19BD);
pub const IID_IXAML_DIAGNOSTICS: GUID = GUID::from_u128(0x18C9_E2B6_3F43_4116_9F2B_FF93_5D77_70D2);

pub const IID_IXAML_READER_STATICS: GUID =
    GUID::from_u128(0x9891_C6BD_534F_4955_B85A_8A8D_C0DC_A602);
pub const IID_IAUTOMATION_PROPERTIES_STATICS: GUID =
    GUID::from_u128(0xB618_FD7B_32D0_4970_9C42_7C03_9AC7_BE78);
pub const IID_IDEPENDENCY_OBJECT: GUID = GUID::from_u128(0x5C52_6665_F60E_4912_AF59_5FE0_680F_089D);
pub const IID_IFRAMEWORK_ELEMENT: GUID = GUID::from_u128(0xA391_D09B_4A99_4B7C_9D8D_6FA5_D01F_6FBF);
pub const IID_IVISUAL_TREE_HELPER_STATICS: GUID =
    GUID::from_u128(0xE757_58C4_D25D_4B1D_971F_596F_17F1_2BAA);
pub const IID_IUIELEMENT: GUID = GUID::from_u128(0x676D_0BE9_B65C_41C6_BA40_58CF_87F2_01C1);
pub const IID_IPANEL: GUID = GUID::from_u128(0xA50A_4BBD_8361_469C_90DA_E9A4_0C74_74DF);
pub const IID_IBORDER: GUID = GUID::from_u128(0x797C_4539_45BD_4633_A044_BFB0_2EF5_170F);
pub const IID_IGRID_STATICS: GUID = GUID::from_u128(0x64FE_2E9F_F951_42B6_A9CE_BB17_9AF1_1595);

pub const CLASS_E_CLASSNOTAVAILABLE: HRESULT = HRESULT(0x8004_0111_u32 as i32);
pub const E_NOINTERFACE: HRESULT = HRESULT(0x8000_4002_u32 as i32);
pub const E_POINTER: HRESULT = HRESULT(0x8000_4003_u32 as i32);
pub const S_OK: HRESULT = HRESULT(0);
pub const S_FALSE: HRESULT = HRESULT(1);

pub const VISIBILITY_VISIBLE: i32 = 0;
pub const VISIBILITY_COLLAPSED: i32 = 1;

pub const MUTATION_ADD: i32 = 0;
pub const MUTATION_REMOVE: i32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SourceInfo {
    pub file_name: *mut u16,
    pub line_number: u32,
    pub column_number: u32,
    pub char_position: u32,
    pub hash: *mut u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParentChildRelation {
    pub parent: u64,
    pub child: u64,
    pub child_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VisualElement {
    pub handle: u64,
    pub src_info: SourceInfo,
    pub element_type: *mut u16,
    pub name: *mut u16,
    pub num_children: u32,
}

#[repr(C)]
struct ComHeader {
    vtbl: *const *const c_void,
}

#[inline]
unsafe fn vtbl_slot<T: Copy>(obj: *mut c_void, slot: usize) -> T {
    let header = unsafe { &*(obj as *const ComHeader) };
    let fn_ptr = unsafe { *header.vtbl.add(slot) };
    unsafe { std::mem::transmute_copy(&fn_ptr) }
}

pub unsafe fn com_query_interface(obj: *mut c_void, iid: &GUID) -> Option<*mut c_void> {
    if obj.is_null() {
        return None;
    }
    type QiFn = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    let qi: QiFn = unsafe { vtbl_slot(obj, 0) };
    let mut out = ptr::null_mut();
    let hr = unsafe { qi(obj, iid, &mut out) };
    if hr.is_ok() && !out.is_null() {
        Some(out)
    } else {
        None
    }
}

pub unsafe fn com_release(obj: *mut c_void) {
    if obj.is_null() {
        return;
    }
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
    let release: ReleaseFn = unsafe { vtbl_slot(obj, 2) };
    let _ = unsafe { release(obj) };
}

pub unsafe fn com_add_ref(obj: *mut c_void) {
    if obj.is_null() {
        return;
    }
    type AddRefFn = unsafe extern "system" fn(*mut c_void) -> u32;
    let add_ref: AddRefFn = unsafe { vtbl_slot(obj, 1) };
    let _ = unsafe { add_ref(obj) };
}

/// Calls `IVisualTreeService::AdviseVisualTreeChange` (slot 3).
pub unsafe fn vts_advise(vts: *mut c_void, callback: *mut c_void) -> HRESULT {
    if vts.is_null() || callback.is_null() {
        return E_POINTER;
    }
    type AdviseFn = unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT;
    let f: AdviseFn = unsafe { vtbl_slot(vts, 3) };
    unsafe { f(vts, callback) }
}

/// Calls `IVisualTreeService::UnadviseVisualTreeChange` (slot 4).
pub unsafe fn vts_unadvise(vts: *mut c_void, callback: *mut c_void) -> HRESULT {
    if vts.is_null() || callback.is_null() {
        return E_POINTER;
    }
    type UnadviseFn = unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT;
    let f: UnadviseFn = unsafe { vtbl_slot(vts, 4) };
    unsafe { f(vts, callback) }
}

/// Calls `IXamlDiagnostics::HitTest` (slot 8) and returns matching instance handles.
pub unsafe fn diag_hit_test(diag: *mut c_void, rect: windows::Win32::Foundation::RECT) -> Vec<u64> {
    if diag.is_null() {
        return Vec::new();
    }
    type HitTestFn = unsafe extern "system" fn(
        *mut c_void,
        windows::Win32::Foundation::RECT,
        *mut u32,
        *mut *mut u64,
    ) -> HRESULT;
    let f: HitTestFn = unsafe { vtbl_slot(diag, 8) };
    let mut count = 0_u32;
    let mut handles: *mut u64 = ptr::null_mut();
    let hr = unsafe { f(diag, rect, &mut count, &mut handles) };
    let mut out = Vec::new();
    if hr.is_ok() && !handles.is_null() && count > 0 {
        let len = (count as usize).min(256);
        let slice = unsafe { std::slice::from_raw_parts(handles, len) };
        out.extend_from_slice(slice);
    }
    if !handles.is_null() {
        unsafe {
            windows::Win32::System::Com::CoTaskMemFree(Some(handles.cast()));
        }
    }
    out
}

/// Calls `IVisualTreeHelperStatics::GetParent` (slot 12). Caller owns returned ref.
pub unsafe fn vth_get_parent(vth: *mut c_void, dep: *mut c_void) -> Option<*mut c_void> {
    if vth.is_null() || dep.is_null() {
        return None;
    }
    type ParentFn =
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
    let f: ParentFn = unsafe { vtbl_slot(vth, 12) };
    let mut out = ptr::null_mut();
    let hr = unsafe { f(vth, dep, &mut out) };
    if hr.is_ok() && !out.is_null() {
        Some(out)
    } else {
        None
    }
}

/// Calls `IXamlDiagnostics::GetIInspectableFromHandle` (slot 6).
pub unsafe fn diag_get_inspectable(diag: *mut c_void, handle: u64) -> Option<*mut c_void> {
    if diag.is_null() || handle == 0 {
        return None;
    }
    type GetFn = unsafe extern "system" fn(*mut c_void, u64, *mut *mut c_void) -> HRESULT;
    let f: GetFn = unsafe { vtbl_slot(diag, 6) };
    let mut out = ptr::null_mut();
    let hr = unsafe { f(diag, handle, &mut out) };
    if hr.is_ok() && !out.is_null() {
        Some(out)
    } else {
        None
    }
}

/// Calls `IInspectable::GetRuntimeClassName` (slot 4).
pub unsafe fn inspectable_class_name(insp: *mut c_void) -> String {
    if insp.is_null() {
        return String::new();
    }
    type GetNameFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
    let f: GetNameFn = unsafe { vtbl_slot(insp, 4) };
    let mut raw_hstr = ptr::null_mut();
    let hr = unsafe { f(insp, &mut raw_hstr) };
    if hr.is_err() || raw_hstr.is_null() {
        return String::new();
    }
    let hstr: HSTRING = unsafe { std::mem::transmute(raw_hstr) };
    hstr.to_string_lossy()
}

/// Calls `IFrameworkElement::get_Name` (slot 33).
pub unsafe fn framework_element_name(insp: *mut c_void) -> String {
    let Some(fe) = (unsafe { com_query_interface(insp, &IID_IFRAMEWORK_ELEMENT) }) else {
        return String::new();
    };
    type GetNameFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
    let f: GetNameFn = unsafe { vtbl_slot(fe, 33) };
    let mut raw_hstr = ptr::null_mut();
    let hr = unsafe { f(fe, &mut raw_hstr) };
    unsafe { com_release(fe) };
    if hr.is_err() || raw_hstr.is_null() {
        return String::new();
    }
    let hstr: HSTRING = unsafe { std::mem::transmute(raw_hstr) };
    hstr.to_string_lossy()
}

/// Gets the `IVisualTreeHelperStatics` singleton (caller must release).
pub unsafe fn get_visual_tree_helper() -> Option<*mut c_void> {
    let class_id = HSTRING::from("Windows.UI.Xaml.Media.VisualTreeHelper");
    let factory: windows_core::IInspectable = unsafe { RoGetActivationFactory(&class_id) }.ok()?;
    let factory_raw = unsafe { std::mem::transmute_copy::<_, *mut c_void>(&factory) };
    unsafe { com_query_interface(factory_raw, &IID_IVISUAL_TREE_HELPER_STATICS) }
}

/// Calls `IVisualTreeHelperStatics::GetChildrenCount` (slot 11).
pub unsafe fn vth_children_count(vth: *mut c_void, dep: *mut c_void) -> i32 {
    if vth.is_null() || dep.is_null() {
        return 0;
    }
    type CountFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i32) -> HRESULT;
    let f: CountFn = unsafe { vtbl_slot(vth, 11) };
    let mut count = 0_i32;
    let hr = unsafe { f(vth, dep, &mut count) };
    if hr.is_ok() && count > 0 { count } else { 0 }
}

/// Calls `IVisualTreeHelperStatics::GetChild` (slot 10). Caller owns returned ref.
pub unsafe fn vth_get_child(vth: *mut c_void, dep: *mut c_void, index: i32) -> Option<*mut c_void> {
    if vth.is_null() || dep.is_null() {
        return None;
    }
    type ChildFn =
        unsafe extern "system" fn(*mut c_void, *mut c_void, i32, *mut *mut c_void) -> HRESULT;
    let f: ChildFn = unsafe { vtbl_slot(vth, 10) };
    let mut out = ptr::null_mut();
    let hr = unsafe { f(vth, dep, index, &mut out) };
    if hr.is_ok() && !out.is_null() {
        Some(out)
    } else {
        None
    }
}

/// Calls `IUIElement::get_Opacity` (slot 9).
pub unsafe fn ui_get_opacity(ui: *mut c_void) -> f64 {
    if ui.is_null() {
        return 0.0;
    }
    type GetOpacityFn = unsafe extern "system" fn(*mut c_void, *mut f64) -> HRESULT;
    let f: GetOpacityFn = unsafe { vtbl_slot(ui, 9) };
    let mut out = 0.0_f64;
    if unsafe { f(ui, &mut out) }.is_ok() {
        out
    } else {
        0.0
    }
}

/// Calls `IUIElement::put_Opacity` (slot 10).
pub unsafe fn ui_put_opacity(ui: *mut c_void, opacity: f64) -> HRESULT {
    if ui.is_null() {
        return E_POINTER;
    }
    type PutOpacityFn = unsafe extern "system" fn(*mut c_void, f64) -> HRESULT;
    let f: PutOpacityFn = unsafe { vtbl_slot(ui, 10) };
    unsafe { f(ui, opacity) }
}

/// Calls `IUIElement::get_Visibility` (slot 21).
pub unsafe fn ui_get_visibility(ui: *mut c_void) -> i32 {
    if ui.is_null() {
        return VISIBILITY_COLLAPSED;
    }
    type GetVisFn = unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT;
    let f: GetVisFn = unsafe { vtbl_slot(ui, 21) };
    let mut out = VISIBILITY_COLLAPSED;
    if unsafe { f(ui, &mut out) }.is_ok() {
        out
    } else {
        VISIBILITY_COLLAPSED
    }
}

/// Calls `IUIElement::put_Visibility` (slot 22).
pub unsafe fn ui_put_visibility(ui: *mut c_void, visibility: i32) -> HRESULT {
    if ui.is_null() {
        return E_POINTER;
    }
    type PutVisFn = unsafe extern "system" fn(*mut c_void, i32) -> HRESULT;
    let f: PutVisFn = unsafe { vtbl_slot(ui, 22) };
    unsafe { f(ui, visibility) }
}

/// Calls `IUIElement::InvalidateMeasure` (99), `InvalidateArrange` (100), `UpdateLayout` (101).
pub unsafe fn ui_update_layout(ui: *mut c_void) {
    if ui.is_null() {
        return;
    }
    type VoidFn = unsafe extern "system" fn(*mut c_void) -> HRESULT;
    let inv_measure: VoidFn = unsafe { vtbl_slot(ui, 99) };
    let inv_arrange: VoidFn = unsafe { vtbl_slot(ui, 100) };
    let update: VoidFn = unsafe { vtbl_slot(ui, 101) };
    let _ = unsafe { inv_measure(ui) };
    let _ = unsafe { inv_arrange(ui) };
    let _ = unsafe { update(ui) };
}

/// Calls `IFrameworkElement::get_ActualWidth` (13) and `get_ActualHeight` (14).
pub unsafe fn fe_actual_size(insp: *mut c_void) -> (f64, f64) {
    let Some(fe) = (unsafe { com_query_interface(insp, &IID_IFRAMEWORK_ELEMENT) }) else {
        return (0.0, 0.0);
    };
    type GetF64Fn = unsafe extern "system" fn(*mut c_void, *mut f64) -> HRESULT;
    let gw: GetF64Fn = unsafe { vtbl_slot(fe, 13) };
    let gh: GetF64Fn = unsafe { vtbl_slot(fe, 14) };
    let mut w = 0.0_f64;
    let mut h = 0.0_f64;
    let _ = unsafe { gw(fe, &mut w) };
    let _ = unsafe { gh(fe, &mut h) };
    unsafe { com_release(fe) };
    (w, h)
}

/// Copies `Grid.Row`, `Grid.Column`, `Grid.RowSpan`, `Grid.ColumnSpan` from `src` to `dst`.
pub unsafe fn grid_copy_cell_position(src_insp: *mut c_void, dst_insp: *mut c_void) {
    let Some(src_fe) = (unsafe { com_query_interface(src_insp, &IID_IFRAMEWORK_ELEMENT) }) else {
        return;
    };
    let Some(dst_fe) = (unsafe { com_query_interface(dst_insp, &IID_IFRAMEWORK_ELEMENT) }) else {
        unsafe { com_release(src_fe) };
        return;
    };
    let class_id = HSTRING::from("Windows.UI.Xaml.Controls.Grid");
    let Ok(factory): Result<windows_core::IInspectable, _> =
        (unsafe { RoGetActivationFactory(&class_id) })
    else {
        unsafe {
            com_release(dst_fe);
            com_release(src_fe);
        }
        return;
    };
    let factory_raw = unsafe { std::mem::transmute_copy::<_, *mut c_void>(&factory) };
    if let Some(statics) = unsafe { com_query_interface(factory_raw, &IID_IGRID_STATICS) } {
        type GetI32Fn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i32) -> HRESULT;
        type SetI32Fn = unsafe extern "system" fn(*mut c_void, *mut c_void, i32) -> HRESULT;
        let get_row: GetI32Fn = unsafe { vtbl_slot(statics, 7) };
        let set_row: SetI32Fn = unsafe { vtbl_slot(statics, 8) };
        let get_col: GetI32Fn = unsafe { vtbl_slot(statics, 10) };
        let set_col: SetI32Fn = unsafe { vtbl_slot(statics, 11) };
        let get_rspan: GetI32Fn = unsafe { vtbl_slot(statics, 13) };
        let set_rspan: SetI32Fn = unsafe { vtbl_slot(statics, 14) };
        let get_cspan: GetI32Fn = unsafe { vtbl_slot(statics, 16) };
        let set_cspan: SetI32Fn = unsafe { vtbl_slot(statics, 17) };
        let mut val = 0_i32;
        if unsafe { get_row(statics, src_fe, &mut val) }.is_ok() {
            let _ = unsafe { set_row(statics, dst_fe, val) };
        }
        val = 0;
        if unsafe { get_col(statics, src_fe, &mut val) }.is_ok() {
            let _ = unsafe { set_col(statics, dst_fe, val) };
        }
        val = 1;
        if unsafe { get_rspan(statics, src_fe, &mut val) }.is_ok() && val > 1 {
            let _ = unsafe { set_rspan(statics, dst_fe, val) };
        }
        val = 1;
        if unsafe { get_cspan(statics, src_fe, &mut val) }.is_ok() && val > 1 {
            let _ = unsafe { set_cspan(statics, dst_fe, val) };
        }
        unsafe { com_release(statics) };
    }
    unsafe {
        com_release(dst_fe);
        com_release(src_fe);
    }
}

/// Calls `IPanel::get_Children` (slot 6) -> returns `IVector<UIElement>`.
pub unsafe fn panel_get_children(panel: *mut c_void) -> Option<*mut c_void> {
    if panel.is_null() {
        return None;
    }
    type GetChildrenFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
    let f: GetChildrenFn = unsafe { vtbl_slot(panel, 6) };
    let mut out = ptr::null_mut();
    let hr = unsafe { f(panel, &mut out) };
    if hr.is_ok() && !out.is_null() {
        Some(out)
    } else {
        None
    }
}

/// Calls `IBorder::get_Child` (slot 16). Caller owns returned ref.
pub unsafe fn border_get_child(border: *mut c_void) -> Option<*mut c_void> {
    if border.is_null() {
        return None;
    }
    type GetChildFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
    let f: GetChildFn = unsafe { vtbl_slot(border, 16) };
    let mut out = ptr::null_mut();
    let hr = unsafe { f(border, &mut out) };
    if hr.is_ok() && !out.is_null() {
        Some(out)
    } else {
        None
    }
}

/// Calls `IBorder::put_Child` (slot 17). Pass `ptr::null_mut()` to clear.
pub unsafe fn border_put_child(border: *mut c_void, child: *mut c_void) -> HRESULT {
    if border.is_null() {
        return E_POINTER;
    }
    type PutChildFn = unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT;
    let f: PutChildFn = unsafe { vtbl_slot(border, 17) };
    unsafe { f(border, child) }
}

/// Calls `IVector<UIElement>::Append` (slot 13).
pub unsafe fn vec_append(vec: *mut c_void, elem: *mut c_void) -> HRESULT {
    if vec.is_null() || elem.is_null() {
        return E_POINTER;
    }
    type AppendFn = unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT;
    let f: AppendFn = unsafe { vtbl_slot(vec, 13) };
    unsafe { f(vec, elem) }
}

/// Calls `IVector<UIElement>::IndexOf` (slot 9) + `RemoveAt` (slot 12).
pub unsafe fn vec_remove_item(vec: *mut c_void, elem: *mut c_void) -> bool {
    if vec.is_null() || elem.is_null() {
        return false;
    }
    type IndexOfFn =
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32, *mut bool) -> HRESULT;
    type RemoveAtFn = unsafe extern "system" fn(*mut c_void, u32) -> HRESULT;
    let index_of: IndexOfFn = unsafe { vtbl_slot(vec, 9) };
    let mut index = 0_u32;
    let mut found = false;
    let hr = unsafe { index_of(vec, elem, &mut index, &mut found) };
    if hr.is_ok() && found {
        let remove_at: RemoveAtFn = unsafe { vtbl_slot(vec, 12) };
        return unsafe { remove_at(vec, index) }.is_ok();
    }
    false
}

/// Queries `AutomationProperties.GetAutomationId` on an `IDependencyObject`.
pub unsafe fn get_automation_id(dep_obj: *mut c_void) -> Option<String> {
    if dep_obj.is_null() {
        return None;
    }
    let class_id = HSTRING::from("Windows.UI.Xaml.Automation.AutomationProperties");
    let factory: windows_core::IInspectable = unsafe { RoGetActivationFactory(&class_id) }.ok()?;
    let factory_raw = unsafe { std::mem::transmute_copy::<_, *mut c_void>(&factory) };
    let statics = unsafe { com_query_interface(factory_raw, &IID_IAUTOMATION_PROPERTIES_STATICS) }?;
    type GetIdFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
    let f: GetIdFn = unsafe { vtbl_slot(statics, 13) };
    let mut raw_hstr = ptr::null_mut();
    let hr = unsafe { f(statics, dep_obj, &mut raw_hstr) };
    unsafe { com_release(statics) };
    if hr.is_err() || raw_hstr.is_null() {
        return None;
    }
    let hstr: HSTRING = unsafe { std::mem::transmute(raw_hstr) };
    let text = hstr.to_string_lossy();
    if text.is_empty() { None } else { Some(text) }
}

/// Calls `XamlReader.Load(xaml)` and returns a new `IUIElement` reference (caller owns ref).
pub unsafe fn xaml_reader_load(xaml: &str) -> Option<*mut c_void> {
    let class_id = HSTRING::from("Windows.UI.Xaml.Markup.XamlReader");
    let factory: windows_core::IInspectable = unsafe { RoGetActivationFactory(&class_id) }.ok()?;
    let factory_raw = unsafe { std::mem::transmute_copy::<_, *mut c_void>(&factory) };
    let statics = unsafe { com_query_interface(factory_raw, &IID_IXAML_READER_STATICS) }?;
    let hstr = HSTRING::from(xaml);
    let raw_hstr = unsafe { std::mem::transmute_copy::<_, *mut c_void>(&hstr) };
    type LoadFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
    let load: LoadFn = unsafe { vtbl_slot(statics, 6) };
    let mut obj = ptr::null_mut();
    let hr = unsafe { load(statics, raw_hstr, &mut obj) };
    unsafe { com_release(statics) };
    if hr.is_err() || obj.is_null() {
        return None;
    }
    let ui = unsafe { com_query_interface(obj, &IID_IUIELEMENT) };
    unsafe { com_release(obj) };
    ui
}

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysFreeString(bstr: *mut u16);
}

/// Frees a BSTR owned by the caller (e.g., strings delivered to `OnVisualTreeChange`).
pub unsafe fn free_bstr(bstr: *mut u16) {
    if !bstr.is_null() {
        unsafe { SysFreeString(bstr) };
    }
}

/// Reads a potentially null BSTR without freeing it.
pub unsafe fn bstr_to_string(bstr: *mut u16) -> String {
    if bstr.is_null() {
        return String::new();
    }
    // BSTR stores its byte length in the u32 right before the UTF-16 buffer.
    let byte_len = unsafe { *(bstr.cast::<u8>().sub(4) as *const u32) };
    let units = (byte_len / 2).min(512) as usize;
    if units == 0 {
        return String::new();
    }
    let slice = unsafe { std::slice::from_raw_parts(bstr, units) };
    String::from_utf16_lossy(slice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn xaml_om_struct_sizes_match_x64_abi() {
        if cfg!(target_pointer_width = "64") {
            assert_eq!(size_of::<SourceInfo>(), 32);
            assert_eq!(size_of::<ParentChildRelation>(), 24);
            assert_eq!(size_of::<VisualElement>(), 64);
        }
    }
}
