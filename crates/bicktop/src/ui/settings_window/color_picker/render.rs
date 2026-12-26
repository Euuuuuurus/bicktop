use bicktop_core::{HsvColor, RgbColor, SETTINGS_CONTENT_RGB, hsv_to_rgb};
use windows::Foundation::Numerics::Vector2;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT, ID2D1RenderTarget, ID2D1SolidColorBrush,
};

use crate::gfx::d2d::RenderSurface;
use crate::gfx::text::{HAlign, TextStyle, VAlign, WEIGHT_NORMAL, WEIGHT_SEMI_BOLD};
use crate::gfx::{ComGuard, text::TextRenderer};
use crate::render::Frame;

use super::{
    ColorPickerState, ControlHit, DragPart, InputField, PickerRect, PickerRects, picker_rects,
};

const DEFAULT_ACCENT_RGB: [u8; 3] = [0, 120, 212];
const FIELD_STROKE_ALPHA: f32 = 0.18;
const ERROR_RGB: [u8; 3] = [255, 107, 107];

struct Canvas<'a> {
    target: &'a ID2D1RenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    scale: f32,
}

impl Canvas<'_> {
    fn px(&self, value: f32) -> f32 {
        (value * self.scale).round()
    }

    fn rect(&self, rect: PickerRect) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.px(rect.x),
            top: self.px(rect.y),
            right: self.px(rect.x + rect.width),
            bottom: self.px(rect.y + rect.height),
        }
    }

    fn rounded(
        &self,
        rect: PickerRect,
        radius: f32,
        fill: D2D1_COLOR_F,
        outline: Option<D2D1_COLOR_F>,
    ) {
        let bounds = self.rect(rect);
        if bounds.right <= bounds.left || bounds.bottom <= bounds.top {
            return;
        }
        let rounded = D2D1_ROUNDED_RECT {
            rect: bounds,
            radiusX: self.px(radius),
            radiusY: self.px(radius),
        };
        // SAFETY: The brush belongs to this target and the geometry is valid.
        unsafe {
            self.brush.SetColor(&fill);
            self.target.FillRoundedRectangle(&rounded, self.brush);
            if let Some(outline) = outline {
                self.brush.SetColor(&outline);
                self.target.DrawRoundedRectangle(
                    &rounded,
                    self.brush,
                    self.px(1.0).max(1.0),
                    None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
                );
            }
        }
    }

    fn circle(
        &self,
        center: (f32, f32),
        radius: f32,
        fill: D2D1_COLOR_F,
        outline: Option<D2D1_COLOR_F>,
    ) {
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 {
                x: self.px(center.0),
                y: self.px(center.1),
            },
            radiusX: self.px(radius),
            radiusY: self.px(radius),
        };
        // SAFETY: The brush belongs to this target and the ellipse is valid.
        unsafe {
            self.brush.SetColor(&fill);
            self.target.FillEllipse(&ellipse, self.brush);
            if let Some(outline) = outline {
                self.brush.SetColor(&outline);
                self.target.DrawEllipse(
                    &ellipse,
                    self.brush,
                    self.px(1.5).max(1.0),
                    None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        renderer: &TextRenderer,
        value: &str,
        rect: PickerRect,
        size: f32,
        weight: u16,
        color: D2D1_COLOR_F,
        align: HAlign,
    ) {
        let style = TextStyle::ui(size * self.scale, weight, color)
            .align(align)
            .valign(VAlign::Center);
        let _ = renderer.draw(
            self.target,
            self.brush,
            value,
            &style,
            self.px(rect.x),
            self.px(rect.y),
            self.px(rect.width).max(1.0),
            self.px(rect.height).max(1.0),
        );
    }
}

fn rgba(rgb: [u8; 3], alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(rgb[0]) / 255.0,
        g: f32::from(rgb[1]) / 255.0,
        b: f32::from(rgb[2]) / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

fn white(alpha: f32) -> D2D1_COLOR_F {
    rgba([255, 255, 255], alpha)
}

fn rgb_color(color: RgbColor) -> D2D1_COLOR_F {
    rgba(color.channels(), 1.0)
}

fn pure_hue_rgb(hue: f32) -> RgbColor {
    hsv_to_rgb(HsvColor {
        h: hue.rem_euclid(360.0),
        s: 1.0,
        v: 1.0,
    })
}

fn linear_gradient(
    canvas: &Canvas<'_>,
    stops: &[D2D1_GRADIENT_STOP],
    start: (f32, f32),
    end: (f32, f32),
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1LinearGradientBrush, String> {
    // SAFETY: The stop list is live for the call and the target is valid.
    let collection = unsafe {
        canvas
            .target
            .CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    }
    .map_err(|error| format!("创建取色器渐变失败：{error}"))?;
    let properties = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2 {
            x: canvas.px(start.0),
            y: canvas.px(start.1),
        },
        endPoint: Vector2 {
            x: canvas.px(end.0),
            y: canvas.px(end.1),
        },
    };
    // SAFETY: The properties and stop collection live for the call.
    unsafe {
        canvas
            .target
            .CreateLinearGradientBrush(&properties, None, &collection)
    }
    .map_err(|error| format!("创建取色器渐变画刷失败：{error}"))
}

pub(super) fn render_color_picker(
    state: &ColorPickerState,
    size: (u32, u32),
    scale: f32,
) -> Result<Frame, String> {
    let (width, height) = size;
    if width == 0 || height == 0 {
        return Err("取色器窗口尺寸无效".to_owned());
    }
    let scale = scale.max(0.5);
    let rects = picker_rects();
    let _com = ComGuard::new();
    let surface = RenderSurface::new(width, height)?;
    let text = TextRenderer::new()?;
    surface.begin_draw();
    let target = surface.target();
    let clear = rgba(SETTINGS_CONTENT_RGB, 1.0);
    // SAFETY: The render target is live and the clear color is copied.
    unsafe {
        target.Clear(Some(&clear));
    }
    let brush = unsafe { target.CreateSolidColorBrush(&white(1.0), None) }
        .map_err(|error| format!("创建取色器画刷失败：{error}"))?;
    let canvas = Canvas {
        target,
        brush: &brush,
        scale,
    };

    canvas.text(
        &text,
        "自定义颜色",
        PickerRect {
            x: 32.0,
            y: 18.0,
            width: 300.0,
            height: 30.0,
        },
        18.0,
        WEIGHT_SEMI_BOLD,
        white(0.96),
        HAlign::Left,
    );

    draw_sv_square(&canvas, state, rects.sv)?;
    draw_hue_bar(&canvas, state, rects.hue)?;
    draw_previews(&canvas, &text, state, &rects);
    draw_inputs(&canvas, &text, state, &rects);
    draw_recent(&canvas, &text, state, &rects);
    draw_buttons(&canvas, &text, state, &rects);

    let pixels = surface.finish()?;
    Frame::from_bgra(width, height, pixels)
}

fn draw_sv_square(
    canvas: &Canvas<'_>,
    state: &ColorPickerState,
    rect: PickerRect,
) -> Result<(), String> {
    let hue = pure_hue_rgb(state.hsv.h);
    let horizontal_stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: white(1.0),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: rgb_color(hue),
        },
    ];
    let horizontal = linear_gradient(
        canvas,
        &horizontal_stops,
        (rect.x, rect.y),
        (rect.x + rect.width, rect.y),
    )?;
    let bounds = canvas.rect(rect);
    // SAFETY: Both the rect and gradient brush belong to this target.
    unsafe {
        canvas.target.FillRectangle(&bounds, &horizontal);
    }
    let vertical_stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
        },
    ];
    let vertical = linear_gradient(
        canvas,
        &vertical_stops,
        (rect.x, rect.y),
        (rect.x, rect.y + rect.height),
    )?;
    // SAFETY: The gradient brush belongs to this target and the clip is restored below.
    unsafe {
        canvas.target.FillRectangle(&bounds, &vertical);
    }
    canvas.rounded(rect, 2.0, rgba([0, 0, 0], 0.0), Some(white(0.16)));
    let marker_x = rect.x + state.hsv.s.clamp(0.0, 1.0) * rect.width;
    let marker_y = rect.y + (1.0 - state.hsv.v.clamp(0.0, 1.0)) * rect.height;
    let radius = if state.drag == Some(DragPart::Sv) {
        7.0
    } else {
        6.0
    };
    canvas.circle(
        (marker_x, marker_y),
        radius,
        rgba([0, 0, 0], 0.0),
        Some(white(0.95)),
    );
    canvas.circle(
        (marker_x, marker_y),
        radius - 1.5,
        rgba([0, 0, 0], 0.0),
        Some(rgba([0, 0, 0], 0.55)),
    );
    Ok(())
}

