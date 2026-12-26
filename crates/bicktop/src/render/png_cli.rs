use super::*;

#[derive(Clone, Debug, PartialEq)]
struct PngCli {
    path: PathBuf,
    scenario: PngScenario,
    width: u32,
    height: u32,
    scale: f32,
    progress: f32,
    background_sigma: Option<f32>,
    background_tint_opacity: Option<f32>,
    background_noise: Option<f32>,
    effect: Option<BackgroundEffect>,
    liquid_radius: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PngBackgroundOverrides {
    pub(super) sigma: Option<f32>,
    pub(super) tint_opacity: Option<f32>,
    pub(super) noise: Option<f32>,
    pub(super) effect: Option<BackgroundEffect>,
    pub(super) liquid_radius: Option<f32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PngScenario {
    Main,
    MainLiquidScenic,
    DesktopMode,
    StartFullscreen,
    StartPartial,
    StartAnimation,
    Motion,
    List,
    SearchOpen,
    SearchEmpty,
    Power,
    ViewTransition,
    RailHover,
    Background,
    BackgroundUnderlay,
    TilesSmall,
    TilesMedium,
    TilesWide,
    TilesLarge,
    TilesMixed,
    Win10Reference,
    TilesDrag,
    TilesSettle,
    TilesReveal,
    TilesHover,
    TilesPress,
    TilesLive,
    TilesFolderLarge,
    TilesFolderWide,
    TilesScroll,
    TilesResize,
    TilesNewGroup,
    TilesGroupDrag,
}

impl PngScenario {
    const fn name(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::MainLiquidScenic => "main-liquid-scenic",
            Self::DesktopMode => "desktop",
            Self::StartFullscreen => "start-fullscreen",
            Self::StartPartial => "start-partial",
            Self::StartAnimation => "start-animation",
            Self::Motion => "motion",
            Self::List => "list",
            Self::SearchOpen => "search-open",
            Self::SearchEmpty => "search-empty",
            Self::Power => "power",
            Self::ViewTransition => "view-transition",
            Self::RailHover => "rail-hover",
            Self::Background => "background",
            Self::BackgroundUnderlay => "background-underlay",
            Self::TilesSmall => "tiles-small",
            Self::TilesMedium => "tiles-medium",
            Self::TilesWide => "tiles-wide",
            Self::TilesLarge => "tiles-large",
            Self::TilesMixed => "tiles-mixed",
            Self::Win10Reference => "win10-reference",
            Self::TilesDrag => "tiles-drag",
            Self::TilesSettle => "tiles-settle",
            Self::TilesReveal => "tiles-reveal",
            Self::TilesHover => "tiles-hover",
            Self::TilesPress => "tiles-press",
            Self::TilesLive => "tiles-live",
            Self::TilesFolderLarge => "tiles-folder-large",
            Self::TilesFolderWide => "tiles-folder-wide",
            Self::TilesScroll => "tiles-scroll",
            Self::TilesResize => "tiles-resize",
            Self::TilesNewGroup => "tiles-new-group",
            Self::TilesGroupDrag => "tiles-group-drag",
        }
    }

    const fn tile_preview(self) -> Option<TilePreview> {
        match self {
            Self::TilesSmall => Some(TilePreview::Small),
            Self::TilesMedium => Some(TilePreview::Medium),
            Self::TilesWide => Some(TilePreview::Wide),
            Self::TilesLarge => Some(TilePreview::Large),
            Self::TilesMixed => Some(TilePreview::Mixed),
            Self::Main
            | Self::MainLiquidScenic
            | Self::DesktopMode
            | Self::StartFullscreen
            | Self::StartPartial
            | Self::StartAnimation
            | Self::Motion
            | Self::List
            | Self::SearchOpen
            | Self::SearchEmpty
            | Self::Power
            | Self::ViewTransition
            | Self::RailHover
            | Self::Background
            | Self::BackgroundUnderlay
            | Self::TilesDrag
            | Self::TilesSettle
            | Self::TilesReveal
            | Self::TilesHover
            | Self::TilesPress
            | Self::TilesLive
            | Self::TilesFolderLarge
            | Self::TilesFolderWide
            | Self::TilesScroll
            | Self::TilesResize
            | Self::TilesNewGroup
            | Self::TilesGroupDrag
            | Self::Win10Reference => None,
        }
    }
}

fn parse_png_cli(args: &[String]) -> Result<PngCli, String> {
    let mut path: Option<PathBuf> = None;
    let mut scenario: Option<PngScenario> = None;
    let mut size: Option<(u32, u32)> = None;
    let mut scale: Option<f32> = None;
    let mut progress: Option<f32> = None;
    let mut background_sigma: Option<f32> = None;
    let mut background_tint_opacity: Option<f32> = None;
    let mut background_noise: Option<f32> = None;
    let mut effect: Option<BackgroundEffect> = None;
    let mut liquid_radius: Option<f32> = None;

    let mut index = 0usize;
    while index < args.len() {
        let flag = &args[index];
        let known = matches!(
            flag.as_str(),
            "--render-png"
                | "--scenario"
                | "--size"
                | "--scale"
                | "--t"
                | "--background-sigma"
                | "--background-tint-opacity"
                | "--background-noise"
                | "--effect"
                | "--liquid-radius"
        );
        if !known {
            return Err(format!("未知参数：{flag}"));
        }
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("参数 {flag} 缺少值"))?;
        if value.starts_with("--") {
            return Err(format!("参数 {flag} 缺少值（收到 {value}）"));
        }
        match flag.as_str() {
            "--render-png" => {
                if path.is_some() {
                    return Err("参数重复：--render-png".to_owned());
                }
                if value.is_empty() {
                    return Err("PNG 输出路径为空".to_owned());
                }
                path = Some(PathBuf::from(value));
            }
            "--scenario" => {
                if scenario.is_some() {
                    return Err("参数重复：--scenario".to_owned());
                }
                scenario = Some(match value.as_str() {
                    "main" => PngScenario::Main,
                    "main-liquid-scenic" => PngScenario::MainLiquidScenic,
                    "desktop" => PngScenario::DesktopMode,
                    "start-fullscreen" => PngScenario::StartFullscreen,
                    "start-partial" => PngScenario::StartPartial,
                    "start-animation" => PngScenario::StartAnimation,
                    "motion" => PngScenario::Motion,
                    "list" => PngScenario::List,
                    "search-open" => PngScenario::SearchOpen,
                    "search-empty" => PngScenario::SearchEmpty,
                    "power" => PngScenario::Power,
                    "view-transition" => PngScenario::ViewTransition,
                    "rail-hover" => PngScenario::RailHover,
                    "background" => PngScenario::Background,
                    "background-underlay" => PngScenario::BackgroundUnderlay,
                    "tiles-small" => PngScenario::TilesSmall,
                    "tiles-medium" => PngScenario::TilesMedium,
                    "tiles-wide" => PngScenario::TilesWide,
                    "tiles-large" => PngScenario::TilesLarge,
                    "tiles-mixed" => PngScenario::TilesMixed,
                    "win10-reference" => PngScenario::Win10Reference,
                    "tiles-drag" => PngScenario::TilesDrag,
                    "tiles-settle" => PngScenario::TilesSettle,
                    "tiles-reveal" => PngScenario::TilesReveal,
                    "tiles-hover" => PngScenario::TilesHover,
                    "tiles-press" => PngScenario::TilesPress,
                    "tiles-live" => PngScenario::TilesLive,
                    "tiles-folder-large" => PngScenario::TilesFolderLarge,
                    "tiles-folder-wide" => PngScenario::TilesFolderWide,
                    "tiles-scroll" => PngScenario::TilesScroll,
                    "tiles-resize" => PngScenario::TilesResize,
                    "tiles-new-group" => PngScenario::TilesNewGroup,
                    "tiles-group-drag" => PngScenario::TilesGroupDrag,
                    _ => return Err(format!("未知场景：{value}")),
                });
            }
            "--size" => {
                if size.is_some() {
                    return Err("参数重复：--size".to_owned());
                }
                let (width, height) = value
                    .split_once('x')
                    .ok_or_else(|| format!("尺寸格式无效：{value}（应为 WxH）"))?;
                let width = width
                    .parse::<u32>()
                    .map_err(|_| format!("尺寸宽度无效：{value}"))?;
                let height = height
                    .parse::<u32>()
                    .map_err(|_| format!("尺寸高度无效：{value}"))?;
                if width == 0
                    || height == 0
                    || width > MAX_RENDER_DIMENSION
                    || height > MAX_RENDER_DIMENSION
                {
                    return Err(format!(
                        "尺寸超出范围：{value}（允许 1..={MAX_RENDER_DIMENSION}）"
                    ));
                }
                size = Some((width, height));
            }
            "--scale" => {
                if scale.is_some() {
                    return Err("参数重复：--scale".to_owned());
                }
                let parsed = value
                    .parse::<f32>()
                    .map_err(|_| format!("缩放比例无效：{value}"))?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    return Err(format!("缩放比例必须为有限正数：{value}"));
                }
                scale = Some(parsed);
            }
            "--t" => {
                if progress.is_some() {
                    return Err("参数重复：--t".to_owned());
                }
                let parsed = value
                    .parse::<f32>()
                    .map_err(|_| format!("动画进度无效：{value}"))?;
                if !parsed.is_finite() || !(0.0..=1.0).contains(&parsed) {
                    return Err(format!("动画进度必须在 [0, 1] 内：{value}"));
                }
                progress = Some(parsed);
            }
            "--background-sigma" => {
                if background_sigma.is_some() {
                    return Err("参数重复：--background-sigma".to_owned());
                }
                let parsed = value
                    .parse::<f32>()
                    .map_err(|_| format!("背景模糊强度无效：{value}"))?;
                if !parsed.is_finite() || !(0.0..=64.0).contains(&parsed) {
                    return Err(format!("背景模糊强度必须在 [0, 64] 内：{value}"));
                }
                background_sigma = Some(parsed);
            }
            "--background-tint-opacity" => {
                if background_tint_opacity.is_some() {
                    return Err("参数重复：--background-tint-opacity".to_owned());
                }
                let parsed = value
                    .parse::<f32>()
                    .map_err(|_| format!("背景着色不透明度无效：{value}"))?;
                if !parsed.is_finite() || !(0.0..=1.0).contains(&parsed) {
                    return Err(format!("背景着色不透明度必须在 [0, 1] 内：{value}"));
                }
                background_tint_opacity = Some(parsed);
            }
            "--background-noise" => {
                if background_noise.is_some() {
                    return Err("参数重复：--background-noise".to_owned());
                }
                let parsed = value
                    .parse::<f32>()
                    .map_err(|_| format!("背景噪点强度无效：{value}"))?;
                if !parsed.is_finite() || !(0.0..=0.08).contains(&parsed) {
                    return Err(format!("背景噪点强度必须在 [0, 0.08] 内：{value}"));
                }
                background_noise = Some(parsed);
            }
            "--effect" => {
                if effect.is_some() {
                    return Err("参数重复：--effect".to_owned());
                }
                effect = Some(
                    BackgroundEffect::parse(value)
                        .ok_or_else(|| format!("未知背景效果：{value}"))?,
                );
            }
            "--liquid-radius" => {
                if liquid_radius.is_some() {
                    return Err("参数重复：--liquid-radius".to_owned());
                }
                let parsed = value
                    .parse::<f32>()
                    .map_err(|_| format!("液态玻璃圆角无效：{value}"))?;
                if !parsed.is_finite() || !(1.0..=64.0).contains(&parsed) {
                    return Err(format!("液态玻璃圆角必须在 [1, 64] 内：{value}"));
                }
                liquid_radius = Some(parsed);
            }
            _ => unreachable!("known flag was checked above"),
        }
        index += 2;
    }

    Ok(PngCli {
        path: path.ok_or_else(|| "缺少必填参数：--render-png".to_owned())?,
        scenario: scenario.ok_or_else(|| "缺少必填参数：--scenario".to_owned())?,
        width: size.ok_or_else(|| "缺少必填参数：--size".to_owned())?.0,
        height: size.ok_or_else(|| "缺少必填参数：--size".to_owned())?.1,
        scale: scale.ok_or_else(|| "缺少必填参数：--scale".to_owned())?,
        progress: progress.unwrap_or(1.0),
        background_sigma,
        background_tint_opacity,
        background_noise,
        effect,
        liquid_radius,
    })
}

