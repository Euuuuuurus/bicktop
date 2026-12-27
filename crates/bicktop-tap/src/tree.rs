//! Direct `VisualTreeHelper` traversal and XAML slot mutation for `bicktop_tap`.

use std::ffi::c_void;
use std::ptr;

use crate::xaml_abi::*;

#[derive(Clone, Copy)]
pub(crate) struct StartSlot {
    /// COM `IUnknown*` identity pointer for deduplication (not owned).
    pub icon_identity: usize,
    /// Owned `IPanel*` (`AddRef`'d) — immediate panel hosting `Icon`.
    pub panel_ptr: usize,
    /// Optional owned `IBorder*` for sibling `Border#BackgroundElement` only
    /// when it is empty, visible, and fully opaque (`Opacity >= 0.99`).
    pub border_ptr: Option<usize>,
    /// Owned `IUIElement*` (`AddRef`'d).
    pub icon_ptr: usize,
    /// Owned injected `IUIElement*` (`AddRef`'d).
    pub injected_ui: Option<usize>,
    /// Whether `injected_ui` was placed inside `border_ptr` (true) or `panel_ptr` (false).
    pub injected_in_border: bool,
}

/// Scans the visual subtree rooted at `root_handle` for StartButton icon slots.
pub(crate) fn scan_root(diag: *mut c_void, root_handle: u64) -> Vec<StartSlot> {
    let Some(insp) = (unsafe { diag_get_inspectable(diag, root_handle) }) else {
        return Vec::new();
    };
    let Some(vth) = (unsafe { get_visual_tree_helper() }) else {
        unsafe { com_release(insp) };
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut budget = 6_000_u32;
    walk_subtree(
        vth,
        insp,
        false,
        ptr::null_mut(),
        ptr::null_mut(),
        0,
        &mut budget,
        &mut found,
    );
    unsafe { com_release(vth) };
    unsafe { com_release(insp) };
    found
}

fn try_capture_opaque_border(insp: *mut c_void) -> Option<*mut c_void> {
    let border = unsafe { com_query_interface(insp, &IID_IBORDER) }?;
    if let Some(existing) = unsafe { border_get_child(border) } {
        unsafe {
            com_release(existing);
            com_release(border);
        }
        return None;
    }
    let Some(ui) = (unsafe { com_query_interface(insp, &IID_IUIELEMENT) }) else {
        unsafe { com_release(border) };
        return None;
    };
    let vis = unsafe { ui_get_visibility(ui) };
    let opacity = unsafe { ui_get_opacity(ui) };
    unsafe { com_release(ui) };
    // Never place our icon inside a faded hover-pill Border (Opacity 0 in Normal state).
    if vis == VISIBILITY_VISIBLE && opacity >= 0.99 {
        Some(border)
    } else {
        unsafe { com_release(border) };
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_subtree(
    vth: *mut c_void,
    insp: *mut c_void,
    inside_start: bool,
    current_panel: *mut c_void,
    current_border: *mut c_void,
    depth: u32,
    budget: &mut u32,
    found: &mut Vec<StartSlot>,
) {
    if depth > 48 || *budget == 0 || insp.is_null() {
        return;
    }
    *budget -= 1;

    let class_name = unsafe { inspectable_class_name(insp) };
    let name = unsafe { framework_element_name(insp) };
    let mut now_inside_start = inside_start;

    if !now_inside_start
        && (class_name.contains("ExperienceToggleButton")
            || name == "LaunchListButton"
            || name == "StartButton")
    {
        let dep = unsafe { com_query_interface(insp, &IID_IDEPENDENCY_OBJECT) };
        let auto_id = dep.and_then(|d| {
            let id = unsafe { get_automation_id(d) };
            unsafe { com_release(d) };
            id
        });
        if auto_id.as_deref() == Some("StartButton") || name == "StartButton" {
            now_inside_start = true;
        }
    }

    let mut owned_panel = ptr::null_mut();
    let mut next_panel = current_panel;
    let mut owned_border = ptr::null_mut();
    let mut next_border = current_border;

    if now_inside_start {
        if let Some(panel) = unsafe { com_query_interface(insp, &IID_IPANEL) } {
            owned_panel = panel;
            next_panel = panel;
        }
        if name == "BackgroundElement"
            && let Some(border) = try_capture_opaque_border(insp)
        {
            owned_border = border;
            next_border = border;
        }
        let is_icon = name == "Icon" || class_name.contains("AnimatedVisualPlayer");
        if is_icon && !next_panel.is_null() {
            if let Some(icon_ui) = unsafe { com_query_interface(insp, &IID_IUIELEMENT) } {
                let ident = unsafe { com_query_interface(insp, &IID_IUNKNOWN) }.map_or(
                    icon_ui as usize,
                    |u| {
                        let raw = u as usize;
                        unsafe { com_release(u) };
                        raw
                    },
                );
                unsafe { com_add_ref(next_panel) };
                let border_ptr = if !next_border.is_null() {
                    unsafe { com_add_ref(next_border) };
                    Some(next_border as usize)
                } else {
                    None
                };
                found.push(StartSlot {
                    icon_identity: ident,
                    panel_ptr: next_panel as usize,
                    border_ptr,
                    icon_ptr: icon_ui as usize,
                    injected_ui: None,
                    injected_in_border: false,
                });
            }
            if !owned_border.is_null() {
                unsafe { com_release(owned_border) };
            }
            if !owned_panel.is_null() {
                unsafe { com_release(owned_panel) };
            }
            return;
        }
    }

    if let Some(dep) = unsafe { com_query_interface(insp, &IID_IDEPENDENCY_OBJECT) } {
        let count = unsafe { vth_children_count(vth, dep) };
        let child_limit = count.min(96);
        // Track a sibling opaque BackgroundElement when scanning a panel inside StartButton.
        let mut sibling_border: *mut c_void = ptr::null_mut();
        if now_inside_start && !owned_panel.is_null() {
            for i in 0..child_limit {
                if let Some(child) = unsafe { vth_get_child(vth, dep, i) } {
                    let cname = unsafe { framework_element_name(child) };
                    if cname == "BackgroundElement"
                        && let Some(border) = try_capture_opaque_border(child)
                    {
                        sibling_border = border;
                        unsafe { com_release(child) };
                        break;
                    }
                    unsafe { com_release(child) };
                }
            }
        }
        let pass_border = if !sibling_border.is_null() {
            sibling_border
        } else {
            next_border
        };
        for i in 0..child_limit {
            if *budget == 0 {
                break;
            }
            if let Some(child) = unsafe { vth_get_child(vth, dep, i) } {
                walk_subtree(
                    vth,
                    child,
                    now_inside_start,
                    next_panel,
                    pass_border,
                    depth + 1,
                    budget,
                    found,
                );
                unsafe { com_release(child) };
            }
        }
        if !sibling_border.is_null() {
            unsafe { com_release(sibling_border) };
        }
        unsafe { com_release(dep) };
    }

    if !owned_border.is_null() {
        unsafe { com_release(owned_border) };
    }
    if !owned_panel.is_null() {
        unsafe { com_release(owned_panel) };
    }
}

pub(crate) fn remove_injected_from_slot(slot: &StartSlot, injected: *mut c_void) {
    if slot.injected_in_border
        && let Some(border) = slot.border_ptr
    {
        let _ = unsafe { border_put_child(border as *mut c_void, ptr::null_mut()) };
        return;
    }
    if let Some(children) = unsafe { panel_get_children(slot.panel_ptr as *mut c_void) } {
        let _ = unsafe { vec_remove_item(children, injected) };
        unsafe { com_release(children) };
    }
}

pub(crate) fn set_native_icon_visible(icon_ptr: *mut c_void, visible: bool) {
    let vis = if visible {
        VISIBILITY_VISIBLE
    } else {
        VISIBILITY_COLLAPSED
    };
    let opacity = if visible { 1.0 } else { 0.0 };
    let _ = unsafe { ui_put_visibility(icon_ptr, vis) };
    let _ = unsafe { ui_put_opacity(icon_ptr, opacity) };
}

pub(crate) fn apply_xaml_to_slot(slot: &StartSlot, xaml: &str) -> (Option<usize>, bool) {
    let panel = slot.panel_ptr as *mut c_void;
    let icon = slot.icon_ptr as *mut c_void;
    if let Some(old_ptr) = slot.injected_ui {
        let raw = old_ptr as *mut c_void;
        remove_injected_from_slot(slot, raw);
        unsafe { com_release(raw) };
    }
    let Some(new_ui) = (unsafe { xaml_reader_load(xaml) }) else {
        set_native_icon_visible(icon, true);
        return (None, false);
    };
    let mut in_border = false;
    let mut placed = false;

    // Prefer direct insertion into Icon's parent Panel (always visible at Opacity 1.0).
    // Copy Grid row/column metadata so it sits at the exact center cell of Icon.
    unsafe { grid_copy_cell_position(icon, new_ui) };
    if let Some(children) = unsafe { panel_get_children(panel) } {
        placed = unsafe { vec_append(children, new_ui) }.is_ok();
        unsafe { com_release(children) };
        if placed {
            if let Some(panel_ui) = unsafe { com_query_interface(panel, &IID_IUIELEMENT) } {
                unsafe {
                    ui_update_layout(panel_ui);
                    com_release(panel_ui);
                }
            }
            let (aw, ah) = unsafe { fe_actual_size(new_ui) };
            // If the parent panel collapsed our element to 0x0, try the opaque border fallback.
            if (aw < 1.0 || ah < 1.0)
                && let Some(border) = slot.border_ptr
            {
                if let Some(children) = unsafe { panel_get_children(panel) } {
                    let _ = unsafe { vec_remove_item(children, new_ui) };
                    unsafe { com_release(children) };
                }
                placed = unsafe { border_put_child(border as *mut c_void, new_ui) }.is_ok();
                in_border = placed;
            }
        }
    }
    if !placed && let Some(border) = slot.border_ptr {
        placed = unsafe { border_put_child(border as *mut c_void, new_ui) }.is_ok();
        in_border = placed;
    }

    if placed {
        let _ = unsafe { ui_put_visibility(new_ui, VISIBILITY_VISIBLE) };
        let _ = unsafe { ui_put_opacity(new_ui, 1.0) };
        set_native_icon_visible(icon, false);
        (Some(new_ui as usize), in_border)
    } else {
        unsafe { com_release(new_ui) };
        set_native_icon_visible(icon, true);
        (None, false)
    }
}