fn draw_hue_bar(
    canvas: &Canvas<'_>,
    state: &ColorPickerState,
    rect: PickerRect,
) -> Result<(), String> {
    let mut stops = Vec::with_capacity(7);
    for index in 0..=6_u8 {
        let hue = f32::from(index) * 60.0;
        stops.push(D2D1_GRADIENT_STOP {
            position: f32::from(index) / 6.0,
            color: rgb_color(pure_hue_rgb(hue)),
        });
    }
    let gradient = linear_gradient(
        canvas,
        &stops,
        (rect.x, rect.y),
        (rect.x, rect.y + rect.height),
    )?;
    let bounds = canvas.rect(rect);
    // SAFETY: Both the rect and gradient brush belong to this target.
    unsafe {
        canvas.target.FillRectangle(&bounds, &gradient);
    }
    canvas.rounded(rect, 2.0, rgba([0, 0, 0], 0.0), Some(white(0.16)));
    let hue_y = rect.y + state.hsv.h.rem_euclid(360.0) / 360.0 * rect.height;
    let marker = PickerRect {
        x: rect.x - 3.0,
        y: hue_y - 3.0,
        width: rect.width + 6.0,
        height: 6.0,
    };
    canvas.rounded(
        marker,
        3.0,
        rgb_color(pure_hue_rgb(state.hsv.h)),
        Some(white(0.96)),
    );
    Ok(())
}

