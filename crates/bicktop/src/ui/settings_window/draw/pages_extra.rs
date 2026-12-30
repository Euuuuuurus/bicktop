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
        SettingsControlId::StartWinKeySwitch,
        settings.start_win_key_enabled,
        hovered,
        pressed,
        accent_rgb,
    );
    for scope in bicktop_core::ContextMenuScope::ALL {
        choice(
            draw,
            text,
            layout,
            settings.context_menu_scope == scope,
            SettingsControlId::ContextMenuScope(scope),
            scope.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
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
    for mode in bicktop_core::TileRevealMode::ALL {
        choice(
            draw,
            text,
            layout,
            settings.tile_reveal_mode == mode,
            SettingsControlId::TileRevealMode(mode),
            mode.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
    for mode in bicktop_core::AnimationRefreshMode::ALL {
        choice(
            draw,
            text,
            layout,
            settings.animation_refresh_mode == mode,
            SettingsControlId::AnimationRefreshMode(mode),
            mode.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
    if let Some(rect) = layout.control(SettingsControlId::DeviceAdaptationSummary) {
        let summary = crate::window::adaptation_summary_text(
            windows::Win32::Foundation::HWND::default(),
            settings.animation_refresh_mode,
        );
        draw.text(text, &summary, rect, 12.5, WEIGHT_NORMAL, white(0.68));
    }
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
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_config_and_sync(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
) {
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

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_taskbar_host(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
) {
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::TaskbarStartButtonSwitch,
        settings.taskbar_start_button_enabled,
        hovered,
        pressed,
        accent_rgb,
    );
    for style in bicktop_core::TaskbarStartStyle::ALL {
        choice(
            draw,
            text,
            layout,
            settings.taskbar_start_style == style,
            SettingsControlId::TaskbarStartStyle(style),
            style.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
    if settings.taskbar_start_style.supports_custom_color() {
        for mode in bicktop_core::TaskbarStartColorMode::ALL {
            choice(
                draw,
                text,
                layout,
                settings.taskbar_start_color_mode == mode,
                SettingsControlId::TaskbarStartColorMode(mode),
                mode.label(),
                hovered,
                pressed,
                accent_rgb,
            );
        }
        if settings.taskbar_start_color_mode == bicktop_core::TaskbarStartColorMode::Custom {
            let selected = settings.taskbar_start_custom_color.channels();
            for (index, preset) in bicktop_core::SETTINGS_THEME_COLOR_PRESETS
                .iter()
                .enumerate()
            {
                let id = SettingsControlId::TaskbarStartSwatch(index);
                if let Some(rect) = layout.control(id) {
                    let outline = if *preset == selected {
                        white(0.95)
                    } else if hovered == Some(id) {
                        white(0.65)
                    } else {
                        white(0.20)
                    };
                    draw.rounded(rect, 4.0, rgba(*preset, 1.0), Some(outline));
                }
            }
            button_ctrl(
                draw,
                text,
                layout,
                SettingsControlId::CustomColor(ColorPickerTarget::TaskbarStart),
                "自定义颜色...",
                false,
                hovered,
                pressed,
                accent_rgb,
            );
        }
    }
    for appearance in bicktop_core::TaskbarAppearance::ALL {
        choice(
            draw,
            text,
            layout,
            settings.taskbar_appearance == appearance,
            SettingsControlId::TaskbarAppearance(appearance),
            appearance.label(),
            hovered,
            pressed,
            accent_rgb,
        );
    }
}

pub(super) fn draw_about(
    draw: &Drawing<'_>,
    text: &TextRenderer,
    layout: &SettingsLayout,
    settings: &Settings,
    accent_rgb: [u8; 3],
    hovered: Option<SettingsControlId>,
    pressed: Option<SettingsControlId>,
) {
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::AutoCheckUpdatesSwitch,
        settings.auto_check_updates,
        hovered,
        pressed,
        accent_rgb,
    );
    switch_ctrl(
        draw,
        layout,
        SettingsControlId::ShowTutorialAfterUpdateSwitch,
        settings.show_tutorial_after_update,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::CheckForUpdates,
        "检查更新",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
    button_ctrl(
        draw,
        text,
        layout,
        SettingsControlId::OpenChangelog,
        "查看当前版本更新日志",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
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
        SettingsControlId::OpenOnboarding,
        "重新打开初次配置与教程",
        false,
        hovered,
        pressed,
        accent_rgb,
    );
}
