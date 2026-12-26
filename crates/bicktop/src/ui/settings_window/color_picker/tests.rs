use super::*;

fn picker_state(color: RgbColor) -> ColorPickerState {
    ColorPickerState {
        hwnd: HWND::default(),
        owner: HWND::default(),
        original: color,
        current: color,
        hsv: rgb_to_hsv(color),
        hex_input: color.hex(),
        rgb_inputs: [
            color.r.to_string(),
            color.g.to_string(),
            color.b.to_string(),
        ],
        focus: Some(InputField::Hex),
        drag: None,
        hovered: ControlHit::None,
        recent: Vec::new(),
        error: None,
    }
}

#[test]
fn picker_geometry_keeps_every_control_inside_and_non_overlapping() {
    let rects = picker_rects();
    let controls = [
        rects.sv,
        rects.hue,
        rects.old_preview,
        rects.new_preview,
        rects.hex,
        rects.red,
        rects.green,
        rects.blue,
        rects.cancel,
        rects.ok,
    ];
    for (index, control) in controls.iter().enumerate() {
        assert!(control.x >= 0.0 && control.y >= 0.0);
        assert!(control.x + control.width <= PICKER_WIDTH_DIP as f32);
        assert!(control.y + control.height <= PICKER_HEIGHT_DIP as f32);
        for other in controls.iter().skip(index + 1) {
            let overlap_x =
                (control.x + control.width).min(other.x + other.width) - control.x.max(other.x);
            let overlap_y =
                (control.y + control.height).min(other.y + other.height) - control.y.max(other.y);
            assert!(
                overlap_x <= 0.0 || overlap_y <= 0.0,
                "picker controls overlap"
            );
        }
    }
}

#[test]
fn invalid_or_mismatched_inputs_do_not_apply_a_color() {
    let original = RgbColor::new(0x20, 0x20, 0x22);
    let mut state = picker_state(original);
    state.hex_input = "#GGGGGG".to_owned();
    assert!(state.try_apply_inputs().is_err());
    assert_eq!(state.current, original);

    state.hex_input = "#112233".to_owned();
    state.rgb_inputs = ["17".to_owned(), "34".to_owned(), "99".to_owned()];
    assert!(state.try_apply_inputs().is_err());
    assert_eq!(state.current, original);
}

#[test]
fn matching_hex_and_rgb_fields_produce_the_expected_preview_color() {
    let mut state = picker_state(RgbColor::new(0x20, 0x20, 0x22));
    state.hex_input = "#112233".to_owned();
    state.rgb_inputs = ["17".to_owned(), "34".to_owned(), "51".to_owned()];
    assert_eq!(
        state.try_apply_inputs(),
        Ok(RgbColor::new(0x11, 0x22, 0x33))
    );
}
