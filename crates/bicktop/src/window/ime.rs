//! Native Win32 IME integration to suppress the floating "Finalize the String"
//! popup window and anchor the system candidate list cleanly under the active
//! search box or rename input.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, GCS_COMPSTR, GCS_RESULTSTR,
    IME_COMPOSITION_STRING, ISC_SHOWUICOMPOSITIONWINDOW, ImmGetCompositionStringW, ImmGetContext,
    ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows::Win32::UI::WindowsAndMessaging::DefWindowProcW;

/// Suppress the legacy floating composition window while keeping the native
/// candidate list window enabled.
pub(super) fn on_ime_set_context(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let masked = LPARAM(lparam.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
    // SAFETY: Standard WM_IME_SETCONTEXT forwarding to DefWindowProcW.
    unsafe { DefWindowProcW(hwnd, msg, wparam, masked) }
}

/// Anchor the IME composition & candidate windows below `anchor_rect_px` (in client coordinates).
pub(super) fn sync_ime_anchor(hwnd: HWND, anchor_rect_px: RECT) {
    // SAFETY: hwnd is live on the UI thread; HIMC is released before returning.
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.0.is_null() {
            return;
        }
        let comp = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT {
                x: anchor_rect_px.left + 8,
                y: anchor_rect_px.bottom,
            },
            rcArea: anchor_rect_px,
        };
        let _ = ImmSetCompositionWindow(himc, &comp);
        let cand = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_EXCLUDE,
            ptCurrentPos: POINT {
                x: anchor_rect_px.left + 8,
                y: anchor_rect_px.bottom,
            },
            rcArea: anchor_rect_px,
        };
        let _ = ImmSetCandidateWindow(himc, &cand);
        let _ = ImmReleaseContext(hwnd, himc);
    }
}

/// Read an IME composition (`GCS_COMPSTR`) or finalized result (`GCS_RESULTSTR`)
/// string as UTF-16 units and decode lossily to `String`.
pub(super) fn read_ime_string(hwnd: HWND, index: IME_COMPOSITION_STRING) -> Option<String> {
    // SAFETY: Standard two-call ImmGetCompositionStringW pattern on UI thread.
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.0.is_null() {
            return None;
        }
        let byte_len = ImmGetCompositionStringW(himc, index, None, 0);
        if byte_len <= 0 {
            let _ = ImmReleaseContext(hwnd, himc);
            return Some(String::new());
        }
        let units = (byte_len as usize) / std::mem::size_of::<u16>();
        let mut buffer = vec![0_u16; units];
        let written = ImmGetCompositionStringW(
            himc,
            index,
            Some(buffer.as_mut_ptr().cast()),
            byte_len as u32,
        );
        let _ = ImmReleaseContext(hwnd, himc);
        if written <= 0 {
            return Some(String::new());
        }
        let written_units = (written as usize) / std::mem::size_of::<u16>();
        buffer.truncate(written_units);
        Some(String::from_utf16_lossy(&buffer))
    }
}

pub(super) const FLAG_COMPSTR: u32 = GCS_COMPSTR.0;
pub(super) const FLAG_RESULTSTR: u32 = GCS_RESULTSTR.0;
pub(super) const KIND_COMPSTR: IME_COMPOSITION_STRING = GCS_COMPSTR;
pub(super) const KIND_RESULTSTR: IME_COMPOSITION_STRING = GCS_RESULTSTR;
