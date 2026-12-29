//! Deterministic animation primitives shared by UI rendering and tests.
//!
//! All values are time-based and operate on caller-supplied deltas. The module
//! is window-system agnostic so animations can be evaluated both by the live
//! message loop and by deterministic `--render-png --t` snapshots.

use std::fmt;

use crate::tile_style::{
    HOVER_REVEAL_MS, NAV_PANEL_OFFSET_DIP, NAV_VIEW_OFFSET_DIP, PRESS_REBOUND_MS, REVEAL_ITEM_MS,
    REVEAL_MAX_DELAY_MS, REVEAL_STAGGER_MS, SCROLLBAR_FADE_DURATION_MS, SCROLLBAR_IDLE_FADE_MS,
    SMOOTH_SCROLL_TIME_CONSTANT_MS,
};
use crate::tile_ui::FOLDER_LIVE_SWAP_MS;

pub use crate::tile_style::{
    LIVE_TILE_MAX_CONCURRENT, LIVE_TILE_TRANSITION_MS, TILE_PRESS_OVERSHOOT, TILE_PRESS_SCALE,
};

/// The standard UI transition duration from the product specification.
pub const STANDARD_TRANSITION_SECONDS: f32 = 0.240;
/// Largest integration step used by [`Spring`], chosen for numerical stability.
pub const SPRING_MAX_STEP_SECONDS: f32 = 1.0 / 120.0;
/// Largest single [`Spring::step`] delta; larger gaps are clamped so a suspend
/// or debugger pause cannot trigger thousands of catch-up integrations.
pub const SPRING_MAX_DELTA_SECONDS: f32 = 10.0;
/// Default settle threshold used by [`Spring::is_settled`].
pub const SPRING_SETTLE_EPSILON: f32 = 0.0005;
/// Default settle velocity threshold used by [`Spring::is_settled`].
pub const SPRING_SETTLE_VELOCITY: f32 = 0.001;

/// A normalized easing curve. Every function maps 0 to 0 and 1 to 1.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Easing {
    Linear,
    EaseInQuad,
    EaseOutQuad,
    EaseInOutQuad,
    EaseInCubic,
    EaseOutCubic,
    EaseInOutCubic,
    EaseOutQuint,
    SmoothStep,
    /// cubic-bezier(0.22, 1, 0.36, 1), the interface standard transition.
    #[default]
    Standard,
}

impl Easing {
    /// Evaluate the easing curve at normalized progress `t`.
    ///
    /// Non-finite inputs are sanitized: `NaN` maps to the start, positive
    /// infinity to the end, and negative infinity to the start.
    #[must_use]
    pub fn apply(self, t: f32) -> f32 {
        let t = sanitize_progress(t);
        match self {
            Self::Linear => t,
            Self::EaseInQuad => t * t,
            Self::EaseOutQuad => 1.0 - (1.0 - t) * (1.0 - t),
            Self::EaseInOutQuad => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            Self::EaseInCubic => t * t * t,
            Self::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Self::EaseInOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Self::EaseOutQuint => 1.0 - (1.0 - t).powi(5),
            Self::SmoothStep => t * t * (3.0 - 2.0 * t),
            Self::Standard => cubic_bezier(0.22, 1.0, 0.36, 1.0, t),
        }
    }

    /// Returns the curve value with an exact endpoint guarantee.
    #[must_use]
    pub fn apply_clamped(self, t: f32) -> f32 {
        let t = sanitize_progress(t);
        if t <= 0.0 {
            0.0
        } else if t >= 1.0 {
            1.0
        } else {
            self.apply(t).clamp(0.0, 1.0)
        }
    }
}

impl fmt::Display for Easing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Linear => "linear",
            Self::EaseInQuad => "ease-in-quad",
            Self::EaseOutQuad => "ease-out-quad",
            Self::EaseInOutQuad => "ease-in-out-quad",
            Self::EaseInCubic => "ease-in-cubic",
            Self::EaseOutCubic => "ease-out-cubic",
            Self::EaseInOutCubic => "ease-in-out-cubic",
            Self::EaseOutQuint => "ease-out-quint",
            Self::SmoothStep => "smooth-step",
            Self::Standard => "cubic-bezier(0.22, 1, 0.36, 1)",
        })
    }
}

/// Evaluate a two-dimensional cubic Bezier easing curve.
///
/// The X coordinates are clamped to `[0, 1]` so the curve remains a function
/// of time. The solver first uses Newton iterations and falls back to
/// bisection, which guarantees convergence even on control curves with a
/// nearly flat slope.
#[must_use]
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = sanitize_progress(t);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let x1 = sanitize_unit(x1, 0.0);
    let x2 = sanitize_unit(x2, 1.0);
    let y1 = if y1.is_finite() { y1 } else { 0.0 };
    let y2 = if y2.is_finite() { y2 } else { 1.0 };

    let mut parameter = t;
    for _ in 0..8 {
        let x = bezier_axis(parameter, x1, x2) - t;
        if x.abs() <= 1.0e-6 {
            break;
        }
        let slope = bezier_slope(parameter, x1, x2);
        if slope.abs() <= 1.0e-6 {
            break;
        }
        let next = (parameter - x / slope).clamp(0.0, 1.0);
        if (next - parameter).abs() <= 1.0e-6 {
            parameter = next;
            break;
        }
        parameter = next;
    }

    if (bezier_axis(parameter, x1, x2) - t).abs() > 1.0e-5 {
        let mut low = 0.0_f32;
        let mut high = 1.0_f32;
        for _ in 0..24 {
            parameter = (low + high) * 0.5;
            let x = bezier_axis(parameter, x1, x2);
            if x < t {
                low = parameter;
            } else {
                high = parameter;
            }
        }
        parameter = (low + high) * 0.5;
    }
    bezier_axis(parameter, y1, y2)
}

fn bezier_axis(parameter: f32, control1: f32, control2: f32) -> f32 {
    let inverse = 1.0 - parameter;
    3.0 * inverse * inverse * parameter * control1
        + 3.0 * inverse * parameter * parameter * control2
        + parameter * parameter * parameter
}

fn bezier_slope(parameter: f32, control1: f32, control2: f32) -> f32 {
    let inverse = 1.0 - parameter;
    3.0 * inverse * inverse * control1
        + 6.0 * inverse * parameter * (control2 - control1)
        + 3.0 * parameter * parameter * (1.0 - control2)
}

/// Linearly interpolate between `from` and `to`.
#[must_use]
pub fn lerp(from: f32, to: f32, t: f32) -> f32 {
    let t = sanitize_progress(t);
    from + (to - from) * t
}

/// Configuration for a damped harmonic spring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

impl Default for SpringConfig {
    fn default() -> Self {
        Self::from_response(0.34, 1.0)
    }
}

impl SpringConfig {
    /// Create a spring from perceptual response time and damping ratio.
    ///
    /// `response_seconds` is the approximate period of the undamped motion;
    /// `damping_ratio` 1.0 is critically damped, values below 1 overshoot and
    /// values above 1 approach slowly without overshoot.
    #[must_use]
    pub fn from_response(response_seconds: f32, damping_ratio: f32) -> Self {
        let response = if response_seconds.is_finite() {
            response_seconds.clamp(0.01, 60.0)
        } else {
            0.34
        };
        let ratio = if damping_ratio.is_finite() {
            damping_ratio.clamp(0.0, 10.0)
        } else {
            1.0
        };
        let mass = 1.0;
        let stiffness = (2.0 * std::f32::consts::PI / response).powi(2);
        let damping = 2.0 * ratio * (stiffness * mass).sqrt();
        Self::new(stiffness, damping, mass)
    }

