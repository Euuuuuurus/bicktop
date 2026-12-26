use super::*;
use bicktop_core::{ContextMenuModel, MenuCommand};

fn model_with_background_effect(
    scenario: PngScenario,
    effect: BackgroundEffect,
) -> RenderModel<'static> {
    let mut model = sample_model(scenario, 1.0, 1280, 800);
    apply_synthetic_p3_5_scenario(
        &mut model,
        scenario,
        1.0,
        1280,
        800,
        Some(PngBackgroundOverrides {
            sigma: None,
            tint_opacity: None,
            noise: None,
            effect: Some(effect),
            liquid_radius: None,
        }),
    );
    model
}

#[test]
fn main_background_overrides_inject_distinct_wallpaper_materials() {
    let _com = crate::gfx::ComGuard::new();
    for effect in [
        BackgroundEffect::Acrylic,
        BackgroundEffect::Custom,
        BackgroundEffect::Liquid,
    ] {
        let model = model_with_background_effect(PngScenario::StartPartial, effect);
        assert!(
            model.wallpaper.is_some(),
            "start must inject wallpaper for {effect:?}"
        );
    }
    let acrylic = Frame::render_model(&model_with_background_effect(
        PngScenario::StartPartial,
        BackgroundEffect::Acrylic,
    ))
    .expect("acrylic main")
    .pixels()
    .to_vec();
    let custom = Frame::render_model(&model_with_background_effect(
        PngScenario::StartPartial,
        BackgroundEffect::Custom,
    ))
    .expect("custom main")
    .pixels()
    .to_vec();
    let liquid = Frame::render_model(&model_with_background_effect(
        PngScenario::StartPartial,
        BackgroundEffect::Liquid,
    ))
    .expect("liquid main")
    .pixels()
    .to_vec();
    assert_ne!(acrylic, custom);
    assert_ne!(acrylic, liquid);
    assert_ne!(custom, liquid);
}

#[test]
fn search_popup_uses_liquid_glass_when_search_open_has_background_effect() {
    let _com = crate::gfx::ComGuard::new();
    let acrylic = Frame::render_model(&model_with_background_effect(
        PngScenario::SearchOpen,
        BackgroundEffect::Acrylic,
    ))
    .expect("acrylic search")
    .pixels()
    .to_vec();
    let model = model_with_background_effect(PngScenario::SearchOpen, BackgroundEffect::Liquid);
    let panel = model.geometry.search_panel;
    let liquid = Frame::render_model(&model).expect("liquid search");
    let changed = acrylic
        .as_chunks::<4>()
        .0
        .iter()
        .zip(liquid.pixels().as_chunks::<4>().0)
        .filter(|(left, right)| left != right)
        .count();
    assert!(
        changed > 20_000,
        "search-open must render the active material, changed={changed}"
    );
    assert!(panel.right - panel.left >= 300 && panel.bottom > panel.top);
}

#[test]
fn liquid_context_menu_renders_the_glass_popup_surface() {
    let _com = crate::gfx::ComGuard::new();
    let mut model = model_with_background_effect(PngScenario::Main, BackgroundEffect::Liquid);
    let baseline = Frame::render_model(&model)
        .expect("liquid baseline")
        .pixels()
        .to_vec();
    let menu_model = ContextMenuModel::new(vec![MenuEntry::action(
        MenuCommand::Properties,
        "Properties",
        true,
        false,
    )]);
    let menu = ContextMenuState {
        model: menu_model,
        anchor_dip: (320.0, 150.0),
        target: crate::app::ContextMenuTarget::Canvas,
        pending_hover: None,
        safe_triangle: None,
        last_pointer_dip: None,
        submenu_leave_started_at: None,
        age_ms: 0,
    };
    model.context_menu = Some(&menu);
    let frame = Frame::render_model(&model).expect("liquid menu frame");
    let changed = baseline
        .as_chunks::<4>()
        .0
        .iter()
        .zip(frame.pixels().as_chunks::<4>().0)
        .filter(|(left, right)| left != right)
        .count();
    assert!(
        changed > 1_000,
        "liquid context menu must render its rounded glass surface, changed={changed}"
    );
}

