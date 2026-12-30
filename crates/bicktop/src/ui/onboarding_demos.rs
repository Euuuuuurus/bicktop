//! Animated mini-demos for Step 3 of the Bicktop onboarding wizard.

use windows::Foundation::Numerics::Vector2;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_ROUNDED_RECT, ID2D1RenderTarget, ID2D1SolidColorBrush,
};

use crate::gfx::text::{HAlign, TextRenderer, TextStyle, VAlign, WEIGHT_NORMAL, WEIGHT_SEMI_BOLD};

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: a.clamp(0.0, 1.0),
    }
}

fn accent_rgba(rgb: [u8; 3], a: f32) -> D2D1_COLOR_F {
    rgba(rgb[0], rgb[1], rgb[2], a)
}

fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn rects_intersect(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    a.0 < b.0 + b.2 && a.0 + a.2 > b.0 && a.1 < b.1 + b.3 && a.1 + a.3 > b.1
}

struct Painter<'a> {
    target: &'a ID2D1RenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    text: &'a TextRenderer,
    s: f32,
    accent: [u8; 3],
}

impl Painter<'_> {
    fn round_rect(
        &self,
        r: (f32, f32, f32, f32),
        rad: f32,
        fill: D2D1_COLOR_F,
        stroke: Option<(D2D1_COLOR_F, f32)>,
    ) {
        let s = self.s;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: r.0 * s,
                top: r.1 * s,
                right: (r.0 + r.2) * s,
                bottom: (r.1 + r.3) * s,
            },
            radiusX: rad * s,
            radiusY: rad * s,
        };
        unsafe {
            self.brush.SetColor(&fill);
            self.target.FillRoundedRectangle(&rr, self.brush);
            if let Some((col, width)) = stroke {
                self.brush.SetColor(&col);
                self.target
                    .DrawRoundedRectangle(&rr, self.brush, (width * s).max(1.0), None);
            }
        }
    }

    fn sharp_rect_px(
        &self,
        r: (f32, f32, f32, f32),
        fill: D2D1_COLOR_F,
        stroke: D2D1_COLOR_F,
        stroke_px: f32,
    ) {
        let s = self.s;
        let fill_rect = D2D_RECT_F {
            left: (r.0 * s).floor(),
            top: (r.1 * s).floor(),
            right: ((r.0 + r.2) * s).floor(),
            bottom: ((r.1 + r.3) * s).floor(),
        };
        let stroke_rect = D2D_RECT_F {
            left: fill_rect.left + 0.5,
            top: fill_rect.top + 0.5,
            right: fill_rect.right - 0.5,
            bottom: fill_rect.bottom - 0.5,
        };
        if stroke_rect.right <= stroke_rect.left || stroke_rect.bottom <= stroke_rect.top {
            return;
        }
        unsafe {
            self.brush.SetColor(&fill);
            self.target.FillRectangle(&fill_rect, self.brush);
            self.brush.SetColor(&stroke);
            self.target
                .DrawRectangle(&stroke_rect, self.brush, stroke_px, None);
        }
    }

    fn text_wrapped(
        &self,
        val: &str,
        r: (f32, f32, f32, f32),
        size: f32,
        weight: u16,
        col: D2D1_COLOR_F,
    ) {
        let s = self.s;
        let style = TextStyle::ui(size * s, weight, col)
            .wrap()
            .valign(VAlign::Top);
        let _ = self.text.draw(
            self.target,
            self.brush,
            val,
            &style,
            r.0 * s,
            r.1 * s,
            r.2 * s,
            r.3 * s,
        );
    }

    fn text_center(
        &self,
        val: &str,
        r: (f32, f32, f32, f32),
        size: f32,
        weight: u16,
        col: D2D1_COLOR_F,
    ) {
        let s = self.s;
        let style = TextStyle::ui(size * s, weight, col)
            .align(HAlign::Center)
            .valign(VAlign::Center);
        let _ = self.text.draw(
            self.target,
            self.brush,
            val,
            &style,
            r.0 * s,
            r.1 * s,
            r.2 * s,
            r.3 * s,
        );
    }

    fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, col: D2D1_COLOR_F, width: f32) {
        let s = self.s;
        unsafe {
            self.brush.SetColor(&col);
            self.target.DrawLine(
                Vector2::new(x0 * s, y0 * s),
                Vector2::new(x1 * s, y1 * s),
                self.brush,
                (width * s).max(1.0),
                None,
            );
        }
    }

    fn click_ring(&self, x: f32, y: f32, progress: f32, col: D2D1_COLOR_F) {
        if !(0.0..=1.0).contains(&progress) {
            return;
        }
        let s = self.s;
        let radius = lerp(4.0, 15.0, progress);
        let alpha = (1.0 - progress) * col.a;
        let c = D2D1_COLOR_F { a: alpha, ..col };
        unsafe {
            self.brush.SetColor(&c);
            self.target.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(x * s, y * s),
                    radiusX: radius * s,
                    radiusY: radius * s,
                },
                self.brush,
                (1.5 * s).max(1.0),
                None,
            );
        }
    }

    /// Minimal crisp pointer arrow drawn with simple vector strokes so it stays
    /// legible at every DPI scale.
    fn cursor(&self, x: f32, y: f32, pressed: bool) {
        let s = self.s;
        let k = if pressed { 0.90 } else { 1.0 };
        let outline = rgba(12, 14, 18, 0.92);
        let fill = rgba(255, 255, 255, 0.98);
        let tip = (x, y);
        let left_bot = (x, y + 13.0 * k);
        let notch = (x + 3.4 * k, y + 9.6 * k);
        let right_mid = (x + 9.4 * k, y + 9.2 * k);
        let tail_l = (x + 3.6 * k, y + 9.8 * k);
        let tail_r = (x + 6.4 * k, y + 14.8 * k);
        // Dark halo stroke for contrast over bright/accent tiles.
        self.line(tip.0, tip.1, left_bot.0, left_bot.1, outline, 3.0);
        self.line(tip.0, tip.1, right_mid.0, right_mid.1, outline, 3.0);
        self.line(left_bot.0, left_bot.1, notch.0, notch.1, outline, 2.8);
        self.line(notch.0, notch.1, right_mid.0, right_mid.1, outline, 2.8);
        self.line(tail_l.0, tail_l.1, tail_r.0, tail_r.1, outline, 3.0);
        // Crisp white inner arrow strokes + small core dot.
        self.line(tip.0, tip.1, left_bot.0, left_bot.1, fill, 1.6);
        self.line(tip.0, tip.1, right_mid.0, right_mid.1, fill, 1.6);
        self.line(left_bot.0, left_bot.1, notch.0, notch.1, fill, 1.4);
        self.line(notch.0, notch.1, right_mid.0, right_mid.1, fill, 1.4);
        self.line(tail_l.0, tail_l.1, tail_r.0, tail_r.1, fill, 1.5);
        unsafe {
            self.brush.SetColor(&fill);
            self.target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new((x + 2.4 * k) * s, (y + 6.6 * k) * s),
                    radiusX: 2.2 * k * s,
                    radiusY: 2.8 * k * s,
                },
                self.brush,
            );
        }
    }

    fn key_pill(&self, label: &str, r: (f32, f32, f32, f32), active: bool) {
        let fill = if active {
            accent_rgba(self.accent, 0.88)
        } else {
            rgba(38, 43, 52, 0.92)
        };
        let border = if active {
            rgba(255, 255, 255, 0.55)
        } else {
            rgba(255, 255, 255, 0.16)
        };
        self.round_rect(r, 4.0, fill, Some((border, 1.0)));
        self.text_center(
            label,
            r,
            9.5,
            WEIGHT_SEMI_BOLD,
            rgba(255, 255, 255, if active { 1.0 } else { 0.72 }),
        );
    }

    fn card_frame(&self, y: f32) -> (f32, f32, f32, f32) {
        self.round_rect(
            (28.0, y, 564.0, 106.0),
            8.0,
            rgba(34, 38, 46, 1.0),
            Some((rgba(255, 255, 255, 0.11), 1.0)),
        );
        let stage = (42.0, y + 12.0, 152.0, 82.0);
        self.round_rect(
            stage,
            6.0,
            rgba(20, 23, 28, 1.0),
            Some((rgba(255, 255, 255, 0.08), 1.0)),
        );
        stage
    }
}

