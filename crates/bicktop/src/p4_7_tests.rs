use bicktop_core::{RunMode, Settings};

#[test]
fn p4_7_settings_round_trip_all_run_mode_and_start_fields() {
    let settings = Settings {
        run_mode: RunMode::Start,
        launch_on_startup: true,
        start_win_key_enabled: true,
        start_fullscreen: false,
        start_width_dip: 1000.0,
        start_height_dip: 720.0,
        start_anchor: bicktop_core::StartAnchor::BottomCenter,
        start_animation: bicktop_core::StartAnimation::Scale,
        start_hotkey: bicktop_core::StartHotkey::CtrlShiftSpace,
        ..Settings::default()
    };
    let parsed = bicktop_core::parse_settings_bytes(
        &serde_json::to_vec(&settings).expect("serialize P4.7 settings"),
    );
    assert!(!parsed.recovered);
    assert_eq!(parsed.settings.run_mode, settings.run_mode);
    assert!(parsed.settings.launch_on_startup);
    assert!(parsed.settings.start_win_key_enabled);
    assert!(!parsed.settings.start_fullscreen);
    assert_eq!(parsed.settings.start_width_dip, 1000.0);
    assert_eq!(parsed.settings.start_height_dip, 720.0);
    assert_eq!(parsed.settings.start_anchor, settings.start_anchor);
    assert_eq!(parsed.settings.start_animation, settings.start_animation);
    assert_eq!(parsed.settings.start_hotkey, settings.start_hotkey);
}

#[test]
fn p4_7_start_size_sanitization_never_drops_below_minimum() {
    let parsed = bicktop_core::parse_settings_bytes(
        br#"{"run_mode":"start","start_width_dip":12,"start_height_dip":34}"#,
    );
    assert_eq!(parsed.settings.start_width_dip, 640.0);
    assert_eq!(parsed.settings.start_height_dip, 480.0);
    assert!(parsed.recovered);
}