#[test]
fn main_liquid_scenic_uses_soft_gradient_and_liquid_background() {
    let _com = crate::gfx::ComGuard::new();
    assert_eq!(crate::render::navigation::BEST_MATCH_BADGE_WIDTH_DIP, 116.0);
    assert_eq!(crate::render::navigation::SEARCH_KIND_BADGE_WIDTH_DIP, 48.0);
    let model = sample_model(PngScenario::MainLiquidScenic, 1.0, 1280, 800);
    assert_eq!(model.settings.background_effect, BackgroundEffect::Liquid);
    let background = model.wallpaper.as_deref().expect("scenic wallpaper");
    assert!(background.liquid_glass_active);
    let sample_alpha = |x: u32, y: u32| {
        let index = ((y * background.width + x) * 4 + 3) as usize;
        background.pixels[index]
    };
    assert_eq!(
        sample_alpha(0, 0),
        0,
        "liquid output corner must be transparent"
    );
    assert_eq!(
        sample_alpha(background.width - 8, background.height / 2),
        255,
        "D3D11 glass pass unexpectedly left the right side empty"
    );
    assert_eq!(
        background.underlay_pixels.len(),
        (background.width * background.height * 4) as usize
    );
    let pixels = background.underlay_pixels.as_chunks::<4>().0;
    let mut maximum_step = 0_u8;
    for y in 0..background.height as usize {
        for x in 1..background.width as usize {
            let left = pixels[y * background.width as usize + x - 1];
            let right = pixels[y * background.width as usize + x];
            for channel in 0..3 {
                maximum_step = maximum_step.max(left[channel].abs_diff(right[channel]));
            }
        }
    }
    assert!(
        maximum_step <= 6,
        "rendered scenic underlay step was {maximum_step}"
    );
    assert!(Frame::render_model(&model).is_ok());
}

#[test]
fn start_window_mask_is_applied_once_to_the_complete_frame() {
    let _com = crate::gfx::ComGuard::new();
    for effect in [
        BackgroundEffect::Custom,
        BackgroundEffect::Acrylic,
        BackgroundEffect::Liquid,
    ] {
        let model = model_with_background_effect(PngScenario::StartPartial, effect);
        let frame = Frame::render_model(&model).expect("masked start frame");
        let alpha = |x: u32, y: u32| {
            let index = ((y * frame.width + x) * 4 + 3) as usize;
            frame.pixels[index]
        };
        assert_eq!(alpha(0, 0), 0, "{effect:?} leaked into top-left corner");
        assert_eq!(
            alpha(frame.width - 1, 0),
            0,
            "{effect:?} leaked into top-right corner"
        );
        assert_eq!(
            alpha(0, frame.height - 1),
            0,
            "{effect:?} leaked into bottom-left corner"
        );
        assert_eq!(
            alpha(frame.width - 1, frame.height - 1),
            0,
            "{effect:?} leaked into bottom-right corner"
        );
        assert!(
            alpha(frame.width / 2, frame.height / 2) > 0,
            "{effect:?} center became transparent"
        );
    }
}

#[test]
fn every_start_animation_has_continuous_open_and_close_frames() {
    let _com = crate::gfx::ComGuard::new();
    let progress = [0.08_f32, 0.20, 0.32, 0.44, 0.56, 0.68];
    for animation in [
        bicktop_core::StartAnimation::Slide,
        bicktop_core::StartAnimation::Fade,
        bicktop_core::StartAnimation::Scale,
    ] {
        for kind in [AnimationKind::StartOpen, AnimationKind::StartClose] {
            let frames: Vec<Frame> = progress
                .iter()
                .map(|value| {
                    let mut model = sample_model(PngScenario::StartPartial, *value, 960, 640);
                    model.settings.to_mut().start_animation = animation;
                    model.animation_kind = kind;
                    model.animation_progress = *value;
                    Frame::render_model(&model).expect("animated start frame")
                })
                .collect();
            for (index, pair) in frames.windows(2).enumerate() {
                assert!(
                    frame_difference(&pair[0], &pair[1]) > 0,
                    "{animation:?} {kind:?} stalled between frames {index} and {}",
                    index + 1
                );
            }
        }
    }

    let mut model = sample_model(PngScenario::StartPartial, 0.0, 960, 640);
    model.settings.to_mut().start_animation = bicktop_core::StartAnimation::None;
    model.animation_kind = AnimationKind::StartOpen;
    let none: Vec<Frame> = progress
        .iter()
        .map(|value| {
            model.animation_progress = *value;
            Frame::render_model(&model).expect("none animation frame")
        })
        .collect();
    assert!(
        none.windows(2)
            .all(|pair| pair[0].pixels() == pair[1].pixels())
    );
}
