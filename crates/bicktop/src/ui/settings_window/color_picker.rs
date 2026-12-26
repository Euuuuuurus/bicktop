use std::cell::Cell;
use std::ffi::c_void;

use bicktop_core::{HsvColor, RgbColor, hsv_to_rgb, parse_hex_color, rgb_to_hsv};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GWLP_USERDATA, GetWindowRect, IsWindow, SW_SHOWNORMAL,
    SetForegroundWindow, ShowWindow, WS_CAPTION, WS_EX_DLGMODALFRAME, WS_EX_TOOLWINDOW, WS_POPUP,
    WS_SYSMENU,
};
use windows::core::{PCWSTR, w};

mod native;
mod render;
pub(super) const WM_APP_PICKER_PREVIEW: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 20;
pub(super) const WM_APP_PICKER_COMMIT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 21;
pub(super) const WM_APP_PICKER_CANCEL: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 22;

const PICKER_CLASS: PCWSTR = w!("Bicktop.ColorPicker");
const PICKER_WIDTH_DIP: i32 = 480;
const PICKER_HEIGHT_DIP: i32 = 520;

thread_local! {
    static PICKER_HWND: Cell<isize> = const { Cell::new(0) };
}

pub(super) fn window_handle() -> Option<HWND> {
    let raw = PICKER_HWND.with(Cell::get);
    (raw != 0).then_some(HWND(raw as *mut c_void))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum InputField {
    Hex,
    Red,
    Green,
    Blue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DragPart {
    Sv,
    Hue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ControlHit {
    Sv,
    Hue,
    Hex,
    Red,
    Green,
    Blue,
    Recent(usize),
    Cancel,
    Ok,
    None,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PickerRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl PickerRect {
    pub(super) fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PickerRects {
    pub sv: PickerRect,
    pub hue: PickerRect,
    pub old_preview: PickerRect,
    pub new_preview: PickerRect,
    pub hex: PickerRect,
    pub red: PickerRect,
    pub green: PickerRect,
    pub blue: PickerRect,
    pub recent: [PickerRect; 8],
    pub cancel: PickerRect,
    pub ok: PickerRect,
}

pub(super) fn picker_rects() -> PickerRects {
    let recent = std::array::from_fn(|index| PickerRect {
        x: 32.0 + index as f32 * 48.0,
        y: 400.0,
        width: 40.0,
        height: 40.0,
    });
    PickerRects {
        sv: PickerRect {
            x: 32.0,
            y: 64.0,
            width: 260.0,
            height: 220.0,
        },
        hue: PickerRect {
            x: 304.0,
            y: 64.0,
            width: 24.0,
            height: 220.0,
        },
        old_preview: PickerRect {
            x: 352.0,
            y: 64.0,
            width: 88.0,
            height: 48.0,
        },
        new_preview: PickerRect {
            x: 352.0,
            y: 128.0,
            width: 88.0,
            height: 48.0,
        },
        hex: PickerRect {
            x: 32.0,
            y: 320.0,
            width: 160.0,
            height: 40.0,
        },
        red: PickerRect {
            x: 208.0,
            y: 320.0,
            width: 72.0,
            height: 40.0,
        },
        green: PickerRect {
            x: 288.0,
            y: 320.0,
            width: 72.0,
            height: 40.0,
        },
        blue: PickerRect {
            x: 368.0,
            y: 320.0,
            width: 72.0,
            height: 40.0,
        },
        recent,
        cancel: PickerRect {
            x: 248.0,
            y: 468.0,
            width: 88.0,
            height: 36.0,
        },
        ok: PickerRect {
            x: 348.0,
            y: 468.0,
            width: 100.0,
            height: 36.0,
        },
    }
}

struct ColorPickerState {
    hwnd: HWND,
    owner: HWND,
    original: RgbColor,
    current: RgbColor,
    hsv: HsvColor,
    hex_input: String,
    rgb_inputs: [String; 3],
    focus: Option<InputField>,
    drag: Option<DragPart>,
    hovered: ControlHit,
    recent: Vec<RgbColor>,
    error: Option<String>,
}

impl ColorPickerState {
    fn pointer(hwnd: HWND) -> Option<*mut Self> {
        // SAFETY: The pointer is installed on WM_CREATE and cleared on WM_NCDESTROY.
        let raw = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(hwnd, GWLP_USERDATA)
        } as *mut Self;
        (!raw.is_null()).then_some(raw)
    }

    fn scale(&self) -> f32 {
        // SAFETY: self.hwnd is live on its owning UI thread.
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
    }

    fn hit_test(&self, x: f32, y: f32) -> ControlHit {
        let rects = picker_rects();
        if rects.sv.contains(x, y) {
            ControlHit::Sv
        } else if rects.hue.contains(x, y) {
            ControlHit::Hue
        } else if rects.hex.contains(x, y) {
            ControlHit::Hex
        } else if rects.red.contains(x, y) {
            ControlHit::Red
        } else if rects.green.contains(x, y) {
            ControlHit::Green
        } else if rects.blue.contains(x, y) {
            ControlHit::Blue
        } else if rects.cancel.contains(x, y) {
            ControlHit::Cancel
        } else if rects.ok.contains(x, y) {
            ControlHit::Ok
        } else if let Some(index) = rects
            .recent
            .iter()
            .position(|rect| rect.contains(x, y))
            .filter(|index| *index < self.recent.len())
        {
            ControlHit::Recent(index)
        } else {
            ControlHit::None
        }
    }

    fn sync_fields_from_current(&mut self) {
        self.hex_input = self.current.hex();
        self.rgb_inputs = [
            self.current.r.to_string(),
            self.current.g.to_string(),
            self.current.b.to_string(),
        ];
    }

    fn apply_rgb(&mut self, color: RgbColor, preview: bool) {
        self.current = color;
        self.hsv = rgb_to_hsv(color);
        self.error = None;
        self.sync_fields_from_current();
        if preview {
            post_color(self.owner, WM_APP_PICKER_PREVIEW, color);
        }
    }

    fn apply_hsv(&mut self, hsv: HsvColor, preview: bool) {
        self.hsv = HsvColor {
            h: hsv.h.rem_euclid(360.0),
            s: hsv.s.clamp(0.0, 1.0),
            v: hsv.v.clamp(0.0, 1.0),
        };
        let color = hsv_to_rgb(self.hsv);
        self.current = color;
        self.error = None;
        self.sync_fields_from_current();
        if preview {
            post_color(self.owner, WM_APP_PICKER_PREVIEW, color);
        }
    }

    fn update_from_rect(&mut self, hit: ControlHit, x: f32, y: f32) {
        let rects = picker_rects();
        match hit {
            ControlHit::Sv => {
                let s = ((x - rects.sv.x) / rects.sv.width).clamp(0.0, 1.0);
                let v = 1.0 - ((y - rects.sv.y) / rects.sv.height).clamp(0.0, 1.0);
                let hsv = HsvColor {
                    h: self.hsv.h,
                    s,
                    v,
                };
                self.apply_hsv(hsv, true);
            }
            ControlHit::Hue => {
                let h = ((y - rects.hue.y) / rects.hue.height).clamp(0.0, 1.0) * 360.0;
                let hsv = HsvColor { h, ..self.hsv };
                self.apply_hsv(hsv, true);
            }
            _ => {}
        }
    }

    fn try_apply_inputs(&mut self) -> Result<RgbColor, String> {
        let hex = parse_hex_color(&self.hex_input)?;
        let mut channels = [0_u8; 3];
        for (index, text) in self.rgb_inputs.iter().enumerate() {
            channels[index] = text
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|value| *value <= 255)
                .ok_or_else(|| "RGB 通道必须是 0 到 255 的整数".to_owned())?
                as u8;
        }
        let rgb = RgbColor::new(channels[0], channels[1], channels[2]);
        if hex != rgb {
            return Err("十六进制与 RGB 数值不一致".to_owned());
        }
        Ok(hex)
    }

    fn append_input(&mut self, character: char) {
        let Some(field) = self.focus else {
            return;
        };
        let is_hex = matches!(field, InputField::Hex);
        let valid = if is_hex {
            character == '#' || character.is_ascii_hexdigit()
        } else {
            character.is_ascii_digit()
        };
        if !valid {
            return;
        }
        let target = match field {
            InputField::Hex => &mut self.hex_input,
            InputField::Red => &mut self.rgb_inputs[0],
            InputField::Green => &mut self.rgb_inputs[1],
            InputField::Blue => &mut self.rgb_inputs[2],
        };
        let limit = if is_hex { 7 } else { 3 };
        if target.len() < limit {
            target.push(character);
        }
        self.apply_typed_fields(field);
    }

    fn backspace_input(&mut self) {
        let Some(field) = self.focus else {
            return;
        };
        let target = match field {
            InputField::Hex => &mut self.hex_input,
            InputField::Red => &mut self.rgb_inputs[0],
            InputField::Green => &mut self.rgb_inputs[1],
            InputField::Blue => &mut self.rgb_inputs[2],
        };
        target.pop();
        self.apply_typed_fields(field);
    }

    fn apply_typed_fields(&mut self, edited: InputField) {
        match self.try_apply_inputs() {
            Ok(color) => {
                self.current = color;
                self.hsv = rgb_to_hsv(color);
                self.error = None;
                match edited {
                    InputField::Hex => {
                        self.rgb_inputs = [
                            color.r.to_string(),
                            color.g.to_string(),
                            color.b.to_string(),
                        ];
                    }
                    InputField::Red | InputField::Green | InputField::Blue => {
                        self.hex_input = color.hex();
                    }
                }
                post_color(self.owner, WM_APP_PICKER_PREVIEW, color);
            }
            Err(error) => {
                self.error = Some(error);
            }
        }
    }

    fn commit(&mut self) -> bool {
        match self.try_apply_inputs() {
            Ok(color) => {
                post_color(self.owner, WM_APP_PICKER_COMMIT, color);
                true
            }
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    fn cancel(&self) {
        // SAFETY: owner is the live settings HWND that opened this picker.
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(self.owner),
                WM_APP_PICKER_CANCEL,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }

    fn cycle_focus(&mut self) {
        self.focus = match self.focus {
            None | Some(InputField::Hex) => Some(InputField::Red),
            Some(InputField::Red) => Some(InputField::Green),
            Some(InputField::Green) => Some(InputField::Blue),
            Some(InputField::Blue) => Some(InputField::Hex),
        };
    }
}

fn post_color(owner: HWND, message: u32, color: RgbColor) {
    // SAFETY: The packed color uses only WPARAM bits and owner is a live HWND.
    let _ = unsafe {
        windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(owner),
            message,
            WPARAM(pack_color_param(color)),
            LPARAM(0),
        )
    };
}

fn pack_color_param(color: RgbColor) -> usize {
    (usize::from(color.r) << 16) | (usize::from(color.g) << 8) | usize::from(color.b)
}

pub(super) fn unpack_color_param(value: usize) -> RgbColor {
    RgbColor::new(
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        (value & 0xff) as u8,
    )
}

pub(super) fn open(owner: HWND, initial: RgbColor, recent: Vec<RgbColor>) -> Result<(), String> {
    let existing = PICKER_HWND.with(Cell::get);
    if existing != 0 {
        let hwnd = HWND(existing as *mut c_void);
        // SAFETY: The stored handle is checked before activation.
        if unsafe { IsWindow(Some(hwnd)).as_bool() } {
            // SAFETY: Live picker window on this UI thread.
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
            return Ok(());
        }
        PICKER_HWND.set(0);
    }
    native::ensure_class_registered()?;
    let state = Box::new(ColorPickerState {
        hwnd: HWND::default(),
        owner,
        original: initial,
        current: initial,
        hsv: rgb_to_hsv(initial),
        hex_input: initial.hex(),
        rgb_inputs: [
            initial.r.to_string(),
            initial.g.to_string(),
            initial.b.to_string(),
        ],
        focus: None,
        drag: None,
        hovered: ControlHit::None,
        recent,
        error: None,
    });
    let raw = Box::into_raw(state);
    let module = unsafe { GetModuleHandleW(None) }.map_err(|error| error.to_string())?;
    let instance = HINSTANCE(module.0);
    let mut owner_rect = RECT::default();
    // SAFETY: owner is live and owner_rect is a valid output.
    let _ = unsafe { GetWindowRect(owner, &mut owner_rect) };
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    let scale = dpi as f32 / 96.0;
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex_style = WS_EX_DLGMODALFRAME | WS_EX_TOOLWINDOW;
    let mut outer = RECT {
        left: 0,
        top: 0,
        right: (PICKER_WIDTH_DIP as f32 * scale).round() as i32,
        bottom: (PICKER_HEIGHT_DIP as f32 * scale).round() as i32,
    };
    // SAFETY: outer is initialized and the style matches the created window.
    let _ = unsafe { AdjustWindowRectExForDpi(&mut outer, style, false, ex_style, dpi) };
    let width = outer.right - outer.left;
    let height = outer.bottom - outer.top;
    let x = owner_rect.left + ((owner_rect.right - owner_rect.left - width) / 2).max(0);
    let y = owner_rect.top + ((owner_rect.bottom - owner_rect.top - height) / 2).max(0);
    // SAFETY: raw remains valid until WM_NCDESTROY and is passed through lpCreateParams.
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            PICKER_CLASS,
            w!("自定义颜色"),
            style,
            x,
            y,
            width,
            height,
            Some(owner),
            None,
            Some(instance),
            Some(raw.cast::<c_void>()),
        )
    };
    let hwnd = match hwnd {
        Ok(hwnd) => hwnd,
        Err(error) => {
            // SAFETY: CreateWindowExW failed before taking ownership.
            unsafe { drop(Box::from_raw(raw)) };
            return Err(error.to_string());
        }
    };
    PICKER_HWND.set(hwnd.0 as isize);
    // SAFETY: hwnd was created above and is live on this UI thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    Ok(())
}

pub(super) fn close_all() {
    let existing = PICKER_HWND.with(Cell::get);
    if existing == 0 {
        return;
    }
    let hwnd = HWND(existing as *mut c_void);
    // SAFETY: The stored handle is checked for liveness.
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
    }
    PICKER_HWND.set(0);
}

pub(super) fn render_preview_frame(
    size: (u32, u32),
    scale: f32,
    original: RgbColor,
    current: RgbColor,
    recent: Vec<RgbColor>,
) -> Result<crate::render::Frame, String> {
    let state = ColorPickerState {
        hwnd: HWND::default(),
        owner: HWND::default(),
        original,
        current,
        hsv: rgb_to_hsv(current),
        hex_input: current.hex(),
        rgb_inputs: [
            current.r.to_string(),
            current.g.to_string(),
            current.b.to_string(),
        ],
        focus: None,
        drag: None,
        hovered: ControlHit::None,
        recent,
        error: None,
    };
    render::render_color_picker(&state, size, scale)
}

#[cfg(test)]
mod tests;
