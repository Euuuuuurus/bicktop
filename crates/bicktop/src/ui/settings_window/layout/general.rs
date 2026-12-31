use super::*;

pub(super) fn build_mode_and_summon(builder: &mut LayoutBuilder, settings: &Settings) {
    builder.section("运行模式");
    for mode in RunMode::ALL {
        builder.choice_row(SettingsControlId::RunMode(mode), mode.label());
    }
    builder.end_group();

    builder.section("启动与呼出");
    builder.switch_row(
        SettingsControlId::LaunchOnStartupSwitch,
        "开机自启",
        Some("写入当前用户启动项，登录 Windows 时自动启动 Bicktop"),
    );
    builder.switch_row(
        SettingsControlId::StartWinKeySwitch,
        "使用 Win 键呼出",
        Some("单按 Windows 键时呼出或收起开始菜单模式"),
    );
    builder.end_group();

    builder.section("资源管理器右键「导入至 Bicktop」");
    for scope in ContextMenuScope::ALL {
        builder.choice_row(SettingsControlId::ContextMenuScope(scope), scope.label());
    }
    builder.end_group();

    builder.section("开始菜单快捷键");
    for hotkey in StartHotkey::ALL {
        builder.choice_row(SettingsControlId::StartHotkey(hotkey), hotkey.label());
    }
    builder.end_group();

    builder.section("窗口形态");
    builder.switch_row(
        SettingsControlId::StartFullscreenSwitch,
        "开始菜单全屏显示",
        Some("关闭后以贴靠工作区底部的自由尺寸面板显示"),
    );
    if !settings.start_fullscreen {
        builder.slider_row(SettingsControlId::StartWidthSlider, "窗口宽度");
        builder.slider_row(SettingsControlId::StartHeightSlider, "窗口高度");
        builder.sub_gap();
        builder.section("停靠位置");
        for anchor in StartAnchor::ALL {
            builder.choice_row(SettingsControlId::StartAnchor(anchor), anchor.label());
        }
    }
    builder.end_group();
}

pub(super) fn build_motion(builder: &mut LayoutBuilder, settings: &Settings) {
    builder.section("动效偏好");
    builder.switch_row(
        SettingsControlId::ReduceMotionSwitch,
        "减弱动效",
        Some("关闭平滑滚动、悬停光效与页面切换动画"),
    );
    builder.slider_row(SettingsControlId::AnimationSpeedSlider, "动画速度");
    builder.slider_row(SettingsControlId::HoverRevealSlider, "悬停光效强度");
    builder.end_group();

    builder.section("磁贴入场动画");
    for mode in TileRevealMode::ALL {
        builder.choice_row(SettingsControlId::TileRevealMode(mode), mode.label());
    }
    builder.end_group();

    builder.section("刷新率与设备适配");
    for mode in AnimationRefreshMode::ALL {
        builder.choice_row(SettingsControlId::AnimationRefreshMode(mode), mode.label());
    }
    builder.push_control(
        SettingsControlId::DeviceAdaptationSummary,
        DipRect::new(builder.x, builder.y + 4.0, builder.content_width, 24.0),
    );
    builder.y += 28.0;
    builder.end_group();

    builder.section("开始菜单动画");
    for animation in StartAnimation::ALL {
        builder.choice_row(
            SettingsControlId::StartAnimation(animation),
            animation.label(),
        );
    }
    if settings.background_effect != BackgroundEffect::Liquid {
        builder.body("提示：「流入」仅适用于液态玻璃材质，切换到液态玻璃后即可启用");
    }
    builder.sub_gap();
    builder.right_button(SettingsControlId::PreviewAnimation, "预览动画");
    builder.end_group();
}

pub(super) fn build_about(builder: &mut LayoutBuilder) {
    builder.section("关于 Bicktop");
    builder.body(concat!("版本：v", env!("CARGO_PKG_VERSION")));
    builder.body("Windows 10/11 原生磁贴桌面与开始菜单壳");
    builder.end_group();

    builder.section("更新与教程");
    builder.switch_row(
        SettingsControlId::AutoCheckUpdatesSwitch,
        "启动时自动检查更新",
        Some("后台静默检查 GitHub 最新版本，不阻塞启动"),
    );
    builder.switch_row(
        SettingsControlId::ShowChangelogAfterUpdateSwitch,
        "更新后自动弹出更新窗口",
        Some("每次版本升级后自动弹出更新日志窗口；关闭后不再自动弹出"),
    );
    builder.switch_row(
        SettingsControlId::ShowTutorialAfterUpdateSwitch,
        "更新后自动弹出手势教程",
        Some("关闭后每次更新仅弹出更新日志，不再重复弹出操作教程"),
    );
    builder.sub_gap();
    builder.right_button(SettingsControlId::CheckForUpdates, "检查更新");
    builder.right_button(SettingsControlId::OpenChangelog, "查看当前版本更新日志");
    builder.end_group();

    builder.section("目录与引导");
    builder.right_button(SettingsControlId::OpenConfigDir, "打开配置目录");
    builder.right_button(SettingsControlId::OpenLogsDir, "打开日志目录");
    builder.right_button(SettingsControlId::OpenOnboarding, "重新打开初次配置与教程");
}