pub(super) fn draw_step3_cards(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    text: &TextRenderer,
    scale: f32,
    accent: [u8; 3],
    elapsed_sec: f32,
) {
    let p = Painter {
        target,
        brush,
        text,
        s: scale,
        accent,
    };
    draw_marquee_card(&p, 98.0, elapsed_sec);
    draw_resize_card(&p, 212.0, elapsed_sec);
    draw_ctrl_merge_card(&p, 326.0, elapsed_sec);
    draw_middle_click_card(&p, 440.0, elapsed_sec);
}

fn draw_marquee_card(p: &Painter<'_>, y: f32, elapsed: f32) {
    let stage = p.card_frame(y);
    let t = elapsed % 3.2;

    // 3x2 grid with blank space on the top-left so cursor starts cleanly on canvas.
    let gx = stage.0 + 20.0;
    let gy = stage.1 + 14.0;
    let tw = 33.0;
    let th = 23.0;
    let gap = 7.0;

    let start = (stage.0 + 11.0, stage.1 + 9.0);
    let end = (gx + tw * 1.65 + gap, gy + th * 1.72 + gap);

    let (cursor_pos, pressed, marquee, fade_alpha) = if t < 0.45 {
        let k = smoothstep(t / 0.45);
        (
            (
                lerp(stage.0 + 36.0, start.0, k),
                lerp(stage.1 + 26.0, start.1, k),
            ),
            false,
            None,
            0.0,
        )
    } else if t < 1.85 {
        let k = smoothstep((t - 0.45) / 1.40);
        let cx = lerp(start.0, end.0, k);
        let cy = lerp(start.1, end.1, k);
        let box_r = (start.0, start.1, cx - start.0, cy - start.1);
        ((cx, cy), true, Some(box_r), 1.0)
    } else if t < 2.65 {
        let box_r = (start.0, start.1, end.0 - start.0, end.1 - start.1);
        (end, false, Some(box_r), 1.0)
    } else {
        let a = 1.0 - smoothstep((t - 2.65) / 0.55);
        let box_r = (start.0, start.1, end.0 - start.0, end.1 - start.1);
        (end, false, Some(box_r), a)
    };

    for r in 0..2 {
        for c in 0..3 {
            let tr = (
                gx + c as f32 * (tw + gap),
                gy + r as f32 * (th + gap),
                tw,
                th,
            );
            let selected = marquee.is_some_and(|mr| rects_intersect(tr, mr)) && fade_alpha > 0.05;
            let fill = if selected {
                accent_rgba(p.accent, 0.46 * fade_alpha)
            } else {
                rgba(58, 64, 74, 0.85)
            };
            let stroke = selected.then(|| (accent_rgba(p.accent, 0.92 * fade_alpha), 1.2));
            p.round_rect(tr, 2.0, fill, stroke);
        }
    }

    if let Some(mr) = marquee
        && fade_alpha > 0.01
    {
        p.sharp_rect_px(
            mr,
            accent_rgba(p.accent, 0.09 * fade_alpha),
            accent_rgba(p.accent, 0.72 * fade_alpha),
            1.0,
        );
    }

    if (0.42..0.78).contains(&t) {
        p.click_ring(
            start.0,
            start.1,
            (t - 0.42) / 0.36,
            accent_rgba(p.accent, 0.85),
        );
    }
    p.cursor(cursor_pos.0, cursor_pos.1, pressed);

    p.text_wrapped(
        "空白区域左键拖动框选",
        (210.0, y + 16.0, 366.0, 24.0),
        14.5,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 0.96),
    );
    p.text_wrapped(
        "在画布空白处按住左键拖动即可拉出选框批量选中多个磁贴，方便一起移动、改色或取消固定。按住 Ctrl 框选可累加选择。",
        (210.0, y + 44.0, 366.0, 52.0),
        12.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.76),
    );
}

