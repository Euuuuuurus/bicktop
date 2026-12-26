use super::*;

pub(super) fn build_theme(builder: &mut LayoutBuilder, settings: &Settings) {
    builder.section("强调色");
    builder.switch_row(
        SettingsControlId::FollowSystemSwitch,
        "跟随系统强调色",
        Some("实时读取 Windows 系统个性化强调色"),
    );
    builder.swatch_grid(false, SETTINGS_THEME_COLOR_PRESETS.len());
    builder.end_group();

    let desktop = settings.run_mode == RunMode::Desktop;
    if !desktop {
        builder.section("背景方案");
        for effect in BackgroundEffect::ALL {
            builder.choice_row(SettingsControlId::BackgroundEffect(effect), effect.label());
        }
        builder.end_group();
    }

    let effect = if desktop {
        BackgroundEffect::Custom
    } else {
        settings.background_effect
    };
    builder.section("背景参数");
    if !(effect == BackgroundEffect::Custom
        && settings.run_mode == RunMode::Start
        && settings.start_fullscreen)
    {
        match effect {
            BackgroundEffect::Custom | BackgroundEffect::Acrylic => {
                builder.slider_row(SettingsControlId::PanelRadiusSlider, "面板圆角");
            }
            BackgroundEffect::Liquid => {}
        }
    }
    match effect {
        BackgroundEffect::Custom => {
            builder.sub_gap();
            builder.section("背景类型");
            for source in BackgroundSource::ALL {
                if settings.run_mode == RunMode::Start && source == BackgroundSource::Desktop {
                    continue;
                }
                builder.choice_row(SettingsControlId::BackgroundSource(source), source.label());
            }
            if settings.background_source == BackgroundSource::Image {
                builder.sub_gap();
                builder.image_picker_block();
                builder.sub_gap();
                for fit in BackgroundFit::ALL {
                    builder.choice_row(SettingsControlId::BackgroundFit(fit), fit.label());
                }
            } else if settings.background_source == BackgroundSource::Solid {
                builder.sub_gap();
                builder.background_swatch_grid(SETTINGS_BACKGROUND_COLOR_PRESETS.len());
            }
            if settings.background_source != BackgroundSource::Solid {
                builder.sub_gap();
                builder.slider_row(SettingsControlId::BrightnessSlider, "背景压暗度");
            }
        }
        BackgroundEffect::Acrylic => {
            builder.slider_row(SettingsControlId::TransparencySlider, "透明度");
            builder.slider_row(SettingsControlId::BlurSlider, "模糊强度");
            builder.sub_gap();
            builder.section("亚克力底色");
            builder.swatch_grid(true, SETTINGS_TINT_COLOR_PRESETS.len());
        }
        BackgroundEffect::Liquid => {
            builder.slider_row(SettingsControlId::TintOpacitySlider, "色调浓度");
            builder.slider_row(SettingsControlId::RefractionSlider, "折射强度");
            builder.sub_gap();
            builder.section("玻璃色调");
            builder.swatch_grid(true, SETTINGS_TINT_COLOR_PRESETS.len());
        }
    }
    builder.end_group();

    if settings.run_mode == RunMode::Start && !settings.start_fullscreen {
        builder.section("窗口边缘阴影");
        for level in WindowShadowLevel::ALL {
            builder.choice_row(SettingsControlId::WindowShadow(level), level.label());
        }
        builder.end_group();
    }
}

