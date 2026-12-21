// Hide the Windows console window in release builds while keeping stdout during debug development.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod fonts;
mod platform;
mod theme;
mod widgets;

use app::OxiSlimApp;
use oxislim_core::AppConfig;
use std::path::PathBuf;

/// Embedded 64x64 RGBA brand icon shared between the runtime window/taskbar icon and topbar logo.
pub(crate) const APP_ICON_64_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

fn build_app_icon() -> egui::IconData {
    debug_assert_eq!(APP_ICON_64_RGBA.len(), 64 * 64 * 4);
    egui::IconData {
        rgba: APP_ICON_64_RGBA.to_vec(),
        width: 64,
        height: 64,
    }
}

fn main() -> eframe::Result {
    let config = AppConfig::load();
    let startup_paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect();

    let win = &config.window;
    let width = win.width.clamp(780.0, 2560.0);
    let height = win.height.clamp(520.0, 1600.0);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("OxiSlim — PNG 无损 / 有损优化")
        .with_app_id("io.oxislim.app")
        .with_inner_size([width, height])
        .with_min_inner_size([780.0, 520.0])
        .with_drag_and_drop(true)
        .with_maximized(win.maximized)
        .with_icon(build_app_icon());

    let mut centered = true;
    // Restore saved window position if finite and within multi-monitor bounds
    // (supports negative coordinates on left/top secondary monitors while rejecting Windows -32000 sentinel).
    if let (Some(x), Some(y)) = (win.x, win.y)
        && x.is_finite()
        && y.is_finite()
        && (-7680.0..=15360.0).contains(&x)
        && (-4320.0..=8640.0).contains(&y)
    {
        viewport = viewport.with_position([x, y]);
        centered = false;
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        centered,
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        "OxiSlim",
        native_options,
        Box::new(move |cc| Ok(Box::new(OxiSlimApp::new(cc, config, startup_paths)))),
    )
}
