use super::*;
use std::cell::Cell;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};

thread_local! {
    static TRACKING_MOUSE_LEAVE: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn ensure_track_mouse_leave(hwnd: HWND) {
    if TRACKING_MOUSE_LEAVE.with(|flag| flag.replace(true)) {
        return;
    }
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: `hwnd` is live on this UI thread and `tme` lives through the call.
    if unsafe { TrackMouseEvent(&mut tme) }.is_err() {
        TRACKING_MOUSE_LEAVE.with(|flag| flag.set(false));
    }
}

pub(super) fn clear_track_mouse_leave() {
    TRACKING_MOUSE_LEAVE.with(|flag| flag.set(false));
}

pub(super) fn modifier_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: GetKeyState reads this UI thread's synchronous key state and has no pointer inputs.
    (unsafe { GetKeyState(i32::from(key.0)) } & 0x8000_u16 as i16) != 0
}

pub(super) fn handle_key(app: &mut App, key: u16) -> bool {
    if app.handle_context_menu_key(key) {
        return true;
    }
    if app.rename_state.is_some() {
        return match key {
            value if value == VK_ESCAPE.0 => app.cancel_rename(),
            value if value == VK_RETURN.0 => app.confirm_rename(),
            value if value == VK_BACK.0 => app.rename_backspace(),
            _ => true,
        };
    }

    let ctrl = modifier_down(VK_CONTROL);
    let shift = modifier_down(VK_SHIFT);
    let alt = modifier_down(VK_MENU);

    if ctrl
        && alt
        && let Some(size) = match key {
            value if value == VK_1.0 => Some(TileSize::Small),
            value if value == VK_2.0 => Some(TileSize::Medium),
            value if value == VK_3.0 => Some(TileSize::Large),
            _ => None,
        }
    {
        return app.resize_selected(size);
    }
    if ctrl && !alt && key == VK_A.0 {
        return app.select_all();
    }
    if ctrl && !alt && key == b'Z' as u16 {
        return if shift {
            app.redo_board()
        } else {
            app.undo_board()
        };
    }
    if ctrl && !alt && key == b'Y' as u16 {
        return app.redo_board();
    }
    match key {
        value if value == VK_LEFT.0 => app.select_direction(SpatialDirection::Left, shift),
        value if value == VK_RIGHT.0 => app.select_direction(SpatialDirection::Right, shift),
        value if value == VK_UP.0 => app.select_direction(SpatialDirection::Up, shift),
        value if value == VK_DOWN.0 => app.select_direction(SpatialDirection::Down, shift),
        value if value == VK_HOME.0 => app.select_edge(false),
        value if value == VK_END.0 => app.select_edge(true),
        value if value == VK_RETURN.0 => {
            let had_selection = !app.selection.is_empty();
            app.open_selected();
            had_selection || !app.tile_board.tiles.is_empty()
        }
        value if value == VK_ESCAPE.0 => app.clear_selection(),
        value if value == VK_F2.0 => app.begin_rename_selected(),
        value if value == VK_F5.0 => app.refresh_current_view(),
        value if value == VK_DELETE.0 => app.unpin_selected(),
        _ => false,
    }
}