pub(super) fn build_tiles(builder: &mut LayoutBuilder) {
    builder.section("网格与间距");
    builder.slider_row(SettingsControlId::TileScaleSlider, "整体缩放");
    builder.slider_row(SettingsControlId::IconScaleSlider, "图标整体缩放");
    builder.slider_row(SettingsControlId::TileGapSlider, "磁贴间距");
    builder.slider_row(SettingsControlId::GroupUnitsSlider, "分组列宽");
    builder.slider_row(SettingsControlId::GroupGapSlider, "分组间距");
    builder.slider_row(SettingsControlId::CornerSlider, "磁贴圆角");
    builder.end_group();

    builder.section("外观与显示");
    builder.slider_row(SettingsControlId::TileOpacitySlider, "磁贴不透明度");
    builder.switch_row(
        SettingsControlId::ShowTileLabelsSwitch,
        "显示磁贴标签",
        Some("关闭后隐藏磁贴左下角标题文字"),
    );
    builder.switch_row(
        SettingsControlId::AutoContrastSwitch,
        "自动文字对比度",
        None,
    );
    builder.end_group();

    builder.default_size_block();
    builder.end_group();
}

pub(super) fn build_list(builder: &mut LayoutBuilder) {
    builder.section("默认排序");
    for mode in LIST_SORT_MODES {
        builder.choice_row(SettingsControlId::SortMode(mode), mode.label());
    }
    builder.end_group();
    builder.section("顺序");
    builder.switch_row(
        SettingsControlId::SortDescendingSwitch,
        "倒序排列",
        Some("开启后按所选分组顺序反向排列"),
    );
    builder.end_group();
}

pub(super) fn build_config_and_sync(builder: &mut LayoutBuilder) {
    builder.section("桌面与开始屏幕同步");
    builder.right_button(SettingsControlId::ResyncDesktop, "重新同步桌面磁贴");
    builder.switch_row(
        SettingsControlId::SyncPinnedStartSwitch,
        "启动时同步开始屏幕固定项",
        Some("只读系统开始布局，不修改系统内容"),
    );
    builder.sub_gap();
    builder.right_button(SettingsControlId::SyncPinnedStartNow, "立即同步开始固定项");
    builder.right_button(
        SettingsControlId::SyncUserStartMenu,
        "从当前用户开始菜单同步",
    );
    builder.right_button(
        SettingsControlId::ManualChooseStartItems,
        "手动选择开始菜单项",
    );
    builder.end_group();

    builder.section("配置文件位置");
    for location in crate::config_dir::ConfigStorageLocation::ALL {
        builder.choice_row(SettingsControlId::ConfigStorage(location), location.label());
    }
    builder.end_group();

    builder.section("配置备份与重置");
    builder.right_button(SettingsControlId::ExportBackup, "导出配置备份 (.json)");
    builder.right_button(SettingsControlId::ImportBackup, "导入恢复配置 (.json)");
    builder.right_button(SettingsControlId::ResetDefaults, "恢复默认设置");
    builder.end_group();
}

pub(super) fn build_taskbar_host(builder: &mut LayoutBuilder, settings: &Settings) {
    builder.section("开始按钮托管");
    builder.switch_row(
        SettingsControlId::TaskbarStartButtonSwitch,
        "托管左下角 Windows 开始按钮",
        Some("直接替换左下角原生开始图标；左键呼出 Bicktop，右键保留系统 Win+X"),
    );
    builder.end_group();

    builder.section("开始按钮样式");
    for style in TaskbarStartStyle::ALL {
        builder.choice_row(SettingsControlId::TaskbarStartStyle(style), style.label());
    }
    builder.end_group();

    if settings.taskbar_start_style.supports_custom_color() {
        builder.section("开始按钮配色");
        for mode in TaskbarStartColorMode::ALL {
            builder.choice_row(SettingsControlId::TaskbarStartColorMode(mode), mode.label());
        }
        if settings.taskbar_start_color_mode == TaskbarStartColorMode::Custom {
            builder.sub_gap();
            builder.taskbar_start_swatch_grid(SETTINGS_THEME_COLOR_PRESETS.len());
        }
        builder.end_group();
    }

    builder.section("任务栏背景外观");
    for appearance in TaskbarAppearance::ALL {
        builder.choice_row(
            SettingsControlId::TaskbarAppearance(appearance),
            appearance.label(),
        );
    }
    builder.end_group();
}