    /// Create a spring configuration while sanitizing invalid numeric input.
    #[must_use]
    pub fn new(stiffness: f32, damping: f32, mass: f32) -> Self {
        Self {
            stiffness: finite_positive(stiffness, 180.0),
            damping: finite_non_negative(damping, 12.0),
            mass: finite_positive(mass, 1.0),
        }
    }
}

/// Stateful damped spring integrated with fixed substeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    config: SpringConfig,
}

impl Spring {
    #[must_use]
    pub fn new(initial: f32) -> Self {
        Self::with_config(initial, initial, SpringConfig::default())
    }

    #[must_use]
    pub fn toward(initial: f32, target: f32) -> Self {
        Self::with_config(initial, target, SpringConfig::default())
    }

    #[must_use]
    pub fn with_config(initial: f32, target: f32, config: SpringConfig) -> Self {
        let value = finite_or(initial, 0.0);
        let target = finite_or(target, value);
        Self {
            value,
            velocity: 0.0,
            target,
            config: SpringConfig::new(config.stiffness, config.damping, config.mass),
        }
    }

    #[must_use]
    pub const fn value(&self) -> f32 {
        self.value
    }

    #[must_use]
    pub const fn velocity(&self) -> f32 {
        self.velocity
    }

    #[must_use]
    pub const fn target(&self) -> f32 {
        self.target
    }

    #[must_use]
    pub const fn config(&self) -> SpringConfig {
        self.config
    }

    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target;
        }
    }

    /// Preserve velocity while jumping to a new value, useful when a drag
    /// gesture hands control back to the animation system.
    pub fn set_value(&mut self, value: f32) {
        if value.is_finite() {
            self.value = value;
        }
    }

    /// Advance the spring and return its new value.
    pub fn step(&mut self, delta_seconds: f32) -> f32 {
        if !delta_seconds.is_finite() || delta_seconds <= 0.0 {
            return self.value;
        }
        let total = delta_seconds.min(SPRING_MAX_DELTA_SECONDS);
        let steps = (total / SPRING_MAX_STEP_SECONDS).ceil().max(1.0) as u32;
        let step = total / steps as f32;
        for _ in 0..steps {
            let force = -self.config.stiffness * (self.value - self.target)
                - self.config.damping * self.velocity;
            let acceleration = force / self.config.mass;
            self.velocity += acceleration * step;
            self.value += self.velocity * step;
            if !self.value.is_finite() || !self.velocity.is_finite() {
                self.value = self.target;
                self.velocity = 0.0;
                break;
            }
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
        self.value
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() <= SPRING_SETTLE_EPSILON
            && self.velocity.abs() <= SPRING_SETTLE_VELOCITY
    }

    pub fn finish(&mut self) {
        self.value = self.target;
        self.velocity = 0.0;
    }
}

/// Repetition behavior for [`Timeline`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LoopMode {
    #[default]
    Once,
    Loop,
    PingPong,
}

/// A small wall-clock-agnostic timeline with speed control and loop modes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    duration: f32,
    elapsed: f32,
    mode: LoopMode,
    speed: f32,
    playing: bool,
}

impl Timeline {
    const MIN_DURATION_SECONDS: f32 = 1.0e-5;
    const MAX_SPEED: f32 = 32.0;

    #[must_use]
    pub fn new(duration_seconds: f32) -> Self {
        Self {
            duration: finite_positive(duration_seconds, 1.0).max(Self::MIN_DURATION_SECONDS),
            elapsed: 0.0,
            mode: LoopMode::Once,
            speed: 1.0,
            playing: true,
        }
    }

    #[must_use]
    pub fn with_mode(mut self, mode: LoopMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub const fn duration(&self) -> f32 {
        self.duration
    }

    #[must_use]
    pub const fn elapsed(&self) -> f32 {
        self.elapsed
    }

    #[must_use]
    pub const fn mode(&self) -> LoopMode {
        self.mode
    }

    #[must_use]
    pub const fn speed(&self) -> f32 {
        self.speed
    }

    #[must_use]
    pub const fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn play(&mut self) {
        if !self.is_finished() {
            self.playing = true;
        }
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = speed.abs().min(Self::MAX_SPEED);
        }
    }

    /// Advance by `delta_seconds`; returns whether the normalized time changed.
    pub fn advance(&mut self, delta_seconds: f32) -> bool {
        if !self.playing || !delta_seconds.is_finite() || delta_seconds <= 0.0 {
            return false;
        }
        if self.is_finished() {
            return false;
        }
        let delta = delta_seconds.min(60.0) * self.speed;
        if delta <= 0.0 {
            return false;
        }
        let previous = self.elapsed;
        self.elapsed += delta;
        match self.mode {
            LoopMode::Once => {
                if self.elapsed >= self.duration {
                    self.elapsed = self.duration;
                    self.playing = false;
                }
            }
            LoopMode::Loop => {
                self.elapsed %= self.duration;
                if self.elapsed < 0.0 {
                    self.elapsed += self.duration;
                }
            }
            LoopMode::PingPong => {
                let cycle = self.duration * 2.0;
                self.elapsed %= cycle;
                if self.elapsed < 0.0 {
                    self.elapsed += cycle;
                }
            }
        }
        (self.elapsed - previous).abs() > f32::EPSILON
    }

    /// Jump within the first duration interval.
    pub fn seek_seconds(&mut self, seconds: f32) {
        let seconds = finite_non_negative(seconds, 0.0);
        self.elapsed = match self.mode {
            LoopMode::Once => seconds.clamp(0.0, self.duration),
            LoopMode::Loop | LoopMode::PingPong => seconds.rem_euclid(self.duration),
        };
        if self.mode == LoopMode::Once && self.elapsed >= self.duration {
            self.playing = false;
        }
    }

    /// Jump to normalized progress within the first duration interval.
    pub fn seek_progress(&mut self, progress: f32) {
        let progress = sanitize_progress(progress);
        self.seek_seconds(progress * self.duration);
    }

    /// Normalized output in `[0, 1]`, including ping-pong reversal.
    #[must_use]
    pub fn progress(&self) -> f32 {
        match self.mode {
            LoopMode::Once => (self.elapsed / self.duration).clamp(0.0, 1.0),
            LoopMode::Loop => (self.elapsed / self.duration).clamp(0.0, 1.0),
            LoopMode::PingPong => {
                let cycle = self.duration * 2.0;
                let position = self.elapsed.rem_euclid(cycle);
                if position <= self.duration {
                    position / self.duration
                } else {
                    (cycle - position) / self.duration
                }
            }
        }
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.mode == LoopMode::Once && self.elapsed >= self.duration
    }

    pub fn reset(&mut self) {
        self.elapsed = 0.0;
        self.playing = true;
    }
}

/// One keyframe in a [`KeyframeTrack`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    pub time: f32,
    pub value: f32,
}

impl Keyframe {
    #[must_use]
    pub const fn new(time: f32, value: f32) -> Self {
        Self { time, value }
    }
}

/// Reasons a keyframe track could not be constructed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrackError {
    Empty,
    NonFinite,
    DuplicateTime,
}

impl fmt::Display for TrackError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Empty => "keyframe track must contain at least one keyframe",
            Self::NonFinite => "keyframe time and value must be finite",
            Self::DuplicateTime => "keyframe times must be unique",
        })
    }
}

impl std::error::Error for TrackError {}

