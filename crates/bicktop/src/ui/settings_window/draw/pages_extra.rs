use super::*;
use bicktop_core::{ANIMATION_SPEED_LIMITS, HOVER_REVEAL_INTENSITY_LIMITS, LIST_SORT_MODES};

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_mode_and_summon(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    editing: Option<(SettingsControlId, &str)>,
) {
    for mode in bicktop_core::RunMode::ALL {
        choice(
            draw,
            text,
            layout,
            settings.run_mode == mode,
            SettingsControlId::RunMode(mode),
            mode.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::LaunchOnStartupSwitch,
        settings.launch_on_startup,
        hovered,
        pressed,
        accent_rgb,
    );
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::ContextMenuSwitch,
        settings.context_menu_enabled,
        hovered,
        pressed,
        accent_rgb,
    );
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::StartWinKeySwitch,
        settings.start_win_key_enabled,
        hovered,
        pressed,
        accent_rgb,
    );
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::HotCornerSwitch,
        settings.hot_corner_enabled,
        hovered,
        pressed,
        accent_rgb,
    );
    for hotkey in bicktop_core::StartHotkey::ALL {
        choice(
            draw,
            text,
            layout,
            settings.start_hotkey == hotkey,
            SettingsControlId::StartHotkey(hotkey),
            hotkey.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::StartFullscreenSwitch,
        settings.start_fullscreen,
        hovered,
        pressed,
        accent_rgb,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::StartWidthSlider,
        settings.start_width_dip,
        (640.0, 2560.0),
        &format!("{} px", settings.start_width_dip.round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::StartHeightSlider,
        settings.start_height_dip,
        (480.0, 1440.0),
        &format!("{} px", settings.start_height_dip.round() as i32),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    for anchor in bicktop_core::StartAnchor::ALL {
        choice(
            draw,
            text,
            layout,
            settings.start_anchor == anchor,
            SettingsControlId::StartAnchor(anchor),
            anchor.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_motion(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
    editing: Option<(SettingsControlId, &str)>,
) {
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::ReduceMotionSwitch,
        settings.reduce_motion,
        hovered,
        pressed,
        accent_rgb,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::AnimationSpeedSlider,
        settings.animation_speed,
        ANIMATION_SPEED_LIMITS,
        &format!("{:.2}x", settings.animation_speed),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    draw_slider(
        draw,
        text,
        layout,
        SettingsControlId::HoverRevealSlider,
        settings.hover_reveal_intensity,
        HOVER_REVEAL_INTENSITY_LIMITS,
        &format!(
            "{}%",
            (settings.hover_reveal_intensity * 100.0).round() as i32
        ),
        hovered,
        pressed,
        accent_rgb,
        editing,
    );
    for animation in bicktop_core::StartAnimation::ALL {
        choice(
            draw,
            text,
            layout,
            settings.start_animation == animation,
            SettingsControlId::StartAnimation(animation),
            animation.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::PreviewAnimation,
        "预览动画",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
}

pub(super) fn draw_list(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
) {
    for mode in LIST_SORT_MODES {
        choice(
            draw,
            text,
            layout,
            settings.list_sort_mode == mode,
            SettingsControlId::SortMode(mode),
            mode.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::SortDescendingSwitch,
        settings.list_sort_descending,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::ResyncDesktop,
        "重新同步桌面磁贴",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::SyncPinnedStartSwitch,
        settings.sync_pinned_start_on_launch,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::SyncPinnedStartNow,
        "立即同步开始固定项",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::SyncUserStartMenu,
        "从当前用户开始菜单同步",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::ManualChooseStartItems,
        "手动选择开始菜单项",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
    let current_location = crate::config_dir::current_storage_location();
    for location in crate::config_dir::ConfigStorageLocation::ALL {
        choice(
            draw,
            text,
            layout,
            current_location == location,
            SettingsControlId::ConfigStorage(location),
            location.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::ExportBackup,
        "导出配置备份 (.json)",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::ImportBackup,
        "导入恢复配置 (.json)",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::ResetDefaults,
        "恢复默认设置",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
}

pub(super) fn draw_about(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
) {
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::OpenConfigDir,
        "打开配置目录",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::OpenLogsDir,
        "打开日志目录",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::Exit,
        "退出 Bicktop",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
}
