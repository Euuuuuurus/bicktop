use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_slider_control(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    rect: DipRect,
    id: SettingsControlId,
    value: f32,
    minimum: f32,
    maximum: f32,
    value_text: &str,
    active: bool,
    accent_rgb: [u8; 3],
) {
    let fraction = if (maximum - minimum).abs() < f32::EPSILON {
        0.0
    } else {
        ((value - minimum) / (maximum - minimum)).clamp(0.0, 1.0)
    };
    let track = DipRect::new(
        rect.x + 10.0,
        rect.y,
        (rect.width - 20.0).max(1.0),
        rect.height,
    );
    let track_y = track.y + track.height * 0.5;
    draw.rounded(
        DipRect::new(track.x, track_y - 2.0, track.width, 4.0),
        2.0,
        white(if active { 0.30 } else { 0.20 }),
        None,
    );
    draw.rounded(
        DipRect::new(track.x, track_y - 2.0, track.width * fraction, 4.0),
        2.0,
        rgba(accent_rgb, 1.0),
        None,
    );
    let thumb_x = track.x + track.width * fraction;
    draw.circle(
        (thumb_x, track_y),
        if active { 10.0 } else { 9.0 },
        rgba(accent_rgb, 1.0),
    );
    draw.circle(
        (thumb_x, track_y),
        if active { 4.0 } else { 3.5 },
        white(0.98),
    );
    if let Some(value_rect) = layout.slider_value(id) {
        draw.text(
            text,
            value_text,
            DipRect::new(value_rect.x, value_rect.y + 10.0, value_rect.width, 20.0),
            12.0,
            WEIGHT_NORMAL,
            white(TEXT_SECONDARY_ALPHA),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_switch(
    draw: &Drawing<'_>,
    rect: DipRect,
    on: bool,
    hovered: bool,
    pressed: bool,
    accent_rgb: [u8; 3],
) {
    let background = if on {
        rgba(accent_rgb, if pressed { 0.82 } else { 1.0 })
    } else if pressed {
        white(0.24)
    } else if hovered {
        white(0.18)
    } else {
        white(0.08)
    };
    draw.rounded(
        rect,
        10.0,
        background,
        Some(white(if on { 0.0 } else { 0.34 })),
    );
    let thumb_x = if on {
        rect.x + rect.width - 10.0
    } else {
        rect.x + 10.0
    };
    draw.circle((thumb_x, rect.y + rect.height * 0.5), 6.0, white(0.98));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_button(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    rect: DipRect,
    label: &str,
    selected: bool,
    hovered: bool,
    pressed: bool,
    accent_rgb: [u8; 3],
    enabled: bool,
) {
    let hovered = hovered && enabled;
    let pressed = pressed && enabled;
    let fill = if !enabled {
        white(0.03)
    } else if selected {
        rgba(accent_rgb, if pressed { 0.72 } else { 0.86 })
    } else if pressed {
        white(PRESSED_ALPHA)
    } else if hovered {
        white(HOVER_ALPHA)
    } else {
        white(0.07)
    };
    draw.rounded(
        rect,
        2.0,
        fill,
        Some(white(if enabled { 0.18 } else { 0.08 })),
    );
    draw.text(
        text,
        label,
        DipRect::new(rect.x + 10.0, rect.y + 10.0, rect.width - 20.0, 20.0),
        13.0,
        WEIGHT_SEMI_BOLD,
        white(if enabled { 0.96 } else { 0.38 }),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_choice_row(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    rect: DipRect,
    label: &str,
    selected: bool,
    hovered: bool,
    pressed: bool,
    accent_rgb: [u8; 3],
    enabled: bool,
) {
    let hovered = hovered && enabled;
    let pressed = pressed && enabled;
    if selected && enabled {
        draw.rounded(rect, 2.0, rgba(accent_rgb, 0.20), None);
        draw.fill_rect(
            DipRect::new(rect.x, rect.y + 6.0, 2.0, rect.height - 12.0),
            rgba(accent_rgb, 1.0),
        );
    } else if hovered || pressed {
        draw.rounded(
            rect,
            2.0,
            white(if pressed { PRESSED_ALPHA } else { HOVER_ALPHA }),
            None,
        );
    }
    let center = (rect.x + 18.0, rect.y + rect.height * 0.5);
    draw.circle(center, 8.0, white(0.82));
    draw.circle(center, 6.0, rgba(SETTINGS_CONTENT_RGB, 1.0));
    if selected {
        draw.circle(center, 4.0, rgba(accent_rgb, 1.0));
    }
    draw.text(
        text,
        label,
        DipRect::new(rect.x + 36.0, rect.y + 10.0, rect.width - 44.0, 20.0),
        13.0,
        if selected {
            WEIGHT_SEMI_BOLD
        } else {
            WEIGHT_NORMAL
        },
        white(if enabled { 0.94 } else { 0.38 }),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_collapsible_header(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    rect: DipRect,
    title: &str,
    expanded: bool,
    hovered: bool,
    pressed: bool,
    accent_rgb: [u8; 3],
) {
    let fill = if pressed {
        white(PRESSED_ALPHA + 0.03)
    } else if hovered {
        white(HOVER_ALPHA + 0.02)
    } else {
        white(0.05)
    };
    draw.rounded(rect, 4.0, fill, Some(white(0.12)));
    if expanded {
        draw.fill_rect(
            DipRect::new(rect.x + 1.0, rect.y + 7.0, 3.0, rect.height - 14.0),
            rgba(accent_rgb, 0.95),
        );
    }
    let chevron = if expanded { "▾" } else { "▸" };
    draw.text(
        text,
        chevron,
        DipRect::new(rect.x + 12.0, rect.y + 8.0, 18.0, 20.0),
        14.0,
        WEIGHT_SEMI_BOLD,
        white(0.90),
    );
    draw.text(
        text,
        title,
        DipRect::new(rect.x + 30.0, rect.y + 8.0, rect.width - 92.0, 20.0),
        14.0,
        WEIGHT_SEMI_BOLD,
        white(0.96),
    );
    let hint = if expanded { "收起" } else { "展开" };
    draw.text(
        text,
        hint,
        DipRect::new(rect.right() - 48.0, rect.y + 9.0, 36.0, 18.0),
        12.0,
        WEIGHT_NORMAL,
        white(TEXT_MUTED_ALPHA),
    );
}
