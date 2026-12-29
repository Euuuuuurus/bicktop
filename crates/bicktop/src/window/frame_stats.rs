//! Lightweight, zero-overhead frame-pacing telemetry for hardware VSync
//! verification. Never disables GPU fast paths; summarizes each animation
//! burst (count, effective FPS, p50/p95/p99/max interval, dropped frames) to
//! `%LOCALAPPDATA%\Bicktop\logs\frame_stats.log` (and stderr when
//! `BICKTOP_FRAME_STATS` is set).

use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

const RING_CAP: usize = 600;
const MIN_BURST_FRAMES: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct BurstSummary {
    pub frames: usize,
    pub refresh_hz: u32,
    pub effective_fps: f32,
    pub p50_ms: f32,
    pub p95_ms: f32,
    pub p99_ms: f32,
    pub max_ms: f32,
    pub avg_draw_ms: f32,
    pub dropped: usize,
}

struct StatsState {
    last_frame_at: Option<Instant>,
    intervals_ms: Vec<f32>,
    draw_ms: Vec<f32>,
    last_backend: &'static str,
    last_gpu: bool,
    last_waitable: bool,
}

impl StatsState {
    const fn new() -> Self {
        Self {
            last_frame_at: None,
            intervals_ms: Vec::new(),
            draw_ms: Vec::new(),
            last_backend: "none",
            last_gpu: false,
            last_waitable: false,
        }
    }
}

thread_local! {
    static STATS: RefCell<StatsState> = const { RefCell::new(StatsState::new()) };
}

fn stderr_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("BICKTOP_FRAME_STATS").is_some())
}

fn stats_log_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("Bicktop")
            .join("logs")
            .join("frame_stats.log"),
    )
}

pub(super) fn reset_clock() {
    STATS.with(|slot| {
        slot.borrow_mut().last_frame_at = None;
    });
}

pub(super) fn record_frame(
    now: Instant,
    draw_ms: f32,
    backend: &'static str,
    gpu_d2d: bool,
    waitable: bool,
) {
    STATS.with(|slot| {
        let mut s = slot.borrow_mut();
        s.last_backend = backend;
        s.last_gpu = gpu_d2d;
        s.last_waitable = waitable;
        if let Some(prev) = s.last_frame_at {
            let dt_ms = now.saturating_duration_since(prev).as_secs_f32() * 1000.0;
            // Ignore long idle gaps between separate animation bursts.
            if dt_ms > 0.05 && dt_ms < 200.0 {
                if s.intervals_ms.len() >= RING_CAP {
                    s.intervals_ms.remove(0);
                }
                s.intervals_ms.push(dt_ms);
            }
        }
        if s.draw_ms.len() >= RING_CAP {
            s.draw_ms.remove(0);
        }
        s.draw_ms.push(draw_ms.max(0.0));
        s.last_frame_at = Some(now);
    });
}

pub(super) fn flush_if_active(reason: &str, refresh_hz: u32) {
    let payload = STATS.with(|slot| {
        let mut s = slot.borrow_mut();
        s.last_frame_at = None;
        if s.intervals_ms.len() < MIN_BURST_FRAMES {
            s.intervals_ms.clear();
            s.draw_ms.clear();
            return None;
        }
        let summary = summarize(&s.intervals_ms, &s.draw_ms, refresh_hz);
        let backend = s.last_backend;
        let gpu = s.last_gpu;
        let waitable = s.last_waitable;
        s.intervals_ms.clear();
        s.draw_ms.clear();
        Some((summary, backend, gpu, waitable))
    });
    let Some((summary, backend, gpu, waitable)) = payload else {
        return;
    };
    let line = format!(
        "reason={reason} backend={backend} gpu_d2d={gpu} waitable={waitable} hz={} frames={} fps={:.1} p50={:.2}ms p95={:.2}ms p99={:.2}ms max={:.2}ms draw_avg={:.2}ms dropped={}\n",
        summary.refresh_hz,
        summary.frames,
        summary.effective_fps,
        summary.p50_ms,
        summary.p95_ms,
        summary.p99_ms,
        summary.max_ms,
        summary.avg_draw_ms,
        summary.dropped,
    );
    if stderr_enabled() {
        eprint!("[frame_stats] {line}");
    }
    if let Some(path) = stats_log_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

pub(super) fn summarize(intervals_ms: &[f32], draw_ms: &[f32], refresh_hz: u32) -> BurstSummary {
    let hz = refresh_hz.max(30);
    let mut sorted = intervals_ms.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let pct = |p: f32| -> f32 {
        if n == 0 {
            return 0.0;
        }
        let idx = ((n - 1) as f32 * p).round() as usize;
        sorted[idx.min(n - 1)]
    };
    let sum_dt: f32 = sorted.iter().copied().sum();
    let effective_fps = if sum_dt > 0.0 {
        (n as f32) * 1000.0 / sum_dt
    } else {
        0.0
    };
    let drop_threshold = 1.5 * (1000.0 / hz as f32);
    let dropped = sorted.iter().filter(|&&dt| dt > drop_threshold).count();
    let avg_draw_ms = if draw_ms.is_empty() {
        0.0
    } else {
        draw_ms.iter().copied().sum::<f32>() / draw_ms.len() as f32
    };
    BurstSummary {
        frames: n,
        refresh_hz: hz,
        effective_fps,
        p50_ms: pct(0.50),
        p95_ms: pct(0.95),
        p99_ms: pct(0.99),
        max_ms: sorted.last().copied().unwrap_or(0.0),
        avg_draw_ms,
        dropped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_percentiles_and_drops_against_refresh_rate() {
        // 9 frames near 300 Hz (~3.33 ms) plus 1 dropped frame (12.0 ms).
        let intervals = [3.3, 3.3, 3.4, 3.3, 3.4, 3.3, 3.3, 3.4, 3.3, 12.0];
        let draws = [0.6; 10];
        let s = summarize(&intervals, &draws, 300);
        assert_eq!(s.frames, 10);
        assert_eq!(s.refresh_hz, 300);
        assert!((s.p50_ms - 3.3).abs() < 0.15);
        assert_eq!(s.dropped, 1);
        assert!((s.max_ms - 12.0).abs() < 0.01);
        assert!((s.avg_draw_ms - 0.6).abs() < 0.01);
        assert!(s.effective_fps > 200.0 && s.effective_fps < 300.0);
    }
}