/// Piecewise scalar keyframe track with a shared easing curve.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyframeTrack {
    keyframes: Vec<Keyframe>,
    easing: Easing,
}

impl KeyframeTrack {
    /// Build a track, sorting keyframes by time and rejecting malformed input.
    pub fn new(mut keyframes: Vec<Keyframe>, easing: Easing) -> Result<Self, TrackError> {
        if keyframes.is_empty() {
            return Err(TrackError::Empty);
        }
        if keyframes
            .iter()
            .any(|frame| !frame.time.is_finite() || !frame.value.is_finite())
        {
            return Err(TrackError::NonFinite);
        }
        keyframes.sort_by(|left, right| left.time.total_cmp(&right.time));
        if keyframes
            .windows(2)
            .any(|pair| pair[0].time.total_cmp(&pair[1].time) == std::cmp::Ordering::Equal)
        {
            return Err(TrackError::DuplicateTime);
        }
        Ok(Self { keyframes, easing })
    }

    #[must_use]
    pub fn keyframes(&self) -> &[Keyframe] {
        &self.keyframes
    }

    #[must_use]
    pub const fn easing(&self) -> Easing {
        self.easing
    }

    /// Sample the track at `time`; values outside the range clamp to endpoints.
    #[must_use]
    pub fn sample(&self, time: f32) -> f32 {
        let time = finite_or(time, 0.0);
        let Some(first) = self.keyframes.first() else {
            return 0.0;
        };
        let Some(last) = self.keyframes.last() else {
            return first.value;
        };
        if time <= first.time {
            return first.value;
        }
        if time >= last.time {
            return last.value;
        }
        for pair in self.keyframes.windows(2) {
            let left = pair[0];
            let right = pair[1];
            if time <= right.time {
                let span = right.time - left.time;
                let local = if span <= f32::EPSILON {
                    1.0
                } else {
                    (time - left.time) / span
                };
                let eased = self.easing.apply(local);
                return left.value + (right.value - left.value) * eased;
            }
        }
        last.value
    }
}

/// Evaluated visual state of one tile in a staggered reveal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RevealItem {
    pub progress: f32,
    pub opacity: f32,
    pub offset_dip: f32,
}

/// Scaled timeline for read-order tile reveals. A non-positive speed disables
/// animation and evaluates every item at its exact final state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RevealTimeline {
    scale: f32,
    stagger_ms: u32,
    max_delay_ms: u32,
    item_duration_ms: u32,
    total_duration_ms: u32,
    offset_dip: f32,
}

impl RevealTimeline {
    #[must_use]
    pub fn new(scale: f32) -> Self {
        Self::new_with_mode(scale, crate::TileRevealMode::Staggered)
    }

    #[must_use]
    pub fn new_with_mode(scale: f32, mode: crate::TileRevealMode) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale.clamp(0.01, 100.0)
        } else {
            0.0
        };
        if scale == 0.0 {
            return Self {
                scale,
                stagger_ms: 0,
                max_delay_ms: 0,
                item_duration_ms: 0,
                total_duration_ms: 0,
                offset_dip: 0.0,
            };
        }
        match mode {
            crate::TileRevealMode::Staggered => {
                let stagger_ms = ((REVEAL_STAGGER_MS as f32) / scale).round().max(1.0) as u32;
                let max_delay_ms = ((REVEAL_MAX_DELAY_MS as f32) / scale).round().max(1.0) as u32;
                let item_duration_ms = ((REVEAL_ITEM_MS as f32) / scale).round().max(1.0) as u32;
                Self {
                    scale,
                    stagger_ms,
                    max_delay_ms,
                    item_duration_ms,
                    total_duration_ms: max_delay_ms.saturating_add(item_duration_ms),
                    offset_dip: 16.0,
                }
            }
            crate::TileRevealMode::Simplified => {
                let item_duration_ms = (130.0 / scale).round().max(1.0) as u32;
                Self {
                    scale,
                    stagger_ms: 0,
                    max_delay_ms: 0,
                    item_duration_ms,
                    total_duration_ms: item_duration_ms,
                    offset_dip: 6.0,
                }
            }
        }
    }

    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.scale > 0.0
    }

    #[must_use]
    pub const fn total_duration_ms(&self) -> u32 {
        self.total_duration_ms
    }

    #[must_use]
    pub fn delay_ms(&self, index: usize) -> u32 {
        if !self.enabled() || self.stagger_ms == 0 || self.max_delay_ms == 0 {
            return 0;
        }
        let stagger_count = (self.max_delay_ms / self.stagger_ms.max(1)) as usize;
        let uncapped = index.min(stagger_count) as u32 * self.stagger_ms;
        uncapped.min(self.max_delay_ms)
    }

    #[must_use]
    pub fn evaluate(&self, index: usize, elapsed_ms: u32) -> RevealItem {
        if !self.enabled() || self.item_duration_ms == 0 {
            return RevealItem {
                progress: 1.0,
                opacity: 1.0,
                offset_dip: 0.0,
            };
        }
        let delay = self.delay_ms(index);
        if elapsed_ms <= delay {
            return RevealItem {
                progress: 0.0,
                opacity: 0.0,
                offset_dip: self.offset_dip,
            };
        }
        let local = (elapsed_ms - delay) as f32 / self.item_duration_ms as f32;
        if local >= 1.0 {
            return RevealItem {
                progress: 1.0,
                opacity: 1.0,
                offset_dip: 0.0,
            };
        }
        let eased = Easing::EaseOutCubic.apply_clamped(local);
        RevealItem {
            progress: eased,
            opacity: eased.clamp(0.0, 1.0),
            offset_dip: self.offset_dip * (1.0 - eased),
        }
    }
}

/// Eased hover-reveal progress. The caller supplies already time-scaled
/// elapsed/duration values so system preferences and UI speed stay unified.
#[must_use]
pub fn hover_reveal_progress(elapsed_ms: u32, duration_ms: u32) -> f32 {
    if duration_ms == 0 || elapsed_ms >= duration_ms {
        return 1.0;
    }
    Easing::EaseOutCubic.apply_clamped(elapsed_ms as f32 / duration_ms.max(1) as f32)
}

/// Duration-independent terminal guard shared by P3.5 navigation motion.
#[must_use]
fn nav_motion_fraction(elapsed_ms: u32, duration_ms: u32) -> Option<f32> {
    if duration_ms == 0 || elapsed_ms >= duration_ms {
        Some(1.0)
    } else {
        Some(elapsed_ms as f32 / duration_ms.max(1) as f32)
    }
}

/// Win10 view/view entering curve from the P3.5 specification.
#[must_use]
pub fn nav_view_ease(progress: f32) -> f32 {
    cubic_bezier(0.0, 0.0, 0.0, 1.0, progress)
}

/// Progress for the incoming List/Tiles/Categories view. A zero duration is
/// the reduced-motion terminal state and resolves directly to one.
#[must_use]
pub fn nav_view_enter_progress(elapsed_ms: u32, duration_ms: u32) -> f32 {
    let fraction = nav_motion_fraction(elapsed_ms, duration_ms).unwrap_or(1.0);
    nav_view_ease(fraction)
}

/// Opacity for an exiting view or flyout using `cubic-bezier(1,0,1,1)`.
#[must_use]
pub fn nav_view_exit_opacity(elapsed_ms: u32, duration_ms: u32) -> f32 {
    let fraction = nav_motion_fraction(elapsed_ms, duration_ms).unwrap_or(1.0);
    if duration_ms == 0 || elapsed_ms >= duration_ms {
        return 0.0;
    }
    1.0 - cubic_bezier(1.0, 0.0, 1.0, 1.0, fraction)
}