fn draw_previews(
    canvas: &Canvas<'_>,
    text: &TextRenderer,
    state: &ColorPickerState,
    rects: &PickerRects,
) {
    canvas.text(
        text,
        "当前",
        PickerRect {
            x: rects.old_preview.x,
            y: 44.0,
            width: rects.old_preview.width,
            height: 18.0,
        },
        11.0,
        WEIGHT_NORMAL,
        white(0.62),
        HAlign::Left,
    );
    canvas.rounded(
        rects.old_preview,
        3.0,
        rgb_color(state.original),
        Some(white(0.22)),
    );
    canvas.text(
        text,
        "新颜色",
        PickerRect {
            x: rects.new_preview.x,
            y: 108.0,
            width: rects.new_preview.width,
            height: 18.0,
        },
        11.0,
        WEIGHT_NORMAL,
        white(0.62),
        HAlign::Left,
    );
    canvas.rounded(
        rects.new_preview,
        3.0,
        rgb_color(state.current),
        Some(white(0.46)),
    );
    canvas.text(
        text,
        &state.current.hex(),
        PickerRect {
            x: rects.new_preview.x,
            y: rects.new_preview.y + rects.new_preview.height + 6.0,
            width: rects.new_preview.width,
            height: 18.0,
        },
        11.0,
        WEIGHT_NORMAL,
        white(0.72),
        HAlign::Left,
    );
}