fn draw_resize_card(p: &Painter<'_>, y: f32, elapsed: f32) {
    let stage = p.card_frame(y);
    let t = elapsed % 3.6;

    let gx = stage.0 + 18.0;
    let gy = stage.1 + 14.0;
    let cw = 33.0;
    let ch = 25.0;
    let gap = 5.0;

    // Background 3x2 grid guides
    for r in 0..2 {
        for c in 0..3 {
            let cell = (
                gx + c as f32 * (cw + gap),
                gy + r as f32 * (ch + gap),
                cw,
                ch,
            );
            p.round_rect(
                cell,
                2.0,
                rgba(42, 47, 56, 0.55),
                Some((rgba(255, 255, 255, 0.06), 1.0)),
            );
        }
    }

    let size_dim = |cols: f32, rows: f32| {
        (
            gx,
            gy,
            cols * cw + (cols - 1.0) * gap,
            rows * ch + (rows - 1.0) * gap,
        )
    };
    let r_1x1 = size_dim(1.0, 1.0);
    let r_2x2 = size_dim(2.0, 2.0);
    let r_3x2 = size_dim(3.0, 2.0);

    let (tile_rect, ghost_rect, badge, alt_active, cursor_pos, pressed) = if t < 0.55 {
        let k = smoothstep(t / 0.55);
        let cx = lerp(stage.0 + 18.0, r_1x1.0 + r_1x1.2 - 3.0, k);
        let cy = lerp(stage.1 + 74.0, r_1x1.1 + r_1x1.3 - 3.0, k);
        (r_1x1, None, None, t > 0.30, (cx, cy), false)
    } else if t < 1.25 {
        let k = smoothstep((t - 0.55) / 0.70);
        let cur_w = lerp(r_1x1.2, r_2x2.2, k);
        let cur_h = lerp(r_1x1.3, r_2x2.3, k);
        let label = if k < 0.45 { "1 × 1" } else { "2 × 2" };
        let snap = if k < 0.45 { r_1x1 } else { r_2x2 };
        (
            r_1x1,
            Some(snap),
            Some(label),
            true,
            (gx + cur_w - 2.0, gy + cur_h - 2.0),
            true,
        )
    } else if t < 2.15 {
        let k = smoothstep((t - 1.25) / 0.90);
        let cur_w = lerp(r_2x2.2, r_3x2.2, k);
        let label = if k < 0.42 { "2 × 2" } else { "3 × 2" };
        let snap = if k < 0.42 { r_2x2 } else { r_3x2 };
        (
            r_1x1,
            Some(snap),
            Some(label),
            true,
            (gx + cur_w - 2.0, gy + r_3x2.3 - 2.0),
            true,
        )
    } else if t < 3.15 {
        (
            r_3x2,
            None,
            Some("3 × 2"),
            false,
            (r_3x2.0 + r_3x2.2 - 2.0, r_3x2.1 + r_3x2.3 - 2.0),
            false,
        )
    } else {
        (
            r_1x1,
            None,
            None,
            false,
            (r_3x2.0 + r_3x2.2 - 2.0, r_3x2.1 + r_3x2.3 - 2.0),
            false,
        )
    };

    // Draw the "A" tile itself
    p.round_rect(
        tile_rect,
        2.0,
        rgba(64, 72, 86, 0.95),
        Some((rgba(255, 255, 255, 0.16), 1.0)),
    );
    let glyph_size = if tile_rect.2 > 80.0 { 26.0 } else { 15.0 };
    p.text_center(
        "A",
        tile_rect,
        glyph_size,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 0.95),
    );

    // Ghost preview during drag
    if let Some(gr) = ghost_rect {
        p.round_rect(
            gr,
            2.0,
            accent_rgba(p.accent, 0.22),
            Some((accent_rgba(p.accent, 0.95), 1.4)),
        );
    }

    // Dimension pill centered in ghost or settled tile
    if let Some(label) = badge {
        let host = ghost_rect.unwrap_or(tile_rect);
        let pw = 42.0;
        let ph = 16.0;
        let pill = (
            host.0 + (host.2 - pw) * 0.5,
            host.1 + host.3 - ph - 3.0,
            pw,
            ph,
        );
        p.round_rect(
            pill,
            8.0,
            rgba(12, 18, 26, 0.86),
            Some((accent_rgba(p.accent, 0.72), 1.0)),
        );
        p.text_center(
            label,
            pill,
            9.5,
            WEIGHT_SEMI_BOLD,
            rgba(255, 255, 255, 0.96),
        );
    }

    p.key_pill(
        "Alt",
        (stage.0 + 6.0, stage.1 + 5.0, 26.0, 14.0),
        alt_active,
    );
    p.cursor(cursor_pos.0, cursor_pos.1, pressed);

    p.text_wrapped(
        "Alt + 左键拖动调整大小",
        (210.0, y + 16.0, 366.0, 24.0),
        14.5,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 0.96),
    );
    p.text_wrapped(
        "按住 Alt 键拖动任意磁贴（或直接拖右下角），实时预览虚影并自由调整列 × 行大小，支持 1×1 到 12×6 任意尺寸。",
        (210.0, y + 44.0, 366.0, 52.0),
        12.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.76),
    );
}

