use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunMode {
    #[serde(alias = "desktop-terminal")]
    Desktop,
    #[default]
    Start,
}

impl RunMode {
    pub const ALL: [Self; 2] = [Self::Desktop, Self::Start];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Desktop => "替换桌面",
            Self::Start => "开始菜单",
        }
    }

    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Start => "start",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "desktop-terminal" => Some(Self::Desktop),
            "desktop" => Some(Self::Desktop),
            "start" => Some(Self::Start),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartAnchor {
    #[default]
    BottomLeft,
    BottomCenter,
}

impl StartAnchor {
    pub const ALL: [Self; 2] = [Self::BottomLeft, Self::BottomCenter];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BottomLeft => "左下",
            Self::BottomCenter => "底部居中",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartAnimation {
    #[default]
    Slide,
    Fade,
    Scale,
    Spring,
    Flow,
    None,
}

impl StartAnimation {
    pub const ALL: [Self; 6] = [
        Self::Slide,
        Self::Fade,
        Self::Scale,
        Self::Spring,
        Self::Flow,
        Self::None,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Slide => "滑入",
            Self::Fade => "淡入",
            Self::Scale => "缩放",
            Self::Spring => "弹性滑入",
            Self::Flow => "流入（液态玻璃专属）",
            Self::None => "无",
        }
    }

    #[must_use]
    pub const fn is_liquid_only(self) -> bool {
        matches!(self, Self::Flow)
    }

    #[must_use]
    pub const fn effective_for(self, effect: crate::BackgroundEffect) -> Self {
        if matches!(self, Self::Flow) && !matches!(effect, crate::BackgroundEffect::Liquid) {
            Self::Slide
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnimationRefreshMode {
    #[default]
    Auto,
    Native,
    Hz120,
    Hz60,
}

impl AnimationRefreshMode {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Native, Self::Hz120, Self::Hz60];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动适配（跟随屏幕与设备）",
            Self::Native => "显示器原生刷新率",
            Self::Hz120 => "上限 120 FPS",
            Self::Hz60 => "省电 60 FPS",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContextMenuScope {
    Off,
    #[default]
    AppsAndShortcuts,
    AllFiles,
}

impl ContextMenuScope {
    pub const ALL: [Self; 3] = [Self::Off, Self::AppsAndShortcuts, Self::AllFiles];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::AppsAndShortcuts => "仅快捷方式与程序 (.lnk / .exe / .url)",
            Self::AllFiles => "所有文件与文件夹",
        }
    }

    #[must_use]
    pub const fn is_enabled(self) -> bool {
        !matches!(self, Self::Off)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartHotkey {
    #[default]
    CtrlAltSpace,
    CtrlShiftSpace,
    AltSpace,
}

impl StartHotkey {
    pub const ALL: [Self; 3] = [Self::CtrlAltSpace, Self::CtrlShiftSpace, Self::AltSpace];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CtrlAltSpace => "Ctrl+Alt+Space",
            Self::CtrlShiftSpace => "Ctrl+Shift+Space",
            Self::AltSpace => "Alt+Space",
        }
    }
}

#[must_use]
pub fn clamp_start_size(width_dip: f32, height_dip: f32) -> (f32, f32) {
    (
        width_dip.clamp(640.0, 3840.0),
        height_dip.clamp(480.0, 2160.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p4_7_run_modes_parse_and_start_size_has_required_minimum() {
        assert_eq!(RunMode::default(), RunMode::Start);
        assert_eq!(RunMode::parse("desktop-terminal"), Some(RunMode::Desktop));
        for mode in RunMode::ALL {
            assert_eq!(RunMode::parse(mode.slug()), Some(mode));
        }
        assert_eq!(clamp_start_size(1.0, 1.0), (640.0, 480.0));
        assert_eq!(clamp_start_size(9999.0, 9999.0), (3840.0, 2160.0));
        assert_eq!(StartHotkey::default().label(), "Ctrl+Alt+Space");
        assert_eq!(StartAnchor::ALL.len(), 2);
        assert_eq!(StartAnimation::ALL.len(), 6);
        assert_eq!(
            StartAnimation::Flow.effective_for(crate::BackgroundEffect::Liquid),
            StartAnimation::Flow
        );
        assert_eq!(
            StartAnimation::Flow.effective_for(crate::BackgroundEffect::Acrylic),
            StartAnimation::Slide
        );
    }
}