/// Incoming view offset: starts 150 DIP below and rises to its final position.
#[must_use]
pub fn nav_view_enter_offset_dip(elapsed_ms: u32, duration_ms: u32) -> f32 {
    lerp(
        NAV_VIEW_OFFSET_DIP,
        0.0,
        nav_view_enter_progress(elapsed_ms, duration_ms),
    )
}

/// Eased opacity for a Search/Power flyout entering from below.
#[must_use]
pub fn nav_panel_enter_opacity(elapsed_ms: u32, duration_ms: u32) -> f32 {
    let fraction = nav_motion_fraction(elapsed_ms, duration_ms).unwrap_or(1.0);
    nav_view_ease(fraction).clamp(0.0, 1.0)
}

/// Incoming flyout vertical offset: +150 DIP below to its resting position.
#[must_use]
pub fn nav_panel_enter_offset_dip(elapsed_ms: u32, duration_ms: u32) -> f32 {
    lerp(
        NAV_PANEL_OFFSET_DIP,
        0.0,
        nav_panel_enter_opacity(elapsed_ms, duration_ms),
    )
}

/// Flyout exit offset: from rest downwards by 150 DIP over 150 ms.
#[must_use]
pub fn nav_panel_exit_offset_dip(elapsed_ms: u32, duration_ms: u32) -> f32 {
    let fraction = nav_motion_fraction(elapsed_ms, duration_ms).unwrap_or(1.0);
    NAV_PANEL_OFFSET_DIP * cubic_bezier(1.0, 0.0, 1.0, 1.0, fraction)
}

/// Eased opacity for a flyout fading out after its logical close has committed.
#[must_use]
pub fn nav_panel_exit_opacity(elapsed_ms: u32, duration_ms: u32) -> f32 {
    nav_view_exit_opacity(elapsed_ms, duration_ms)
}

/// Power menu entry offset: 24 DIP below to its resting position.
#[must_use]
pub fn nav_power_enter_offset_dip(elapsed_ms: u32, duration_ms: u32) -> f32 {
    let fraction = nav_motion_fraction(elapsed_ms, duration_ms).unwrap_or(1.0);
    let eased = cubic_bezier(0.0, 0.0, 0.0, 1.0, fraction).clamp(0.0, 1.0);
    crate::tile_style::NAV_POWER_OFFSET_DIP * (1.0 - eased)
}

/// Progress for a hover or pressed rail/row state. Zero duration resolves to
/// the active terminal state immediately for reduced-motion users.
#[must_use]
pub fn nav_control_progress(elapsed_ms: u32, duration_ms: u32) -> f32 {
    let fraction = nav_motion_fraction(elapsed_ms, duration_ms).unwrap_or(1.0);
    Easing::EaseOutCubic.apply_clamped(fraction)
}

/// Pressed rail button scale, settling at the Win10 0.97 factor.
#[must_use]
pub fn nav_pressed_scale(elapsed_ms: u32, duration_ms: u32) -> f32 {
    lerp(
        1.0,
        TILE_PRESS_SCALE,
        nav_control_progress(elapsed_ms, duration_ms),
    )
}
/// Scale for the 160 ms release rebound. It starts at the specified pressed
/// scale, overshoots the resting size, then settles back to 1.0.
#[must_use]
pub fn tile_press_rebound_scale(elapsed_ms: u32, duration_ms: u32) -> f32 {
    tile_press_rebound_scale_from(TILE_PRESS_SCALE, elapsed_ms, duration_ms)
}

/// Eased compression from rest to the fully pressed tile scale.
#[must_use]
pub fn tile_press_enter_scale(elapsed_ms: u32, duration_ms: u32) -> f32 {
    if duration_ms == 0 || elapsed_ms >= duration_ms {
        return TILE_PRESS_SCALE;
    }
    lerp(
        1.0,
        TILE_PRESS_SCALE,
        Easing::EaseOutCubic.apply_clamped(elapsed_ms as f32 / duration_ms as f32),
    )
}

/// Release rebound that continues from the scale visible at pointer-up.
#[must_use]
pub fn tile_press_rebound_scale_from(start_scale: f32, elapsed_ms: u32, duration_ms: u32) -> f32 {
    if duration_ms == 0 || elapsed_ms >= duration_ms {
        return 1.0;
    }
    let progress = elapsed_ms as f32 / duration_ms.max(1) as f32;
    let overshoot = 1.0 + TILE_PRESS_OVERSHOOT;
    if progress < 0.65 {
        let local = Easing::EaseOutCubic.apply_clamped(progress / 0.65);
        lerp(
            start_scale.clamp(TILE_PRESS_SCALE, overshoot),
            overshoot,
            local,
        )
    } else {
        let local = Easing::EaseInOutCubic.apply_clamped((progress - 0.65) / 0.35);
        lerp(overshoot, 1.0, local)
    }
}

/// Exact exponential-decay integration for smooth wheel scrolling using
/// sub-millisecond floating-point delta time.
#[must_use]
pub fn smooth_scroll_step_f32(
    current: f32,
    target: f32,
    delta_ms: f32,
    time_constant_ms: f32,
) -> f32 {
    let target = finite_or(target, 0.0);
    let current = finite_or(current, target);
    if !delta_ms.is_finite() || delta_ms <= 0.0 {
        return current;
    }
    if !time_constant_ms.is_finite() || time_constant_ms <= 0.0 {
        return target;
    }
    let remaining = (current - target)
        * (-delta_ms / time_constant_ms.max(SMOOTH_SCROLL_TIME_CONSTANT_MS * 0.05)).exp();
    if remaining.abs() <= 0.01 {
        target
    } else {
        target + remaining
    }
}

/// Exact exponential-decay integration for smooth wheel scrolling.
#[must_use]
pub fn smooth_scroll_step(current: f32, target: f32, delta_ms: u32, time_constant_ms: f32) -> f32 {
    smooth_scroll_step_f32(current, target, delta_ms as f32, time_constant_ms)
}

/// Returns whether exponential smooth scrolling still needs animation frames.
/// The threshold matches [`smooth_scroll_step`], which snaps to the target once
/// the remaining distance is at most 0.01 DIP.
#[must_use]
pub fn smooth_scroll_is_active(current: f32, target: f32) -> bool {
    let target = finite_or(target, 0.0);
    let current = finite_or(current, target);
    (current - target).abs() > 0.01
}

/// Scrollbar opacity after `idle_ms` without pointer or wheel activity.
/// A hovered or dragged scrollbar stays fully visible; otherwise it holds for
/// two seconds and then fades over 280 ms with an ease-out curve.
#[must_use]
pub fn scrollbar_opacity(idle_ms: u32, hovered_or_dragging: bool) -> f32 {
    if hovered_or_dragging || idle_ms <= SCROLLBAR_IDLE_FADE_MS {
        return 1.0;
    }
    if SCROLLBAR_FADE_DURATION_MS == 0 {
        return 0.0;
    }
    let fade_elapsed = idle_ms - SCROLLBAR_IDLE_FADE_MS;
    if fade_elapsed >= SCROLLBAR_FADE_DURATION_MS {
        return 0.0;
    }
    1.0 - Easing::EaseOutCubic
        .apply_clamped(fade_elapsed as f32 / SCROLLBAR_FADE_DURATION_MS as f32)
}

