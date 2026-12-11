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

/// Generates a lightweight 32x32 RGBA window icon at startup (no bundled PNG/ICO file overhead).
fn build_app_icon() -> egui::IconData {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = (x as f32 + 0.5) / SIZE as f32;
            let fy = (y as f32 + 0.5) / SIZE as f32;
            let dx = (fx - 0.5).abs();
            let dy = (fy - 0.5).abs();
            // Rounded squircle SDF
            let corner = 0.24f32;
            let qx = (dx - (0.48 - corner)).max(0.0);
            let qy = (dy - (0.48 - corner)).max(0.0);
            let dist = (qx * qx + qy * qy).sqrt() - corner;

            let idx = (y * SIZE + x) * 4;
            if dist <= 0.0 {
                // Smooth gradient from royal blue to indigo
                let r = (37.0 + fy * 12.0) as u8;
                let g = (99.0 + (1.0 - fy) * 28.0) as u8;
                let b = 235u8;

                // Subtle white inward chevrons matching brand_logo
                let on_top_chevron = ((fy - (0.30 + dx * 0.72)).abs() < 0.065) && dx < 0.26;
                let on_bot_chevron = ((fy - (0.70 - dx * 0.72)).abs() < 0.065) && dx < 0.26;

                if on_top_chevron {
                    rgba[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
                } else if on_bot_chevron {
                    rgba[idx..idx + 4].copy_from_slice(&[167, 243, 208, 255]);
                } else {
                    rgba[idx..idx + 4].copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    }
    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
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
        .with_title("OxiSlim — 无损 PNG 优化")
        .with_app_id("io.oxislim.app")
        .with_inner_size([width, height])
        .with_min_inner_size([780.0, 520.0])
        .with_drag_and_drop(true)
        .with_maximized(win.maximized)
        .with_icon(build_app_icon());

    let mut centered = true;
    // Restore saved window position if it falls within a sane desktop coordinate range.
    if let (Some(x), Some(y)) = (win.x, win.y)
        && (-100.0..=7680.0).contains(&x)
        && (-40.0..=4320.0).contains(&y)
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