fn draw_ctrl_merge_card(p: &Painter<'_>, y: f32, elapsed: f32) {
    let stage = p.card_frame(y);
    let t = elapsed % 3.6;

    let target_r = (stage.0 + 82.0, stage.1 + 21.0, 42.0, 38.0);
    let source_start = (stage.0 + 18.0, stage.1 + 21.0);

    let (src_pos, ctrl_on, merge_k, merged, pressed) = if t < 0.55 {
        (source_start, t > 0.25, 0.0, false, false)
    } else if t < 1.85 {
        let k = smoothstep((t - 0.55) / 1.30);
        let sx = lerp(source_start.0, target_r.0, k);
        let sy = source_start.1;
        let near = smoothstep((k - 0.45) / 0.55);
        ((sx, sy), true, near, false, true)
    } else if t < 3.00 {
        ((target_r.0, target_r.1), false, 0.0, true, false)
    } else {
        (source_start, false, 0.0, false, false)
    };

    if merged {
        // Folder tile showing two mini icons inside
        p.round_rect(
            target_r,
            5.0,
            accent_rgba(p.accent, 0.24),
            Some((accent_rgba(p.accent, 0.94), 1.4)),
        );
        p.round_rect(
            (target_r.0 + 6.0, target_r.1 + 7.0, 13.0, 13.0),
            2.0,
            rgba(235, 240, 248, 0.90),
            None,
        );
        p.round_rect(
            (target_r.0 + 23.0, target_r.1 + 7.0, 13.0, 13.0),
            2.0,
            accent_rgba(p.accent, 0.92),
            None,
        );
        let pill = (target_r.0 + 3.0, target_r.1 + 23.0, 36.0, 12.0);
        p.round_rect(pill, 6.0, rgba(10, 16, 24, 0.85), None);
        p.text_center(
            "文件夹",
            pill,
            8.2,
            WEIGHT_SEMI_BOLD,
            rgba(255, 255, 255, 0.95),
        );
    } else {
        // Target tile enlarges slightly as the dragged tile enters merge zone
        let grow = merge_k * 3.5;
        let tr = (
            target_r.0 - grow,
            target_r.1 - grow,
            target_r.2 + grow * 2.0,
            target_r.3 + grow * 2.0,
        );
        let stroke = if merge_k > 0.15 {
            Some((accent_rgba(p.accent, 0.95), 1.5))
        } else {
            Some((rgba(255, 255, 255, 0.16), 1.0))
        };
        p.round_rect(
            tr,
            4.0,
            if merge_k > 0.15 {
                accent_rgba(p.accent, 0.24)
            } else {
                rgba(64, 72, 86, 0.94)
            },
            stroke,
        );
        p.text_center("B", tr, 13.0, WEIGHT_SEMI_BOLD, rgba(255, 255, 255, 0.92));

        // Source tile
        let sr = (src_pos.0, src_pos.1, 40.0, 36.0);
        p.round_rect(
            sr,
            4.0,
            rgba(76, 86, 104, 0.96),
            Some((rgba(255, 255, 255, 0.28), 1.0)),
        );
        p.text_center("A", sr, 12.5, WEIGHT_SEMI_BOLD, rgba(255, 255, 255, 0.96));

        if merge_k > 0.35 {
            let pill = (tr.0 + (tr.2 - 34.0) * 0.5, tr.1 + tr.3 + 2.0, 34.0, 14.0);
            p.round_rect(
                pill,
                7.0,
                rgba(10, 16, 24, 0.88),
                Some((accent_rgba(p.accent, 0.88), 1.0)),
            );
            p.text_center(
                "合并",
                pill,
                8.8,
                WEIGHT_SEMI_BOLD,
                rgba(255, 255, 255, 0.96),
            );
        }

        p.cursor(src_pos.0 + 22.0, src_pos.1 + 19.0, pressed);
    }

    p.key_pill("Ctrl", (stage.0 + 6.0, stage.1 + 5.0, 28.0, 14.0), ctrl_on);

    p.text_wrapped(
        "Ctrl + 左键拖动合并文件夹",
        (210.0, y + 16.0, 366.0, 24.0),
        14.5,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 0.96),
    );
    p.text_wrapped(
        "开启避让时普通拖动不会误建文件夹；拖动时按住 Ctrl 即可临时取消避让并合并为磁贴文件夹（液态玻璃下呈现融合张力）。",
        (210.0, y + 44.0, 366.0, 52.0),
        12.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.76),
    );
}