/// Pseudo-random phase assignment for visible live tiles. IDs are hashed and
/// ranked, then spread over at most 21 slots of at least 380 ms; each slot
/// carries at most three tiles, guaranteeing the concurrency cap. The schedule
/// is derived from the 6 second dwell window and 380 ms transition.
/// visible tiles rotate per cycle; extras remain on the title face.
#[must_use]
pub fn live_tile_phase_offsets(tile_ids: &[&str]) -> Vec<Option<u32>> {
    let slot_count_max = (FOLDER_LIVE_SWAP_MS / LIVE_TILE_TRANSITION_MS) as usize;
    let max_scheduled = slot_count_max * LIVE_TILE_MAX_CONCURRENT;
    let mut ranked: Vec<(u64, usize)> = tile_ids
        .iter()
        .enumerate()
        .map(|(index, id)| (stable_live_tile_hash(id), index))
        .collect();
    ranked.sort_by_key(|(hash, index)| (*hash, *index));
    ranked.truncate(max_scheduled);
    let scheduled = ranked.len();
    let mut phases = vec![None; tile_ids.len()];
    if scheduled == 0 {
        return phases;
    }
    let slot_count = scheduled.div_ceil(LIVE_TILE_MAX_CONCURRENT).max(1);
    let slot_width_ms = FOLDER_LIVE_SWAP_MS / slot_count as u32;
    for (rank, (_, index)) in ranked.into_iter().enumerate() {
        phases[index] = Some((rank % slot_count) as u32 * slot_width_ms);
    }
    phases
}

#[must_use]
pub fn stable_live_tile_hash(value: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// One vertical face swap, always expressed from the outgoing face to the
/// incoming face. Rendering moves the outgoing face up by `eased_progress`
/// and the incoming face down by `1 - eased_progress`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveTileTransition {
    pub from_preview: bool,
    pub to_preview: bool,
    pub progress: f32,
    pub eased_progress: f32,
}

/// Evaluated live-tile state. When `transition` is `None`, `preview_face`
/// selects the resting face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveTileVisual {
    pub preview_face: bool,
    pub transition: Option<LiveTileTransition>,
}

impl LiveTileVisual {
    #[must_use]
    pub const fn resting(preview_face: bool) -> Self {
        Self {
            preview_face,
            transition: None,
        }
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.transition.is_some()
    }
}

/// Evaluate one deterministic 6-second live-tile cycle. The caller scales
/// `clock_ms` by the UI animation speed (zero disables live tiles entirely)
/// while `transition_ms` is the scaled 380 ms swap duration.
#[must_use]
pub fn live_tile_visual(
    phase_offset_ms: Option<u32>,
    clock_ms: u64,
    transition_ms: u32,
) -> LiveTileVisual {
    if transition_ms == 0 {
        return LiveTileVisual::resting(false);
    }
    let Some(phase) = phase_offset_ms else {
        return LiveTileVisual::resting(false);
    };
    let cycle_ms = u64::from(FOLDER_LIVE_SWAP_MS.max(1));
    let eye = clock_ms.saturating_add(u64::from(phase));
    let cycle = eye / cycle_ms;
    let local_ms = eye % cycle_ms;
    let target_preview = cycle.is_multiple_of(2);
    let transition = u64::from(transition_ms.min(FOLDER_LIVE_SWAP_MS));
    if local_ms < transition {
        let progress = (local_ms as f32 / transition as f32).clamp(0.0, 1.0);
        LiveTileVisual {
            preview_face: target_preview,
            transition: Some(LiveTileTransition {
                from_preview: !target_preview,
                to_preview: target_preview,
                progress,
                eased_progress: Easing::EaseInOutCubic.apply_clamped(progress),
            }),
        }
    } else {
        LiveTileVisual::resting(target_preview)
    }
}

/// Delay until one live tile starts its next 380 ms face swap. A value of
/// `Some(0)` means a transition is already active and the caller should run
/// continuous animation frames. `None` means the tile never rotates.
#[must_use]
pub fn live_tile_next_wake_delay_ms(
    phase_offset_ms: Option<u32>,
    clock_ms: u64,
    transition_ms: u32,
) -> Option<u32> {
    if transition_ms == 0 {
        return None;
    }
    let phase = phase_offset_ms?;
    let cycle_ms = u64::from(FOLDER_LIVE_SWAP_MS.max(1));
    let eye = clock_ms.saturating_add(u64::from(phase));
    let local_ms = eye % cycle_ms;
    let transition_ms = u64::from(transition_ms.min(FOLDER_LIVE_SWAP_MS));
    if local_ms < transition_ms {
        Some(0)
    } else {
        u32::try_from(cycle_ms - local_ms).ok()
    }
}

/// Earliest sparse wake-up needed by any visible live tile.
#[must_use]
pub fn live_tile_next_wake_ms(
    phases: &[Option<u32>],
    clock_ms: u64,
    transition_ms: u32,
) -> Option<u32> {
    phases
        .iter()
        .filter_map(|phase| live_tile_next_wake_delay_ms(*phase, clock_ms, transition_ms))
        .min()
}

/// Default hover duration in unscaled milliseconds, retained here so tests
/// can verify the shared specification constants without duplicating values.
#[must_use]
pub const fn hover_reveal_duration_ms() -> u32 {
    HOVER_REVEAL_MS
}

/// Default release rebound duration in unscaled milliseconds.
#[must_use]
pub const fn press_rebound_duration_ms() -> u32 {
    PRESS_REBOUND_MS
}

fn sanitize_progress(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else if value.is_infinite() {
        if value.is_sign_positive() { 1.0 } else { 0.0 }
    } else {
        value.clamp(0.0, 1.0)
    }
}