fn draw_inputs(
    canvas: &Canvas<'_>,
    text: &TextRenderer,
    state: &ColorPickerState,
    rects: &PickerRects,
) {
    let label = |value: &'static str, rect: PickerRect| {
        canvas.text(
            text,
            value,
            PickerRect {
                x: rect.x,
                y: 294.0,
                width: rect.width,
                height: 18.0,
            },
            11.0,
            WEIGHT_NORMAL,
            white(0.62),
            HAlign::Left,
        );
    };
    label("十六进制", rects.hex);
    label("R", rects.red);
    label("G", rects.green);
    label("B", rects.blue);

    let draw_field = |value: &str, rect: PickerRect, field: InputField| {
        let focused = state.focus == Some(field);
        let hovered = state.hovered
            == match field {
                InputField::Hex => ControlHit::Hex,
                InputField::Red => ControlHit::Red,
                InputField::Green => ControlHit::Green,
                InputField::Blue => ControlHit::Blue,
            };
        let fill = if hovered && !focused {
            white(0.09)
        } else {
            white(0.06)
        };
        let outline = if focused {
            rgba(DEFAULT_ACCENT_RGB, 0.95)
        } else {
            white(FIELD_STROKE_ALPHA)
        };
        canvas.rounded(rect, 2.0, fill, Some(outline));
        canvas.text(
            text,
            value,
            PickerRect {
                x: rect.x + 10.0,
                y: rect.y,
                width: rect.width - 20.0,
                height: rect.height,
            },
            13.0,
            if focused {
                WEIGHT_SEMI_BOLD
            } else {
                WEIGHT_NORMAL
            },
            white(0.94),
            HAlign::Left,
        );
    };
    draw_field(&state.hex_input, rects.hex, InputField::Hex);
    draw_field(&state.rgb_inputs[0], rects.red, InputField::Red);
    draw_field(&state.rgb_inputs[1], rects.green, InputField::Green);
    draw_field(&state.rgb_inputs[2], rects.blue, InputField::Blue);

    if let Some(error) = &state.error {
        canvas.text(
            text,
            error,
            PickerRect {
                x: 32.0,
                y: 362.0,
                width: 408.0,
                height: 20.0,
            },
            11.0,
            WEIGHT_NORMAL,
            rgba(ERROR_RGB, 0.96),
            HAlign::Left,
        );
    }
}

fn draw_recent(
    canvas: &Canvas<'_>,
    text: &TextRenderer,
    state: &ColorPickerState,
    rects: &PickerRects,
) {
    canvas.text(
        text,
        "最近使用",
        PickerRect {
            x: 32.0,
            y: 378.0,
            width: 160.0,
            height: 18.0,
        },
        11.0,
        WEIGHT_NORMAL,
        white(0.62),
        HAlign::Left,
    );
    if state.recent.is_empty() {
        canvas.text(
            text,
            "确认颜色后会保存在这里",
            PickerRect {
                x: 32.0,
                y: rects.recent[0].y,
                width: 360.0,
                height: rects.recent[0].height,
            },
            12.0,
            WEIGHT_NORMAL,
            white(0.38),
            HAlign::Left,
        );
        return;
    }
    for (index, rect) in rects.recent.iter().enumerate() {
        let Some(color) = state.recent.get(index) else {
            break;
        };
        let hovered = state.hovered == ControlHit::Recent(index);
        canvas.rounded(
            *rect,
            2.0,
            rgb_color(*color),
            Some(if hovered { white(0.92) } else { white(0.20) }),
        );
    }
}

fn draw_buttons(
    canvas: &Canvas<'_>,
    text: &TextRenderer,
    state: &ColorPickerState,
    rects: &PickerRects,
) {
    let cancel_hover = state.hovered == ControlHit::Cancel;
    canvas.rounded(
        rects.cancel,
        2.0,
        white(if cancel_hover { 0.14 } else { 0.08 }),
        Some(white(0.22)),
    );
    canvas.text(
        text,
        "取消",
        rects.cancel,
        13.0,
        WEIGHT_NORMAL,
        white(0.92),
        HAlign::Center,
    );
    let ok_hover = state.hovered == ControlHit::Ok;
    canvas.rounded(
        rects.ok,
        2.0,
        rgba(DEFAULT_ACCENT_RGB, if ok_hover { 1.0 } else { 0.86 }),
        Some(white(0.16)),
    );
    canvas.text(
        text,
        "确定",
        rects.ok,
        13.0,
        WEIGHT_SEMI_BOLD,
        white(0.98),
        HAlign::Center,
    );
}
