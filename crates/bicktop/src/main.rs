#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config_dir;
mod desktop;
mod desktop_tiles;
mod drop_target;
mod dryrun;
mod dump_text;
mod folders;
mod gfx;
mod logging;
mod logo;
mod power;
mod presenter;
mod render;
mod singleton;
mod start_mode;

#[cfg(test)]
mod p4_7_tests;
mod start_pin_sync;
mod startup_registry;
mod ui;
mod window;

fn main() {
    if let Some(result) = logo::run_cli_from_args() {
        match result {
            Ok(()) => return,
            Err(error) => {
                eprintln!("Bicktop 图标导出失败：{error}");
                std::process::exit(1);
            }
        }
    }

    if let Some(result) = render::run_bench_cli_from_args() {
        render::shutdown_render_cache();
        match result {
            Ok(()) => return,
            Err(error) => {
                eprintln!("Bicktop 性能基准失败：{error}");
                std::process::exit(1);
            }
        }
    }

    if let Some(result) = render::run_png_cli_from_args() {
        render::shutdown_render_cache();
        match result {
            Ok(()) => return,
            Err(error) => {
                eprintln!("Bicktop PNG 渲染失败：{error}");
                std::process::exit(1);
            }
        }
    }

    if let Some(result) = ui::settings_window::run_png_cli_from_args() {
        render::shutdown_render_cache();
        match result {
            Ok(()) => return,
            Err(error) => {
                eprintln!("Bicktop 设置页 PNG 渲染失败：{error}");
                std::process::exit(1);
            }
        }
    }

    if let Some(result) = start_pin_sync::run_cli_from_args() {
        match result {
            Ok(()) => return,
            Err(error) => {
                eprintln!("Bicktop 开始固定项同步失败：{error}");
                std::process::exit(1);
            }
        }
    }

    if let Some(result) = dump_text::run_from_args() {
        match result {
            Ok(()) => return,
            Err(error) => {
                eprintln!("Bicktop 文本导出失败：{error}");
                std::process::exit(1);
            }
        }
    }

    let window_result = window::run();
    render::shutdown_render_cache();
    if let Err(error) = window_result {
        eprintln!("Bicktop 启动失败：{error}");
        let message: Vec<u16> = format!("Bicktop 启动失败：\n{error}\0")
            .encode_utf16()
            .collect();
        // SAFETY: Both strings are live NUL-terminated UTF-16 buffers.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                None,
                windows::core::PCWSTR(message.as_ptr()),
                windows::core::w!("Bicktop"),
                windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR
                    | windows::Win32::UI::WindowsAndMessaging::MB_OK,
            );
        }
        std::process::exit(1);
    }
}