fn sanitize_unit(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn finite_positive(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn finite_non_negative(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f32, expected: f32, tolerance: f32) -> bool {
        (actual - expected).abs() <= tolerance
    }

    #[test]
    fn linear_easing_is_identity_inside_the_unit_interval() {
        for value in [0.0, 0.125, 0.5, 0.875, 1.0] {
            assert_eq!(Easing::Linear.apply(value), value);
        }
    }

    #[test]
    fn every_easing_has_exact_endpoints() {
        for easing in [
            Easing::Linear,
            Easing::EaseInQuad,
            Easing::EaseOutQuad,
            Easing::EaseInOutQuad,
            Easing::EaseInCubic,
            Easing::EaseOutCubic,
            Easing::EaseInOutCubic,
            Easing::EaseOutQuint,
            Easing::SmoothStep,
            Easing::Standard,
        ] {
            assert_eq!(easing.apply(0.0), 0.0, "{easing}");
            assert_eq!(easing.apply_clamped(1.0), 1.0, "{easing}");
        }
    }

    #[test]
    fn easing_clamps_out_of_range_progress() {
        assert_eq!(Easing::EaseInCubic.apply(-3.0), 0.0);
        assert_eq!(Easing::EaseInCubic.apply(4.0), 1.0);
    }

    #[test]
    fn easing_sanitizes_non_finite_progress() {
        assert_eq!(Easing::EaseOutQuad.apply(f32::NAN), 0.0);
        assert_eq!(Easing::EaseOutQuad.apply(f32::NEG_INFINITY), 0.0);
        assert_eq!(Easing::EaseOutQuad.apply(f32::INFINITY), 1.0);
    }

    #[test]
    fn cubic_bezier_linear_controls_match_linear_curve() {
        for t in [0.1, 0.25, 0.5, 0.75, 0.9] {
            let actual = cubic_bezier(0.0, 0.0, 1.0, 1.0, t);
            assert!(close(actual, t, 1.0e-4), "t={t}, actual={actual}");
        }
    }

    #[test]
    fn standard_curve_is_fast_in_the_middle_and_soft_at_the_end() {
        let quarter = Easing::Standard.apply_clamped(0.25);
        let half = Easing::Standard.apply_clamped(0.5);
        let tail = Easing::Standard.apply_clamped(0.95);
        assert!(quarter > 0.5);
        assert!(half > 0.85);
        assert!(tail > 0.98 && tail < 1.0);
    }

    #[test]
    fn standard_curve_is_monotonic() {
        let mut previous = 0.0;
        for step in 0..=100 {
            let current = Easing::Standard.apply(step as f32 / 100.0);
            assert!(current + 1.0e-6 >= previous, "step={step}");
            previous = current;
        }
    }

    #[test]
    fn bezier_sanitizes_invalid_control_points_and_time() {
        assert_eq!(
            cubic_bezier(f32::NAN, f32::NAN, f32::NAN, f32::NAN, 0.0),
            0.0
        );
        assert_eq!(cubic_bezier(0.22, 1.0, 0.36, 1.0, f32::INFINITY), 1.0);
        let midpoint = cubic_bezier(f32::NAN, f32::INFINITY, f32::INFINITY, f32::NAN, 0.5);
        assert!(midpoint.is_finite());
    }

    #[test]
    fn easing_display_names_are_stable() {
        assert_eq!(
            Easing::Standard.to_string(),
            "cubic-bezier(0.22, 1, 0.36, 1)"
        );
        assert_eq!(Easing::SmoothStep.to_string(), "smooth-step");
    }

    #[test]
    fn lerp_interpolates_and_clamps_progress() {
        assert_eq!(lerp(10.0, 20.0, 0.25), 12.5);
        assert_eq!(lerp(10.0, 20.0, -2.0), 10.0);
        assert_eq!(lerp(10.0, 20.0, 2.0), 20.0);
    }

    #[test]
    fn spring_config_from_response_computes_critical_damping() {
        let config = SpringConfig::from_response(0.5, 1.0);
        let critical = 2.0 * (config.stiffness * config.mass).sqrt();
        assert!(close(config.damping, critical, 0.001));
    }

    #[test]
    fn spring_config_sanitizes_invalid_values() {
        let config = SpringConfig::new(f32::NAN, f32::INFINITY, 0.0);
        assert_eq!(config, SpringConfig::new(180.0, 12.0, 1.0));
        let response = SpringConfig::from_response(-5.0, f32::NAN);
        assert!(response.stiffness.is_finite() && response.damping.is_finite());
    }

    #[test]
    fn critically_damped_spring_converges_without_large_overshoot() {
        let mut spring = Spring::toward(0.0, 1.0);
        for _ in 0..240 {
            spring.step(1.0 / 60.0);
        }
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 1.0);
        assert!(spring.velocity().abs() <= f32::EPSILON);
    }

    #[test]
    fn critically_damped_spring_has_bounded_transient_overshoot() {
        let mut spring = Spring::toward(0.0, 1.0);
        let mut peak = 0.0_f32;
        for _ in 0..60 {
            peak = peak.max(spring.step(1.0 / 120.0));
        }
        assert!(peak < 1.02, "unexpected overshoot: {peak}");
        assert!(spring.value() > 0.8);
    }

    #[test]
    fn underdamped_spring_overshoots_and_eventually_settles() {
        let config = SpringConfig::new(220.0, 12.0, 1.0);
        let mut spring = Spring::with_config(0.0, 1.0, config);
        let mut peak = 0.0_f32;
        for _ in 0..480 {
            peak = peak.max(spring.step(1.0 / 120.0));
        }
        assert!(peak > 1.05, "expected overshoot, peak={peak}");
        assert!(spring.is_settled());
        assert_eq!(spring.value(), 1.0);
    }

    #[test]
    fn spring_ignores_invalid_delta_and_keeps_state() {
        let mut spring = Spring::toward(2.0, 5.0);
        assert_eq!(spring.step(0.0), 2.0);
        assert_eq!(spring.step(-1.0), 2.0);
        assert_eq!(spring.step(f32::NAN), 2.0);
        assert_eq!(spring.step(f32::INFINITY), 2.0);
        assert_eq!(spring.velocity(), 0.0);
    }

    #[test]
    fn spring_retargets_without_resetting_motion() {
        let mut spring = Spring::toward(0.0, 1.0);
        for _ in 0..8 {
            spring.step(1.0 / 60.0);
        }
        let velocity = spring.velocity();
        spring.set_target(0.5);
        assert_eq!(spring.target(), 0.5);
        assert_eq!(spring.velocity(), velocity);
        spring.set_target(f32::NAN);
        assert_eq!(spring.target(), 0.5);
    }

    #[test]
    fn spring_finish_snaps_exactly_to_target() {
        let mut spring = Spring::toward(10.0, 42.0);
        spring.finish();
        assert_eq!(spring.value(), 42.0);
        assert_eq!(spring.velocity(), 0.0);
        assert!(spring.is_settled());
    }

    #[test]
    fn spring_restricts_one_long_delta_for_stability() {
        let config = SpringConfig::new(10_000.0, 0.0, 1.0);
        let mut spring = Spring::with_config(0.0, 1.0, config);
        let value = spring.step(1000.0);
        assert!(value.is_finite());
        assert!(spring.velocity().is_finite());
    }

    #[test]
    fn timeline_once_advances_to_exact_end_and_stops() {
        let mut timeline = Timeline::new(0.24);
        assert!(timeline.advance(0.1));
        assert!(close(timeline.progress(), 0.1 / 0.24, 1.0e-6));
        assert!(timeline.advance(1.0));
        assert_eq!(timeline.progress(), 1.0);
        assert!(timeline.is_finished());
        assert!(!timeline.is_playing());
        assert!(!timeline.advance(0.1));
    }

    #[test]
    fn timeline_pause_freezes_progress_and_play_resumes() {
        let mut timeline = Timeline::new(1.0);
        timeline.advance(0.25);
        timeline.pause();
        assert!(!timeline.advance(0.5));
        assert_eq!(timeline.progress(), 0.25);
        timeline.play();
        assert!(timeline.advance(0.25));
        assert_eq!(timeline.progress(), 0.5);
    }

    #[test]
    fn timeline_loop_wraps_instead_of_finishing() {
        let mut timeline = Timeline::new(0.5).with_mode(LoopMode::Loop);
        timeline.advance(0.625);
        assert!(close(timeline.progress(), 0.25, 1.0e-6));
        assert!(!timeline.is_finished());
        assert!(timeline.is_playing());
    }

    #[test]
    fn timeline_pingpong_reverses_on_the_second_half() {
        let mut timeline = Timeline::new(1.0).with_mode(LoopMode::PingPong);
        timeline.advance(0.5);
        assert!(close(timeline.progress(), 0.5, 1.0e-6));
        timeline.advance(0.5);
        assert!(close(timeline.progress(), 1.0, 1.0e-6));
        timeline.advance(0.25);
        assert!(close(timeline.progress(), 0.75, 1.0e-6));
    }

    #[test]
    fn timeline_speed_scales_elapsed_and_is_sanitized() {
        let mut timeline = Timeline::new(2.0);
        timeline.set_speed(2.0);
        timeline.advance(0.25);
        assert!(close(timeline.progress(), 0.25, 1.0e-6));
        timeline.set_speed(f32::NAN);
        assert_eq!(timeline.speed(), 2.0);
        timeline.set_speed(-8.0);
        assert_eq!(timeline.speed(), 8.0);
        timeline.set_speed(1000.0);
        assert_eq!(timeline.speed(), Timeline::MAX_SPEED);
    }

    #[test]
    fn timeline_seek_and_reset_apply_mode_rules() {
        let mut timeline = Timeline::new(1.0);
        timeline.seek_progress(0.4);
        assert!(close(timeline.progress(), 0.4, 1.0e-6));
        timeline.seek_progress(2.0);
        assert!(timeline.is_finished());
        timeline.reset();
        assert_eq!(timeline.progress(), 0.0);
        assert!(timeline.is_playing());
        let mut looping = Timeline::new(1.0).with_mode(LoopMode::Loop);
        looping.seek_seconds(1.25);
        assert!(close(looping.progress(), 0.25, 1.0e-6));
    }

    #[test]
    fn timeline_sanitizes_invalid_duration_and_delta() {
        let mut timeline = Timeline::new(f32::NAN);
        assert_eq!(timeline.duration(), 1.0);
        assert!(!timeline.advance(f32::NAN));
        assert!(!timeline.advance(-5.0));
        assert_eq!(timeline.progress(), 0.0);
    }

    #[test]
    fn keyframe_track_samples_and_clamps_endpoints() {
        let track = KeyframeTrack::new(
            vec![
                Keyframe::new(0.0, 10.0),
                Keyframe::new(1.0, 20.0),
                Keyframe::new(2.0, 0.0),
            ],
            Easing::Linear,
        )
        .expect("valid track");
        assert_eq!(track.sample(-1.0), 10.0);
        assert_eq!(track.sample(0.5), 15.0);
        assert_eq!(track.sample(1.5), 10.0);
        assert_eq!(track.sample(9.0), 0.0);
    }

    #[test]
    fn keyframe_track_sorts_frames_before_sampling() {
        let track = KeyframeTrack::new(
            vec![Keyframe::new(1.0, 100.0), Keyframe::new(0.0, 0.0)],
            Easing::Linear,
        )
        .expect("valid track");
        assert_eq!(track.keyframes()[0].time, 0.0);
        assert_eq!(track.sample(0.25), 25.0);
    }

    #[test]
    fn keyframe_track_applies_easing_and_handles_single_frame() {
        let track = KeyframeTrack::new(
            vec![Keyframe::new(0.0, 0.0), Keyframe::new(0.5, 100.0)],
            Easing::EaseInQuad,
        )
        .expect("valid track");
        assert!(close(track.sample(0.25), 25.0, 0.001));
        let single = KeyframeTrack::new(vec![Keyframe::new(2.0, 7.0)], Easing::Linear)
            .expect("single frame");
        assert_eq!(single.sample(-100.0), 7.0);
        assert_eq!(single.sample(100.0), 7.0);
    }

    #[test]
    fn keyframe_track_rejects_empty_non_finite_and_duplicate_frames() {
        assert_eq!(
            KeyframeTrack::new(Vec::new(), Easing::Linear),
            Err(TrackError::Empty)
        );
        assert_eq!(
            KeyframeTrack::new(vec![Keyframe::new(f32::NAN, 1.0)], Easing::Linear),
            Err(TrackError::NonFinite)
        );
        assert_eq!(
            KeyframeTrack::new(
                vec![Keyframe::new(0.0, 1.0), Keyframe::new(0.0, 2.0)],
                Easing::Linear
            ),
            Err(TrackError::DuplicateTime)
        );
    }

    #[test]
    fn reveal_timeline_uses_read_order_delay_cap_and_ease_out() {
        let timeline = RevealTimeline::new(1.0);
        assert!(timeline.enabled());
        assert_eq!(timeline.total_duration_ms(), 730);
        assert_eq!(timeline.delay_ms(0), 0);
        assert_eq!(timeline.delay_ms(10), 180);
        assert_eq!(timeline.delay_ms(25), 450);
        assert_eq!(timeline.delay_ms(500), 450);

        assert_eq!(
            timeline.evaluate(0, 0),
            RevealItem {
                progress: 0.0,
                opacity: 0.0,
                offset_dip: 16.0,
            }
        );
        let midpoint = timeline.evaluate(0, 140);
        assert!(midpoint.progress > 0.5 && midpoint.progress < 1.0);
        assert!(close(midpoint.opacity, midpoint.progress, f32::EPSILON));
        assert!(midpoint.offset_dip > 0.0 && midpoint.offset_dip < 16.0);
        assert_eq!(
            timeline.evaluate(0, 280),
            RevealItem {
                progress: 1.0,
                opacity: 1.0,
                offset_dip: 0.0,
            }
        );
        assert_eq!(timeline.evaluate(10, 180).progress, 0.0);
        assert!(timeline.evaluate(10, 181).progress > 0.0);
        assert_eq!(timeline.evaluate(100, 730).progress, 1.0);
    }

    #[test]
    fn reveal_timeline_scales_with_speed_and_disables_at_zero() {
        let doubled = RevealTimeline::new(2.0);
        assert_eq!(doubled.delay_ms(1), 9);
        assert_eq!(doubled.delay_ms(10), 90);
        assert_eq!(doubled.delay_ms(25), 225);
        assert_eq!(doubled.total_duration_ms(), 365);
        assert_eq!(doubled.evaluate(25, 225).progress, 0.0);
        assert!(doubled.evaluate(25, 226).progress > 0.0);
        assert_eq!(doubled.evaluate(25, 365).progress, 1.0);

        for disabled in [
            RevealTimeline::new(0.0),
            RevealTimeline::new(-2.0),
            RevealTimeline::new(f32::NAN),
        ] {
            assert!(!disabled.enabled());
            assert_eq!(disabled.total_duration_ms(), 0);
            assert_eq!(disabled.delay_ms(12), 0);
            assert_eq!(disabled.evaluate(12, 0).progress, 1.0);
        }
    }

    #[test]
    fn hover_and_press_helpers_match_spec_durations() {
        assert_eq!(hover_reveal_duration_ms(), 120);
        assert_eq!(press_rebound_duration_ms(), 160);
        assert!(close(tile_press_enter_scale(0, 100), 1.0, f32::EPSILON));
        assert!(close(
            tile_press_enter_scale(100, 100),
            TILE_PRESS_SCALE,
            f32::EPSILON
        ));
        assert_eq!(hover_reveal_progress(0, 120), 0.0);
        assert!(close(hover_reveal_progress(60, 120), 0.875, 0.001));
        assert_eq!(hover_reveal_progress(120, 120), 1.0);
        assert_eq!(hover_reveal_progress(0, 0), 1.0);

        assert!(close(tile_press_rebound_scale(0, 160), 0.97, f32::EPSILON));
        let peak = (0..=160)
            .map(|elapsed| tile_press_rebound_scale(elapsed, 160))
            .fold(0.0_f32, f32::max);
        assert!(close(peak, 1.015, 0.001), "peak={peak}");
        assert!(close(tile_press_rebound_scale(160, 160), 1.0, f32::EPSILON));
        assert!(close(
            tile_press_rebound_scale_from(0.99, 0, 160),
            0.99,
            f32::EPSILON
        ));
        assert_eq!(tile_press_rebound_scale(0, 0), 1.0);
    }

    #[test]
    fn smooth_scroll_integrates_exponential_decay_and_sanitizes_inputs() {
        let expected = 100.0 * (1.0 - (-1.0_f32).exp());
        assert!(close(
            smooth_scroll_step(0.0, 100.0, 90, 90.0),
            expected,
            0.001
        ));
        assert_eq!(smooth_scroll_step(25.0, 100.0, 0, 90.0), 25.0);
        assert_eq!(smooth_scroll_step(25.0, 100.0, 16, 0.0), 100.0);
        assert_eq!(smooth_scroll_step(f32::NAN, 60.0, 16, 90.0), 60.0);
        let non_finite_target = smooth_scroll_step(10.0, f32::INFINITY, 16, 90.0);
        assert!(non_finite_target.is_finite());
        assert!((0.0..10.0).contains(&non_finite_target));
        assert_eq!(smooth_scroll_step(99.999, 100.0, 1, 90.0), 100.0);
    }

    #[test]
    fn live_tile_phases_are_stable_and_respect_concurrency_cap() {
        let ids: Vec<String> = (0..100).map(|index| format!("tile-{index:03}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let first = live_tile_phase_offsets(&refs);
        let second = live_tile_phase_offsets(&refs);
        assert_eq!(first, second);
        assert_eq!(first.len(), 100);
        assert_eq!(first.iter().filter(|phase| phase.is_some()).count(), 45);
        assert_eq!(first.iter().filter(|phase| phase.is_none()).count(), 55);

        let mut observed_concurrency = 0;
        for clock_ms in 0..6_000 {
            let active = first
                .iter()
                .filter(|phase| live_tile_visual(**phase, clock_ms, 380).is_animating())
                .count();
            observed_concurrency = observed_concurrency.max(active);
            assert!(
                active <= LIVE_TILE_MAX_CONCURRENT,
                "active={active} at {clock_ms}ms"
            );
        }
        assert_eq!(observed_concurrency, LIVE_TILE_MAX_CONCURRENT);
        assert_ne!(
            stable_live_tile_hash("alpha"),
            stable_live_tile_hash("beta")
        );
        assert!(live_tile_phase_offsets(&[]).is_empty());
    }

    #[test]
    fn live_tile_visual_cycles_faces_and_slides_in_ease_in_out() {
        let start = live_tile_visual(Some(0), 0, 380);
        assert!(start.is_animating());
        let transition = start.transition.expect("transition");
        assert!(!transition.from_preview);
        assert!(transition.to_preview);
        assert_eq!(transition.progress, 0.0);
        assert_eq!(transition.eased_progress, 0.0);

        let middle = live_tile_visual(Some(0), 190, 380)
            .transition
            .expect("transition");
        assert!(close(middle.progress, 0.5, f32::EPSILON));
        assert!(close(middle.eased_progress, 0.5, f32::EPSILON));
        assert_eq!(
            live_tile_visual(Some(0), 380, 380),
            LiveTileVisual::resting(true)
        );

        let reverse = live_tile_visual(Some(0), 6_000, 380)
            .transition
            .expect("transition");
        assert!(reverse.from_preview);
        assert!(!reverse.to_preview);
        assert_eq!(
            live_tile_visual(Some(0), 6_380, 380),
            LiveTileVisual::resting(false)
        );
        assert_eq!(
            live_tile_visual(None, 0, 380),
            LiveTileVisual::resting(false)
        );
        assert_eq!(
            live_tile_visual(Some(0), 0, 0),
            LiveTileVisual::resting(false)
        );
    }

    #[test]
    fn live_tile_wakeups_are_sparse_and_stay_inside_the_cycle() {
        assert_eq!(live_tile_next_wake_delay_ms(None, 0, 380), None);
        assert_eq!(live_tile_next_wake_delay_ms(Some(0), 0, 0), None);
        assert_eq!(live_tile_next_wake_delay_ms(Some(0), 0, 380), Some(0));
        assert_eq!(live_tile_next_wake_delay_ms(Some(0), 189, 380), Some(0));
        assert_eq!(live_tile_next_wake_delay_ms(Some(0), 380, 380), Some(5_620));
        assert_eq!(live_tile_next_wake_delay_ms(Some(12_000), 0, 380), Some(0));
        assert_eq!(
            live_tile_next_wake_ms(&[None, Some(0), Some(4_000)], 1_000, 380),
            Some(1_000)
        );
        assert_eq!(live_tile_next_wake_ms(&[None, None], 0, 380), None);
    }

    #[test]
    fn smooth_scroll_activity_and_scrollbar_fade_match_spec() {
        assert!(!smooth_scroll_is_active(99.995, 100.0));
        assert!(smooth_scroll_is_active(99.98, 100.0));
        assert!(!smooth_scroll_is_active(0.0, f32::NAN));

        assert_eq!(scrollbar_opacity(0, false), 1.0);
        assert_eq!(scrollbar_opacity(2_000, false), 1.0);
        assert_eq!(scrollbar_opacity(10_000, true), 1.0);
        let midway = scrollbar_opacity(2_140, false);
        assert!(midway > 0.0 && midway < 1.0);
        assert_eq!(scrollbar_opacity(2_280, false), 0.0);
        assert_eq!(scrollbar_opacity(u32::MAX, false), 0.0);
    }
    #[test]
    fn p3_5_navigation_motion_respects_curves_and_reduced_motion() {
        assert_eq!(nav_view_enter_progress(0, 0), 1.0);
        assert_eq!(nav_view_enter_progress(0, 300), 0.0);
        assert_eq!(nav_view_enter_progress(300, 300), 1.0);
        assert!((0.0..=1.0).contains(&nav_view_enter_progress(150, 300)));
        assert_eq!(nav_view_enter_offset_dip(0, 300), NAV_VIEW_OFFSET_DIP);
        assert_eq!(nav_view_enter_offset_dip(0, 0), 0.0);
        assert_eq!(nav_view_exit_opacity(0, 0), 0.0);
        assert_eq!(nav_view_exit_opacity(0, 150), 1.0);
        assert_eq!(nav_view_exit_opacity(150, 150), 0.0);
        assert_eq!(nav_panel_enter_opacity(0, 0), 1.0);
        assert_eq!(nav_panel_enter_offset_dip(0, 300), NAV_PANEL_OFFSET_DIP);
        assert_eq!(nav_panel_enter_offset_dip(300, 300), 0.0);
        assert_eq!(nav_panel_exit_opacity(0, 0), 0.0);
        assert_eq!(nav_panel_exit_opacity(0, 150), 1.0);
        assert_eq!(nav_panel_exit_opacity(150, 150), 0.0);
        assert_eq!(nav_power_enter_offset_dip(0, 167), 24.0);
        assert_eq!(nav_power_enter_offset_dip(167, 167), 0.0);
        assert_eq!(nav_control_progress(0, 0), 1.0);
        assert_eq!(nav_pressed_scale(0, 0), TILE_PRESS_SCALE);
        assert_eq!(nav_pressed_scale(80, 80), TILE_PRESS_SCALE);
    }

    #[test]
    fn simplified_reveal_uses_zero_stagger_and_shorter_duration() {
        let staggered = RevealTimeline::new_with_mode(1.0, crate::TileRevealMode::Staggered);
        let simplified = RevealTimeline::new_with_mode(1.0, crate::TileRevealMode::Simplified);
        assert!(staggered.delay_ms(5) > 0);
        assert_eq!(simplified.delay_ms(0), 0);
        assert_eq!(simplified.delay_ms(5), 0);
        assert_eq!(simplified.delay_ms(50), 0);
        assert!(simplified.total_duration_ms() < staggered.total_duration_ms());
        assert_eq!(simplified.evaluate(0, 65), simplified.evaluate(12, 65));
    }
}
