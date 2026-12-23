//! K40 Úngula: graphical application for K40 laser cutters.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod tracedraw;

use app::K40App;

fn main() -> eframe::Result {
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([1140.0, 880.0])
        .with_min_inner_size([900.0, 850.0])
        .with_title("K40 Úngula");
    if let Ok((width, height, rgba)) =
        k40_core::svg::render_icon(include_bytes!("../assets/k40-ungula.svg"), 256)
    {
        viewport = viewport.with_icon(eframe::egui::IconData {
            rgba,
            width,
            height,
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "K40 Úngula",
        options,
        Box::new(|cc| Ok(Box::new(K40App::new(cc)))),
    )
}
