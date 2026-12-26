use super::*;

pub(super) fn run_tiles_benchmark() -> Result<(), String> {
    let _com = ComGuard::new();
    let window = BenchmarkWindow::create()?;
    let presenter = Presenter::create(window.hwnd, BENCH_WIDTH, BENCH_HEIGHT)?;
    let mut model =
        synthetic_render_model(PngScenario::TilesSmall, 1.0, BENCH_WIDTH, BENCH_HEIGHT, 1.0);
    let benchmark_board = synthetic_benchmark_tile_board();
    model.canvas_scrollbar = canvas_scrollbar_geometry(
        &model.geometry.grid,
        model.geometry.grid.content_height_dip(&benchmark_board),
    );
    model.tile_board = Cow::Owned(benchmark_board);
    model.hovered = Some(BENCH_VISIBLE_FOLDER_COUNT);

    for _ in 0..BENCH_WARMUP_FRAMES {
        let frame = Frame::render_model(&model)?;
        presenter
            .present(&frame)
            .map_err(|error| format!("性能基准 Present 失败：{error:?}"))?;
    }

    let mut render_samples = Vec::with_capacity(BENCH_SAMPLE_FRAMES);
    let mut present_samples = Vec::with_capacity(BENCH_SAMPLE_FRAMES);
    let mut total_samples = Vec::with_capacity(BENCH_SAMPLE_FRAMES);
    for _ in 0..BENCH_SAMPLE_FRAMES {
        let render_start = Instant::now();
        let frame = Frame::render_model(&model)?;
        let render_ms = render_start.elapsed().as_secs_f64() * 1_000.0;
        let present_start = Instant::now();
        presenter
            .present(&frame)
            .map_err(|error| format!("性能基准 Present 失败：{error:?}"))?;
        let present_ms = present_start.elapsed().as_secs_f64() * 1_000.0;
        render_samples.push(render_ms);
        present_samples.push(present_ms);
        total_samples.push(render_ms + present_ms);
    }

    let render = SampleStats::from_samples(&mut render_samples);
    let present = SampleStats::from_samples(&mut present_samples);
    let total = SampleStats::from_samples(&mut total_samples);
    println!(
        "P3 bench config: size={}x{}, tiles={}, visible_folder_tiles={}, warmup={}, samples={}, presenter={}",
        BENCH_WIDTH,
        BENCH_HEIGHT,
        BENCH_TILE_COUNT,
        BENCH_VISIBLE_FOLDER_COUNT,
        BENCH_WARMUP_FRAMES,
        BENCH_SAMPLE_FRAMES,
        presenter.strategy().label()
    );
    println!("render_ms: {}", render.format());
    println!("present_submit_ms: {}", present.format());
    println!("total_ms: {}", total.format());
    println!(
        "P3 bench result: {} ({:.3} ms p95 < 8.000 ms; render CPU + GPU submit)",
        if total.p95 < 8.0 { "PASS" } else { "FAIL" },
        total.p95
    );
    shutdown_render_cache();
    if total.p95 < 8.0 {
        Ok(())
    } else {
        Err(format!(
            "动画帧 p95 为 {:.3} ms，未达到 8 ms 门禁",
            total.p95
        ))
    }
}

struct BenchmarkWindow {
    hwnd: HWND,
}

impl BenchmarkWindow {
    fn create() -> Result<Self, String> {
        // SAFETY: The built-in STATIC class accepts a hidden popup window;
        // all nullable handles are intentionally omitted.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Bicktop benchmark"),
                WS_POPUP,
                -32_000,
                -32_000,
                64,
                64,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|error| format!("创建性能基准隐藏窗口失败：{error}"))?;
        Ok(Self { hwnd })
    }
}

impl Drop for BenchmarkWindow {
    fn drop(&mut self) {
        // SAFETY: The HWND was created by this object and is destroyed once.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

struct SampleStats {
    p50: f64,
    p95: f64,
    max: f64,
}

impl SampleStats {
    fn from_samples(samples: &mut [f64]) -> Self {
        samples.sort_by(f64::total_cmp);
        let percentile = |fraction: f64| {
            let rank = ((samples.len() as f64 * fraction).ceil() as usize)
                .saturating_sub(1)
                .min(samples.len().saturating_sub(1));
            samples[rank]
        };
        Self {
            p50: percentile(0.50),
            p95: percentile(0.95),
            max: samples.last().copied().unwrap_or(0.0),
        }
    }

    fn format(&self) -> String {
        format!(
            "p50={:.3} p95={:.3} max={:.3}",
            self.p50, self.p95, self.max
        )
    }
}

pub(super) fn synthetic_benchmark_tile_board() -> TileBoard {
    let tiles = (0..BENCH_TILE_COUNT)
        .map(|index| {
            let kind = if index < BENCH_VISIBLE_FOLDER_COUNT {
                TileSourceKind::Folder
            } else {
                match index % 4 {
                    0 => TileSourceKind::Application,
                    1 => TileSourceKind::File,
                    2 => TileSourceKind::Folder,
                    _ => TileSourceKind::Application,
                }
            };
            let target = format!(r"C:\Bicktop\Benchmark\Tiles\Tile-{index:03}");
            let mut tile = Tile::new(kind, target, TileSize::Small, DESKTOP_GROUP_ID);
            tile.title_override = Some(format!("Tile {index:03}"));
            tile
        })
        .collect();
    TileBoard {
        tiles,
        ..TileBoard::default()
    }
}