pub(crate) fn run_png_cli_from_args() -> Option<Result<(), String>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|argument| argument == "--render-png") {
        return None;
    }
    Some(parse_png_cli(&args).and_then(render_png_cli))
}

const BENCH_WIDTH: u32 = 1920;
const BENCH_HEIGHT: u32 = 1080;
const BENCH_TILE_COUNT: usize = 200;
const BENCH_VISIBLE_FOLDER_COUNT: usize = 20;
const BENCH_WARMUP_FRAMES: usize = 5;
const BENCH_SAMPLE_FRAMES: usize = 30;

/// Runs the fixed P3 animation-frame benchmark. The reported GPU stage is the
/// CPU-side upload, CopyResource, and Present submission cost; Presenter does
/// not expose a completion fence, so this is intentionally not labelled GPU
/// execution time.
pub(crate) fn run_bench_cli_from_args() -> Option<Result<(), String>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|argument| argument == "--bench-tiles") {
        return None;
    }
    if args.iter().any(|argument| argument != "--bench-tiles") {
        const MESSAGE: &str = "--bench-tiles 不接受额外参数";
        println!("{MESSAGE}");
        return Some(Err(MESSAGE.to_owned()));
    }
    Some(run_tiles_benchmark())
}

mod benchmark;
use benchmark::*;
mod synthetic;
use synthetic::*;
mod synthetic_state;
use synthetic_state::*;

#[cfg(test)]
mod tests;