fn draw_middle_click_card(p: &Painter<'_>, y: f32, elapsed: f32) {
    let stage = p.card_frame(y);
    let t = elapsed % 4.8;

    let gx = stage.0 + 18.0;
    let gy = stage.1 + 10.0;
    let tw = 34.0;
    let th = 22.0;
    let gap = 6.0;

    let tile_rect = |idx: usize| -> (f32, f32, f32, f32) {
        let r = idx / 3;
        let c = idx % 3;
        (
            gx + c as f32 * (tw + gap),
            gy + r as f32 * (th + gap),
            tw,
            th,
        )
    };
    let tile_center = |idx: usize| -> (f32, f32) {
        let tr = tile_rect(idx);
        (tr.0 + tr.2 * 0.5, tr.1 + tr.3 * 0.5)
    };

    // Phase 0 (0.0..1.6): Middle click tile 0 -> {0}
    // Phase 1 (1.6..3.2): Ctrl + Middle click tile 5 -> {0, 5} (free multi-select, anchor=5)
    // Phase 2 (3.2..4.8): Shift + Middle click tile 1 -> {1, 2, 3, 4, 5} (visual order)
    let (selected, cursor_pos, key_label, ring, pressed) = if t < 1.6 {
        let local = t;
        let p0 = (stage.0 + 18.0, stage.1 + 66.0);
        let target = tile_center(0);
        let k = smoothstep((local / 0.45).min(1.0));
        let sel = if local >= 0.50 { &[0_usize][..] } else { &[] };
        let r =
            (0.50..0.95)
                .contains(&local)
                .then_some((target.0, target.1, (local - 0.50) / 0.45));
        (
            sel,
            (lerp(p0.0, target.0, k), lerp(p0.1, target.1, k)),
            "中键",
            r,
            (0.46..0.60).contains(&local),
        )
    } else if t < 3.2 {
        let local = t - 1.6;
        let p0 = tile_center(0);
        let target = tile_center(5);
        let k = smoothstep((local / 0.55).min(1.0));
        let sel = if local >= 0.60 {
            &[0_usize, 5][..]
        } else {
            &[0_usize][..]
        };
        let r =
            (0.60..1.05)
                .contains(&local)
                .then_some((target.0, target.1, (local - 0.60) / 0.45));
        (
            sel,
            (lerp(p0.0, target.0, k), lerp(p0.1, target.1, k)),
            "Ctrl + 中键",
            r,
            (0.56..0.70).contains(&local),
        )
    } else {
        let local = t - 3.2;
        let p0 = tile_center(5);
        let target = tile_center(1);
        let k = smoothstep((local / 0.55).min(1.0));
        let sel = if local >= 0.60 {
            &[1_usize, 2, 3, 4, 5][..]
        } else {
            &[0_usize, 5][..]
        };
        let r =
            (0.60..1.05)
                .contains(&local)
                .then_some((target.0, target.1, (local - 0.60) / 0.45));
        (
            sel,
            (lerp(p0.0, target.0, k), lerp(p0.1, target.1, k)),
            "Shift + 中键",
            r,
            (0.56..0.70).contains(&local),
        )
    };

    for idx in 0..6 {
        let tr = tile_rect(idx);
        let is_sel = selected.contains(&idx);
        p.round_rect(
            tr,
            2.0,
            if is_sel {
                accent_rgba(p.accent, 0.52)
            } else {
                rgba(58, 64, 74, 0.85)
            },
            is_sel.then(|| (accent_rgba(p.accent, 0.96), 1.3)),
        );
    }

    if let Some((rx, ry, progress)) = ring {
        p.click_ring(rx, ry, progress, rgba(255, 255, 255, 0.85));
    }

    let pill_w = if key_label.len() > 8 { 76.0 } else { 48.0 };
    p.key_pill(
        key_label,
        (
            stage.0 + stage.2 - pill_w - 8.0,
            stage.1 + stage.3 - 20.0,
            pill_w,
            15.0,
        ),
        true,
    );
    p.cursor(cursor_pos.0, cursor_pos.1, pressed);

    p.text_wrapped(
        "中键多选 & 右键快速导入",
        (210.0, y + 16.0, 366.0, 24.0),
        14.5,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 0.96),
    );
    p.text_wrapped(
        "中键仅选中不打开（Ctrl 自由多选，Shift 连续多选）；画布右键可选「导入...」弹出角落小窗或开启「固定模式」。",
        (210.0, y + 44.0, 366.0, 52.0),
        12.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.76),
    );
}
