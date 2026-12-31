//! Main window: same layout of controls as K40 Whisperer.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use eframe::egui;
use k40_core::K40Error;
use k40_i18n::{Language, tr, tr_fmt};
use k40_core::dxf::{DxfJob, MAX_DXF_BYTES, load_dxf};
use k40_core::egv::{ECoord, Egv};
use k40_core::gcode::{GcodeJob, MAX_GCODE_BYTES, load_gcode};
use k40_core::job::{
    JobSettings, build_dxf_egv, build_egv, build_gcode_egv, build_trace_egv, clip_segment_rect,
    ecoords_lengths, egv_file_text, estimate_raster_time, estimate_vector_time, format_time,
    gcode_time, make_ecoords, prepare_raster_image, raster_ecoords, raster_for_job,
    raster_step_mils, strip_egv_header, svg_lines_y_up,
};
use k40_core::paths::optimize_paths;
use k40_core::{py_round, py_round_int};
use k40_core::svg::{SvgJob, VectorPart, load_svg_with_resources, render_icon};
use k40_usb::{K40Device, SendEvent, SendOptions, UsbError};

use crate::tracedraw::{PendingFile, SpoolWatcher};

const BOARDS: [&str; 8] = [
    "LASER-M3", "LASER-M2", "LASER-M1", "LASER-M", "LASER-B2", "LASER-B1", "LASER-B", "LASER-A",
];

/// Height of one row of the operation controls in the sidebar.
const ROW_H: f32 = 32.0;

/// Width of the left column (300 px content + 18 px left + 8 px right margin)
/// and of the advanced column.
const SIDEBAR_W: f32 = 326.0;
const ADVANCED_W: f32 = 280.0;

const VERSION: &str = env!("CARGO_PKG_VERSION");

// Palette of the visual style (matches reference HTML).
const BG_WINDOW: egui::Color32 = egui::Color32::from_rgb(0xf7, 0xf8, 0xfa);
const BG_PANEL: egui::Color32 = egui::Color32::from_rgb(0xf1, 0xf2, 0xf5);
const BG_CANVAS: egui::Color32 = egui::Color32::from_rgb(0xde, 0xdf, 0xe1);
/// Fill and border of the laser work area shown in the preview.
const BG_BED: egui::Color32 = egui::Color32::from_rgb(0xe9, 0xea, 0xed);
const BED_BORDER: egui::Color32 = egui::Color32::from_rgb(0xb9, 0xbe, 0xc7);
const BG_BTN: egui::Color32 = egui::Color32::from_rgb(0xf4, 0xf5, 0xf7);
const BG_BTN_HOVER: egui::Color32 = egui::Color32::from_rgb(0xea, 0xec, 0xf0);
const BG_BTN_ACTIVE: egui::Color32 = egui::Color32::from_rgb(0xe2, 0xe5, 0xeb);
const BG_CARD: egui::Color32 = egui::Color32::from_rgb(0xf1, 0xf2, 0xf4);
const BORDER: egui::Color32 = egui::Color32::from_rgb(0xd9, 0xdc, 0xe2);
const BORDER_SOFT: egui::Color32 = egui::Color32::from_rgb(0xe4, 0xe6, 0xeb);
const BORDER_HOVER: egui::Color32 = egui::Color32::from_rgb(0xc5, 0xca, 0xd3);
const TEXT_MAIN: egui::Color32 = egui::Color32::from_rgb(0x1b, 0x1e, 0x23);
const TEXT_BODY: egui::Color32 = egui::Color32::from_rgb(0x2b, 0x2f, 0x36);
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(0x5a, 0x60, 0x6b);
const STATUS_SEP: egui::Color32 = egui::Color32::from_rgb(0xb5, 0xba, 0xc4);
const DARK_BTN: egui::Color32 = egui::Color32::from_rgb(0x1f, 0x24, 0x26);
const DARK_BTN_HOVER: egui::Color32 = egui::Color32::from_rgb(0x2d, 0x34, 0x37);
const GREEN: egui::Color32 = egui::Color32::from_rgb(0x2c, 0xa8, 0x5c);
const GRAY: egui::Color32 = egui::Color32::from_rgb(0x8a, 0x90, 0x99);
const BLUE: egui::Color32 = egui::Color32::from_rgb(0x1a, 0x56, 0xdb);
const RED: egui::Color32 = egui::Color32::from_rgb(0xd9, 0x2d, 0x20);
const AMBER: egui::Color32 = egui::Color32::from_rgb(0xb5, 0x47, 0x08);
const BLUE_BG: egui::Color32 = egui::Color32::from_rgb(0xee, 0xf4, 0xff);
const RED_BG: egui::Color32 = egui::Color32::from_rgb(0xfe, 0xf2, 0xf2);
const BTN_SHADOW: egui::Color32 = egui::Color32::from_rgba_premultiplied(0, 0, 0, 10);

/// Style for top-level menu bar buttons (`Archivo`, `Ver`, ...).
fn bar_menu_style(style: &mut egui::Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.open.corner_radius = egui::CornerRadius::same(6);
}

/// Style for dropdown/context menus: gives hover highlights comfortable
/// horizontal and vertical breathing room around item text.
fn popup_menu_style(style: &mut egui::Style) {
    egui::containers::menu::menu_style(style);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.item_spacing = egui::vec2(8.0, 2.0);
    style.spacing.menu_margin = egui::Margin::same(6);
    style.spacing.interact_size.y = 28.0;
    style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(7);
    style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(7);
    style.visuals.widgets.open.corner_radius = egui::CornerRadius::same(7);
}

/// Wraps menu or popup contents in a vertical scroll area limited to the
/// screen height, so long menus show a draggable scroll bar instead of
/// running off the bottom of the screen.
fn scrollable_menu<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let screen_bottom = ui.ctx().content_rect().bottom();
    let available = (screen_bottom - ui.cursor().top() - 24.0).max(180.0);
    egui::ScrollArea::vertical()
        .max_height(available)
        .show(ui, add_contents)
        .inner
}

/// Scroll area for window contents: the window grows with the content up to
/// `max_height` and then shows a vertical scroll bar instead of squeezing it.
fn window_scroll<R>(
    ui: &mut egui::Ui,
    id_salt: &str,
    max_height: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .max_height(max_height)
        .show(ui, add_contents)
        .inner
}

/// Paints a crisp 16x16 rounded checkbox with a smooth, optically balanced
/// checkmark when `checked` is true.
fn paint_checkbox_box(
    painter: &egui::Painter,
    rect: egui::Rect,
    checked: bool,
    hovered: bool,
    pressed: bool,
) {
    let radius = 4.5;
    if checked {
        let fill = if pressed || hovered {
            DARK_BTN_HOVER
        } else {
            DARK_BTN
        };
        painter.rect_filled(rect, radius, fill);
        let s = rect.width() / 16.0;
        let pt = |x: f32, y: f32| egui::pos2(rect.left() + x * s, rect.top() + y * s);
        let p0 = pt(4.1, 8.3);
        let p1 = pt(6.8, 11.1);
        let p2 = pt(12.1, 5.2);
        let stroke_w = (1.9 * s).max(1.5);
        let stroke = egui::Stroke::new(stroke_w, egui::Color32::WHITE);
        painter.line_segment([p0, p1], stroke);
        painter.line_segment([p1, p2], stroke);
        let cap_r = stroke_w * 0.5;
        painter.circle_filled(p0, cap_r, egui::Color32::WHITE);
        painter.circle_filled(p1, cap_r, egui::Color32::WHITE);
        painter.circle_filled(p2, cap_r, egui::Color32::WHITE);
    } else {
        let fill = if pressed {
            BG_BTN_ACTIVE
        } else if hovered {
            BG_BTN_HOVER
        } else {
            BG_WINDOW
        };
        let border = if hovered || pressed {
            BORDER_HOVER
        } else {
            BORDER
        };
        painter.rect(
            rect,
            radius,
            fill,
            egui::Stroke::new(1.2, border),
            egui::StrokeKind::Inside,
        );
    }
}

/// Custom checkbox for panels and dialogs with the refined checkmark icon.
fn styled_checkbox(
    ui: &mut egui::Ui,
    checked: &mut bool,
    label: &str,
    font_size: f32,
) -> egui::Response {
    let box_size = 16.0;
    let gap = 8.0;
    let enabled = ui.is_enabled();
    let text_color = if enabled { TEXT_MAIN } else { TEXT_MUTED };
    let galley = if label.is_empty() {
        None
    } else {
        Some(ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::FontId::proportional(font_size),
            text_color,
        ))
    };
    let (w, h) = match &galley {
        Some(g) => (box_size + gap + g.size().x, g.size().y.max(20.0)),
        None => (20.0, 20.0),
    };
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(w, h), sense);
    if enabled {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            *checked = !*checked;
            response.mark_changed();
        }
    }
    if ui.is_rect_visible(rect) {
        let box_left = if galley.is_some() {
            rect.left()
        } else {
            rect.center().x - box_size * 0.5
        };
        let box_rect = egui::Rect::from_center_size(
            egui::pos2(box_left + box_size * 0.5, rect.center().y),
            egui::vec2(box_size, box_size),
        );
        if enabled {
            paint_checkbox_box(
                ui.painter(),
                box_rect,
                *checked,
                response.hovered(),
                response.is_pointer_button_down_on(),
            );
        } else {
            let painter = ui.painter();
            painter.rect(
                box_rect,
                4.5,
                BG_BTN,
                egui::Stroke::new(1.2, BORDER_SOFT),
                egui::StrokeKind::Inside,
            );
            if *checked {
                let s = box_rect.width() / 16.0;
                let pt = |x: f32, y: f32| {
                    egui::pos2(box_rect.left() + x * s, box_rect.top() + y * s)
                };
                let stroke = egui::Stroke::new((1.9 * s).max(1.5), TEXT_MUTED);
                painter.line_segment([pt(4.1, 8.3), pt(6.8, 11.1)], stroke);
                painter.line_segment([pt(6.8, 11.1), pt(12.1, 5.2)], stroke);
            }
        }
        if let Some(galley) = galley {
            ui.painter().galley(
                egui::pos2(
                    box_rect.right() + gap,
                    rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                text_color,
            );
        }
    }
    response
}

/// Full-width checkbox item for dropdown/context menus with airy hover padding
/// matching `popup_menu_style` and the refined checkmark icon.
fn menu_checkbox(ui: &mut egui::Ui, checked: &mut bool, label: &str) -> egui::Response {
    let pad_x = 12.0;
    let pad_y = 6.0;
    let box_size = 16.0;
    let gap = 9.0;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, TEXT_BODY);
    let content_w = pad_x + box_size + gap + galley.size().x + pad_x;
    let h = (galley.size().y + pad_y * 2.0).max(28.0);
    let w = if ui.is_sizing_pass() {
        content_w
    } else {
        ui.available_width().max(content_w)
    };
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.is_pointer_button_down_on() {
            painter.rect_filled(rect, 7.0, BG_BTN_ACTIVE);
        } else if response.hovered() {
            painter.rect_filled(rect, 7.0, BG_BTN_HOVER);
        }
        let box_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + pad_x + box_size * 0.5, rect.center().y),
            egui::vec2(box_size, box_size),
        );
        paint_checkbox_box(
            painter,
            box_rect,
            *checked,
            response.hovered(),
            response.is_pointer_button_down_on(),
        );
        painter.galley(
            egui::pos2(
                box_rect.right() + gap,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            TEXT_BODY,
        );
    }
    response
}

/// Applies the light visual style: rounded buttons, soft borders and cards.
fn apply_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = BG_WINDOW;
    visuals.window_fill = BG_WINDOW;
    visuals.window_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = egui::CornerRadius::same(14);
    visuals.window_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: egui::Color32::from_black_alpha(20),
    };
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: egui::Color32::from_black_alpha(18),
    };
    visuals.menu_corner_radius = egui::CornerRadius::same(10);
    visuals.extreme_bg_color = egui::Color32::WHITE;
    visuals.faint_bg_color = BG_PANEL;
    visuals.hyperlink_color = BLUE;
    visuals.selection.bg_fill = egui::Color32::from_rgba_unmultiplied(0x1a, 0x56, 0xdb, 45);
    visuals.selection.stroke = egui::Stroke::new(1.0, BLUE);
    visuals.handle_shape = egui::style::HandleShape::Circle;
    visuals.widgets.noninteractive.bg_fill = BG_WINDOW;
    visuals.widgets.noninteractive.weak_bg_fill = BG_WINDOW;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER_SOFT);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_MAIN);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(8);
    for (widget, fill, border) in [
        (&mut visuals.widgets.inactive, BG_BTN, BORDER),
        (&mut visuals.widgets.hovered, BG_BTN_HOVER, BORDER_HOVER),
        (&mut visuals.widgets.active, BG_BTN_ACTIVE, BORDER_HOVER),
        (&mut visuals.widgets.open, BG_BTN_HOVER, BORDER_HOVER),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = egui::Stroke::new(1.0, border);
        widget.fg_stroke = egui::Stroke::new(1.0, TEXT_MAIN);
        widget.corner_radius = egui::CornerRadius::same(10);
        widget.expansion = 0.0;
    }
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 24.0;
        style.spacing.window_margin = egui::Margin::same(16);
        // Always-visible thin scroll bars that can be dragged with the mouse.
        style.spacing.scroll = egui::style::ScrollStyle::thin();
    });
}

/// Color of the status bar, as in the original.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusKind {
    Normal,
    Warn,
    Error,
    Busy,
}

/// Settings window that is asking whether to save its changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsKind {
    General,
    Raster,
    Rotary,
}

/// One operation, as the buttons and the "Guardar EGV" menu offer them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Raster,
    Engrave,
    Cut,
    Gcode,
    RasterEngrave,
    EngraveCut,
    RasterEngraveCut,
}

impl Operation {
    /// `(raster, engrave, cut)` flags for `JobSettings`.
    fn mask(self) -> (bool, bool, bool) {
        match self {
            Operation::Raster => (true, false, false),
            Operation::Engrave => (false, true, false),
            Operation::Cut => (false, false, true),
            Operation::RasterEngrave => (true, true, false),
            Operation::EngraveCut => (false, true, true),
            Operation::RasterEngraveCut => (true, true, true),
            Operation::Gcode => (false, false, false),
        }
    }

    /// Suffix of the EGV file name, as in the original.
    fn type_name(self) -> &'static str {
        match self {
            Operation::Raster => "Raster_Eng",
            Operation::Engrave => "Vector_Eng",
            Operation::Cut => "Vector_Cut",
            Operation::Gcode => "Gcode_Cut",
            Operation::RasterEngrave => "Raster_Eng-Vector_Eng",
            Operation::EngraveCut => "Vector_Eng-Vector_Cut",
            Operation::RasterEngraveCut => "Raster_Eng-Vector_Eng-Vector_Cut",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Operation::Raster => tr("grabado raster"),
            Operation::Engrave => tr("grabado vectorial"),
            Operation::Cut => tr("corte vectorial"),
            Operation::Gcode => "G-code",
            Operation::RasterEngrave => tr("grabado raster y vectorial"),
            Operation::EngraveCut => tr("grabado y corte vectorial"),
            Operation::RasterEngraveCut => tr("grabado raster, grabado vectorial y corte"),
        }
    }
}

/// Kind of profile shown in the bottom palette.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProfileKind {
    Delineado,
    Corte,
    Grabado,
}

impl std::fmt::Debug for ProfileKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ProfileKind::Delineado => "Delineado",
            ProfileKind::Corte => "Corte",
            ProfileKind::Grabado => "Grabado",
        })
    }
}

struct Profile {
    name: &'static str,
    kind: ProfileKind,
    color: [u8; 3],
}

/// Bottom palette: two colors for each operation type.
const PROFILES: [Profile; 6] = [
    Profile {
        name: "Delineado azul",
        kind: ProfileKind::Delineado,
        color: [0x15, 0x5e, 0xc2],
    },
    Profile {
        name: "Delineado verde",
        kind: ProfileKind::Delineado,
        color: [0x15, 0x9e, 0x6e],
    },
    Profile {
        name: "Corte rojo",
        kind: ProfileKind::Corte,
        color: [0xe1, 0x1d, 0x1d],
    },
    Profile {
        name: "Corte naranja",
        kind: ProfileKind::Corte,
        color: [0xe8, 0x7a, 0x12],
    },
    Profile {
        name: "Grabado negro",
        kind: ProfileKind::Grabado,
        color: [0x2b, 0x2b, 0x2b],
    },
    Profile {
        name: "Grabado morado",
        kind: ProfileKind::Grabado,
        color: [0x7b, 0x2f, 0xbe],
    },
];

impl ProfileKind {
    fn letter(self) -> &'static str {
        match self {
            ProfileKind::Delineado => "D",
            ProfileKind::Corte => "C",
            ProfileKind::Grabado => "G",
        }
    }
}

/// Profile closest to the original stroke color of an imported SVG part.
fn profile_index_for_color(color: [u8; 3]) -> usize {
    let mut best = 0;
    let mut best_dist = u32::MAX;
    for (index, profile) in PROFILES.iter().enumerate() {
        let dr = color[0] as i32 - profile.color[0] as i32;
        let dg = color[1] as i32 - profile.color[1] as i32;
        let db = color[2] as i32 - profile.color[2] as i32;
        let dist = (dr * dr + dg * dg + db * db) as u32;
        if dist < best_dist {
            best = index;
            best_dist = dist;
        }
    }
    best
}

/// Rebuilds cut, engrave and raster lines from the profile of each part.
fn lines_for_profiles(
    parts: &[VectorPart],
    profiles: &[usize],
) -> (Vec<[f64; 4]>, Vec<[f64; 4]>, Vec<[f64; 4]>) {
    let mut cut = Vec::new();
    let mut engrave = Vec::new();
    let mut raster = Vec::new();
    for (part, index) in parts.iter().zip(profiles.iter()) {
        let Some(profile) = PROFILES.get(*index) else {
            continue;
        };
        match profile.kind {
            ProfileKind::Delineado => engrave.extend(part.lines.iter().copied()),
            ProfileKind::Corte => cut.extend(part.lines.iter().copied()),
            ProfileKind::Grabado => raster.extend(part.lines.iter().copied()),
        }
    }
    (cut, engrave, raster)
}

/// Distance from a point to a line segment `[x1, y1, x2, y2]` in mm.
fn distance_to_segment(px: f64, py: f64, line: &[f64; 4]) -> f64 {
    let (x1, y1, x2, y2) = (line[0], line[1], line[2], line[3]);
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return ((px - x1).powi(2) + (py - y1).powi(2)).sqrt();
    }
    let t = (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0.0, 1.0);
    let qx = x1 + t * dx;
    let qy = y1 + t * dy;
    ((px - qx).powi(2) + (py - qy).powi(2)).sqrt()
}

/// Nearest vector part within `tolerance` mm of a point.
fn hit_test_parts(
    parts: &[VectorPart],
    px: f64,
    py: f64,
    tolerance: f64,
) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (index, part) in parts.iter().enumerate() {
        for line in &part.lines {
            let dist = distance_to_segment(px, py, line);
            if dist <= tolerance && best.is_none_or(|(_, d)| dist < d) {
                best = Some((index, dist));
            }
        }
    }
    best.map(|(index, _)| index)
}

/// Gray stroke for the part of the design outside the work area.
fn outside_area_color() -> egui::Color32 {
    egui::Color32::from_rgb(0xa6, 0xa6, 0xa6)
}

/// Clips line segments `[x1, y1, x2, y2]` to a rectangle.
fn clip_lines_to_rect(lines: &[[f64; 4]], rect: [f64; 4]) -> Vec<[f64; 4]> {
    lines
        .iter()
        .filter_map(|line| clip_segment_rect(line[0], line[1], line[2], line[3], rect))
        .collect()
}

/// Clips G-code points to a local rectangle, keeping loop ids continuous.
fn clip_gcode_ecoords(ecoords: &[ECoord], rect: [f64; 4]) -> Vec<ECoord> {
    let mut out = Vec::new();
    let mut loop_id = 0;
    let mut previous_end: Option<(f64, f64)> = None;
    for pair in ecoords.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.loop_id != b.loop_id {
            previous_end = None;
            continue;
        }
        let Some(clipped) = clip_segment_rect(a.x, a.y, b.x, b.y, rect) else {
            previous_end = None;
            continue;
        };
        let start = (clipped[0], clipped[1]);
        let end = (clipped[2], clipped[3]);
        let continuous = previous_end
            .is_some_and(|p| (p.0 - start.0).abs() < 1e-9 && (p.1 - start.1).abs() < 1e-9);
        if !continuous {
            loop_id += 1;
            let mut point = ECoord::new(start.0, start.1, loop_id);
            point.feed = a.feed.or(b.feed);
            point.spindle = a.spindle.or(b.spindle);
            out.push(point);
        }
        let mut point = ECoord::new(end.0, end.1, loop_id);
        point.feed = b.feed.or(a.feed);
        point.spindle = b.spindle.or(a.spindle);
        out.push(point);
        previous_end = Some(end);
    }
    out
}

/// Bounds `(xmin, xmax, ymin, ymax)` of a G-code point list.
fn gcode_point_bounds(ecoords: &[ECoord]) -> (f64, f64, f64, f64) {
    let (mut minx, mut maxx, mut miny, mut maxy) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for e in ecoords {
        minx = minx.min(e.x);
        maxx = maxx.max(e.x);
        miny = miny.min(e.y);
        maxy = maxy.max(e.y);
    }
    (minx, maxx, miny, maxy)
}

/// Kind of move in the simulation preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SimKind {
    Travel,
    Raster,
    Engrave,
    Cut,
    Gcode,
}

impl SimKind {
    fn is_burn(self) -> bool {
        !matches!(self, SimKind::Travel)
    }

    fn color(self) -> egui::Color32 {
        match self {
            SimKind::Travel => egui::Color32::from_rgb(0x7a, 0x82, 0x90),
            SimKind::Raster => egui::Color32::from_rgb(0x2b, 0x2b, 0x2b),
            SimKind::Engrave => egui::Color32::from_rgb(0x15, 0x5e, 0xc2),
            SimKind::Cut => egui::Color32::from_rgb(0xe1, 0x1d, 0x1d),
            SimKind::Gcode => egui::Color32::from_rgb(0x1b, 0x1e, 0x23),
        }
    }

    fn label(self) -> &'static str {
        match self {
            SimKind::Travel => tr("Desplazamiento"),
            SimKind::Raster => tr("Grabado raster"),
            SimKind::Engrave => tr("Grabado vectorial"),
            SimKind::Cut => tr("Corte"),
            SimKind::Gcode => tr("G-code"),
        }
    }
}

/// One timed move of the simulation, in bed millimeters (X right, Y down).
struct SimSeg {
    a: (f32, f32),
    b: (f32, f32),
    kind: SimKind,
    t0: f64,
    t1: f64,
}

/// Timed path of the loaded job for the simulation window.
struct SimJob {
    segs: Vec<SimSeg>,
    total: f64,
    area_w: f32,
    area_h: f32,
    page_rect_mm: Option<[f32; 4]>,
}

impl SimJob {
    /// Head position at time `t` (seconds).
    fn head_at(&self, t: f64) -> Option<(f32, f32)> {
        let first = self.segs.first()?;
        if t <= first.t0 {
            return Some(first.a);
        }
        for seg in &self.segs {
            if t <= seg.t1 {
                let span = (seg.t1 - seg.t0).max(1e-9);
                let f = ((t - seg.t0) / span).clamp(0.0, 1.0) as f32;
                return Some((
                    seg.a.0 + (seg.b.0 - seg.a.0) * f,
                    seg.a.1 + (seg.b.1 - seg.a.1) * f,
                ));
            }
        }
        self.segs.last().map(|s| s.b)
    }

    /// Move active at time `t`.
    fn activity_at(&self, t: f64) -> SimKind {
        for seg in &self.segs {
            if t <= seg.t1 {
                return seg.kind;
            }
        }
        self.segs
            .last()
            .map(|s| s.kind)
            .unwrap_or(SimKind::Travel)
    }
}

/// State of the simulation window.
struct Simulation {
    show: bool,
    job: Option<SimJob>,
    error: Option<String>,
    dirty: bool,
    playing: bool,
    time: f64,
    speed: f64,
    show_travel: bool,
    show_path: bool,
    show_image: bool,
    last_tick: Option<Instant>,
}

impl Default for Simulation {
    fn default() -> Self {
        Self {
            show: false,
            job: None,
            error: None,
            dirty: false,
            playing: false,
            time: 0.0,
            speed: 10.0,
            show_travel: true,
            show_path: true,
            show_image: true,
            last_tick: None,
        }
    }
}

/// Rapid movement speed used for the travel times of the simulation (mm/s).
const SIM_RAPID_MM_S: f64 = 2540.0; // 100 in/s

/// Builds the timed simulation path from lines and coordinates.
struct SimBuilder {
    segs: Vec<SimSeg>,
    t: f64,
    last: Option<(f32, f32)>,
}

impl SimBuilder {
    fn new(start: (f32, f32)) -> Self {
        Self {
            segs: Vec::new(),
            t: 0.0,
            last: Some(start),
        }
    }

    fn travel_to(&mut self, p: (f32, f32)) {
        if let Some(last) = self.last {
            let dx = (p.0 - last.0) as f64;
            let dy = (p.1 - last.1) as f64;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > 0.01 {
                let dt = (dist / SIM_RAPID_MM_S).max(1e-4);
                self.segs.push(SimSeg {
                    a: last,
                    b: p,
                    kind: SimKind::Travel,
                    t0: self.t,
                    t1: self.t + dt,
                });
                self.t += dt;
            }
        }
        self.last = Some(p);
    }

    fn burn(&mut self, a: (f32, f32), b: (f32, f32), kind: SimKind, feed_mm_s: f64) {
        let dx = (b.0 - a.0) as f64;
        let dy = (b.1 - a.1) as f64;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist <= 0.001 {
            self.last = Some(a);
            return;
        }
        if self.last != Some(a) {
            self.travel_to(a);
        }
        let speed = if feed_mm_s > 0.0 { feed_mm_s } else { 1.0 };
        let dt = (dist / speed).max(1e-4);
        self.segs.push(SimSeg {
            a,
            b,
            kind,
            t0: self.t,
            t1: self.t + dt,
        });
        self.t += dt;
        self.last = Some(b);
    }

    /// Adds the loops of `coords`, with travel moves between different loops.
    fn add_ecoords<F: Fn(&ECoord) -> (f32, f32)>(
        &mut self,
        coords: &[ECoord],
        to_bed: F,
        kind: SimKind,
        feed_mm_s: f64,
        passes: u32,
    ) {
        if coords.is_empty() {
            return;
        }
        for _ in 0..passes.max(1) {
            let mut prev = to_bed(&coords[0]);
            self.travel_to(prev);
            let mut prev_loop = coords[0].loop_id;
            for c in &coords[1..] {
                let p = to_bed(c);
                if c.loop_id == prev_loop {
                    self.burn(prev, p, kind, feed_mm_s);
                } else {
                    self.travel_to(p);
                }
                prev = p;
                prev_loop = c.loop_id;
            }
        }
    }

    /// Adds G-code points. The feed is in inches per minute.
    fn add_gcode<F: Fn(&ECoord) -> (f32, f32)>(
        &mut self,
        coords: &[ECoord],
        to_bed: F,
        passes: u32,
    ) {
        if coords.is_empty() {
            return;
        }
        for _ in 0..passes.max(1) {
            let mut prev = to_bed(&coords[0]);
            self.travel_to(prev);
            let mut prev_loop = coords[0].loop_id;
            for c in &coords[1..] {
                let p = to_bed(c);
                if c.loop_id == prev_loop {
                    match c.feed.filter(|f| *f > 0.0) {
                        Some(feed_in_min) => {
                            self.burn(prev, p, SimKind::Gcode, feed_in_min * 25.4 / 60.0);
                        }
                        None => self.travel_to(p),
                    }
                } else {
                    self.travel_to(p);
                }
                prev = p;
                prev_loop = c.loop_id;
            }
        }
    }
}

/// Draws the simulation canvas. Returns the head position in bed millimeters.
fn draw_sim_canvas(
    ui: &mut egui::Ui,
    job: &SimJob,
    time: f64,
    show_travel: bool,
    show_path: bool,
    show_image: bool,
    preview: Option<&egui::TextureHandle>,
) -> Option<(f32, f32)> {
    let width = ui.available_width().max(320.0);
    let aspect = (job.area_w / job.area_h.max(1.0)).max(0.1);
    let height = (width / aspect).clamp(240.0, 520.0);
    let (response, painter) =
        ui.allocate_painter(egui::vec2(width, height), egui::Sense::hover());
    let frame = response.rect;
    painter.rect_filled(frame, 10.0, BG_CANVAS);
    let inner = frame.shrink(12.0);
    let scale = (inner.width() / job.area_w.max(1.0))
        .min(inner.height() / job.area_h.max(1.0))
        .max(0.01);
    let size = egui::vec2(job.area_w * scale, job.area_h * scale);
    let bed = egui::Rect::from_center_size(inner.center(), size);
    painter.rect_filled(bed, 0.0, BG_BED);
    painter.rect_stroke(
        bed,
        0.0,
        egui::Stroke::new(1.0, BED_BORDER),
        egui::StrokeKind::Inside,
    );
    let to_screen = |p: (f32, f32)| -> egui::Pos2 {
        egui::pos2(bed.left() + p.0 * scale, bed.top() + p.1 * scale)
    };
    let clip = painter.with_clip_rect(bed);
    if show_image {
        if let (Some(preview), Some(pr)) = (preview, job.page_rect_mm) {
            let page = egui::Rect::from_min_max(
                to_screen((pr[0], pr[1])),
                to_screen((pr[0] + pr[2], pr[1] + pr[3])),
            );
            clip.image(
                preview.id(),
                page,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::from_white_alpha(110),
            );
        }
    }
    let bed_mm = [0.0_f64, 0.0, job.area_w as f64, job.area_h as f64];
    let draw_seg = |a: (f32, f32), b: (f32, f32), color: egui::Color32, width: f32| {
        if let Some(c) = clip_segment_rect(
            a.0 as f64,
            a.1 as f64,
            b.0 as f64,
            b.1 as f64,
            bed_mm,
        ) {
            clip.line_segment(
                [
                    to_screen((c[0] as f32, c[1] as f32)),
                    to_screen((c[2] as f32, c[3] as f32)),
                ],
                egui::Stroke::new(width, color),
            );
        }
    };
    if show_path {
        for seg in &job.segs {
            if seg.kind == SimKind::Travel && !show_travel {
                continue;
            }
            let base = seg.kind.color();
            let color = if seg.kind == SimKind::Travel {
                egui::Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 70)
            } else {
                egui::Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 80)
            };
            draw_seg(seg.a, seg.b, color, 1.0);
        }
    }
    for seg in &job.segs {
        if seg.t0 >= time {
            break;
        }
        if seg.kind == SimKind::Travel && !show_travel {
            continue;
        }
        let width = if seg.kind == SimKind::Cut { 2.0 } else { 1.5 };
        if seg.t1 <= time {
            draw_seg(seg.a, seg.b, seg.kind.color(), width);
        } else {
            let span = (seg.t1 - seg.t0).max(1e-9);
            let f = ((time - seg.t0) / span).clamp(0.0, 1.0) as f32;
            let p = (
                seg.a.0 + (seg.b.0 - seg.a.0) * f,
                seg.a.1 + (seg.b.1 - seg.a.1) * f,
            );
            draw_seg(seg.a, p, seg.kind.color(), width);
        }
    }
    let head = job.head_at(time)?;
    if head.0 >= 0.0 && head.1 >= 0.0 && head.0 <= job.area_w && head.1 <= job.area_h {
        let pos = to_screen(head);
        let active = job.activity_at(time);
        if active.is_burn() {
            clip.circle_filled(
                pos,
                (5.0 * scale).clamp(6.0, 12.0),
                egui::Color32::from_rgba_unmultiplied(245, 170, 20, 90),
            );
        }
        clip.circle_filled(pos, 4.0, RED);
        clip.circle_stroke(pos, 4.0, egui::Stroke::new(1.5, egui::Color32::WHITE));
    }
    Some(head)
}

/// Button kind of an operation button: highlighted while that operation runs.
fn op_kind(op: Operation, active: Option<Operation>) -> BtnKind {
    if active == Some(op) {
        match op {
            Operation::Engrave => BtnKind::Blue,
            Operation::Cut => BtnKind::Red,
            _ => BtnKind::Dark,
        }
    } else {
        BtnKind::Param
    }
}

/// Corner and center buttons of the position grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DesignSpot {
    UpperLeft,
    UpperRight,
    LowerRight,
    LowerLeft,
    Center,
}

/// Times shown in the time HUD (seconds).
#[derive(Clone, Copy, Default)]
struct TimeEstimates {
    raster: Option<f64>,
    engrave: f64,
    cut: f64,
    gcode: Option<f64>,
}

/// Outcome of a send started from the window.
enum SendOutcome {
    Completed,
    Stopped,
    Failed(String),
}

/// Final report of the send thread.
struct SendDone {
    outcome: SendOutcome,
    /// `None`: no recovery needed; `Some(true)`: head returned to the design
    /// start; `Some(false)`: recovery failed and the position is unknown.
    recovered: Option<bool>,
    recovery_error: Option<String>,
}

/// Message from the send thread to the window.
enum ThreadMsg {
    Event(SendEvent),
    Done(SendDone),
}

/// True when a design of `width_in` x `height_in` placed at `origin_in` fits
/// inside the work area. `origin_in` is the design's top-left corner in the
/// machine coordinates used by `laser_in` (X right, Y down).
fn design_fits_in_area(
    origin_in: (f64, f64),
    width_in: f64,
    height_in: f64,
    area_x_in: f64,
    area_y_in: f64,
) -> bool {
    const EPS: f64 = 0.0011;
    origin_in.0 >= -EPS
        && origin_in.0 + width_in <= area_x_in + EPS
        && origin_in.1 <= EPS
        && origin_in.1 - height_in >= -area_y_in - EPS
}

/// Target of the "Move to" button in machine inches (laser coordinates).
fn goto_target_in(x_mm: f64, y_mm: f64, home_ur: bool) -> (f64, f64) {
    let x = py_round(x_mm / 25.4, 3);
    let y = py_round(y_mm / 25.4, 3);
    (if home_ur { -x } else { x }, y)
}

/// Relative move from home to the design start after a stop, in mils.
fn recovery_move_mils(target_in: (f64, f64)) -> (f64, f64) {
    ((target_in.0 * 1000.0).trunc(), (target_in.1 * 1000.0).trunc())
}

/// Temporary head offset (mils) for the corner/center buttons, as
/// `Move_UL`, `Move_UR`, `Move_LR`, `Move_LL` and `Move_CC` of K40 Whisperer.
/// The offset is relative to the design origin; the design itself does not
/// move. Returns `None` when the target would leave the work area.
fn design_spot_offset_mils(
    spot: DesignSpot,
    home_ur: bool,
    laser_in: (f64, f64),
    width_in: f64,
    height_in: f64,
    area_x_in: f64,
    area_y_in: f64,
) -> Option<(i64, i64)> {
    const EPS: f64 = 0.001;
    let dx = py_round_int(width_in * 1000.0);
    let dy = py_round_int(height_in * 1000.0);
    let miny = -area_y_in;
    let fits_x = |x: f64| x <= area_x_in + EPS;
    let fits_y = |y: f64| y >= miny - EPS;
    match spot {
        DesignSpot::UpperLeft => {
            let x = laser_in.0 + if home_ur { width_in } else { 0.0 };
            if fits_x(x) {
                Some(if home_ur { (dx, 0) } else { (0, 0) })
            } else {
                None
            }
        }
        DesignSpot::UpperRight => {
            let x = laser_in.0 + if !home_ur { width_in } else { 0.0 };
            if fits_x(x) {
                Some(if home_ur { (0, 0) } else { (dx, 0) })
            } else {
                None
            }
        }
        DesignSpot::LowerRight => {
            let x = laser_in.0 + if !home_ur { width_in } else { 0.0 };
            let y = laser_in.1 - height_in;
            if fits_x(x) && fits_y(y) {
                Some(if home_ur { (0, -dy) } else { (dx, -dy) })
            } else {
                None
            }
        }
        DesignSpot::LowerLeft => {
            let x = laser_in.0 + if home_ur { width_in } else { 0.0 };
            let y = laser_in.1 - height_in;
            if fits_x(x) && fits_y(y) {
                Some(if home_ur { (dx, -dy) } else { (0, -dy) })
            } else {
                None
            }
        }
        DesignSpot::Center => {
            let x = laser_in.0 + width_in / 2.0;
            let y = laser_in.1 - height_in / 2.0;
            if fits_x(x) && fits_y(y) {
                let half_w = py_round_int(width_in / 2.0 * 1000.0);
                let half_h = py_round_int(height_in / 2.0 * 1000.0);
                Some((half_w, -half_h))
            } else {
                None
            }
        }
    }
}

/// Position of the head marker relative to the design's top-left corner on
/// screen (mm, X right, Y down). With `home_ur` the design origin is its
/// upper-right corner and X is mirrored, as in K40 Whisperer `Plot_circle`.
fn head_marker_offset_mm(
    home_ur: bool,
    head_offset_mils: (i64, i64),
    design_w_mm: f32,
) -> (f32, f32) {
    let x = head_offset_mils.0 as f32 / 1000.0 * 25.4;
    let y = head_offset_mils.1 as f32 / 1000.0 * 25.4;
    if home_ur {
        (design_w_mm - x, -y)
    } else {
        (x, -y)
    }
}

/// After a stop or a failed send, returns the head to a known position and
/// then to the design start: HOME first, then a relative move from home to
/// `target_in`. The controller has no position feedback, so homing is the
/// only way to discard where the head actually stopped.
fn recover_head_to_start(
    device: &mut K40Device,
    target_in: (f64, f64),
    preprocess_crc: bool,
) -> Result<(), String> {
            device
            .home()
            .map_err(|e| tr_fmt!("no se pudo enviar la orden de Inicio: {}", e))?;
    let (dxm, dym) = recovery_move_mils(target_in);
    if dxm != 0.0 || dym != 0.0 {
        let mut egv = Egv::new();
        egv.make_move_data(dxm, dym)
            .map_err(|e| tr_fmt!("no se pudo preparar la vuelta al inicio: {}", e))?;
        let data = egv.into_bytes();
        let options = SendOptions {
            passes: 1,
            wait_for_laser: false,
            preprocess_crc,
        };
        let stop = || false;
        let mut on_event = |_event: SendEvent| {};
        device
            .send_egv(&data, &options, &stop, &mut on_event)
            .map_err(|e| tr_fmt!("no se pudo mover al inicio del diseño: {}", e))?;
    }
    Ok(())
}

/// Settings saved in the user configuration folder.
#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(default)]
struct AppSettings {
    job: JobSettings,
    /// Interface language: `es` or `en`.
    language: String,
    wait_for_laser: bool,
    jog_step_mm: f64,
    units_mm: bool,
    laser_x_mm: f64,
    laser_y_mm: f64,
    init_home: bool,
    preprocess_crc: bool,
    comb_engrave: bool,
    comb_vector: bool,
    show_time: bool,
    post_home: bool,
    post_beep: bool,
    post_disp: bool,
    post_exec: bool,
    batch_path: String,
    default_open_dir: String,
    reduced_mem: bool,
    /// Watch the TraceDraw spool folder for designs sent by the plugin.
    tracedraw_enabled: bool,
    /// Send each received design to the laser without waiting for a click.
    tracedraw_auto_send: bool,
    /// Spool folder; empty uses the default one.
    tracedraw_dir: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            job: JobSettings::default(),
            language: "es".to_string(),
            wait_for_laser: true,
            jog_step_mm: 10.0,
            units_mm: true,
            laser_x_mm: 325.0,
            laser_y_mm: 220.0,
            init_home: true,
            preprocess_crc: true,
            comb_engrave: false,
            comb_vector: false,
            show_time: false,
            post_home: false,
            post_beep: false,
            post_disp: false,
            post_exec: false,
            batch_path: String::new(),
            default_open_dir: String::new(),
            reduced_mem: false,
            tracedraw_enabled: false,
            tracedraw_auto_send: false,
            tracedraw_dir: String::new(),
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(dir).join("k40-ungula").join("settings.json"));
    }
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("k40-ungula")
            .join("settings.json"),
    )
}

/// Default folder where the TraceDraw plugin leaves its designs:
/// `spool` next to the settings file (`%APPDATA%\k40-ungula\spool` on
/// Windows, `~/.config/k40-ungula/spool` elsewhere).
fn default_spool_dir() -> Option<PathBuf> {
    settings_path().and_then(|path| path.parent().map(|dir| dir.join("spool")))
}

/// State of an arrow button held down (continuous move).
struct JogHold {
    /// Direction of the arrow: -1, 0 or 1 on each axis.
    dir: (i8, i8),
    /// Next time a small move is sent.
    next_repeat: Instant,
    /// True when the head reached the limit or the move cannot continue.
    finished: bool,
}

/// State of a transfer running in a background thread.
struct RunningSend {
    rx: Receiver<ThreadMsg>,
    stop: Arc<AtomicBool>,
}

/// Kind of pill button.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnKind {
    Light,
    Param,
    Dark,
    Blue,
    Red,
}

/// Small icon painted inside a button.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Icon {
    None,
    Gear,
    Folder,
    Reload,
    Home,
    Lock,
    Target,
    Stop,
    Raster,
    Vector,
    Scissors,
}

/// Icon painted inside a button of the 3x3 jog pad.
#[derive(Clone, Copy, PartialEq, Eq)]
enum JogIcon {
    UpperLeft,
    Up,
    UpperRight,
    Left,
    Center,
    Right,
    LowerLeft,
    Down,
    LowerRight,
}

/// `(background, hover, border, hover_border, text)` of one button kind.
fn button_colors(
    kind: BtnKind,
) -> (
    egui::Color32,
    egui::Color32,
    egui::Color32,
    egui::Color32,
    egui::Color32,
) {
    match kind {
        BtnKind::Light => (BG_BTN, BG_BTN_HOVER, BORDER, BORDER_HOVER, TEXT_MAIN),
        BtnKind::Param => (BG_WINDOW, BG_BTN_HOVER, BORDER, BORDER_HOVER, TEXT_MAIN),
        BtnKind::Dark => (
            DARK_BTN,
            DARK_BTN_HOVER,
            DARK_BTN,
            DARK_BTN_HOVER,
            egui::Color32::WHITE,
        ),
        BtnKind::Blue => (
            BLUE_BG,
            egui::Color32::from_rgb(0xdf, 0xea, 0xff),
            BLUE,
            BLUE,
            BLUE,
        ),
        BtnKind::Red => (
            RED_BG,
            egui::Color32::from_rgb(0xfc, 0xe1, 0xe1),
            RED,
            RED,
            RED,
        ),
    }
}

fn hover_fill(
    response: &egui::Response,
    normal: egui::Color32,
    hover: egui::Color32,
) -> egui::Color32 {
    if response.is_pointer_button_down_on() || response.hovered() {
        hover
    } else {
        normal
    }
}

/// Downward shift of a pressed button: exactly one physical pixel. Text
/// positions are rounded to pixels, while icons are vector shapes; a
/// fractional shift can move one and leave the other in place.
fn press_offset(ui: &egui::Ui) -> f32 {
    1.0 / ui.ctx().pixels_per_point()
}

fn paint_dashed_line(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    dash: f32,
    gap: f32,
    stroke: egui::Stroke,
) {
    let v = b - a;
    let len = v.length();
    if len <= 0.001 {
        return;
    }
    let dir = v / len;
    let mut t = 0.0;
    while t < len {
        let t1 = (t + dash).min(len);
        painter.line_segment([a + dir * t, a + dir * t1], stroke);
        t += dash + gap;
    }
}

/// Paints one icon centered at `center` with the given `size` (24 px viewBox).
fn paint_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    icon: Icon,
    color: egui::Color32,
) {
    let k = size / 24.0;
    // Map SVG 24x24 coordinates (0..24) to screen coordinates centered on `center`.
    let svg = |x: f32, y: f32| egui::pos2(center.x + (x - 12.0) * k, center.y + (y - 12.0) * k);
    let stroke = egui::Stroke::new((2.0 * k).max(1.2), color);
    let thin_stroke = egui::Stroke::new((1.8 * k).max(1.2), color);
    match icon {
        Icon::None => {}
        Icon::Gear => {
            // Laser starburst icon matching HTML SVG.
            painter.circle_filled(svg(12.0, 12.0), 3.5 * k, color);
            for (x1, y1, x2, y2) in [
                (12.0, 2.0, 12.0, 5.0),
                (12.0, 19.0, 12.0, 22.0),
                (2.0, 12.0, 5.0, 12.0),
                (19.0, 12.0, 22.0, 12.0),
                (4.9, 4.9, 7.0, 7.0),
                (17.0, 17.0, 19.1, 19.1),
                (19.1, 4.9, 17.0, 7.0),
                (7.0, 17.0, 4.9, 19.1),
            ] {
                painter.line_segment([svg(x1, y1), svg(x2, y2)], stroke);
            }
        }
        Icon::Folder => {
            let pts = vec![
                svg(3.0, 7.0),
                svg(3.6, 5.6),
                svg(5.0, 5.0),
                svg(9.0, 5.0),
                svg(11.0, 7.0),
                svg(19.0, 7.0),
                svg(20.4, 7.6),
                svg(21.0, 9.0),
                svg(21.0, 17.0),
                svg(20.4, 18.4),
                svg(19.0, 19.0),
                svg(5.0, 19.0),
                svg(3.6, 18.4),
                svg(3.0, 17.0),
            ];
            painter.add(egui::Shape::closed_line(pts, thin_stroke));
        }
        Icon::Reload => {
            // Clockwise arc ending at top-right with L-shaped arrowhead, matching HTML SVG.
            let mut pts = Vec::with_capacity(28);
            let start = -0.25 * std::f32::consts::PI;
            let sweep = 1.75 * std::f32::consts::PI;
            for i in 0..=26 {
                let a = start - (i as f32 / 26.0) * sweep;
                pts.push(svg(12.0 + a.cos() * 8.5, 12.0 + a.sin() * 8.5));
            }
            painter.add(egui::Shape::line(pts, thin_stroke));
            let arrow = vec![svg(20.5, 3.0), svg(20.5, 8.0), svg(15.5, 8.0)];
            painter.add(egui::Shape::line(arrow, thin_stroke));
        }
        Icon::Home => {
            // Filled house with doorway cutout, built from convex shapes.
            let roof = vec![svg(12.0, 3.0), svg(21.0, 11.0), svg(3.0, 11.0)];
            painter.add(egui::Shape::convex_polygon(roof, color, egui::Stroke::NONE));
            // Upper wall above doorway
            painter.rect_filled(
                egui::Rect::from_min_max(svg(6.0, 10.5), svg(18.0, 14.2)),
                0.0,
                color,
            );
            // Left and right pillars around doorway
            painter.rect_filled(
                egui::Rect::from_min_max(svg(6.0, 14.0), svg(10.6, 20.0)),
                0.0,
                color,
            );
            painter.rect_filled(
                egui::Rect::from_min_max(svg(13.4, 14.0), svg(18.0, 20.0)),
                0.0,
                color,
            );
        }
        Icon::Lock => {
            // Lock body + shackle arching cleanly above the body.
            painter.rect_stroke(
                egui::Rect::from_min_max(svg(5.0, 11.0), svg(19.0, 21.0)),
                2.0 * k,
                stroke,
                egui::StrokeKind::Middle,
            );
            let mut shackle = Vec::with_capacity(16);
            shackle.push(svg(8.0, 11.0));
            for i in 0..=12 {
                let a = std::f32::consts::PI + (i as f32 / 12.0) * std::f32::consts::PI;
                shackle.push(svg(12.0 + a.cos() * 4.0, 7.0 + a.sin() * 4.0));
            }
            shackle.push(svg(16.0, 11.0));
            painter.add(egui::Shape::line(shackle, stroke));
        }
        Icon::Target => {
            painter.circle_stroke(svg(12.0, 12.0), 6.0 * k, stroke);
            painter.circle_filled(svg(12.0, 12.0), 1.6 * k, color);
            for (x1, y1, x2, y2) in [
                (12.0, 2.0, 12.0, 6.0),
                (12.0, 18.0, 12.0, 22.0),
                (2.0, 12.0, 6.0, 12.0),
                (18.0, 12.0, 22.0, 12.0),
            ] {
                painter.line_segment([svg(x1, y1), svg(x2, y2)], stroke);
            }
        }
        Icon::Stop => {
            // Solid 12x12 px stop square matching HTML `.stop-square`.
            let q = 12.0;
            painter.rect_filled(
                egui::Rect::from_center_size(center, egui::vec2(q, q)),
                2.0,
                color,
            );
        }
        Icon::Raster => {
            let bold = egui::Stroke::new((2.2 * k).max(1.4), color);
            painter.line_segment([svg(5.0, 12.0), svg(10.0, 7.0)], bold);
            painter.line_segment([svg(5.0, 18.0), svg(16.0, 7.0)], bold);
            painter.line_segment([svg(11.0, 18.0), svg(19.0, 10.0)], bold);
        }
        Icon::Vector => {
            // Symmetric 6-pointed star outline centered at (12, 12).
            let mut pts = Vec::with_capacity(12);
            for i in 0..12 {
                let a = -std::f32::consts::FRAC_PI_2
                    + (i as f32) * (std::f32::consts::TAU / 12.0);
                let r = if i % 2 == 0 { 8.8 } else { 4.8 };
                pts.push(svg(12.0 + a.cos() * r, 12.0 + a.sin() * r));
            }
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Icon::Scissors => {
            painter.circle_stroke(svg(6.0, 7.0), 2.5 * k, stroke);
            painter.circle_stroke(svg(6.0, 17.0), 2.5 * k, stroke);
            painter.line_segment([svg(8.5, 8.5), svg(19.0, 19.0)], stroke);
            painter.line_segment([svg(8.5, 15.5), svg(19.0, 5.0)], stroke);
        }
    }
}

/// Pill button with an optional icon and text.
#[allow(clippy::too_many_arguments)]
fn pill_button(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    radius: f32,
    kind: BtnKind,
    icon: Icon,
    text: &str,
    size: f32,
) -> bool {
    pill_button_ext(ui, width, height, radius, kind, icon, text, size, 15.0, false)
}

/// Pill button with configurable icon size and horizontal alignment.
#[allow(clippy::too_many_arguments)]
fn pill_button_ext(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    radius: f32,
    kind: BtnKind,
    icon: Icon,
    text: &str,
    size: f32,
    icon_size: f32,
    align_left: bool,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let (bg, hover, border, border_hover, fg) = button_colors(kind);
    let fill = hover_fill(&response, bg, hover);
    let stroke_col = if response.hovered() || response.is_pointer_button_down_on() {
        border_hover
    } else {
        border
    };
    let press_y = if response.is_pointer_button_down_on() {
        press_offset(ui)
    } else {
        0.0
    };
    let draw_rect = rect.translate(egui::vec2(0.0, press_y));
    let painter = ui.painter();
    if kind != BtnKind::Dark && press_y == 0.0 {
        painter.rect_filled(
            draw_rect.translate(egui::vec2(0.0, 1.0)),
            radius,
            BTN_SHADOW,
        );
    }
    painter.rect(
        draw_rect,
        radius,
        fill,
        egui::Stroke::new(1.0, stroke_col),
        egui::StrokeKind::Inside,
    );
    if !text.is_empty() {
        let icon_gap = 8.0;
        let icon_w = if icon == Icon::None { 0.0 } else { icon_size + icon_gap };
        let pad_x = if align_left { 12.0 } else { 10.0 };
        let wrap = (width - icon_w - pad_x * 2.0).max(10.0);
        let galley = painter.layout(
            text.to_owned(),
            egui::FontId::proportional(size),
            fg,
            wrap,
        );
        let left = if align_left {
            draw_rect.left() + pad_x
        } else {
            let total = galley.size().x + icon_w;
            draw_rect.center().x - total / 2.0
        };
        if icon != Icon::None {
            paint_icon(
                painter,
                egui::pos2(left + icon_size * 0.5, draw_rect.center().y),
                icon_size,
                icon,
                fg,
            );
        }
        painter.galley(
            egui::pos2(left + icon_w, draw_rect.center().y - galley.size().y / 2.0),
            galley,
            fg,
        );
    }
    response.clicked()
}

/// Rounded card button with an icon above one line of text.
fn card_button(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    icon: Icon,
    text: &str,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = hover_fill(&response, BG_BTN, BG_BTN_HOVER);
    let border = if response.hovered() || response.is_pointer_button_down_on() {
        BORDER_HOVER
    } else {
        BORDER
    };
    let press_y = if response.is_pointer_button_down_on() {
        press_offset(ui)
    } else {
        0.0
    };
    let draw_rect = rect.translate(egui::vec2(0.0, press_y));
    let painter = ui.painter();
    if press_y == 0.0 {
        painter.rect_filled(draw_rect.translate(egui::vec2(0.0, 1.0)), 14.0, BTN_SHADOW);
    }
    painter.rect(
        draw_rect,
        14.0,
        fill,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    paint_icon(
        painter,
        egui::pos2(draw_rect.center().x, draw_rect.top() + 19.0),
        18.0,
        icon,
        TEXT_MAIN,
    );
    let font = egui::FontId::proportional(12.5);
    let galley = painter.layout_no_wrap(text.to_owned(), font, TEXT_MAIN);
    painter.galley(
        egui::pos2(
            draw_rect.center().x - galley.size().x / 2.0,
            draw_rect.top() + 39.5,
        ),
        galley,
        TEXT_MAIN,
    );
    response.clicked()
}

/// Button of the 3x3 jog grid with solid cardinal arrows, dashed corner
/// alignment marks, or dashed center cross matching the reference HTML.
fn jog_button(ui: &mut egui::Ui, size: [f32; 2], kind: JogIcon) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size[0], size[1]), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = hover_fill(&response, BG_BTN, BG_BTN_HOVER);
    let border = if response.hovered() || response.is_pointer_button_down_on() {
        BORDER_HOVER
    } else {
        BORDER
    };
    let press_y = if response.is_pointer_button_down_on() {
        press_offset(ui)
    } else {
        0.0
    };
    let draw_rect = rect.translate(egui::vec2(0.0, press_y));
    let painter = ui.painter();
    if press_y == 0.0 {
        painter.rect_filled(draw_rect.translate(egui::vec2(0.0, 1.0)), 10.0, BTN_SHADOW);
    }
    painter.rect(
        draw_rect,
        10.0,
        fill,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let col = TEXT_MAIN;
    let c = draw_rect.center();
    let k = 22.0 / 24.0;
    let svg = |x: f32, y: f32| egui::pos2(c.x + (x - 12.0) * k, c.y + (y - 12.0) * k);
    let dash_stroke = egui::Stroke::new(1.8, col);
    match kind {
        JogIcon::Up => {
            painter.add(egui::Shape::convex_polygon(
                vec![svg(12.0, 4.0), svg(19.0, 12.0), svg(5.0, 12.0)],
                col,
                egui::Stroke::NONE,
            ));
            painter.rect_filled(
                egui::Rect::from_min_max(svg(9.0, 11.5), svg(15.0, 20.0)),
                0.0,
                col,
            );
        }
        JogIcon::Down => {
            painter.add(egui::Shape::convex_polygon(
                vec![svg(12.0, 20.0), svg(5.0, 12.0), svg(19.0, 12.0)],
                col,
                egui::Stroke::NONE,
            ));
            painter.rect_filled(
                egui::Rect::from_min_max(svg(9.0, 4.0), svg(15.0, 12.5)),
                0.0,
                col,
            );
        }
        JogIcon::Left => {
            painter.add(egui::Shape::convex_polygon(
                vec![svg(4.0, 12.0), svg(12.0, 5.0), svg(12.0, 19.0)],
                col,
                egui::Stroke::NONE,
            ));
            painter.rect_filled(
                egui::Rect::from_min_max(svg(11.5, 9.0), svg(20.0, 15.0)),
                0.0,
                col,
            );
        }
        JogIcon::Right => {
            painter.add(egui::Shape::convex_polygon(
                vec![svg(20.0, 12.0), svg(12.0, 19.0), svg(12.0, 5.0)],
                col,
                egui::Stroke::NONE,
            ));
            painter.rect_filled(
                egui::Rect::from_min_max(svg(4.0, 9.0), svg(12.5, 15.0)),
                0.0,
                col,
            );
        }
        JogIcon::UpperLeft => {
            painter.circle_filled(svg(8.0, 7.5), 2.3 * k, col);
            paint_dashed_line(painter, svg(8.0, 10.5), svg(8.0, 18.5), 2.3, 2.0, dash_stroke);
            paint_dashed_line(painter, svg(11.0, 7.5), svg(17.5, 7.5), 2.3, 2.0, dash_stroke);
        }
        JogIcon::UpperRight => {
            painter.circle_filled(svg(16.0, 7.5), 2.3 * k, col);
            paint_dashed_line(painter, svg(16.0, 10.5), svg(16.0, 18.5), 2.3, 2.0, dash_stroke);
            paint_dashed_line(painter, svg(13.0, 7.5), svg(6.5, 7.5), 2.3, 2.0, dash_stroke);
        }
        JogIcon::LowerLeft => {
            painter.circle_filled(svg(8.0, 16.5), 2.3 * k, col);
            paint_dashed_line(painter, svg(8.0, 13.5), svg(8.0, 5.5), 2.3, 2.0, dash_stroke);
            paint_dashed_line(painter, svg(11.0, 16.5), svg(17.5, 16.5), 2.3, 2.0, dash_stroke);
        }
        JogIcon::LowerRight => {
            painter.circle_filled(svg(16.0, 16.5), 2.3 * k, col);
            paint_dashed_line(painter, svg(16.0, 13.5), svg(16.0, 5.5), 2.3, 2.0, dash_stroke);
            paint_dashed_line(painter, svg(13.0, 16.5), svg(6.5, 16.5), 2.3, 2.0, dash_stroke);
        }
        JogIcon::Center => {
            paint_dashed_line(painter, svg(6.0, 6.0), svg(18.0, 18.0), 2.4, 2.2, dash_stroke);
            paint_dashed_line(painter, svg(18.0, 6.0), svg(6.0, 18.0), 2.4, 2.2, dash_stroke);
            painter.circle_filled(svg(12.0, 12.0), 2.2 * k, col);
        }
    }
    response
}

/// Fields edited by the raster settings window.
fn raster_settings_differ(a: &JobSettings, b: &JobSettings) -> bool {
    a.raster_step_in != b.raster_step_in
        || a.raster_dpi != b.raster_dpi
        || a.halftone != b.halftone
        || a.halftone_dpi != b.halftone_dpi
        || a.bezier_m1 != b.bezier_m1
        || a.bezier_m2 != b.bezier_m2
        || a.bezier_weight != b.bezier_weight
        || a.engrave_up != b.engrave_up
}

fn restore_raster_settings(dst: &mut JobSettings, src: &JobSettings) {
    dst.raster_step_in = src.raster_step_in;
    dst.raster_dpi = src.raster_dpi;
    dst.halftone = src.halftone;
    dst.halftone_dpi = src.halftone_dpi;
    dst.bezier_m1 = src.bezier_m1;
    dst.bezier_m2 = src.bezier_m2;
    dst.bezier_weight = src.bezier_weight;
    dst.engrave_up = src.engrave_up;
}

/// Fields edited by the rotary settings window.
fn rotary_settings_differ(a: &JobSettings, b: &JobSettings) -> bool {
    a.rotary != b.rotary
        || a.rotary_scale != b.rotary_scale
        || a.rotary_rapid_speed != b.rotary_rapid_speed
}

fn restore_rotary_settings(dst: &mut JobSettings, src: &JobSettings) {
    dst.rotary = src.rotary;
    dst.rotary_scale = src.rotary_scale;
    dst.rotary_rapid_speed = src.rotary_rapid_speed;
}

fn length_unit_label(units_mm: bool) -> &'static str {
    if units_mm { "mm" } else { "in" }
}

fn feed_unit_label(units_mm: bool) -> &'static str {
    if units_mm { "mm/s" } else { "in/min" }
}

/// Strips the default inner box visuals of `DragValue` so our single outer
/// rounded pill frame renders cleanly without double borders.
fn strip_drag_visuals(ui: &mut egui::Ui, color: egui::Color32, height: f32) {
    let v = ui.visuals_mut();
    v.override_text_color = Some(color);
    v.extreme_bg_color = egui::Color32::TRANSPARENT;
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.bg_fill = egui::Color32::TRANSPARENT;
        w.weak_bg_fill = egui::Color32::TRANSPARENT;
        w.bg_stroke = egui::Stroke::NONE;
        w.expansion = 0.0;
    }
    // Focused text edits outline themselves with `selection.stroke`; a zero
    // width keeps the outer pill border as the only outline. The color stays
    // so selected text remains visible.
    v.selection.stroke = egui::Stroke::new(0.0, color);
    ui.spacing_mut().button_padding = egui::vec2(0.0, 0.0);
    ui.spacing_mut().interact_size = egui::vec2(0.0, height);
}

/// Numeric entry inside a single-bordered rounded pill frame, with centered text.
#[allow(clippy::too_many_arguments)]
fn pill_drag_f64(
    ui: &mut egui::Ui,
    shown: &mut f64,
    width: f32,
    height: f32,
    bg: egui::Color32,
    color: egui::Color32,
    speed: f64,
    range: std::ops::RangeInclusive<f64>,
    min_decimals: usize,
    max_decimals: usize,
) -> bool {
    pill_drag_f64_response(
        ui,
        shown,
        width,
        height,
        bg,
        color,
        speed,
        range,
        min_decimals,
        max_decimals,
    )
    .changed()
}

#[allow(clippy::too_many_arguments)]
fn pill_drag_f64_response(
    ui: &mut egui::Ui,
    shown: &mut f64,
    width: f32,
    height: f32,
    bg: egui::Color32,
    color: egui::Color32,
    speed: f64,
    range: std::ops::RangeInclusive<f64>,
    min_decimals: usize,
    max_decimals: usize,
) -> egui::Response {
    let mut prepared = egui::Frame::new()
        .fill(bg)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .corner_radius(height / 2.0)
        .inner_margin(egui::Margin::ZERO)
        .begin(ui);
    let response = {
        let ui = &mut prepared.content_ui;
        strip_drag_visuals(ui, color, height);
        ui.allocate_ui_with_layout(
            egui::vec2(width, height),
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| {
                ui.add(
                    egui::DragValue::new(shown)
                        .speed(speed)
                        .range(range)
                        .min_decimals(min_decimals)
                        .max_decimals(max_decimals),
                )
            },
        )
        .inner
    };
    if response.has_focus() {
        prepared.frame.stroke = egui::Stroke::new(1.0, BLUE);
    } else if response.hovered() || response.dragged() {
        prepared.frame.stroke = egui::Stroke::new(1.0, BORDER_HOVER);
    }
    prepared.end(ui);
    response
}

/// Integer entry inside a single-bordered rounded pill frame.
fn pill_drag_u32(ui: &mut egui::Ui, value: &mut u32, width: f32, height: f32) -> bool {
    pill_drag_u32_ranged(ui, value, width, height, 0.1, 1..=100)
}

/// Integer entry with explicit speed and range.
fn pill_drag_u32_ranged(
    ui: &mut egui::Ui,
    value: &mut u32,
    width: f32,
    height: f32,
    speed: f64,
    range: std::ops::RangeInclusive<u32>,
) -> bool {
    let mut prepared = egui::Frame::new()
        .fill(BG_WINDOW)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .corner_radius(height / 2.0)
        .inner_margin(egui::Margin::ZERO)
        .begin(ui);
    let response = {
        let ui = &mut prepared.content_ui;
        strip_drag_visuals(ui, TEXT_MAIN, height);
        ui.allocate_ui_with_layout(
            egui::vec2(width, height),
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| ui.add(egui::DragValue::new(value).speed(speed).range(range)),
        )
        .inner
    };
    if response.has_focus() {
        prepared.frame.stroke = egui::Stroke::new(1.0, BLUE);
    } else if response.hovered() || response.dragged() {
        prepared.frame.stroke = egui::Stroke::new(1.0, BORDER_HOVER);
    }
    prepared.end(ui);
    response.changed()
}

/// Entry of a feed rate in mm/s, shown in mm/s or in/min like the original.
fn feed_entry(
    ui: &mut egui::Ui,
    value_mm_s: &mut f64,
    units_mm: bool,
    color: egui::Color32,
    width: f32,
    height: f32,
) -> bool {
    let factor = if units_mm { 1.0 } else { 25.4 / 60.0 };
    let mut shown = *value_mm_s / factor;
    let changed = pill_drag_f64(
        ui,
        &mut shown,
        width,
        height,
        BG_WINDOW,
        color,
        if units_mm { 0.5 } else { 1.0 },
        0.5 / factor..=240.0 / factor,
        0,
        1,
    );
    if changed {
        *value_mm_s = py_round(shown * factor, 3);
    }
    changed
}

/// Entry of a length in mm, shown in mm or inches.
#[allow(clippy::too_many_arguments)]
fn unit_entry(
    ui: &mut egui::Ui,
    value_mm: &mut f64,
    units_mm: bool,
    bg: egui::Color32,
    width: f32,
    height: f32,
    speed: f64,
    range_mm: std::ops::RangeInclusive<f64>,
) -> bool {
    let factor = if units_mm { 1.0 } else { 1.0 / 25.4 };
    let mut shown = *value_mm * factor;
    let min = *range_mm.start() * factor;
    let max = *range_mm.end() * factor;
    let changed = pill_drag_f64(
        ui,
        &mut shown,
        width,
        height,
        bg,
        TEXT_MAIN,
        speed * factor,
        min..=max,
        1,
        3,
    );
    if changed {
        *value_mm = py_round(shown / factor, 4);
    }
    changed
}

/// Like `unit_entry`, but also reports whether Enter was pressed in the field.
#[allow(clippy::too_many_arguments)]
fn unit_entry_enter(
    ui: &mut egui::Ui,
    value_mm: &mut f64,
    units_mm: bool,
    bg: egui::Color32,
    width: f32,
    height: f32,
    speed: f64,
    range_mm: std::ops::RangeInclusive<f64>,
) -> bool {
    let factor = if units_mm { 1.0 } else { 1.0 / 25.4 };
    let mut shown = *value_mm * factor;
    let min = *range_mm.start() * factor;
    let max = *range_mm.end() * factor;
    let response = pill_drag_f64_response(
        ui,
        &mut shown,
        width,
        height,
        bg,
        TEXT_MAIN,
        speed * factor,
        min..=max,
        1,
        3,
    );
    if response.changed() {
        *value_mm = py_round(shown / factor, 4);
    }
    (response.has_focus() || response.lost_focus())
        && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// Beep when a job ends (port of the Tk bell of the original).
fn beep() {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("rundll32")
            .args(["user32.dll,MessageBeep"])
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        print!("\x07");
        use std::io::Write;
        let _ = std::io::stdout().flush();
    }
}

pub struct K40App {
    settings: JobSettings,
    language: String,
    units_mm: bool,
    svg_path: Option<PathBuf>,
    svg_data: Option<Vec<u8>>,
    job: Option<SvgJob>,
    gcode_path: Option<PathBuf>,
    gcode: Option<GcodeJob>,
    dxf_path: Option<PathBuf>,
    dxf: Option<DxfJob>,
    last_design: Option<PathBuf>,
    preview: Option<egui::TextureHandle>,
    /// Pixels per mm.
    zoom: f32,
    /// Page point (mm) shown at the center of the canvas.
    center_mm: (f32, f32),
    /// Head position (inches) when the current design drag started.
    drag_origin: Option<(f64, f64)>,
    needs_fit: bool,
    /// Message shown in the status bar; `None` shows the current position.
    message: Option<String>,
    status_kind: StatusKind,
    view_raster: bool,
    view_engrave: bool,
    view_cut: bool,
    view_gcode: bool,
    show_time: bool,
    zoom_to_design: bool,
    send: Option<RunningSend>,
    wait_for_laser: bool,
    init_home: bool,
    preprocess_crc: bool,
    /// Design origin position in inches (X 0..area, Y -area..0).
    laser_in: (f64, f64),
    /// Temporary offset between the design origin and the laser head, in mils
    /// (port of K40 Whisperer `pos_offset`). The corner buttons move only this
    /// offset; the design stays in place.
    head_offset_mils: (i64, i64),
    /// True when `laser_in` and `head_offset_mils` match the real head position.
    /// It starts false,
    /// and becomes false again after unlocking the rail or a failed recovery.
    head_known: bool,
    /// True only after the laser answers the status check (`hello`).
    laser_connected: bool,
    /// Result of a connection check running in a background thread.
    conn_check: Option<Receiver<bool>>,
    /// Time of the next connection check.
    next_conn_check: Instant,
    /// Arrow button held down, for continuous movement.
    jog_hold: Option<JogHold>,
    laser_area_x_mm: f64,
    laser_area_y_mm: f64,
    jog_step_mm: f64,
    goto_x_mm: f64,
    goto_y_mm: f64,
    show_advanced: bool,
    comb_engrave: bool,
    comb_vector: bool,
    /// Raster scan data (`length_in`, number of scanlines) when calculated.
    raster_length: Option<(f64, u32)>,
    times: TimeEstimates,
    times_dirty: bool,
    show_general: bool,
    show_raster: bool,
    show_rotary: bool,
    show_trace: bool,
    show_about: bool,
    /// Settings window waiting for the save/discard answer.
    save_prompt: Option<SettingsKind>,
    /// Settings when each window was opened, to detect unsaved changes.
    general_baseline: Option<AppSettings>,
    raster_baseline: Option<JobSettings>,
    rotary_baseline: Option<JobSettings>,
    post_home: bool,
    post_beep: bool,
    post_disp: bool,
    post_exec: bool,
    batch_path: String,
    /// Default folder for the "Open design" dialog.
    default_open_dir: String,
    reduced_mem: bool,
    report_text: Option<String>,
    title: String,
    /// Application logo, shown in the About window.
    logo: Option<egui::TextureHandle>,
    /// Operation sending now, to highlight its button.
    active_op: Option<Operation>,
    /// Profile selected in the bottom palette.
    active_profile: usize,
    /// Profile assigned to each vector part of the loaded SVG.
    part_profiles: Vec<usize>,
    /// Vector part selected with a click in the canvas.
    selected_part: Option<usize>,
    /// Profile assignments before each change, for Undo.
    undo_stack: Vec<Vec<usize>>,
    /// Profile assignments removed by Undo, for Redo.
    redo_stack: Vec<Vec<usize>>,
    /// Simulation window and its playback state.
    sim: Simulation,
    /// TraceDraw spool watcher (present only while receiving is on).
    tracedraw_watch: Option<SpoolWatcher>,
    /// Files seen in the spool folder whose size is not stable yet.
    tracedraw_pending: Vec<PendingFile>,
    /// Watch the TraceDraw spool folder for designs sent by the plugin.
    tracedraw_enabled: bool,
    /// Send each received design to the laser without waiting for a click.
    tracedraw_auto_send: bool,
    /// Spool folder; empty uses the default one.
    tracedraw_dir: String,
}

impl K40App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_style(&cc.egui_ctx);
        let mut app = Self {
            settings: JobSettings::default(),
            language: "es".to_string(),
            units_mm: true,
            svg_path: None,
            svg_data: None,
            job: None,
            gcode_path: None,
            gcode: None,
            dxf_path: None,
            dxf: None,
            last_design: None,
            preview: None,
            zoom: 4.0,
            center_mm: (0.0, 0.0),
            drag_origin: None,
            needs_fit: false,
            message: None,
            status_kind: StatusKind::Normal,
            view_raster: true,
            view_engrave: true,
            view_cut: true,
            view_gcode: true,
            show_time: false,
            zoom_to_design: false,
            send: None,
            wait_for_laser: true,
            init_home: true,
            preprocess_crc: true,
            laser_in: (0.0, 0.0),
            head_offset_mils: (0, 0),
            head_known: false,
            laser_connected: false,
            conn_check: None,
            next_conn_check: Instant::now(),
            jog_hold: None,
            laser_area_x_mm: 325.0,
            laser_area_y_mm: 220.0,
            jog_step_mm: 10.0,
            goto_x_mm: 0.0,
            goto_y_mm: 0.0,
            show_advanced: false,
            comb_engrave: false,
            comb_vector: false,
            raster_length: None,
            times: TimeEstimates::default(),
            times_dirty: false,
            show_general: false,
            show_raster: false,
            show_rotary: false,
            show_trace: false,
            show_about: false,
            save_prompt: None,
            general_baseline: None,
            raster_baseline: None,
            rotary_baseline: None,
            post_home: false,
            post_beep: false,
            post_disp: false,
            post_exec: false,
            batch_path: String::new(),
            default_open_dir: String::new(),
            reduced_mem: false,
            report_text: None,
            title: String::new(),
            logo: render_icon(include_bytes!("../assets/k40-ungula.svg"), 128)
                .ok()
                .map(|(w, h, rgba)| {
                    let image =
                        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                    cc.egui_ctx
                        .load_texture("logo", image, egui::TextureOptions::LINEAR)
                }),
            active_op: None,
            active_profile: 0,
            part_profiles: Vec::new(),
            selected_part: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            sim: Simulation::default(),
            tracedraw_watch: None,
            tracedraw_pending: Vec::new(),
            tracedraw_enabled: false,
            tracedraw_auto_send: false,
            tracedraw_dir: String::new(),
        };
        app.load_settings();
        // Optional: path of a design file (SVG, DXF or G-code) given on the command line.
        if let Some(path) = std::env::args().nth(1) {
            app.open_design(&cc.egui_ctx, PathBuf::from(path));
        }
        app
    }

    fn snapshot_settings(&self) -> AppSettings {
        AppSettings {
            job: self.settings.clone(),
            language: self.language.clone(),
            wait_for_laser: self.wait_for_laser,
            jog_step_mm: self.jog_step_mm,
            units_mm: self.units_mm,
            laser_x_mm: self.laser_area_x_mm,
            laser_y_mm: self.laser_area_y_mm,
            init_home: self.init_home,
            preprocess_crc: self.preprocess_crc,
            comb_engrave: self.comb_engrave,
            comb_vector: self.comb_vector,
            show_time: self.show_time,
            post_home: self.post_home,
            post_beep: self.post_beep,
            post_disp: self.post_disp,
            post_exec: self.post_exec,
            batch_path: self.batch_path.clone(),
            default_open_dir: self.default_open_dir.clone(),
            reduced_mem: self.reduced_mem,
            tracedraw_enabled: self.tracedraw_enabled,
            tracedraw_auto_send: self.tracedraw_auto_send,
            tracedraw_dir: self.tracedraw_dir.clone(),
        }
    }

    fn apply_settings(&mut self, loaded: AppSettings) {
        self.settings = loaded.job;
        self.language = loaded.language;
        k40_i18n::set_language(Language::from_code(&self.language));
        self.wait_for_laser = loaded.wait_for_laser;
        self.jog_step_mm = loaded.jog_step_mm.clamp(0.1, 100.0);
        self.units_mm = loaded.units_mm;
        self.laser_area_x_mm = loaded.laser_x_mm.max(1.0);
        self.laser_area_y_mm = loaded.laser_y_mm.max(1.0);
        self.init_home = loaded.init_home;
        self.preprocess_crc = loaded.preprocess_crc;
        self.comb_engrave = loaded.comb_engrave;
        self.comb_vector = loaded.comb_vector;
        self.show_time = loaded.show_time;
        self.post_home = loaded.post_home;
        self.post_beep = loaded.post_beep;
        self.post_disp = loaded.post_disp;
        self.post_exec = loaded.post_exec;
        self.batch_path = loaded.batch_path;
        self.default_open_dir = loaded.default_open_dir;
        self.reduced_mem = loaded.reduced_mem;
        self.tracedraw_enabled = loaded.tracedraw_enabled;
        self.tracedraw_auto_send = loaded.tracedraw_auto_send;
        self.tracedraw_dir = loaded.tracedraw_dir;
        self.raster_length = None;
        self.times_dirty = true;
        self.sim.dirty = true;
    }

    fn load_settings(&mut self) {
        let Some(path) = settings_path() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        match serde_json::from_str::<AppSettings>(&text) {
            Ok(loaded) => self.apply_settings(loaded),
            Err(e) => self.set_message(
                tr_fmt!("No se pudieron leer los ajustes: {}", e),
                StatusKind::Error,
            ),
        }
    }

    fn write_settings(&mut self, path: &std::path::Path) {
        let data = self.snapshot_settings();
        let text = match serde_json::to_string_pretty(&data) {
            Ok(text) => text,
            Err(e) => {
                self.set_message(
                    tr_fmt!("Error al guardar los ajustes: {}", e),
                    StatusKind::Error,
                );
                return;
            }
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(path, text) {
            Ok(()) => self.clear_message(),
            Err(e) => self.set_message(
                tr_fmt!("No se pudieron guardar los ajustes: {}", e),
                StatusKind::Error,
            ),
        }
    }

    /// Saves the settings and marks them as the baseline of the open general
    /// window, so closing it later does not ask to save again.
    fn save_general_settings(&mut self) {
        self.save_settings();
        self.general_baseline = Some(self.snapshot_settings());
    }

    /// Saves the settings in the user configuration folder.
    fn save_settings(&mut self) {
        let Some(path) = settings_path() else {
            self.set_message(
                tr("No se encontró la carpeta de configuración del usuario."),
                StatusKind::Error,
            );
            return;
        };
        self.write_settings(&path);
    }

    /// File > Save Settings File.
    fn save_settings_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(tr("Ajustes (JSON)"), &["json"])
            .set_file_name("k40_ungula.json")
            .save_file()
        else {
            return;
        };
        self.write_settings(&path);
    }

    /// File > Read Settings File.
    fn read_settings_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(tr("Ajustes (JSON)"), &["json"])
            .pick_file()
        else {
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<AppSettings>(&text) {
                Ok(loaded) => {
                    self.apply_settings(loaded);
                    self.set_message(
                        tr_fmt!("Ajustes leídos de {}", path.display()),
                        StatusKind::Normal,
                    );
                }
                Err(e) => self.set_message(
                    tr_fmt!("Ajustes no válidos: {}", e),
                    StatusKind::Error,
                ),
            },
            Err(e) => self.set_message(
                tr_fmt!("No se pudo leer {}: {}", path.display(), e),
                StatusKind::Error,
            ),
        }
    }

    fn set_message(&mut self, text: impl Into<String>, kind: StatusKind) {
        self.message = Some(text.into());
        self.status_kind = kind;
    }

    fn clear_message(&mut self) {
        self.message = None;
        self.status_kind = StatusKind::Normal;
    }

    /// Folder the TraceDraw plugin writes to: the one in the settings, or
    /// the default `spool` folder next to the settings file.
    fn tracedraw_dir_path(&self) -> Option<PathBuf> {
        let text = self.tracedraw_dir.trim();
        if !text.is_empty() {
            return Some(PathBuf::from(text));
        }
        default_spool_dir()
    }

    /// Starts, stops or moves the spool watcher to match the settings.
    fn sync_tracedraw(&mut self, ctx: &egui::Context) {
        let desired = if self.tracedraw_enabled {
            self.tracedraw_dir_path()
        } else {
            None
        };
        let active = self
            .tracedraw_watch
            .as_ref()
            .map(|watcher| watcher.dir().to_path_buf());
        if desired == active {
            return;
        }
        self.tracedraw_watch = None;
        self.tracedraw_pending.clear();
        let Some(dir) = desired else {
            return;
        };
        let ctx_events = ctx.clone();
        match SpoolWatcher::start(&dir, move || ctx_events.request_repaint()) {
            Ok(watcher) => self.tracedraw_watch = Some(watcher),
            Err(e) => {
                self.tracedraw_enabled = false;
                self.set_message(
                    tr_fmt!("No se pudo vigilar la carpeta de TraceDraw: {}", e),
                    StatusKind::Error,
                );
            }
        }
    }

    /// Loads the designs that arrive from TraceDraw once they are complete
    /// and, when "Enviar al láser automáticamente" is on, sends them.
    fn poll_tracedraw(&mut self, ctx: &egui::Context) {
        if let Some(watcher) = self.tracedraw_watch.as_ref() {
            for path in watcher.new_files() {
                if self.tracedraw_pending.iter().any(|p| p.path == path) {
                    continue;
                }
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                self.tracedraw_pending.push(PendingFile {
                    path,
                    size: meta.len(),
                    since: Instant::now(),
                });
            }
        }
        if self.tracedraw_pending.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut ready: Option<PathBuf> = None;
        let mut keep: Vec<PendingFile> = Vec::with_capacity(self.tracedraw_pending.len());
        for mut pending in self.tracedraw_pending.drain(..) {
            let Ok(meta) = std::fs::metadata(&pending.path) else {
                // Gone: it was moved or removed while pending.
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            if meta.len() != pending.size {
                // Still being written: wait for the size to settle.
                pending.size = meta.len();
                pending.since = now;
            } else if pending.since.elapsed() >= Duration::from_millis(350)
                && ready.is_none()
                && self.send.is_none()
            {
                ready = Some(pending.path);
                continue;
            }
            keep.push(pending);
        }
        self.tracedraw_pending = keep;
        if let Some(path) = ready {
            self.process_tracedraw_file(ctx, path);
        }
        if !self.tracedraw_pending.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }

    /// Opens a design received from TraceDraw, moves the spool file to
    /// `done/` (or `error/` when it could not be loaded) and, if asked,
    /// sends it to the laser.
    fn process_tracedraw_file(&mut self, ctx: &egui::Context, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.open_design(ctx, path.clone());
        let loaded = self.last_design.as_ref() == Some(&path);
        let mut moved_to: Option<PathBuf> = None;
        if let Some(dir) = path.parent() {
            let sub = if loaded { "done" } else { "error" };
            let target_dir = dir.join(sub);
            let dest = crate::tracedraw::unique_destination(&target_dir, &name);
            if std::fs::create_dir_all(&target_dir).is_ok()
                && std::fs::rename(&path, &dest).is_ok()
            {
                moved_to = Some(dest);
            }
        }
        if loaded {
            if let Some(dest) = moved_to {
                self.last_design = Some(dest);
            }
            if self.tracedraw_auto_send {
                self.send_operation(ctx, Operation::RasterEngraveCut);
            } else if self.message.is_none() {
                self.set_message(
                    tr_fmt!("Recibido de TraceDraw: {}", name),
                    StatusKind::Normal,
                );
            }
        }
    }

    /// Writes a copy of the TraceDraw plugin with the spool folder in use
    /// already set, ready to install in TraceDraw. TraceDraw's scripts cannot
    /// read files, so the folder goes into the plugin source itself.
    fn save_tracedraw_plugin(&mut self) {
        let Some(dir) = self.tracedraw_dir_path() else {
            self.set_message(
                tr("No se encontró la carpeta de configuración del usuario."),
                StatusKind::Error,
            );
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        let source = crate::tracedraw::plugin_source_for(&dir);
        let mut dialog = rfd::FileDialog::new()
            .add_filter("JavaScript (*.js)", &["js"])
            .set_file_name("k40-ungula.js");
        if dir.is_dir() {
            dialog = dialog.set_directory(&dir);
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        match std::fs::write(&path, source) {
            Ok(()) => self.set_message(
                tr_fmt!(
                    "Plugin generado en {}. En TraceDraw: Tools > Plugins > Install Plugin…",
                    path.display()
                ),
                StatusKind::Normal,
            ),
            Err(e) => self.set_message(
                tr_fmt!("No se pudo escribir {}: {}", path.display(), e),
                StatusKind::Error,
            ),
        }
    }

    /// Checks the laser in a background thread, without blocking the window.
    /// The status shows «Conectado» only when the laser answers `hello`.
    fn poll_connection(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.conn_check.as_ref() {
            match rx.try_recv() {
                Ok(ok) => {
                    self.conn_check = None;
                    self.laser_connected = ok;
                    self.next_conn_check = Instant::now() + Duration::from_secs(2);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.conn_check = None;
                    self.laser_connected = false;
                    self.next_conn_check = Instant::now() + Duration::from_secs(2);
                }
            }
        }
        // Do not touch USB while a job is being sent.
        if self.send.is_some() {
            return;
        }
        if self.conn_check.is_none() && Instant::now() >= self.next_conn_check {
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            let _ = std::thread::spawn(move || {
                let ok = match K40Device::open() {
                    Ok(mut device) => device.hello() == Some(k40_usb::RESPONSE_OK),
                    Err(_) => false,
                };
                let _ = tx.send(ok);
                ctx.request_repaint();
            });
            self.conn_check = Some(rx);
            self.next_conn_check = Instant::now() + Duration::from_secs(2);
        }
        if self.conn_check.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn clear_profile_state(&mut self) {
        self.part_profiles.clear();
        self.selected_part = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Copies the profile lines to the job lists used to draw and build EGV.
    fn apply_profiles_to_job(&mut self) {
        self.sim.dirty = true;
        let lines = self
            .job
            .as_ref()
            .map(|job| lines_for_profiles(&job.parts, &self.part_profiles));
        if let (Some((cut, engrave, raster)), Some(job)) = (lines, self.job.as_mut()) {
            job.cut_lines = cut;
            job.engrave_lines = engrave;
            job.raster_lines = raster;
        }
        self.times_dirty = true;
    }

    fn undo_profiles(&mut self) {
        let Some(previous) = self.undo_stack.pop() else {
            return;
        };
        self.redo_stack.push(self.part_profiles.clone());
        self.part_profiles = previous;
        self.apply_profiles_to_job();
    }

    fn redo_profiles(&mut self) {
        let Some(next) = self.redo_stack.pop() else {
            return;
        };
        self.undo_stack.push(self.part_profiles.clone());
        self.part_profiles = next;
        self.apply_profiles_to_job();
    }

    /// Paints the selected vector part with a palette profile.
    fn choose_profile(&mut self, index: usize) {
        if index >= PROFILES.len() {
            return;
        }
        self.active_profile = index;
        let Some(selected) = self.selected_part else {
            return;
        };
        if self.part_profiles.get(selected).copied() == Some(index) {
            return;
        }
        if selected >= self.part_profiles.len() {
            return;
        }
        self.undo_stack.push(self.part_profiles.clone());
        self.redo_stack.clear();
        self.part_profiles[selected] = index;
        self.apply_profiles_to_job();
    }

    /// Squares at the bottom: click one to assign its profile to the selected
    /// vector part.
    fn profile_palette(&mut self, ui: &mut egui::Ui) {
        let mut clicked_profile = None;
        egui::Panel::bottom("profile_palette")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(BG_WINDOW)
                    .inner_margin(egui::Margin {
                        left: 20,
                        right: 20,
                        top: 7,
                        bottom: 7,
                    }),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(
                        egui::RichText::new(tr("Perfiles"))
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                    for (index, profile) in PROFILES.iter().enumerate() {
                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(28.0, 28.0),
                            egui::Sense::click(),
                        );
                        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let fill = egui::Color32::from_rgb(
                            profile.color[0],
                            profile.color[1],
                            profile.color[2],
                        );
                        let hovered = response.hovered();
                        ui.painter().rect_filled(rect, 5.0, fill);
                        let border = if index == self.active_profile {
                            egui::Stroke::new(2.5, TEXT_MAIN)
                        } else if hovered {
                            egui::Stroke::new(1.5, TEXT_BODY)
                        } else {
                            egui::Stroke::new(1.0, BORDER_SOFT)
                        };
                        ui.painter().rect_stroke(
                            rect,
                            5.0,
                            border,
                            egui::StrokeKind::Inside,
                        );
                        let lum = profile.color[0] as u32 * 299
                            + profile.color[1] as u32 * 587
                            + profile.color[2] as u32 * 114;
                        let text_color = if lum > 130_000 {
                            egui::Color32::BLACK
                        } else {
                            egui::Color32::WHITE
                        };
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            profile.kind.letter(),
                            egui::FontId::proportional(15.0),
                            text_color,
                        );
                        let tip = format!("{} ({})", tr(profile.name), profile.kind.letter());
                        let response = response.on_hover_text(tip);
                        if response.clicked() {
                            clicked_profile = Some(index);
                        }
                    }
                    let has_parts = self
                        .job
                        .as_ref()
                        .is_some_and(|job| !job.parts.is_empty());
                    let hint = if !has_parts {
                        tr("Los perfiles se aplican a líneas SVG.").to_string()
                    } else if let Some(selected) = self.selected_part {
                        let n = self
                            .job
                            .as_ref()
                            .and_then(|job| job.parts.get(selected))
                            .map_or(0, |part| part.lines.len());
                        tr_fmt!("Seleccionada: {} líneas. Pulsa un cuadrito para pintarla.", n)
                    } else {
                        tr("Haz clic en una línea del SVG para seleccionarla.").to_string()
                    };
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(hint).size(11.5).color(TEXT_MUTED));
                });
            });
        if let Some(index) = clicked_profile {
            self.choose_profile(index);
        }
    }

    fn zoom_pan_canvas(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        canvas: egui::Rect,
    ) {
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let factor = (scroll * 0.0025).exp();
                let new_zoom = (self.zoom * factor).clamp(0.05, 400.0);
                if let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) {
                    let ox = pointer.x - canvas.center().x;
                    let oy = pointer.y - canvas.center().y;
                    let world_x = self.center_mm.0 + ox / self.zoom;
                    let world_y = self.center_mm.1 + oy / self.zoom;
                    self.center_mm = (world_x - ox / new_zoom, world_y - oy / new_zoom);
                }
                self.zoom = new_zoom;
                self.zoom_to_design = false;
            }
        }
        if response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
        {
            let delta = response.drag_delta();
            self.center_mm.0 -= delta.x / self.zoom;
            self.center_mm.1 -= delta.y / self.zoom;
            self.zoom_to_design = false;
        }
    }

    fn fit_view(
        &mut self,
        canvas: egui::Rect,
        fit_w: f32,
        fit_h: f32,
        fit_x: f32,
        fit_y: f32,
    ) {
        self.zoom = ((canvas.width() - 40.0) / fit_w.max(0.001))
            .min((canvas.height() - 40.0) / fit_h.max(0.001))
            .max(0.05);
        self.center_mm = (fit_x, fit_y);
        self.needs_fit = false;
    }

    fn open_svg(&mut self, ctx: &egui::Context, path: PathBuf) {
        let data = match std::fs::read(&path) {
            Ok(data) => data,
            Err(e) => {
                self.set_message(
                    tr_fmt!("No se pudo leer {}: {}", path.display(), e),
                    StatusKind::Error,
                );
                return;
            }
        };
        let job = match load_svg_with_resources(&data, path.parent()) {
            Ok(job) => job,
            Err(e) => {
                self.set_message(
                    tr_fmt!("Error al cargar el SVG: {}", e),
                    StatusKind::Error,
                );
                return;
            }
        };
        let warnings = job.warnings.clone();
        let preview_result = job.render_preview(1000);
        let preview_failed = preview_result.is_err();
        let preview = match preview_result {
            Ok((w, h, rgba)) => {
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                Some(ctx.load_texture("preview", image, egui::TextureOptions::LINEAR))
            }
            Err(e) => {
                self.set_message(
                    tr_fmt!("Error al crear la vista previa: {}", e),
                    StatusKind::Error,
                );
                None
            }
        };
        let initial_profiles: Vec<usize> = job
            .parts
            .iter()
            .map(|part| profile_index_for_color(part.color))
            .collect();
        self.svg_path = Some(path.clone());
        self.svg_data = Some(data);
        self.job = Some(job);
        self.part_profiles = initial_profiles;
        self.selected_part = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.apply_profiles_to_job();
        self.gcode_path = None;
        self.gcode = None;
        self.dxf_path = None;
        self.dxf = None;
        self.preview = preview;
        self.last_design = Some(path);
        self.raster_length = None;
        self.times_dirty = true;
        self.needs_fit = true;
        self.sim.dirty = true;
        if preview_failed {
            // Keep the preview error shown above.
        } else if warnings.is_empty() {
            self.clear_message();
        } else {
            let text = warnings
                .iter()
                .map(|w| match w.as_str() {
                    "El SVG no tiene ancho o alto explícito. Se usa el tamaño del viewBox." => {
                        tr("El SVG no tiene ancho o alto explícito. Se usa el tamaño del viewBox.")
                    }
                    "Se ignoró una imagen externa no permitida." => {
                        tr("Se ignoró una imagen externa no permitida.")
                    }
                    "Se ignoró una imagen demasiado grande." => {
                        tr("Se ignoró una imagen demasiado grande.")
                    }
                    other => other,
                })
                .collect::<Vec<_>>()
                .join(" ");
            self.set_message(text, StatusKind::Warn);
        }
    }

    fn open_gcode(&mut self, path: PathBuf) {
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > MAX_GCODE_BYTES as u64 {
                self.set_message(
                    tr("El archivo es demasiado grande (máximo 64 MiB)."),
                    StatusKind::Error,
                );
                return;
            }
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.set_message(
                    tr_fmt!("No se pudo leer {}: {}", path.display(), e),
                    StatusKind::Error,
                );
                return;
            }
        };
        let text = String::from_utf8_lossy(&bytes);
        let job = match load_gcode(&text) {
            Ok(job) => job,
            Err(e) => {
                self.set_message(
                    tr_fmt!("Error al cargar el G-code: {}", e),
                    StatusKind::Error,
                );
                return;
            }
        };
        let warning = if job.warnings.is_empty() {
            None
        } else {
            Some(tr_fmt!("Aviso G-code: {}", job.warnings.join("; ")))
        };
        self.gcode_path = Some(path.clone());
        self.gcode = Some(job);
        self.svg_path = None;
        self.svg_data = None;
        self.job = None;
        self.clear_profile_state();
        self.dxf_path = None;
        self.dxf = None;
        self.preview = None;
        self.last_design = Some(path);
        self.raster_length = None;
        self.times_dirty = true;
        self.needs_fit = true;
        self.sim.dirty = true;
        match warning {
            Some(text) => self.set_message(text, StatusKind::Warn),
            None => self.clear_message(),
        }
    }

    fn open_dxf(&mut self, path: PathBuf) {
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > MAX_DXF_BYTES as u64 {
                self.set_message(
                    tr("El archivo es demasiado grande (máximo 64 MiB)."),
                    StatusKind::Error,
                );
                return;
            }
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.set_message(
                    tr_fmt!("No se pudo leer {}: {}", path.display(), e),
                    StatusKind::Error,
                );
                return;
            }
        };
        let mut job = match load_dxf(&bytes, None) {
            Ok(job) => job,
            Err(e) => {
                self.set_message(
                    tr_fmt!("Error al cargar el DXF: {}", e),
                    StatusKind::Error,
                );
                return;
            }
        };
        // The original asks for the units when the DXF header has none.
        if job.declared_units == "Unitless" {
            let mm = matches!(
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Info)
                    .set_title(tr("Unidades del DXF"))
                    .set_description(tr(
                        "El DXF no indica unidades. ¿Está dibujado en milímetros?\n\nSí = milímetros, No = pulgadas",
                    ))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show(),
                rfd::MessageDialogResult::Yes
            );
            let choice = if mm { "Millimeters" } else { "Inches" };
            job = match load_dxf(&bytes, Some(choice)) {
                Ok(job) => job,
                Err(e) => {
                    self.set_message(
                        tr_fmt!("Error al cargar el DXF: {}", e),
                        StatusKind::Error,
                    );
                    return;
                }
            };
        }
        let warnings = job.message_summary();
        self.dxf_path = Some(path.clone());
        self.dxf = Some(job);
        self.svg_path = None;
        self.svg_data = None;
        self.job = None;
        self.clear_profile_state();
        self.gcode_path = None;
        self.gcode = None;
        self.preview = None;
        self.last_design = Some(path);
        self.raster_length = None;
        self.times_dirty = true;
        self.needs_fit = true;
        self.sim.dirty = true;
        if warnings.trim().is_empty() {
            self.clear_message();
        } else {
            let summary: Vec<&str> = warnings.lines().collect();
            self.set_message(tr_fmt!("DXF: {}", summary.join("; ")), StatusKind::Warn);
        }
    }

    fn open_design(&mut self, ctx: &egui::Context, path: PathBuf) {
        // Port of `resetPath`: before replacing the design, move the head back
        // from any temporary offset to the design origin, then clear it.
        if self.head_offset_mils != (0, 0) && self.head_known && self.send.is_none() {
            let _ = self.prepare_for_job();
        }
        self.head_offset_mils = (0, 0);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "nc" | "ngc" | "gcode" | "tap" | "gco") {
            self.open_gcode(path);
        } else if ext == "dxf" {
            self.open_dxf(path);
        } else {
            self.open_svg(ctx, path);
        }
    }

    /// Folder set as default for opening designs, when it still exists.
    fn default_open_dir_path(&self) -> Option<PathBuf> {
        let text = self.default_open_dir.trim();
        if text.is_empty() {
            return None;
        }
        let path = PathBuf::from(text);
        path.is_dir().then_some(path)
    }

    fn choose_and_open(&mut self, ctx: &egui::Context) {
        let mut dialog = rfd::FileDialog::new().add_filter(
            tr("Diseño (SVG, DXF, G-code)"),
            &["svg", "svgz", "dxf", "nc", "ngc", "gcode", "tap", "gco"],
        );
        if let Some(dir) = self.default_open_dir_path() {
            dialog = dialog.set_directory(dir);
        } else if !self.default_open_dir.trim().is_empty() {
            self.set_message(
                tr("La carpeta predeterminada no existe. Se usa la última carpeta."),
                StatusKind::Warn,
            );
        }
        if let Some(path) = dialog.pick_file() {
            self.open_design(ctx, path);
        }
    }

    /// File > Reload Design.
    fn reload_design(&mut self, ctx: &egui::Context) {
        let Some(path) = self.last_design.clone() else {
            self.set_message(tr("No hay ningún diseño abierto."), StatusKind::Warn);
            return;
        };
        if !path.is_file() {
            self.set_message(
                tr_fmt!("No se encontró el archivo: {}", path.display()),
                StatusKind::Error,
            );
            return;
        }
        self.open_design(ctx, path);
    }

    /// Removes the loaded design from the work area (Delete key).
    /// The file on disk is not deleted.
    fn unload_design(&mut self) {
        if self.send.is_some() {
            self.set_message(
                tr("Hay un trabajo en curso. Detenlo antes de quitar el diseño."),
                StatusKind::Warn,
            );
            return;
        }
        if self.job.is_none() && self.dxf.is_none() && self.gcode.is_none() {
            return;
        }
        self.svg_path = None;
        self.svg_data = None;
        self.job = None;
        self.clear_profile_state();
        self.gcode_path = None;
        self.gcode = None;
        self.dxf_path = None;
        self.dxf = None;
        self.preview = None;
        self.last_design = None;
        self.drag_origin = None;
        self.raster_length = None;
        self.times = TimeEstimates::default();
        self.times_dirty = true;
        self.needs_fit = false;
        self.report_text = None;
        self.sim.dirty = true;
        self.clear_message();
    }

    /// Name of the loaded design without extension, for EGV files.
    fn design_stem(&self) -> String {
        self.last_design
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "out".to_string())
    }

    fn is_m3(&self) -> bool {
        k40_core::laser_speed::normalize_board(&self.settings.board_name) == Some("M3")
    }

    /// True when the M3 power settings must be shown and used. Hardware PWM
    /// also requires the explicit setting: older M3 boards are M2+.
    fn display_power(&self) -> bool {
        self.is_m3() && self.settings.show_power && self.settings.pwm_hardware
    }

    /// True when the test fire button must be shown.
    fn display_test(&self) -> bool {
        self.display_power() && self.settings.show_test
    }

    /// Power percent sent to the board: power fraction (0..1) × max power (%).
    fn power_level(&self, fraction: f64) -> f64 {
        let fraction = if fraction > 1.0 { 0.0 } else { fraction.max(0.0) };
        fraction * self.settings.max_power.clamp(0.0, 100.0)
    }

    /// Builds the EGV data of one operation, with all geometry clipped to the
    /// work area.
    fn build_operation(&self, op: Operation) -> Result<Vec<u8>, K40Error> {
        if op == Operation::Gcode {
            let Some(job) = self.gcode.as_ref() else {
                return Err(K40Error::msg("No laser data was generated."));
            };
            let mut job = job.clone();
            if let Some(rect) = self.gcode_clip_rect(&job) {
                job.ecoords = clip_gcode_ecoords(&job.ecoords, rect);
            }
            if job.ecoords.is_empty() {
                return Err(K40Error::msg("No laser data was generated."));
            }
            return build_gcode_egv(&job, &self.settings);
        }
        if self.gcode.is_some() {
            return Err(K40Error::msg("No laser data was generated."));
        }
        let (raster, engrave, cut) = op.mask();
        let mut settings = self.settings.clone();
        settings.do_raster = raster;
        settings.do_engrave = engrave;
        settings.do_cut = cut;
        if let Some(job) = self.dxf.as_ref() {
            let original_cut = make_ecoords(&job.cut_lines, job.scale);
            let original_engrave = make_ecoords(&job.engrave_lines, job.scale);
            let bounds_of = |coords: &[ECoord]| -> [f64; 4] {
                if coords.is_empty() {
                    return [1e10, -1e10, 1e10, -1e10];
                }
                let mut b = [
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                ];
                for c in coords {
                    b[0] = b[0].min(c.x);
                    b[1] = b[1].max(c.x);
                    b[2] = b[2].min(c.y);
                    b[3] = b[3].max(c.y);
                }
                b
            };
            let cb = bounds_of(&original_cut);
            let eb = bounds_of(&original_engrave);
            let original_design = [
                cb[0].min(eb[0]),
                cb[1].max(eb[1]),
                cb[2].min(eb[2]),
                cb[3].max(eb[3]),
            ];
            let mut job = job.clone();
            if let Some(rect) = self.dxf_clip_rect(&job) {
                job.cut_lines = clip_lines_to_rect(&job.cut_lines, rect);
                job.engrave_lines = clip_lines_to_rect(&job.engrave_lines, rect);
                job.design_bounds = Some(original_design);
            }
            build_dxf_egv(&job, &settings)
        } else if let (Some(data), Some(job)) = (self.svg_data.as_ref(), self.job.as_ref()) {
            let mut job = job.clone();
            job.clip_rect_mm = self.svg_clip_rect(job.width_mm, job.height_mm);
            build_egv(data, &job, &settings)
        } else {
            Err(K40Error::msg("No laser data was generated."))
        }
    }

    /// Builds the EGV segments of an operation. With LASER-M3 power settings
    /// on, each operation (raster, engrave, cut, G-code) is a separate segment
    /// with its own power level, as K40 Whisperer 0.71 sends them. With speed
    /// code power (`Wxxx`) the power is inside the EGV and no `AT1` is needed.
    fn build_operation_segments(
        &self,
        op: Operation,
    ) -> Result<Vec<(Vec<u8>, Option<f64>)>, K40Error> {
        if !self.display_power() || self.settings.pwm_speedcode {
            return Ok(vec![(self.build_operation(op)?, None)]);
        }
        if op == Operation::Gcode {
            let data = self.build_operation(op)?;
            return Ok(vec![(
                data,
                Some(self.power_level(self.settings.gcode_power)),
            )]);
        }
        let parts: [(Operation, f64); 3] = [
            (Operation::Raster, self.settings.raster_power),
            (Operation::Engrave, self.settings.engrave_power),
            (Operation::Cut, self.settings.cut_power),
        ];
        let mask = op.mask();
        let wanted = [mask.0, mask.1, mask.2];
        let mut segments = Vec::new();
        for ((single, fraction), keep) in parts.into_iter().zip(wanted) {
            if !keep {
                continue;
            }
            match self.build_operation(single) {
                Ok(data) => segments.push((data, Some(self.power_level(fraction)))),
                Err(K40Error::Message(text)) if text.contains("No laser data") => {}
                Err(e) => return Err(e),
            }
        }
        if segments.is_empty() {
            return Err(K40Error::msg("No laser data was generated."));
        }
        Ok(segments)
    }

    /// Reports an error of `build_operation` in the status bar.
    fn report_build_error(&mut self, op: Operation, err: K40Error) {
        match err {
            K40Error::Message(text) if text.contains("No laser data") => {
                self.set_message(
                    tr_fmt!("No hay datos para: {}.", op.label()),
                    StatusKind::Warn,
                );
            }
            K40Error::Message(text) => {
                self.set_message(tr_fmt!("Error al generar el EGV: {}", text), StatusKind::Error);
            }
        }
    }

    /// File > Save EGV File > ...
    fn save_operation(&mut self, op: Operation) {
        if self.display_power() && !self.settings.pwm_speedcode {
            self.set_message(
                tr("No se puede guardar un EGV con los ajustes de potencia M3 activados."),
                StatusKind::Warn,
            );
            return;
        }
        let egv = match self.build_operation(op) {
            Ok(egv) => egv,
            Err(e) => {
                self.report_build_error(op, e);
                return;
            }
        };
        let default_name = format!("{}_{}.egv", self.design_stem(), op.type_name());
        let Some(path) = rfd::FileDialog::new()
            .add_filter("EGV File", &["egv", "EGV"])
            .set_file_name(&default_name)
            .save_file()
        else {
            return;
        };
        let text = egv_file_text(&egv);
        match std::fs::write(&path, &text) {
            Ok(()) => {
                let name = path.display().to_string();
                self.set_message(tr_fmt!("Datos guardados en: {}", name), StatusKind::Normal);
            }
            Err(e) => self.set_message(
                tr_fmt!("No se pudo escribir {}: {}", path.display(), e),
                StatusKind::Error,
            ),
        }
    }

    /// Sends one operation to the laser (buttons of the left column).
    fn send_operation(&mut self, ctx: &egui::Context, op: Operation) {
        if !self.can_start_job(true) || !self.prepare_for_job() {
            return;
        }
        let segments = match self.build_operation_segments(op) {
            Ok(segments) => segments,
            Err(e) => {
                self.report_build_error(op, e);
                return;
            }
        };
        self.active_op = Some(op);
        self.start_sending(ctx, segments);
    }

    /// Opens an EGV file and sends its data to the laser.
    fn choose_egv_and_send(&mut self, ctx: &egui::Context) {
        if !self.can_start_job(false) {
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("EGV File", &["egv", "EGV"])
            .pick_file()
        else {
            return;
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                let data = strip_egv_header(&bytes).to_vec();
                if data.len() < 4 {
                    self.set_message(
                        tr_fmt!("{} no tiene datos EGV.", path.display()),
                        StatusKind::Error,
                    );
                    return;
                }
                self.last_design = Some(path);
                self.active_op = None;
                self.start_sending(ctx, vec![(data, None)]);
            }
            Err(e) => self.set_message(
                tr_fmt!("No se pudo leer {}: {}", path.display(), e),
                StatusKind::Error,
            ),
        }
    }

    /// Sends EGV data segments in a background thread. Each segment can set
    /// the M3 PWM power before its EGV data is sent. If the job is stopped or
    /// fails after movement started, the same thread homes the head and moves
    /// it back to the design start before reporting the result.
    fn start_sending(&mut self, ctx: &egui::Context, segments: Vec<(Vec<u8>, Option<f64>)>) {
        let options = SendOptions {
            passes: 1,
            wait_for_laser: self.wait_for_laser,
            preprocess_crc: self.preprocess_crc,
        };
        let start_in = self.laser_in;
        let preprocess_crc = self.preprocess_crc;
        let (tx, rx) = mpsc::channel::<ThreadMsg>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let ctx_events = ctx.clone();
        let ctx_done = ctx.clone();
        let tx_events = tx.clone();
        let _ = std::thread::spawn(move || {
            let mut done = SendDone {
                outcome: SendOutcome::Completed,
                recovered: None,
                recovery_error: None,
            };
            let mut device = match K40Device::open() {
                Ok(device) => device,
                Err(e) => {
                    done.outcome = SendOutcome::Failed(e.to_string());
                    let _ = tx.send(ThreadMsg::Done(done));
                    ctx_done.request_repaint();
                    return;
                }
            };
            let is_stopped = || stop_thread.load(Ordering::Relaxed);
            let mut on_event = |event: SendEvent| {
                let _ = tx_events.send(ThreadMsg::Event(event));
                ctx_events.request_repaint();
            };
            let mut job_started = false;
            for (egv, power) in segments {
                if let Some(power) = power {
                    if let Err(e) = device.set_pwm_register(power) {
                        done.outcome = SendOutcome::Failed(e.to_string());
                        break;
                    }
                }
                job_started = true;
                match device.send_egv(&egv, &options, &is_stopped, &mut on_event) {
                    Ok(()) => {}
                    Err(UsbError::Stopped) => {
                        done.outcome = SendOutcome::Stopped;
                        break;
                    }
                    Err(e) => {
                        done.outcome = SendOutcome::Failed(e.to_string());
                        break;
                    }
                }
            }
            if job_started && !matches!(&done.outcome, SendOutcome::Completed) {
                let _ = tx_events.send(ThreadMsg::Event(SendEvent::Message(
                    tr("Devolviendo el cabezal al inicio del diseño…").to_string(),
                )));
                ctx_events.request_repaint();
                match recover_head_to_start(&mut device, start_in, preprocess_crc) {
                    Ok(()) => done.recovered = Some(true),
                    Err(e) => {
                        done.recovered = Some(false);
                        done.recovery_error = Some(e);
                    }
                }
            }
            let _ = tx.send(ThreadMsg::Done(done));
            ctx_done.request_repaint();
        });
        self.send = Some(RunningSend { rx, stop });
        self.set_message(tr("Conectando con el láser…"), StatusKind::Busy);
    }

    fn poll_send(&mut self, ctx: &egui::Context) {
        let Some(running) = self.send.as_mut() else {
            return;
        };
        let mut done: Option<SendDone> = None;
        let mut message: Option<(String, StatusKind)> = None;
        while let Ok(msg) = running.rx.try_recv() {
            match msg {
                ThreadMsg::Event(SendEvent::Ready) => {
                    message = Some((tr("Datos listos; enviando…").to_string(), StatusKind::Busy));
                }
                ThreadMsg::Event(SendEvent::Sending(percent)) => {
                    message = Some((
                        tr_fmt!("Enviando al láser… {}%", percent),
                        StatusKind::Busy,
                    ));
                }
                ThreadMsg::Event(SendEvent::Waiting) => {
                    message = Some((
                        tr("Esperando a que termine el láser…").to_string(),
                        StatusKind::Busy,
                    ));
                }
                ThreadMsg::Event(SendEvent::Message(text)) => {
                    message = Some((text, StatusKind::Busy));
                }
                ThreadMsg::Done(report) => done = Some(report),
            }
        }
        if let Some(done) = done {
            self.send = None;
            self.active_op = None;
            let SendDone {
                outcome,
                recovered,
                recovery_error,
            } = done;
            match outcome {
                SendOutcome::Completed => {
                    self.clear_message();
                    self.finish_job();
                }
                SendOutcome::Stopped => {
                    if recovered == Some(true) {
                        self.head_known = true;
                        self.head_offset_mils = (0, 0);
                        self.set_message(
                            tr("Trabajo detenido. El cabezal volvió al inicio del diseño."),
                            StatusKind::Warn,
                        );
                    } else {
                        self.head_known = false;
                        let detail = recovery_error
                            .unwrap_or_else(|| tr("sin detalle").to_string());
                        self.set_message(
                            tr_fmt!(
                                "Trabajo detenido, pero no se pudo devolver el cabezal al inicio ({}). Pulsa «Inicio» antes de mover o cortar.",
                                detail
                            ),
                            StatusKind::Error,
                        );
                    }
                }
                SendOutcome::Failed(err) => match recovered {
                    Some(true) => {
                        self.head_known = true;
                        self.head_offset_mils = (0, 0);
                        self.set_message(
                            tr_fmt!(
                                "Error al enviar: {}. El cabezal volvió al inicio del diseño.",
                                err
                            ),
                            StatusKind::Error,
                        );
                    }
                    Some(false) => {
                        self.head_known = false;
                        let detail = recovery_error
                            .unwrap_or_else(|| tr("sin detalle").to_string());
                        self.set_message(
                            tr_fmt!(
                                "Error al enviar: {}. No se pudo devolver el cabezal al inicio ({}). Pulsa «Inicio» antes de mover o cortar.",
                                err, detail
                            ),
                            StatusKind::Error,
                        );
                    }
                    None => {
                        self.set_message(tr_fmt!("Error al enviar: {}", err), StatusKind::Error);
                    }
                },
            }
        } else {
            if let Some((text, kind)) = message {
                self.set_message(text, kind);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// True when the design fits in the work area from the current head
    /// position, with the current mirror/rotation settings.
    fn design_fits_area(&self) -> bool {
        let b = self.rotated_bounds_in();
        design_fits_in_area(
            self.laser_in,
            b[1] - b[0],
            b[3] - b[2],
            self.laser_area_x_mm / 25.4,
            self.laser_area_y_mm / 25.4,
        )
    }

    /// Checks that a job can start: no other job running and known head
    /// position. Without mirror/rotation, geometry outside the work area is
    /// clipped and the job can continue. With mirror/rotation, an oversized
    /// design is rejected so the plotter cannot leave the work area.
    fn can_start_job(&mut self, check_fit: bool) -> bool {
        if self.send.is_some() {
            return false;
        }
        if !self.head_known {
            self.set_message(
                tr("Posición del cabezal desconocida. Pulsa «Inicio» o «Inicializar láser» antes de mover o cortar."),
                StatusKind::Warn,
            );
            return false;
        }
        if check_fit
            && (self.settings.mirror || self.settings.rotate)
            && !self.design_fits_area()
        {
            self.set_message(
                tr("El diseño no cabe en el área de trabajo con espejo o rotación activados. Desactívalos para cortar solo la parte que cabe."),
                StatusKind::Error,
            );
            return false;
        }
        true
    }

    /// Page area of an SVG inside the work area, in mm, Y down.
    fn svg_clip_rect(&self, page_w_mm: f64, page_h_mm: f64) -> Option<[f64; 4]> {
        let (sx, sy) = self.design_shift_mm(page_w_mm as f32);
        let x0 = (-sx as f64).max(0.0);
        let y0 = (-sy as f64).max(0.0);
        let x1 = (self.laser_area_x_mm - sx as f64).min(page_w_mm);
        let y1 = (self.laser_area_y_mm - sy as f64).min(page_h_mm);
        if x1 > x0 + 1e-9 && y1 > y0 + 1e-9 {
            Some([x0, y0, x1, y1])
        } else {
            None
        }
    }

    /// DXF area inside the work area, in the raw DXF coordinates of `dxf`.
    fn dxf_clip_rect(&self, dxf: &DxfJob) -> Option<[f64; 4]> {
        let k = dxf.scale * 25.4;
        let mut min_px = f64::INFINITY;
        let mut max_px = f64::NEG_INFINITY;
        let mut min_py = f64::INFINITY;
        let mut max_py = f64::NEG_INFINITY;
        for line in dxf.cut_lines.iter().chain(dxf.engrave_lines.iter()) {
            for (x, y) in [(line[0], line[1]), (line[2], line[3])] {
                let px = x * k;
                let py = -y * k;
                min_px = min_px.min(px);
                max_px = max_px.max(px);
                min_py = min_py.min(py);
                max_py = max_py.max(py);
            }
        }
        if !min_px.is_finite() {
            return None;
        }
        let design_w = (max_px - min_px).max(0.001);
        let (shift_x, shift_y) = self.design_shift_mm(design_w as f32);
        let tx = shift_x as f64 - min_px;
        let ty = -self.laser_area_y_mm + shift_y as f64 - min_py;
        let x0 = (-tx) / k;
        let x1 = (self.laser_area_x_mm - tx) / k;
        let y0 = ty / k;
        let y1 = (ty + self.laser_area_y_mm) / k;
        let rect = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
        if rect[2] > rect[0] + 1e-9 && rect[3] > rect[1] + 1e-9 {
            Some(rect)
        } else {
            None
        }
    }

    /// G-code area inside the work area, in the local inches of `g`.
    fn gcode_clip_rect(&self, g: &GcodeJob) -> Option<[f64; 4]> {
        let (minx, maxx, _miny, maxy) = gcode_point_bounds(&g.ecoords);
        if !minx.is_finite() {
            return None;
        }
        let bx = self.laser_area_x_mm / 25.4;
        let by = self.laser_area_y_mm / 25.4;
        let design_w_mm = ((maxx - minx) * 25.4) as f32;
        let (shift_x, shift_y) = self.design_shift_mm(design_w_mm);
        let shift_x_in = shift_x as f64 / 25.4;
        let shift_y_in = shift_y as f64 / 25.4;
        let tx = shift_x_in - minx;
        let ty = -by + shift_y_in + maxy;
        let x0 = -tx;
        let x1 = bx - tx;
        let y0 = ty;
        let y1 = ty + by;
        let rect = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
        if rect[2] > rect[0] + 1e-9 && rect[3] > rect[1] + 1e-9 {
            Some(rect)
        } else {
            None
        }
    }

    /// Tools > Initialize Laser / "Inicializar láser" button.
    fn initialize_laser(&mut self) {
        if self.send.is_some() {
            self.set_message(
                tr("Hay un trabajo en curso. Detenlo antes de inicializar el láser."),
                StatusKind::Warn,
            );
            return;
        }
        let mut device = match K40Device::open() {
            Ok(device) => device,
            Err(e) => {
                self.head_known = false;
                self.set_message(e.to_string(), StatusKind::Error);
                return;
            }
        };
        match device.hello() {
            Some(code) if code == k40_usb::RESPONSE_OK => {
                self.laser_connected = true;
            }
            Some(code) => {
                self.head_known = false;
                self.laser_connected = false;
                self.set_message(
                    tr_fmt!(
                        "El láser respondió {} ({}). Se esperaba {} ({}).",
                        code,
                        k40_usb::response_label(code),
                        k40_usb::RESPONSE_OK,
                        k40_usb::response_label(k40_usb::RESPONSE_OK)
                    ),
                    StatusKind::Error,
                );
                return;
            }
            None => {
                self.head_known = false;
                self.laser_connected = false;
                self.set_message(tr("El láser encontrado no responde."), StatusKind::Error);
                return;
            }
        }
        if self.init_home {
            match device.home() {
                Ok(()) => {
                    self.laser_in = (0.0, 0.0);
                    self.head_offset_mils = (0, 0);
                    self.head_known = true;
                    self.set_message(tr("Láser inicializado. Cabezal en inicio."), StatusKind::Normal);
                }
                Err(e) => {
                    self.head_known = false;
                    self.set_message(tr_fmt!("Error al ir a inicio: {}", e), StatusKind::Error);
                }
            }
        } else if let Err(e) = device.unlock_rail() {
            self.head_known = false;
            self.set_message(
                tr_fmt!("Error al desbloquear el riel: {}", e),
                StatusKind::Error,
            );
        } else {
            self.head_known = false;
            self.set_message(
                tr("Riel desbloqueado. Posición del cabezal desconocida; pulsa «Inicio» antes de mover o cortar."),
                StatusKind::Warn,
            );
        }
    }

    /// Moves the carriage to the home position.
    fn home(&mut self) {
        if self.send.is_some() {
            self.set_message(
                tr("Hay un trabajo en curso. Detenlo antes de ir a inicio."),
                StatusKind::Warn,
            );
            return;
        }
        match K40Device::open() {
            Ok(mut device) => match device.home() {
                Ok(()) => {
                    self.laser_in = (0.0, 0.0);
                    self.head_offset_mils = (0, 0);
                    self.head_known = true;
                    self.set_message(tr("Cabezal en inicio."), StatusKind::Normal);
                }
                Err(e) => {
                    self.head_known = false;
                    self.set_message(tr_fmt!("Inicio: {}", e), StatusKind::Error);
                }
            },
            Err(e) => {
                self.head_known = false;
                self.set_message(e.to_string(), StatusKind::Error);
            }
        }
    }

    /// Releases the carriage rail. The motors turn off, so the head can be
    /// moved by hand and the program no longer knows its position.
    fn unlock_rail(&mut self) {
        if self.send.is_some() {
            self.set_message(
                tr("Hay un trabajo en curso. Detenlo antes de desbloquear el riel."),
                StatusKind::Warn,
            );
            return;
        }
        match K40Device::open().and_then(|mut device| device.unlock_rail()) {
            Ok(()) => {
                self.head_known = false;
                self.set_message(
                    tr("Riel desbloqueado. Posición del cabezal desconocida; pulsa «Inicio» antes de mover o cortar."),
                    StatusKind::Warn,
                );
            }
            Err(e) => self.set_message(tr_fmt!("Desbloquear riel: {}", e), StatusKind::Error),
        }
    }

    /// Runs a short command on the laser (unfreeze) and shows the result.
    fn machine_simple(&mut self, action: &str, f: impl FnOnce(&mut K40Device) -> Result<(), UsbError>) {
        if self.send.is_some() {
            self.set_message(
                tr("Hay un trabajo en curso. Detenlo antes de ejecutar esta orden."),
                StatusKind::Warn,
            );
            return;
        }
        match K40Device::open() {
            Ok(mut device) => match f(&mut device) {
                Ok(()) => self.clear_message(),
                Err(e) => self.set_message(format!("{}: {}", action, e), StatusKind::Error),
            },
            Err(e) => self.set_message(e.to_string(), StatusKind::Error),
        }
    }

    /// Tools > Request M3 board information (`AT01`).
    fn m3_board_info(&mut self) {
        if self.send.is_some() {
            self.set_message(
                tr("Hay un trabajo en curso. Detenlo antes de ejecutar esta orden."),
                StatusKind::Warn,
            );
            return;
        }
        match K40Device::open() {
            Ok(mut device) => match device.m3_info() {
                Ok(()) => self.set_message(
                    tr("Petición AT01 enviada a la placa M3."),
                    StatusKind::Normal,
                ),
                Err(e) => self.set_message(
                    tr_fmt!("Información M3 (AT01): {}", e),
                    StatusKind::Error,
                ),
            },
            Err(e) => self.set_message(e.to_string(), StatusKind::Error),
        }
    }

    /// Stops the transfer in progress (Pause/Stop button). The send thread
    /// stops the laser, homes the head and returns it to the design start.
    fn pause_stop(&mut self) {
        match self.send.as_ref() {
            Some(running) => {
                running.stop.store(true, Ordering::Relaxed);
                self.set_message(
                    tr("Deteniendo el trabajo y devolviendo el cabezal al inicio…"),
                    StatusKind::Busy,
                );
            }
            None => self.set_message(tr("No hay ningún trabajo en curso."), StatusKind::Warn),
        }
    }

    /// Test Fire Laser (LASER-M3). Port of `Test_Fire` in k40_whisperer.py 0.71.
    fn test_fire(&mut self) {
        if self.send.is_some() {
            self.set_message(
                tr("No se puede disparar mientras hay un envío en curso."),
                StatusKind::Warn,
            );
            return;
        }
        let mut time = self.settings.test_time_ms;
        if time > 1000 {
            time = 0;
        }
        let power_level = self.power_level(self.settings.test_power);
        let result = match K40Device::open() {
            Ok(mut device) => {
                if time < 1 || power_level == 0.0 {
                    device.set_pwm_register(power_level).map(|()| None)
                } else {
                    device.pulse_laser(power_level, time).map(|()| Some(time))
                }
            }
            Err(e) => Err(e),
        };
        match result {
            Ok(Some(ms)) => self.set_message(
                tr_fmt!(
                    "Disparo de prueba: {} ms, potencia {}%.",
                    ms,
                    format!("{:.0}", power_level)
                ),
                StatusKind::Normal,
            ),
            Ok(None) => self.set_message(
                tr_fmt!(
                    "Potencia PWM ajustada a {}% (sin disparo).",
                    format!("{:.0}", power_level)
                ),
                StatusKind::Normal,
            ),
            Err(e) => self.set_message(
                tr_fmt!("Error en el disparo de prueba: {}", e),
                StatusKind::Error,
            ),
        }
    }

    /// Design bounds `(xmin, xmax, ymin, ymax)` in inches.
    fn design_bounds_in(&self) -> [f64; 4] {
        // `inputCSYS`: without a raster image the design page has no bounds.
        let has_raster = self.job.as_ref().is_some_and(|job| job.has_raster_content);
        if self.settings.input_csys && !has_raster {
            return [0.0; 4];
        }
        if let Some(job) = self.job.as_ref() {
            return [0.0, job.width_mm / 25.4, 0.0, job.height_mm / 25.4];
        }
        if let Some(dxf) = self.dxf.as_ref() {
            let mut b = [
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ];
            for line in dxf.cut_lines.iter().chain(dxf.engrave_lines.iter()) {
                for (x, y) in [(line[0], line[1]), (line[2], line[3])] {
                    let x = x * dxf.scale;
                    let y = y * dxf.scale;
                    b[0] = b[0].min(x);
                    b[1] = b[1].max(x);
                    b[2] = b[2].min(y);
                    b[3] = b[3].max(y);
                }
            }
            if b[0].is_finite() {
                return b;
            }
            return [0.0; 4];
        }
        if let Some(g) = self.gcode.as_ref() {
            return g.bounds;
        }
        [0.0; 4]
    }

    /// Port of `Get_Design_Bounds`: bounds with the 90 degree rotation.
    fn rotated_bounds_in(&self) -> [f64; 4] {
        let d = self.design_bounds_in();
        if self.settings.rotate {
            [-d[3], -d[2], d[0], d[1]]
        } else {
            d
        }
    }

    /// Port of `XY_in_bounds`: new head position (inches) inside the laser area.
    fn xy_in_bounds(&self, dx_in: f64, dy_in: f64, no_size: bool) -> (f64, f64) {
        let maxx = self.laser_area_x_mm / 25.4;
        let miny = -self.laser_area_y_mm / 25.4;
        let (dx, dy) = if no_size {
            (0.0, 0.0)
        } else {
            let b = self.rotated_bounds_in();
            (b[1] - b[0], b[3] - b[2])
        };
        let mut x = self.laser_in.0 + dx_in;
        let mut y = self.laser_in.1 + dy_in;
        let max_origin_x = if dx > maxx { maxx } else { maxx - dx };
        let area_y = -miny;
        let min_origin_y = if dy > area_y { miny } else { miny + dy };
        if x < 0.0 {
            x = 0.0;
        }
        if x > max_origin_x {
            x = max_origin_x;
        }
        if y < min_origin_y {
            y = min_origin_y;
        }
        if y > 0.0 {
            y = 0.0;
        }
        if !no_size {
            // Keep the offset head marker inside the work area too, as
            // `XY_in_bounds` does with `pos_offset`.
            let xoff = self.head_offset_mils.0 as f64 / 1000.0;
            let yoff = self.head_offset_mils.1 as f64 / 1000.0;
            if x + xoff < 0.0 {
                x += 0.0 - (x + xoff);
            }
            if x + xoff > maxx {
                x -= (x + xoff) - maxx;
            }
            if y + yoff < miny {
                y += miny - (y + yoff);
            }
            if y + yoff > 0.0 {
                y -= y + yoff;
            }
        }
        (py_round(x, 3), py_round(y, 3))
    }

    /// Top-left corner of the design on the bed (mm, X right, Y down) from
    /// the head position, as `laserX/laserY` place the design in K40 Whisperer.
    fn design_shift_mm(&self, design_w_mm: f32) -> (f32, f32) {
        let x = if self.settings.home_ur {
            self.laser_area_x_mm as f32 - self.laser_in.0 as f32 * 25.4 - design_w_mm
        } else {
            self.laser_in.0 as f32 * 25.4
        };
        let y = -self.laser_in.1 as f32 * 25.4;
        (x, y)
    }

    /// Dragging in the preview moves the design inside the fixed work area
    /// (port of the canvas drag of K40 Whisperer). On release the head moves
    /// to the new position, as `mousePanStop` does.
    fn drag_design(&mut self, response: &egui::Response) {
        if self.send.is_some() {
            return;
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.drag_origin = Some(self.laser_in);
        }
        if response.dragged_by(egui::PointerButton::Primary) {
            let delta = response.drag_delta();
            let mut dx_in = delta.x as f64 / self.zoom as f64 / 25.4;
            if self.settings.home_ur {
                dx_in = -dx_in;
            }
            let dy_in = -(delta.y as f64) / self.zoom as f64 / 25.4;
            self.laser_in = self.xy_in_bounds(dx_in, dy_in, false);
        }
        if response.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(origin) = self.drag_origin.take() {
                let dx = self.laser_in.0 - origin.0;
                let dy = self.laser_in.1 - origin.1;
                if dx != 0.0 || dy != 0.0 {
                    self.laser_in = origin;
                    self.rapid_move_delta_in(dx, dy, false);
                }
            }
        }
    }

    /// Relative rapid move of the laser head (port of `Rapid_Move`).
    ///
    /// A relative move is only sent when the head position is known. Without
    /// a laser, moving the preview only changes where the design is placed;
    /// the real head position stays unknown until Inicio.
    fn rapid_move_delta_in(&mut self, dx_in: f64, dy_in: f64, no_size: bool) {
        if self.send.is_some() {
            return;
        }
        let (x_new, y_new) = self.xy_in_bounds(dx_in, dy_in, no_size);
        let dxmils = (x_new - self.laser_in.0) * 1000.0;
        let dymils = (y_new - self.laser_in.1) * 1000.0;
        // Python `int()` truncates toward zero.
        let dxm = dxmils.trunc();
        let dym = dymils.trunc();
        if dxm == 0.0 && dym == 0.0 {
            self.laser_in = (x_new, y_new);
            return;
        }
        if !self.head_known {
            match K40Device::open() {
                Ok(_) => {
                    self.set_message(
                        tr("Posición del cabezal desconocida. Pulsa «Inicio» antes de mover con los botones."),
                        StatusKind::Warn,
                    );
                }
                Err(UsbError::NotFound) => {
                    // Offline layout: only the design preview moves.
                    self.laser_in = (x_new, y_new);
                    self.set_message(
                        tr("Láser no conectado: posición del diseño actualizada sin mover. Posición real del cabezal desconocida."),
                        StatusKind::Warn,
                    );
                }
                Err(e) => {
                    self.set_message(tr_fmt!("Error al mover: {}", e), StatusKind::Error);
                }
            }
            return;
        }
        let mut egv = Egv::new();
        if let Err(e) = egv.make_move_data(dxm, dym) {
            self.set_message(
                tr_fmt!("Error al preparar el movimiento: {}", e),
                StatusKind::Error,
            );
            return;
        }
        let data = egv.into_bytes();
        let options = SendOptions {
            passes: 1,
            wait_for_laser: false,
            preprocess_crc: self.preprocess_crc,
        };
        let stop = || false;
        let mut on_event = |_event: SendEvent| {};
        match K40Device::open() {
            Ok(mut device) => match device.send_egv(&data, &options, &stop, &mut on_event) {
                Ok(()) => {
                    self.laser_in = (x_new, y_new);
                    self.clear_message();
                }
                Err(e) => {
                    self.head_known = false;
                    self.set_message(
                        tr_fmt!(
                            "Error al mover: {}. Posición del cabezal desconocida; pulsa «Inicio».",
                            e
                        ),
                        StatusKind::Error,
                    );
                }
            },
            Err(e) => {
                // Do not update the position: the head did not move. Without
                // the laser we cannot know if it was moved by hand either.
                self.head_known = false;
                self.set_message(
                    tr_fmt!("No se movió el cabezal: {}. Posición desconocida; pulsa «Inicio» al conectar.", e),
                    StatusKind::Error,
                );
            }
        }
    }

    /// Arrow buttons: jogs the head by `step_mm` (mm) in the current direction.
    fn jog(&mut self, dx_mm: f64, dy_mm: f64) {
        let mut dx_in = py_round(dx_mm / 25.4, 3);
        if self.settings.home_ur {
            dx_in = -dx_in;
        }
        let dy_in = py_round(dy_mm / 25.4, 3);
        self.rapid_move_delta_in(dx_in, dy_in, false);
    }

    /// True when a jog of `(dx_mm, dy_mm)` would not move the head because
    /// the work area limit (or the design limit) was reached.
    fn jog_would_not_move(&self, dx_mm: f64, dy_mm: f64) -> bool {
        let mut dx_in = py_round(dx_mm / 25.4, 3);
        if self.settings.home_ur {
            dx_in = -dx_in;
        }
        let dy_in = py_round(dy_mm / 25.4, 3);
        let (x_new, y_new) = self.xy_in_bounds(dx_in, dy_in, false);
        let dxm = ((x_new - self.laser_in.0) * 1000.0).trunc();
        let dym = ((y_new - self.laser_in.1) * 1000.0).trunc();
        dxm == 0.0 && dym == 0.0
    }

    /// Moves the head while an arrow stays pressed. The first step uses the
    /// «Paso» value. After a short delay it repeats small moves until the
    /// button is released, the head reaches the work area limit, or the
    /// position becomes unknown. It never sends a move outside the area.
    fn update_jog_hold(&mut self, ctx: &egui::Context, pressed: Option<(f64, f64)>) {
        const HOLD_DELAY: Duration = Duration::from_millis(350);
        const REPEAT: Duration = Duration::from_millis(60);
        const HOLD_STEP_MM: f64 = 0.5;
        let Some((dx, dy)) = pressed else {
            self.jog_hold = None;
            return;
        };
        let key = (dx.signum() as i8, dy.signum() as i8);
        let now = Instant::now();
        let same = self.jog_hold.as_ref().is_some_and(|h| h.dir == key);
        if !same {
            if self.send.is_some() {
                self.jog_hold = None;
                return;
            }
            self.jog(dx, dy);
            let can_hold = self.head_known && self.send.is_none();
            self.jog_hold = Some(JogHold {
                dir: key,
                next_repeat: now + HOLD_DELAY,
                finished: !can_hold,
            });
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        }
        if self.jog_hold.as_ref().is_some_and(|h| h.finished) {
            return;
        }
        if !self.head_known || self.send.is_some() {
            if let Some(h) = self.jog_hold.as_mut() {
                h.finished = true;
            }
            return;
        }
        let due = self.jog_hold.as_ref().is_some_and(|h| now >= h.next_repeat);
        if due {
            let rdx = key.0 as f64 * HOLD_STEP_MM;
            let rdy = key.1 as f64 * HOLD_STEP_MM;
            if self.jog_would_not_move(rdx, rdy) {
                if let Some(h) = self.jog_hold.as_mut() {
                    h.finished = true;
                }
            } else {
                self.jog(rdx, rdy);
                if let Some(h) = self.jog_hold.as_mut() {
                    h.next_repeat = Instant::now() + REPEAT;
                    if !self.head_known || self.send.is_some() {
                        h.finished = true;
                    }
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(30));
    }

    /// Corner/center buttons of the position grid (ports of `Move_UL`, ...).
    /// They move only the temporary head offset relative to the design; the
    /// design stays in place.
    fn move_to_design_spot(&mut self, spot: DesignSpot) {
        let b = self.rotated_bounds_in();
        let Some(offset_mils) = design_spot_offset_mils(
            spot,
            self.settings.home_ur,
            self.laser_in,
            b[1] - b[0],
            b[3] - b[2],
            self.laser_area_x_mm / 25.4,
            self.laser_area_y_mm / 25.4,
        ) else {
            return;
        };
        self.move_head_to_offset_mils(offset_mils);
    }

    /// Port of `move_head_window_temporary`: moves the head to a temporary
    /// offset from the design origin. `new_pos_offset` is in mils relative to
    /// the design origin, as in K40 Whisperer. The design origin (`laser_in`)
    /// does not change.
    fn move_head_to_offset_mils(&mut self, new_pos_offset: (i64, i64)) {
        if self.send.is_some() {
            return;
        }
        let dx_in = py_round(new_pos_offset.0 as f64 / 1000.0, 3);
        let dy_in = py_round(new_pos_offset.1 as f64 / 1000.0, 3);
        let (x_new, y_new) = self.xy_in_bounds(dx_in, dy_in, true);
        let mut target = (
            py_round_int((x_new - self.laser_in.0) * 1000.0),
            py_round_int((y_new - self.laser_in.1) * 1000.0),
        );
        let has_raster = self.job.as_ref().is_some_and(|job| job.has_raster_content);
        let (dxm, dym) = if self.settings.input_csys && !has_raster {
            target = (0, 0);
            (
                -self.head_offset_mils.0,
                -self.head_offset_mils.1,
            )
        } else {
            (
                target.0 - self.head_offset_mils.0,
                target.1 - self.head_offset_mils.1,
            )
        };
        if dxm == 0 && dym == 0 {
            self.head_offset_mils = target;
            return;
        }
        if !self.head_known {
            match K40Device::open() {
                Ok(_) => {
                    self.set_message(
                        tr("Posición del cabezal desconocida. Pulsa «Inicio» antes de mover con los botones."),
                        StatusKind::Warn,
                    );
                }
                Err(UsbError::NotFound) => {
                    self.head_offset_mils = target;
                    self.set_message(
                        tr("Láser no conectado: marca de referencia movida solo en la vista."),
                        StatusKind::Warn,
                    );
                }
                Err(e) => {
                    self.set_message(tr_fmt!("Error al mover: {}", e), StatusKind::Error);
                }
            }
            return;
        }
        let mut egv = Egv::new();
        if let Err(e) = egv.make_move_data(dxm as f64, dym as f64) {
            self.set_message(
                tr_fmt!("Error al preparar el movimiento: {}", e),
                StatusKind::Error,
            );
            return;
        }
        let data = egv.into_bytes();
        let options = SendOptions {
            passes: 1,
            wait_for_laser: false,
            preprocess_crc: self.preprocess_crc,
        };
        let stop = || false;
        let mut on_event = |_event: SendEvent| {};
        match K40Device::open() {
            Ok(mut device) => match device.send_egv(&data, &options, &stop, &mut on_event) {
                Ok(()) => {
                    self.head_offset_mils = target;
                    self.clear_message();
                }
                Err(e) => {
                    self.head_known = false;
                    self.set_message(
                        tr_fmt!(
                            "Error al mover: {}. Posición del cabezal desconocida; pulsa «Inicio».",
                            e
                        ),
                        StatusKind::Error,
                    );
                }
            },
            Err(e) => {
                self.head_known = false;
                self.set_message(
                    tr_fmt!("No se movió el cabezal: {}. Posición desconocida; pulsa «Inicio» al conectar.", e),
                    StatusKind::Error,
                );
            }
        }
    }

    /// Port of `Prepare_for_laser_run`: moves the head from the temporary
    /// offset back to the design origin before sending a job. The design does
    /// not move. Returns false and reports the error if the move fails.
    fn prepare_for_job(&mut self) -> bool {
        if self.head_offset_mils == (0, 0) {
            return true;
        }
        if !self.head_known {
            self.set_message(
                tr("Posición del cabezal desconocida. Pulsa «Inicio» o «Inicializar láser» antes de mover o cortar."),
                StatusKind::Warn,
            );
            return false;
        }
        let dxm = -self.head_offset_mils.0;
        let dym = -self.head_offset_mils.1;
        let mut egv = Egv::new();
        if let Err(e) = egv.make_move_data(dxm as f64, dym as f64) {
            self.set_message(
                tr_fmt!("Error al preparar el movimiento: {}", e),
                StatusKind::Error,
            );
            return false;
        }
        let data = egv.into_bytes();
        let options = SendOptions {
            passes: 1,
            wait_for_laser: false,
            preprocess_crc: self.preprocess_crc,
        };
        let stop = || false;
        let mut on_event = |_event: SendEvent| {};
        match K40Device::open() {
            Ok(mut device) => match device.send_egv(&data, &options, &stop, &mut on_event) {
                Ok(()) => {
                    self.head_offset_mils = (0, 0);
                    true
                }
                Err(e) => {
                    self.head_known = false;
                    self.set_message(
                        tr_fmt!(
                            "Error al volver al inicio del diseño: {}. Posición del cabezal desconocida; pulsa «Inicio».",
                            e
                        ),
                        StatusKind::Error,
                    );
                    false
                }
            },
            Err(e) => {
                self.head_known = false;
                self.set_message(
                    tr_fmt!("No se movió el cabezal: {}. Posición desconocida; pulsa «Inicio» al conectar.", e),
                    StatusKind::Error,
                );
                false
            }
        }
    }

    /// Port of `GoTo`: homes the laser head, then moves it to X, Y. Without a
    /// laser, the design preview moves as K40 Whisperer does.
    fn go_to(&mut self) {
        if self.send.is_some() {
            return;
        }
        let (x_in, y_in) = goto_target_in(self.goto_x_mm, self.goto_y_mm, self.settings.home_ur);
        match K40Device::open() {
            Ok(mut device) => match device.home() {
                Ok(()) => {
                    self.laser_in = (0.0, 0.0);
                    self.head_offset_mils = (0, 0);
                    self.head_known = true;
                    self.rapid_move_delta_in(x_in, y_in, false);
                }
                Err(e) => {
                    self.head_known = false;
                    self.set_message(tr_fmt!("Inicio: {}", e), StatusKind::Error);
                }
            },
            Err(UsbError::NotFound) => {
                // Offline layout: move only the design preview, as the
                // original does when `k40 == None`.
                self.laser_in = (0.0, 0.0);
                self.head_offset_mils = (0, 0);
                self.head_known = false;
                let (x_new, y_new) = self.xy_in_bounds(x_in, y_in, false);
                self.laser_in = (x_new, y_new);
                self.set_message(
                    tr("Láser no conectado: posición del diseño actualizada sin mover. Posición real del cabezal desconocida."),
                    StatusKind::Warn,
                );
            }
            Err(e) => {
                self.head_known = false;
                self.set_message(
                    tr_fmt!("No se pudo ir a inicio: {}. Posición desconocida.", e),
                    StatusKind::Error,
                );
            }
        }
    }

    /// Computes the raster scan lines and its estimated time.
    fn calc_raster_time(&mut self) {
        let (Some(_), Some(job)) = (self.svg_data.as_ref(), self.job.as_ref()) else {
            self.set_message(
                tr("El tiempo de raster solo se calcula con un SVG abierto."),
                StatusKind::Warn,
            );
            return;
        };
        if !job.has_raster_content {
            self.set_message(tr("El SVG no tiene contenido raster."), StatusKind::Warn);
            return;
        }
        let step = raster_step_mils(self.settings.raster_step_in);
        if step < 1.0 {
            self.set_message(
                tr("El paso del raster debe ser de al menos 1 mil (0.001 in)."),
                StatusKind::Error,
            );
            return;
        }
        let result = (|| -> Result<(f64, u32), K40Error> {
            let image = job.render_grayscale(self.settings.raster_dpi)?;
            let image = prepare_raster_image(&image, &self.settings)?;
            let raster = raster_ecoords(&image, self.settings.raster_dpi, step, false)?;
            Ok((raster.length_in, raster.n_scanlines))
        })();
        match result {
            Ok((length_in, n_scanlines)) => {
                self.raster_length = Some((length_in, n_scanlines));
                self.times_dirty = true;
                self.refresh_times();
                let seconds = estimate_raster_time(
                    length_in,
                    n_scanlines,
                    self.settings.raster_feed,
                    self.settings.raster_passes.max(1),
                );
                self.set_message(
                    tr_fmt!(
                        "Tiempo de raster aproximado: {} ({} líneas)",
                        format_time(seconds),
                        n_scanlines
                    ),
                    StatusKind::Normal,
                );
            }
            Err(e) => self.set_message(
                tr_fmt!("Error al calcular el raster: {}", e),
                StatusKind::Error,
            ),
        }
    }

    /// Recomputes the time estimates shown in the HUD.
    fn refresh_times(&mut self) {
        let mut times = TimeEstimates::default();
        if let Some(job) = self.gcode.as_ref() {
            times.gcode =
                Some(gcode_time(&job.ecoords) * self.settings.gcode_passes.max(1) as f64);
        } else if let Some(job) = self.dxf.as_ref() {
            let mut engrave = make_ecoords(&job.engrave_lines, job.scale);
            if self.settings.inside_first && !engrave.is_empty() {
                engrave = optimize_paths(&engrave, false);
            }
            let (len, mv) = ecoords_lengths(&engrave);
            times.engrave = estimate_vector_time(
                len,
                mv,
                self.settings.engrave_feed,
                self.settings.engrave_passes.max(1),
            );
            let mut cut = make_ecoords(&job.cut_lines, job.scale);
            if self.settings.inside_first && !cut.is_empty() {
                cut = optimize_paths(&cut, true);
            }
            let (len, mv) = ecoords_lengths(&cut);
            times.cut = estimate_vector_time(
                len,
                mv,
                self.settings.cut_feed,
                self.settings.cut_passes.max(1),
            );
        } else if let Some(job) = self.job.as_ref() {
            let mut engrave = make_ecoords(&job.engrave_lines, 1.0 / 25.4);
            if self.settings.inside_first && !engrave.is_empty() {
                engrave = optimize_paths(&engrave, false);
            }
            let (len, mv) = ecoords_lengths(&engrave);
            times.engrave = estimate_vector_time(
                len,
                mv,
                self.settings.engrave_feed,
                self.settings.engrave_passes.max(1),
            );
            let mut cut = make_ecoords(&job.cut_lines, 1.0 / 25.4);
            if self.settings.inside_first && !cut.is_empty() {
                cut = optimize_paths(&cut, true);
            }
            let (len, mv) = ecoords_lengths(&cut);
            times.cut = estimate_vector_time(
                len,
                mv,
                self.settings.cut_feed,
                self.settings.cut_passes.max(1),
            );
            times.raster = self.raster_length.map(|(len, n)| {
                estimate_raster_time(
                    len,
                    n,
                    self.settings.raster_feed,
                    self.settings.raster_passes.max(1),
                )
            });
        }
        self.times = times;
    }

    fn position_text(&self) -> String {
        if !self.head_known {
            return tr("Current Position: desconocida").to_string();
        }
        let factor = if self.units_mm { 25.4 } else { 1.0 };
        let head_x = self.laser_in.0 + self.head_offset_mils.0 as f64 / 1000.0;
        let head_y = self.laser_in.1 + self.head_offset_mils.1 as f64 / 1000.0;
        let pos_x = if self.settings.home_ur { -head_x } else { head_x };
        let x = pos_x * factor;
        let y = head_y * factor;
        format!("Current Position: X={:.3} Y={:.3}", x, y)
    }

    fn size_text(&self) -> String {
        let factor = if self.units_mm { 25.4 } else { 1.0 };
        let unit = length_unit_label(self.units_mm);
        let b = self.rotated_bounds_in();
        let w = (b[1] - b[0]) * factor;
        let h = (b[3] - b[2]) * factor;
        format!("( W X H ) = ( {:.3}{} X {:.3}{} )", w, unit, h, unit)
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self
            .last_design
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let title = if name.is_empty() {
            format!("K40 Úngula {}", VERSION)
        } else {
            format!("K40 Úngula {}   {}", VERSION, name)
        };
        if title != self.title {
            self.title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    /// Values that change the raster scan lines. When one of them changes,
    /// the cached raster time is dropped and both are calculated again.
    fn raster_fingerprint(&self) -> [f64; 15] {
        let s = &self.settings;
        [
            s.raster_step_in,
            s.raster_dpi,
            s.negate as u8 as f64,
            s.mirror as u8 as f64,
            s.rotate as u8 as f64,
            s.engrave_up as u8 as f64,
            s.halftone as u8 as f64,
            s.halftone_dpi,
            s.bezier_m1,
            s.bezier_m2,
            s.bezier_weight,
            s.laser_x_scale,
            s.laser_y_scale,
            s.rotary as u8 as f64,
            s.rotary_scale,
        ]
    }

    /// Fits the loaded design again after the canvas changes width (the
    /// advanced panel opens or closes).
    fn refit_after_panel_toggle(&mut self) {
        if self.job.is_some() || self.dxf.is_some() || self.gcode.is_some() {
            self.needs_fit = true;
        }
    }

    /// Refreshes the view (View > Refresh, F5).
    fn refresh_view(&mut self) {
        if self.zoom_to_design {
            self.needs_fit = true;
        }
        self.times_dirty = true;
        self.clear_message();
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let (
            f1,
            f2,
            f3,
            f4,
            f5,
            f6,
            ctrl_i,
            ctrl_f,
            ctrl_o,
            ctrl_l,
            ctrl_h,
            ctrl_u,
            ctrl_t,
            escape,
            delete,
            undo_key,
            redo_key,
        ) = {
            // Delete removes the design only in the main window, and never
            // while a text field or a dialog window has the keyboard.
            let dialog_open = self.show_general
                || self.show_raster
                || self.show_rotary
                || self.show_trace
                || self.sim.show
                || self.report_text.is_some()
                || self.show_about;
            let no_focus = ctx.memory(|m| m.focused().is_none());
            let delete = no_focus
                && !dialog_open
                && ctx.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
                });
            let (undo_key, redo_key) = if no_focus && !dialog_open {
                ctx.input_mut(|i| {
                    let redo_shift = i.consume_key(
                        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
                        egui::Key::Z,
                    );
                    let redo_y = i.consume_key(egui::Modifiers::CTRL, egui::Key::Y);
                    let undo_z = i.consume_key(egui::Modifiers::CTRL, egui::Key::Z);
                    (undo_z, redo_shift || redo_y)
                })
            } else {
                (false, false)
            };
            let rest = ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::NONE, egui::Key::F1),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::F2),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::F3),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::F4),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::F5),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::F6),
                    i.consume_key(egui::Modifiers::CTRL, egui::Key::I),
                    i.consume_key(egui::Modifiers::CTRL, egui::Key::F),
                    i.consume_key(egui::Modifiers::CTRL, egui::Key::O),
                    i.consume_key(egui::Modifiers::CTRL, egui::Key::L),
                    i.consume_key(egui::Modifiers::CTRL, egui::Key::H),
                    i.consume_key(egui::Modifiers::CTRL, egui::Key::U),
                    i.consume_key(egui::Modifiers::CTRL, egui::Key::T),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
                )
            });
            (rest.0, rest.1, rest.2, rest.3, rest.4, rest.5, rest.6, rest.7, rest.8, rest.9, rest.10, rest.11, rest.12, rest.13, delete, undo_key, redo_key)
        };
        if f1 {
            self.show_about = true;
        }
        if f2 {
            self.show_general = true;
        }
        if f3 {
            self.show_raster = true;
        }
        if f4 {
            self.show_rotary = true;
        }
        if f5 {
            self.refresh_view();
        }
        if f6 {
            self.show_advanced = !self.show_advanced;
            self.refit_after_panel_toggle();
        }
        if ctrl_i {
            self.initialize_laser();
        }
        if ctrl_f {
            self.machine_simple(tr("Descongelar láser"), |d| d.unfreeze());
        }
        if ctrl_o {
            self.choose_and_open(ctx);
        }
        if ctrl_l {
            self.reload_design(ctx);
        }
        if ctrl_h {
            self.home();
        }
        if ctrl_u {
            self.unlock_rail();
        }
        if ctrl_t {
            self.show_trace = true;
        }
        if undo_key {
            self.undo_profiles();
        }
        if redo_key {
            self.redo_profiles();
        }
        if escape {
            self.pause_stop();
        }
        if delete {
            self.unload_design();
        }
    }

    fn top_menu(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let response = egui::Panel::top("menubar")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(BG_WINDOW)
                    .inner_margin(egui::Margin {
                        left: 10,
                        right: 18,
                        top: 5,
                        bottom: 7,
                    }),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.visuals_mut().override_text_color = Some(TEXT_BODY);
                egui::MenuBar::new()
                    .style(bar_menu_style)
                    .config(
                        egui::containers::menu::MenuConfig::new()
                            .style(popup_menu_style)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
                    )
                    .ui(ui, |ui| {
                ui.menu_button(tr("Archivo"), |ui| {
                    scrollable_menu(ui, |ui| {
                    if ui.button(tr("Guardar archivo de ajustes…")).clicked() {
                        ui.close();
                        self.save_settings_file();
                    }
                    if ui.button(tr("Leer archivo de ajustes…")).clicked() {
                        ui.close();
                        self.read_settings_file();
                    }
                    ui.separator();
                    if ui.button(tr("Abrir diseño (SVG/DXF/G-code)…")).clicked() {
                        ui.close();
                        self.choose_and_open(ctx);
                    }
                    let can_reload = self.last_design.is_some();
                    if ui
                        .add_enabled(can_reload, egui::Button::new(tr("Recargar diseño")))
                        .clicked()
                    {
                        ui.close();
                        self.reload_design(ctx);
                    }
                    ui.separator();
                    if ui.button(tr("Enviar archivo EGV al láser…")).clicked() {
                        ui.close();
                        self.choose_egv_and_send(ctx);
                    }
                    ui.menu_button(tr("Guardar archivo EGV"), |ui| {
                        scrollable_menu(ui, |ui| {
                        let entries: [(&str, Operation); 7] = [
                            (tr("Grabado raster"), Operation::Raster),
                            (tr("Grabado vectorial"), Operation::Engrave),
                            (tr("Corte vectorial"), Operation::Cut),
                            (tr("Operaciones G-code"), Operation::Gcode),
                            (tr("Grabado raster y vectorial"), Operation::RasterEngrave),
                            (tr("Grabado y corte vectorial"), Operation::EngraveCut),
                            (tr("Raster, grabado vectorial y corte"), Operation::RasterEngraveCut),
                        ];
                        for (index, (label, op)) in entries.iter().enumerate() {
                            if index == 4 {
                                ui.separator();
                            }
                            if ui.button(*label).clicked() {
                                ui.close();
                                self.save_operation(*op);
                            }
                        }
                        });
                    });
                    ui.separator();
                    if ui.button(tr("Salir")).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    });
                });

                ui.menu_button(tr("Ver"), |ui| {
                    scrollable_menu(ui, |ui| {
                    if ui.button(tr("Refrescar   <F5>")).clicked() {
                        ui.close();
                        self.refresh_view();
                    }
                    ui.separator();
                    if menu_checkbox(ui, &mut self.view_raster, tr("Mostrar imagen raster")).changed() {
                        ui.close();
                    }
                    if menu_checkbox(ui, &mut self.view_engrave, tr("Mostrar grabado vectorial")).changed() {
                        ui.close();
                    }
                    if menu_checkbox(ui, &mut self.view_cut, tr("Mostrar corte vectorial")).changed() {
                        ui.close();
                    }
                    if menu_checkbox(ui, &mut self.view_gcode, tr("Mostrar trazados G-code")).changed() {
                        ui.close();
                    }
                    ui.separator();
                    if menu_checkbox(ui, &mut self.show_time, tr("Mostrar tiempos estimados"))
                        .changed()
                    {
                        self.times_dirty = true;
                        ui.close();
                    }
                    if menu_checkbox(
                        ui,
                        &mut self.zoom_to_design,
                        tr("Zoom al tamaño del diseño"),
                    )
                    .changed()
                    {
                        self.needs_fit = true;
                        ui.close();
                    }
                    });
                });

                ui.menu_button(tr("Herramientas"), |ui| {
                    scrollable_menu(ui, |ui| {
                    if ui.button(tr("Calcular tiempo de raster")).clicked() {
                        ui.close();
                        self.calc_raster_time();
                    }
                    if ui
                        .button(tr("Trazar contorno con el cabezal <Ctrl-T>…"))
                        .clicked()
                    {
                        ui.close();
                        self.show_trace = true;
                    }
                    ui.separator();
                    if ui.button(tr("Inicializar láser <Ctrl-I>")).clicked() {
                        ui.close();
                        self.initialize_laser();
                    }
                    if ui.button(tr("Descongelar láser <Ctrl-F>")).clicked() {
                        ui.close();
                        self.machine_simple(tr("Descongelar láser"), |d| d.unfreeze());
                    }
                    if ui.button(tr("Pedir información M3 (AT01)")).clicked() {
                        ui.close();
                        self.m3_board_info();
                    }
                    ui.menu_button(tr("USB"), |ui| {
                        scrollable_menu(ui, |ui| {
                        if ui.button(tr("Reiniciar USB")).clicked() {
                            ui.close();
                            self.reset_usb();
                        }
                        if ui.button(tr("Liberar USB")).clicked() {
                            ui.close();
                            self.release_usb();
                        }
                        });
                    });
                    });
                });

                ui.menu_button(tr("Ajustes"), |ui| {
                    scrollable_menu(ui, |ui| {
                    if ui.button(tr("Ajustes generales <F2>")).clicked() {
                        ui.close();
                        self.show_general = true;
                    }
                    if ui.button(tr("Ajustes de raster <F3>")).clicked() {
                        ui.close();
                        self.show_raster = true;
                    }
                    if ui.button(tr("Ajustes rotativos <F4>")).clicked() {
                        ui.close();
                        self.show_rotary = true;
                    }
                    ui.separator();
                    if menu_checkbox(ui, &mut self.show_advanced, tr("Ajustes avanzados <F6>")).changed() {
                        self.refit_after_panel_toggle();
                        ui.close();
                    }
                    });
                });

                ui.menu_button(tr("Ayuda"), |ui| {
                    if ui.button(tr("Acerca de K40 Úngula")).clicked() {
                        ui.close();
                        self.show_about = true;
                    }
                });
                ui.separator();
                let can_undo = !self.undo_stack.is_empty();
                if ui
                    .add_enabled(can_undo, egui::Button::new(tr("Deshacer")))
                    .on_hover_text(tr("Deshacer (Ctrl+Z)"))
                    .clicked()
                {
                    self.undo_profiles();
                }
                let can_redo = !self.redo_stack.is_empty();
                if ui
                    .add_enabled(can_redo, egui::Button::new(tr("Rehacer")))
                    .on_hover_text(tr("Rehacer (Ctrl+Y o Ctrl+Mayús+Z)"))
                    .clicked()
                {
                    self.redo_profiles();
                }
                if ui
                    .add(egui::Button::new(tr("Simular")))
                    .on_hover_text(tr("Abrir la simulación del trabajo"))
                    .clicked()
                {
                    self.open_simulation();
                }
                });
            });
        ui.painter().hline(
            response.response.rect.x_range(),
            response.response.rect.bottom(),
            egui::Stroke::new(1.0, BORDER_SOFT),
        );
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let (text, dot) = match &self.message {
            Some(msg) => (
                msg.clone(),
                match self.status_kind {
                    StatusKind::Normal => GREEN,
                    StatusKind::Warn => AMBER,
                    StatusKind::Error => RED,
                    StatusKind::Busy => BLUE,
                },
            ),
            None => {
                if self.laser_connected {
                    (tr("Conectado").to_string(), GREEN)
                } else {
                    (tr("Sin conexión").to_string(), GRAY)
                }
            }
        };
        let position = self.position_text();
        let size = self.size_text();
        let response = egui::Panel::bottom("statusbar")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(BG_WINDOW)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    // Ready / status indicator with minimum width matching HTML `.ready-indicator`.
                    ui.allocate_ui_with_layout(
                        egui::vec2(160.0, 18.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(160.0);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (dot_rect, _) = ui
                                .allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot_rect.center(), 4.5, dot);
                            ui.label(egui::RichText::new(text).color(TEXT_BODY).size(12.5));
                        },
                    );
                    let sep = egui::RichText::new("|").color(STATUS_SEP).size(12.5);
                    ui.label(sep.clone());
                    ui.label(egui::RichText::new(position).color(TEXT_BODY).size(12.5));
                    ui.label(sep);
                    ui.label(egui::RichText::new(size).color(TEXT_BODY).size(12.5));
                });
            });
        ui.painter().hline(
            response.response.rect.x_range(),
            response.response.rect.top(),
            egui::Stroke::new(1.0, BORDER_SOFT),
        );
    }

    fn left_panel(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let mut fire_test = false;
        // Arrow button held down in this frame, with its first step (mm).
        let mut arrows_down: Option<(f64, f64)> = None;
        let _response = egui::Panel::left("controls")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(SIDEBAR_W)
            .frame(
                egui::Frame::new()
                    .fill(BG_WINDOW)
                    .inner_margin(egui::Margin {
                        left: 18,
                        right: 8,
                        top: 14,
                        bottom: 14,
                    }),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("controls_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let wide = ui.available_width();
                let m3_power = self.display_power();
                let m3_test = self.display_test();

                // Initialize Laser Cutter (light pill button, matching HTML `#btnInit`).
                if pill_button_ext(
                    ui,
                    wide,
                    38.0,
                    19.0,
                    BtnKind::Light,
                    Icon::Gear,
                    tr("Inicializar láser"),
                    13.0,
                    16.0,
                    false,
                ) {
                    self.initialize_laser();
                }
                ui.add_space(12.0);

                // Open / Reload design cards.
                let card_w = (wide - 10.0) / 2.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if card_button(ui, card_w, 68.0, Icon::Folder, tr("Abrir diseño")) {
                        self.choose_and_open(ctx);
                    }
                    if card_button(ui, card_w, 68.0, Icon::Reload, tr("Recargar diseño")) {
                        self.reload_design(ctx);
                    }
                });
                ui.add_space(12.0);

                // Position Controls heading.
                ui.label(
                    egui::RichText::new(tr("Controles de posición"))
                        .strong()
                        .color(TEXT_MAIN)
                        .size(13.5),
                );
                ui.add_space(10.0);

                // Home / Unlock Rail row.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if pill_button(
                        ui,
                        card_w,
                        36.0,
                        18.0,
                        BtnKind::Dark,
                        Icon::Home,
                        tr("Inicio"),
                        13.0,
                    ) {
                        self.home();
                    }
                    if pill_button(
                        ui,
                        card_w,
                        36.0,
                        18.0,
                        BtnKind::Light,
                        Icon::Lock,
                        tr("Desbloquear riel"),
                        12.5,
                    ) {
                        self.unlock_rail();
                    }
                });
                ui.add_space(12.0);

                // Jog Step row: full-width space-between matching HTML `.jog-step-row`.
                ui.allocate_ui_with_layout(
                    egui::vec2(wide, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(wide);
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let step_input_w = 114.0;
                        let side_w = (wide - step_input_w) / 2.0;
                        ui.allocate_ui_with_layout(
                            egui::vec2(side_w, 28.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_size(egui::vec2(side_w, 28.0));
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new(tr("Paso"))
                                        .color(TEXT_MAIN)
                                        .size(13.0),
                                );
                            },
                        );
                        unit_entry(
                            ui,
                            &mut self.jog_step_mm,
                            self.units_mm,
                            BG_WINDOW,
                            step_input_w,
                            28.0,
                            0.5,
                            0.1..=100.0,
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(side_w, 28.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.set_min_size(egui::vec2(side_w, 28.0));
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new(length_unit_label(self.units_mm))
                                        .color(TEXT_MAIN)
                                        .size(13.0),
                                );
                            },
                        );
                    },
                );
                ui.add_space(12.0);

                // 3x3 Jog Pad matching HTML `.jog-grid` (width ~82%, gap 8px, height 44px).
                let sp = 8.0;
                let m = ((wide * 0.82 - sp * 2.0) / 3.0).floor();
                let grid_w = m * 3.0 + sp * 2.0;
                let btn_h = 44.0;
                let step = self.jog_step_mm;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                    ui.add_space(((wide - grid_w) / 2.0).max(0.0));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(sp, sp);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = sp;
                            if jog_button(ui, [m, btn_h], JogIcon::UpperLeft).clicked() {
                                self.move_to_design_spot(DesignSpot::UpperLeft);
                            }
                            if jog_button(ui, [m, btn_h], JogIcon::Up)
                                .is_pointer_button_down_on()
                            {
                                arrows_down = Some((0.0, step));
                            }
                            if jog_button(ui, [m, btn_h], JogIcon::UpperRight).clicked() {
                                self.move_to_design_spot(DesignSpot::UpperRight);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = sp;
                            if jog_button(ui, [m, btn_h], JogIcon::Left)
                                .is_pointer_button_down_on()
                            {
                                arrows_down = Some((-step, 0.0));
                            }
                            if jog_button(ui, [m, btn_h], JogIcon::Center).clicked() {
                                self.move_to_design_spot(DesignSpot::Center);
                            }
                            if jog_button(ui, [m, btn_h], JogIcon::Right)
                                .is_pointer_button_down_on()
                            {
                                arrows_down = Some((step, 0.0));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = sp;
                            if jog_button(ui, [m, btn_h], JogIcon::LowerLeft).clicked() {
                                self.move_to_design_spot(DesignSpot::LowerLeft);
                            }
                            if jog_button(ui, [m, btn_h], JogIcon::Down)
                                .is_pointer_button_down_on()
                            {
                                arrows_down = Some((0.0, -step));
                            }
                            if jog_button(ui, [m, btn_h], JogIcon::LowerRight).clicked() {
                                self.move_to_design_spot(DesignSpot::LowerRight);
                            }
                        });
                    });
                });
                ui.add_space(12.0);

                // Move To row: 3 bottom-aligned columns so X and Y labels sit dead-center above inputs.
                let gap_move = 8.0;
                let entry_w = ((wide - gap_move * 2.0) / 3.45).floor();
                let move_w = wide - entry_w * 2.0 - gap_move * 2.0;
                let move_row_h = 56.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(wide, move_row_h),
                    egui::Layout::left_to_right(egui::Align::Max),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = gap_move;
                        if pill_button(
                            ui,
                            move_w,
                            36.0,
                            18.0,
                            BtnKind::Light,
                            Icon::Target,
                            tr("Mover a"),
                            13.0,
                        ) {
                            self.go_to();
                        }
                        let mut go_on_enter = false;
                        for (label, value) in [
                            ("X", &mut self.goto_x_mm),
                            ("Y", &mut self.goto_y_mm),
                        ] {
                            ui.allocate_ui_with_layout(
                                egui::vec2(entry_w, move_row_h),
                                egui::Layout::top_down(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(
                                        egui::RichText::new(label)
                                            .color(TEXT_MAIN)
                                            .size(12.0),
                                    );
                                    if unit_entry_enter(
                                        ui,
                                        value,
                                        self.units_mm,
                                        BG_BTN,
                                        entry_w,
                                        36.0,
                                        1.0,
                                        -1000.0..=1000.0,
                                    ) {
                                        go_on_enter = true;
                                    }
                                },
                            );
                        }
                        if go_on_enter {
                            self.go_to();
                        }
                    },
                );
                ui.add_space(12.0);

                // Operations / Parameters Card matching HTML `.params-card`.
                let mut actions: Vec<Operation> = Vec::new();
                egui::Frame::new()
                    .fill(BG_CARD)
                    .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
                    .corner_radius(14.0)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        let row_w = wide - 24.0;
                        if self.gcode.is_some() {
                            let kind = if self.active_op == Some(Operation::Gcode) {
                                BtnKind::Dark
                            } else {
                                BtnKind::Param
                            };
                            if pill_button_ext(
                                ui,
                                row_w,
                                ROW_H,
                                ROW_H / 2.0,
                                kind,
                                Icon::Raster,
                                tr("Ejecutar G-code"),
                                12.5,
                                15.0,
                                true,
                            ) {
                                actions.push(Operation::Gcode);
                            }
                            if m3_power {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(tr("Fracción de potencia (0–1)"))
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                    );
                                    pill_drag_f64(
                                        ui,
                                        &mut self.settings.gcode_power,
                                        58.0,
                                        28.0,
                                        BG_WINDOW,
                                        RED,
                                        0.01,
                                        0.0..=1.0,
                                        0,
                                        2,
                                    );
                                });
                            }
                            return;
                        }
                        let units_mm = self.units_mm;
                        let unit = feed_unit_label(units_mm);
                        let gap = 8.0;
                        let entry_w = 58.0;
                        let unit_w = if units_mm { 36.0 } else { 44.0 };
                        let power_w = 54.0;
                        let btn_w = (row_w
                            - entry_w
                            - unit_w
                            - gap * 2.0
                            - if m3_power { power_w + gap } else { 0.0 })
                            .max(80.0);
                        let row_gap = 8.0;
                        let total_h = ROW_H * 3.0 + row_gap * 2.0;
                        let comb_e = self.comb_engrave;
                        let comb_v = self.comb_vector;
                        let active = self.active_op;
                        if m3_power {
                            let header_h = 24.0;
                            ui.allocate_ui_with_layout(
                                egui::vec2(row_w, header_h),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(btn_w, header_h),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |_ui| {},
                                    );
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(entry_w, header_h),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(tr("Velocidad"))
                                                    .size(10.0)
                                                    .color(TEXT_MUTED),
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(unit_w, header_h),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |_ui| {},
                                    );
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(power_w, header_h),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.label(
                                                egui::RichText::new(tr("Fracción"))
                                                    .size(9.5)
                                                    .color(TEXT_MUTED),
                                            );
                                            ui.label(
                                                egui::RichText::new(tr("de potencia"))
                                                    .size(9.5)
                                                    .color(TEXT_MUTED),
                                            );
                                        },
                                    );
                                },
                            );
                            ui.add_space(2.0);
                        }
                        // The M3 panel also shows the power column, which leaves the
                        // operation buttons narrower: use shorter labels there.
                        let short_labels = self.is_m3();
                        let mut rows: Vec<(Operation, &str, Icon, usize)> = Vec::new();
                        if comb_e && comb_v {
                            rows.push((
                                Operation::RasterEngraveCut,
                                if short_labels {
                                    tr("Grabado, delineado y corte")
                                } else {
                                    tr("Grabado raster, vectorial y corte")
                                },
                                Icon::Raster,
                                3,
                            ));
                        } else if comb_e {
                            rows.push((
                                Operation::RasterEngrave,
                                if short_labels {
                                    tr("Grabado y delineado")
                                } else {
                                    tr("Grabado raster y vectorial")
                                },
                                Icon::Raster,
                                2,
                            ));
                            rows.push((
                                Operation::Cut,
                                if short_labels { tr("Corte") } else { tr("Corte vectorial") },
                                Icon::Scissors,
                                1,
                            ));
                        } else if comb_v {
                            rows.push((
                                Operation::Raster,
                                if short_labels { tr("Grabado") } else { tr("Grabado raster") },
                                Icon::Raster,
                                1,
                            ));
                            rows.push((
                                Operation::EngraveCut,
                                if short_labels {
                                    tr("Delineado y corte")
                                } else {
                                    tr("Grabado vectorial y corte")
                                },
                                Icon::Vector,
                                2,
                            ));
                        } else {
                            rows.push((
                                Operation::Raster,
                                if short_labels { tr("Grabado") } else { tr("Grabado raster") },
                                Icon::Raster,
                                1,
                            ));
                            rows.push((
                                Operation::Engrave,
                                if short_labels { tr("Delineado") } else { tr("Grabado vectorial") },
                                Icon::Vector,
                                1,
                            ));
                            rows.push((
                                Operation::Cut,
                                if short_labels { tr("Corte") } else { tr("Corte vectorial") },
                                Icon::Scissors,
                                1,
                            ));
                        }
                        ui.allocate_ui_with_layout(
                            egui::vec2(row_w, total_h),
                            egui::Layout::left_to_right(egui::Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                ui.allocate_ui_with_layout(
                                    egui::vec2(btn_w, total_h),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(0.0, row_gap);
                                        for (op, label, icon, spans) in &rows {
                                            let h = ROW_H * *spans as f32
                                                + row_gap * (*spans as f32 - 1.0);
                                            if pill_button_ext(
                                                ui,
                                                btn_w,
                                                h,
                                                if *spans == 1 { h / 2.0 } else { 14.0 },
                                                op_kind(*op, active),
                                                *icon,
                                                label,
                                                12.5,
                                                15.0,
                                                true,
                                            ) {
                                                actions.push(*op);
                                            }
                                        }
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(entry_w, total_h),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(0.0, row_gap);
                                        for (value, color) in [
                                            (&mut self.settings.raster_feed, TEXT_MAIN),
                                            (&mut self.settings.engrave_feed, BLUE),
                                            (&mut self.settings.cut_feed, RED),
                                        ] {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(entry_w, ROW_H),
                                                egui::Layout::centered_and_justified(
                                                    egui::Direction::LeftToRight,
                                                ),
                                                |ui| {
                                                    feed_entry(
                                                        ui, value, units_mm, color, entry_w, 28.0,
                                                    );
                                                },
                                            );
                                        }
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(unit_w, total_h),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(0.0, row_gap);
                                        for _ in 0..3 {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(unit_w, ROW_H),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        egui::RichText::new(unit)
                                                            .color(TEXT_MAIN)
                                                            .size(12.5),
                                                    );
                                                },
                                            );
                                        }
                                    },
                                );
                                if m3_power {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(power_w, total_h),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.spacing_mut().item_spacing = egui::vec2(0.0, row_gap);
                                            for (value, color) in [
                                                (&mut self.settings.raster_power, TEXT_MAIN),
                                                (&mut self.settings.engrave_power, BLUE),
                                                (&mut self.settings.cut_power, RED),
                                            ] {
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(power_w, ROW_H),
                                                    egui::Layout::centered_and_justified(
                                                        egui::Direction::LeftToRight,
                                                    ),
                                                    |ui| {
                                                        pill_drag_f64(
                                                            ui,
                                                            value,
                                                            power_w,
                                                            28.0,
                                                            BG_WINDOW,
                                                            color,
                                                            0.01,
                                                            0.0..=1.0,
                                                            0,
                                                            2,
                                                        );
                                                    },
                                                );
                                            }
                                        },
                                    );
                                }
                            },
                        );
                    });

                // Test fire row (LASER-M3 with power settings and test button on).
                if m3_test {
                    ui.add_space(8.0);
                    let gap = 8.0;
                    let test_btn_w = 128.0;
                    let test_entry_w = ((wide - test_btn_w - gap * 2.0) / 2.0).floor();
                    ui.allocate_ui_with_layout(
                        egui::vec2(wide, 14.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            ui.allocate_ui_with_layout(
                                egui::vec2(test_btn_w, 14.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |_ui| {},
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(test_entry_w, 14.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(tr("Tiempo (ms)"))
                                            .size(10.0)
                                            .color(TEXT_MUTED),
                                    );
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(test_entry_w, 14.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(tr("Potencia (0–1)"))
                                            .size(10.0)
                                            .color(TEXT_MUTED),
                                    );
                                },
                            );
                        },
                    );
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        if pill_button(
                            ui,
                            test_btn_w,
                            32.0,
                            16.0,
                            BtnKind::Light,
                            Icon::None,
                            tr("Disparo de prueba"),
                            11.5,
                        ) {
                            fire_test = true;
                        }
                        ui.allocate_ui_with_layout(
                            egui::vec2(test_entry_w, 32.0),
                            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                            |ui| {
                                pill_drag_u32_ranged(
                                    ui,
                                    &mut self.settings.test_time_ms,
                                    test_entry_w,
                                    28.0,
                                    1.0,
                                    0..=9999,
                                );
                            },
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(test_entry_w, 32.0),
                            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                            |ui| {
                                pill_drag_f64(
                                    ui,
                                    &mut self.settings.test_power,
                                    test_entry_w,
                                    28.0,
                                    BG_WINDOW,
                                    TEXT_MAIN,
                                    0.01,
                                    0.0..=1.0,
                                    0,
                                    2,
                                );
                            },
                        );
                    });
                }

                // Push Stop button to the bottom (`margin-top: auto` in HTML).
                let stop_h = 42.0;
                let extra_space = (ui.available_height() - stop_h).max(12.0);
                ui.add_space(extra_space);
                if pill_button_ext(
                    ui,
                    wide,
                    stop_h,
                    12.0,
                    BtnKind::Dark,
                    Icon::Stop,
                    tr("Pausa/Parar"),
                    13.5,
                    12.0,
                    false,
                ) {
                    self.pause_stop();
                }

                for op in actions {
                    self.send_operation(ctx, op);
                }
                    });
            });
        self.update_jog_hold(ctx, arrows_down);
        if fire_test {
            self.test_fire();
        }
    }

    fn advanced_panel(&mut self, ui: &mut egui::Ui) {
        let response = egui::Panel::left("advanced")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(ADVANCED_W)
            .frame(
                egui::Frame::new()
                    .fill(BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(16, 14)),
            )
            .show(ui, |ui| {
                // Bottom block: Hide Advanced and grouping options.
                egui::Panel::bottom("advanced_bottom")
                    .show_separator_line(false)
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let wide = ui.available_width();
                        if pill_button(
                            ui,
                            wide,
                            34.0,
                            17.0,
                            BtnKind::Light,
                            Icon::None,
                            tr("Ocultar avanzados"),
                            12.5,
                        ) {
                            self.show_advanced = false;
                            self.refit_after_panel_toggle();
                        }
                        ui.add_space(8.0);
                        if self.gcode.is_none() {
                            styled_checkbox(
                                ui,
                                &mut self.comb_engrave,
                                tr("Agrupar tareas de grabado"),
                                12.5,
                            );
                            styled_checkbox(
                                ui,
                                &mut self.comb_vector,
                                tr("Agrupar tareas vectoriales"),
                                12.5,
                            );
                            ui.add_space(6.0);
                        }
                    });

                egui::ScrollArea::vertical()
                    .id_salt("advanced_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(tr("Ajustes avanzados"))
                        .strong()
                        .color(TEXT_MAIN)
                        .size(14.0),
                );
                ui.add_space(10.0);
                let card = egui::Frame::new()
                    .fill(BG_WINDOW)
                    .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
                    .corner_radius(14.0)
                    .inner_margin(egui::Margin::symmetric(12, 10));
                card.show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
                    styled_checkbox(
                        ui,
                        &mut self.settings.negate,
                        tr("Invertir color del raster"),
                        12.5,
                    );
                    styled_checkbox(ui, &mut self.settings.mirror, tr("Espejo del diseño"), 12.5);
                    styled_checkbox(ui, &mut self.settings.rotate, tr("Rotar el diseño"), 12.5);
                    styled_checkbox(
                        ui,
                        &mut self.settings.inside_first,
                        tr("Cortar primero lo interior"),
                        12.5,
                    );
                    styled_checkbox(
                        ui,
                        &mut self.settings.input_csys,
                        tr("Usar coordenadas de entrada"),
                        12.5,
                    );
                    ui.separator();
                    styled_checkbox(
                        ui,
                        &mut self.settings.fix_speeds,
                        tr("Corregir velocidad real (92 %)"),
                        12.5,
                    );
                    styled_checkbox(
                        ui,
                        &mut self.settings.fix_limit,
                        tr("Quitar límite de 240 mm/s"),
                        12.5,
                    );
                    styled_checkbox(
                        ui,
                        &mut self.settings.fix_lows,
                        tr("Corregir velocidades bajas"),
                        12.5,
                    );
                    styled_checkbox(
                        ui,
                        &mut self.settings.raster_horizontal,
                        tr("Ráster horizontal (aceleración)"),
                        12.5,
                    );
                    ui.horizontal(|ui| {
                        let pill_w = 52.0;
                        let gap = ui.spacing().item_spacing.x;
                        let label_w = (ui.available_width() - pill_w - gap).max(80.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(label_w, 26.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_max_width(label_w);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(
                                            tr("Aceleración forzada (0 = auto)")
                                                .replace(" (", "\n("),
                                        )
                                        .size(12.5),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                pill_drag_u32_ranged(
                                    ui,
                                    &mut self.settings.acceleration,
                                    pill_w,
                                    26.0,
                                    0.1,
                                    0..=4,
                                );
                            },
                        );
                    });
                });
                ui.add_space(10.0);
                card.show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
                    let has_gcode = self.gcode.is_some();
                    let row = |ui: &mut egui::Ui, label: &str, value: &mut u32| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(label).size(12.5));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    pill_drag_u32(ui, value, 52.0, 26.0);
                                },
                            );
                        });
                    };
                    if has_gcode {
                        row(ui, tr("Pasos G-code"), &mut self.settings.gcode_passes);
                    } else {
                        row(
                            ui,
                            tr("Pasos grabado raster"),
                            &mut self.settings.raster_passes,
                        );
                        row(
                            ui,
                            tr("Pasos grabado vectorial"),
                            &mut self.settings.engrave_passes,
                        );
                        row(ui, tr("Pasos corte vectorial"), &mut self.settings.cut_passes);
                    }
                });
                ui.add_space(10.0);
                card.show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
                    styled_checkbox(ui, &mut self.settings.rotary, tr("Motor rotativo (eje Y)"), 12.5);
                    let row = |ui: &mut egui::Ui, label: &str, value: &mut f64| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(label).size(12.5));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    pill_drag_f64(
                                        ui,
                                        value,
                                        52.0,
                                        26.0,
                                        BG_WINDOW,
                                        TEXT_MAIN,
                                        0.01,
                                        0.1..=10.0,
                                        2,
                                        3,
                                    );
                                },
                            );
                        });
                    };
                    row(ui, tr("Escala rotativa"), &mut self.settings.rotary_scale);
                    row(ui, tr("Escala X láser"), &mut self.settings.laser_x_scale);
                    row(ui, tr("Escala Y láser"), &mut self.settings.laser_y_scale);
                });
                    });
            });
        ui.painter().vline(
            response.response.rect.left(),
            response.response.rect.y_range(),
            egui::Stroke::new(1.0, BORDER_SOFT),
        );
        ui.painter().vline(
            response.response.rect.right(),
            response.response.rect.y_range(),
            egui::Stroke::new(1.0, BORDER_SOFT),
        );
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        let (response, painter) = ui.allocate_painter(available, egui::Sense::click_and_drag());
        let frame_rect = response.rect;
        painter.rect_filled(frame_rect, 14.0, BG_CANVAS);
        let canvas = frame_rect.shrink2(egui::vec2(16.0, 20.0));
        let clip_rect = frame_rect.shrink(4.0).intersect(painter.clip_rect());

        if self.job.is_none() && self.gcode.is_some() {
            self.canvas_gcode(ui, &response, &painter, canvas, clip_rect);
            self.draw_time_hud(ui, &painter, canvas);
            return;
        }
        if self.job.is_none() && self.dxf.is_some() {
            self.canvas_dxf(ui, &response, &painter, canvas, clip_rect);
            self.draw_time_hud(ui, &painter, canvas);
            return;
        }
        let (page_w, page_h) = match self.job.as_ref() {
            Some(job) => (
                (job.width_mm as f32).max(1.0),
                (job.height_mm as f32).max(1.0),
            ),
            None => {
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                painter.text(
                    canvas.center(),
                    egui::Align2::CENTER_CENTER,
                    tr("Abre un archivo SVG, DXF o G-code"),
                    egui::FontId::proportional(15.0),
                    TEXT_MUTED,
                );
                if response.clicked_by(egui::PointerButton::Primary) {
                    let ctx = ui.ctx().clone();
                    self.choose_and_open(&ctx);
                }
                self.draw_time_hud(ui, &painter, canvas);
                return;
            }
        };
        let area_w = (self.laser_area_x_mm as f32).max(1.0);
        let area_h = (self.laser_area_y_mm as f32).max(1.0);
        // Fit only when requested (open, F5 or panel change). The wheel and
        // the middle/right mouse buttons move the view.
        if self.needs_fit {
            let (shift_x, shift_y) = self.design_shift_mm(page_w);
            let (fit_w, fit_h, fit_x, fit_y) = if self.zoom_to_design {
                (
                    page_w,
                    page_h,
                    shift_x + page_w / 2.0,
                    shift_y + page_h / 2.0,
                )
            } else {
                (area_w, area_h, area_w / 2.0, area_h / 2.0)
            };
            self.fit_view(canvas, fit_w, fit_h, fit_x, fit_y);
        }
        self.zoom_pan_canvas(ui, &response, canvas);
        self.drag_design(&response);
        let (sx, sy) = self.design_shift_mm(page_w);
        if response.clicked_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let zoom = self.zoom.max(0.05);
                let world_x = self.center_mm.0 + (pos.x - canvas.center().x) / zoom;
                let world_y = self.center_mm.1 + (pos.y - canvas.center().y) / zoom;
                let page_x = (world_x - sx) as f64;
                let page_y = (world_y - sy) as f64;
                let tolerance = (8.0 / zoom) as f64;
                self.selected_part = self.job.as_ref().and_then(|job| {
                    hit_test_parts(&job.parts, page_x, page_y, tolerance)
                });
            }
        }
        let Some(job) = self.job.as_ref() else {
            return;
        };

        let to_screen = |p: (f32, f32)| -> egui::Pos2 {
            egui::pos2(
                canvas.center().x + (p.0 - self.center_mm.0) * self.zoom,
                canvas.center().y + (p.1 - self.center_mm.1) * self.zoom,
            )
        };

        let page_min = to_screen((sx, sy));
        let page_max = to_screen((sx + page_w, sy + page_h));
        let page_rect = egui::Rect::from_min_max(page_min, page_max);
        let clip = painter.with_clip_rect(clip_rect);
        // Laser work area (port of the gray80 rectangle of `Plot_Data`).
        let bed_min = to_screen((0.0, 0.0));
        let bed_max = to_screen((area_w, area_h));
        let bed_rect = egui::Rect::from_min_max(bed_min, bed_max);
        clip.rect_filled(bed_rect, 0.0, BG_BED);
        clip.rect_stroke(
            bed_rect,
            0.0,
            egui::Stroke::new(1.0, BED_BORDER),
            egui::StrokeKind::Inside,
        );
        clip.rect_filled(
            page_rect.translate(egui::vec2(0.0, 2.0)).expand(3.0),
            2.0,
            egui::Color32::from_black_alpha(12),
        );
        clip.rect_filled(page_rect, 0.0, egui::Color32::WHITE);

        if self.view_raster {
            if let Some(preview) = self.preview.as_ref() {
                clip.image(
                    preview.id(),
                    page_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
        }

        // Gray cover over the page area outside the work area.
        let outside_fill = egui::Color32::from_rgba_unmultiplied(166, 166, 166, 175);
        let inter = page_rect.intersect(bed_rect);
        let fill_strip = |min: egui::Pos2, max: egui::Pos2| {
            let r = egui::Rect::from_min_max(min, max);
            if r.width() > 0.0 && r.height() > 0.0 {
                clip.rect_filled(r, 0.0, outside_fill);
            }
        };
        if !inter.is_positive() {
            fill_strip(page_rect.min, page_rect.max);
        } else {
            fill_strip(page_rect.min, egui::pos2(page_rect.max.x, inter.min.y));
            fill_strip(egui::pos2(page_rect.min.x, inter.max.y), page_rect.max);
            fill_strip(
                egui::pos2(page_rect.min.x, inter.min.y),
                egui::pos2(inter.min.x, inter.max.y),
            );
            fill_strip(
                egui::pos2(inter.max.x, inter.min.y),
                egui::pos2(page_rect.max.x, inter.max.y),
            );
        }

        let stroke_width = (self.zoom * 0.15).clamp(1.0, 3.0);
        let bed_world = [0.0_f64, 0.0_f64, area_w as f64, area_h as f64];
        let offset_x = sx as f64;
        let offset_y = sy as f64;
        let paint_line = |line: [f64; 4],
                          color: egui::Color32,
                          width: f32,
                          halo: bool| {
            let wx1 = line[0] + offset_x;
            let wy1 = line[1] + offset_y;
            let wx2 = line[2] + offset_x;
            let wy2 = line[3] + offset_y;
            let clipped = clip_segment_rect(wx1, wy1, wx2, wy2, bed_world);
            let partial = match clipped {
                None => true,
                Some(c) => {
                    (c[0] - wx1).abs() > 1e-6
                        || (c[1] - wy1).abs() > 1e-6
                        || (c[2] - wx2).abs() > 1e-6
                        || (c[3] - wy2).abs() > 1e-6
                }
            };
            if partial {
                let stroke = egui::Stroke::new(width, outside_area_color());
                clip.line_segment(
                    [
                        to_screen((wx1 as f32, wy1 as f32)),
                        to_screen((wx2 as f32, wy2 as f32)),
                    ],
                    stroke,
                );
            }
            if let Some(c) = clipped {
                let a = to_screen((c[0] as f32, c[1] as f32));
                let b = to_screen((c[2] as f32, c[3] as f32));
                if halo {
                    let halo_stroke = egui::Stroke::new(
                        width + 5.0,
                        egui::Color32::from_rgba_unmultiplied(245, 190, 20, 180),
                    );
                    clip.line_segment([a, b], halo_stroke);
                }
                clip.line_segment([a, b], egui::Stroke::new(width, color));
            }
        };
        if !job.parts.is_empty() && job.parts.len() == self.part_profiles.len() {
            for (index, part) in job.parts.iter().enumerate() {
                let profile = &PROFILES[self.part_profiles[index]];
                let visible = match profile.kind {
                    ProfileKind::Delineado => self.view_engrave,
                    ProfileKind::Corte => self.view_cut,
                    ProfileKind::Grabado => self.view_raster,
                };
                if !visible {
                    continue;
                }
                let width = match profile.kind {
                    ProfileKind::Corte => stroke_width * 1.3,
                    _ => stroke_width,
                };
                let selected = self.selected_part == Some(index);
                let color = egui::Color32::from_rgb(
                    profile.color[0],
                    profile.color[1],
                    profile.color[2],
                );
                for line in &part.lines {
                    paint_line(*line, color, width, selected);
                }
            }
        } else {
            if self.view_engrave {
                for line in &job.engrave_lines {
                    paint_line(
                        *line,
                        egui::Color32::from_rgb(0x15, 0x5e, 0xc2),
                        stroke_width,
                        false,
                    );
                }
            }
            if self.view_cut {
                for line in &job.cut_lines {
                    paint_line(
                        *line,
                        egui::Color32::from_rgb(0xe1, 0x1d, 0x1d),
                        stroke_width * 1.3,
                        false,
                    );
                }
            }
        }

        clip.rect_stroke(
            page_rect,
            0.0,
            egui::Stroke::new(1.0, egui::Color32::from_gray(51)),
            egui::StrokeKind::Outside,
        );
        // Design origin square handle matching HTML `.design-handle`.
        clip.rect_filled(
            egui::Rect::from_center_size(page_min, egui::vec2(9.0, 9.0)),
            0.0,
            egui::Color32::from_gray(17),
        );

        // Red crosshair at the laser head position: design origin plus the
        // temporary offset set by the corner/center buttons.
        let (off_x, off_y) = head_marker_offset_mm(
            self.settings.home_ur,
            self.head_offset_mils,
            page_w,
        );
        let head = to_screen((sx + off_x, sy + off_y));
        self.paint_laser_cross(&clip, clip_rect, head);

        self.draw_time_hud(ui, &painter, canvas);
    }

    /// Time estimates in the bottom-right corner of the canvas, like the HUD
    /// of K40 Whisperer.
    fn draw_time_hud(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, canvas: egui::Rect) {
        if !self.show_time {
            return;
        }
        let font = egui::FontId::proportional(13.0);
        let mut y = canvas.bottom() - 8.0;
        let right = canvas.right() - 8.0;
        let mut calc_rect: Option<egui::Rect> = None;
        if self.gcode.is_some() {
            let t = self.times.gcode.unwrap_or(0.0);
            painter.text(
                egui::pos2(right, y),
                egui::Align2::RIGHT_BOTTOM,
                tr_fmt!("Gcode: {}", format_time(t)),
                font,
                TEXT_MAIN,
            );
        } else {
            painter.text(
                egui::pos2(right, y),
                egui::Align2::RIGHT_BOTTOM,
                tr_fmt!("Corte vectorial: {}", format_time(self.times.cut)),
                font.clone(),
                RED,
            );
            y -= 16.0;
            painter.text(
                egui::pos2(right, y),
                egui::Align2::RIGHT_BOTTOM,
                tr_fmt!("Grabado vectorial: {}", format_time(self.times.engrave)),
                font.clone(),
                BLUE,
            );
            y -= 16.0;
            match self.times.raster {
                Some(t) => {
                    painter.text(
                        egui::pos2(right, y),
                        egui::Align2::RIGHT_BOTTOM,
                        tr_fmt!("Grabado raster: {}", format_time(t)),
                        font,
                        TEXT_MAIN,
                    );
                }
                None => {
                    let has_raster = self.job.as_ref().is_some_and(|j| j.has_raster_content);
                    if has_raster {
                        calc_rect = Some(egui::Rect::from_min_size(
                            egui::pos2(right - 168.0, y - 24.0),
                            egui::vec2(168.0, 24.0),
                        ));
                    }
                }
            }
        }
        if let Some(rect) = calc_rect {
            if ui
                .put(rect, egui::Button::new(tr("Calcular tiempo de raster")))
                .clicked()
            {
                self.calc_raster_time();
            }
        }
    }

    /// Draws a G-code preview. The work area is fixed; dragging moves the design.
    fn canvas_gcode(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        painter: &egui::Painter,
        canvas: egui::Rect,
        clip_rect: egui::Rect,
    ) {
        let Some((minx, maxx, miny, maxy)) = self.gcode.as_ref().map(|g| {
            let (mut minx, mut maxx, mut miny, mut maxy) = (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            );
            for e in &g.ecoords {
                minx = minx.min(e.x);
                maxx = maxx.max(e.x);
                miny = miny.min(e.y);
                maxy = maxy.max(e.y);
            }
            (minx, maxx, miny, maxy)
        }) else {
            return;
        };
        if self.gcode.as_ref().is_some_and(|g| g.ecoords.is_empty()) {
            painter.text(
                canvas.center(),
                egui::Align2::CENTER_CENTER,
                                        tr("El G-code no tiene movimientos para el láser"),
                egui::FontId::proportional(15.0),
                TEXT_MUTED,
            );
            return;
        }
        let bx = (self.laser_area_x_mm / 25.4) as f32;
        let by = (self.laser_area_y_mm / 25.4) as f32;
        let design_w = (maxx - minx) as f32;
        let design_h = (maxy - miny) as f32;
        let design_w_mm = design_w * 25.4;
        if self.needs_fit {
            let (shift_x, shift_y) = self.design_shift_mm(design_w_mm);
            let (shift_x_in, shift_y_in) = (shift_x / 25.4, shift_y / 25.4);
            let (fit_w, fit_h, fit_x, fit_y) = if self.zoom_to_design {
                (
                    design_w.max(0.001),
                    design_h.max(0.001),
                    shift_x_in + design_w / 2.0,
                    -by + shift_y_in + design_h / 2.0,
                )
            } else {
                (bx.max(0.001), by.max(0.001), bx / 2.0, -by / 2.0)
            };
            self.fit_view(canvas, fit_w, fit_h, fit_x, fit_y);
        }
        self.zoom_pan_canvas(ui, response, canvas);
        self.drag_design(response);
        let (shift_x, shift_y) = self.design_shift_mm(design_w_mm);
        let (shift_x_in, shift_y_in) = (shift_x / 25.4, shift_y / 25.4);
        let to_screen = |p: (f32, f32)| -> egui::Pos2 {
            egui::pos2(
                canvas.center().x + (p.0 - self.center_mm.0) * self.zoom,
                canvas.center().y + (p.1 - self.center_mm.1) * self.zoom,
            )
        };
        let clip = painter.with_clip_rect(clip_rect);
        let bed_rect = egui::Rect::from_two_pos(
            to_screen((0.0, -by)),
            to_screen((bx, 0.0)),
        );
        clip.rect_filled(bed_rect, 0.0, BG_BED);
        clip.rect_stroke(
            bed_rect,
            0.0,
            egui::Stroke::new(1.0, BED_BORDER),
            egui::StrokeKind::Inside,
        );
        // The design's top-left corner starts at the bed top-left plus the drag
        // offset. G-code Y goes up, so the largest Y is the design top.
        let tx = shift_x_in - minx as f32;
        let ty = -by + shift_y_in + maxy as f32;
        let (off_x, off_y) = head_marker_offset_mm(
            self.settings.home_ur,
            self.head_offset_mils,
            design_w_mm,
        );
        let head = to_screen((
            shift_x_in + off_x / 25.4,
            -by + shift_y_in + off_y / 25.4,
        ));
        self.paint_laser_cross(&clip, clip_rect, head);
        if !self.view_gcode {
            return;
        }
        let Some(g) = self.gcode.as_ref() else {
            return;
        };
        let width = (self.zoom * 0.005).clamp(1.0, 2.5);
        let stroke = egui::Stroke::new(width, TEXT_MAIN);
        let bed_world = [0.0_f64, -(by as f64), bx as f64, 0.0];
        let paint = |x1: f64, y1: f64, x2: f64, y2: f64| {
            let wx1 = x1 + tx as f64;
            let wy1 = -y1 + ty as f64;
            let wx2 = x2 + tx as f64;
            let wy2 = -y2 + ty as f64;
            let closed = clip_segment_rect(wx1, wy1, wx2, wy2, bed_world);
            let partial = match closed {
                None => true,
                Some(c) => {
                    (c[0] - wx1).abs() > 1e-9
                        || (c[1] - wy1).abs() > 1e-9
                        || (c[2] - wx2).abs() > 1e-9
                        || (c[3] - wy2).abs() > 1e-9
                }
            };
            if partial {
                let gray = egui::Stroke::new(width, outside_area_color());
                clip.line_segment(
                    [
                        to_screen((wx1 as f32, wy1 as f32)),
                        to_screen((wx2 as f32, wy2 as f32)),
                    ],
                    gray,
                );
            }
            if let Some(c) = closed {
                let a = to_screen((c[0] as f32, c[1] as f32));
                let b = to_screen((c[2] as f32, c[3] as f32));
                clip.line_segment([a, b], stroke);
            }
        };
        let pts = &g.ecoords;
        for i in 1..pts.len() {
            if pts[i].loop_id != pts[i - 1].loop_id {
                continue;
            }
            paint(
                pts[i - 1].x,
                pts[i - 1].y,
                pts[i].x,
                pts[i].y,
            );
        }
    }

    /// Draws the cut (red) and engrave (blue) lines of a DXF file. The work
    /// area is fixed; dragging moves the design inside it.
    fn canvas_dxf(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        painter: &egui::Painter,
        canvas: egui::Rect,
        clip_rect: egui::Rect,
    ) {
        let Some((has_lines, k, minx, maxx, miny, maxy)) = self.dxf.as_ref().map(|dxf| {
            let k = dxf.scale * 25.4;
            let (mut minx, mut maxx, mut miny, mut maxy) = (
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
            );
            for line in dxf.cut_lines.iter().chain(dxf.engrave_lines.iter()) {
                for (x, y) in [(line[0], line[1]), (line[2], line[3])] {
                    let px = (x * k) as f32;
                    let py = (-y * k) as f32;
                    minx = minx.min(px);
                    maxx = maxx.max(px);
                    miny = miny.min(py);
                    maxy = maxy.max(py);
                }
            }
            (
                !dxf.cut_lines.is_empty() || !dxf.engrave_lines.is_empty(),
                k,
                minx,
                maxx,
                miny,
                maxy,
            )
        }) else {
            return;
        };
        if !has_lines {
            painter.text(
                canvas.center(),
                egui::Align2::CENTER_CENTER,
                tr("El DXF no tiene líneas para el láser"),
                egui::FontId::proportional(15.0),
                TEXT_MUTED,
            );
            return;
        }
        let area_w = (self.laser_area_x_mm as f32).max(1.0);
        let area_h = (self.laser_area_y_mm as f32).max(1.0);
        let design_w = (maxx - minx).max(0.001);
        let design_h = (maxy - miny).max(0.001);
        if self.needs_fit {
            let (shift_x, shift_y) = self.design_shift_mm(design_w);
            let (fit_w, fit_h, fit_x, fit_y) = if self.zoom_to_design {
                (
                    design_w,
                    design_h,
                    shift_x + design_w / 2.0,
                    -area_h + shift_y + design_h / 2.0,
                )
            } else {
                (area_w, area_h, area_w / 2.0, -area_h / 2.0)
            };
            self.fit_view(canvas, fit_w, fit_h, fit_x, fit_y);
        }
        self.zoom_pan_canvas(ui, response, canvas);
        self.drag_design(response);
        let (shift_x, shift_y) = self.design_shift_mm(design_w);
        let tx = shift_x - minx;
        let ty = -area_h + shift_y - miny;
        let to_screen = |p: (f32, f32)| -> egui::Pos2 {
            egui::pos2(
                canvas.center().x + (p.0 - self.center_mm.0) * self.zoom,
                canvas.center().y + (p.1 - self.center_mm.1) * self.zoom,
            )
        };
        let clip = painter.with_clip_rect(clip_rect);
        let bed_rect = egui::Rect::from_two_pos(
            to_screen((0.0, -area_h)),
            to_screen((area_w, 0.0)),
        );
        clip.rect_filled(bed_rect, 0.0, BG_BED);
        clip.rect_stroke(
            bed_rect,
            0.0,
            egui::Stroke::new(1.0, BED_BORDER),
            egui::StrokeKind::Inside,
        );
        let (off_x, off_y) = head_marker_offset_mm(
            self.settings.home_ur,
            self.head_offset_mils,
            design_w,
        );
        let head = to_screen((shift_x + off_x, -area_h + shift_y + off_y));
        self.paint_laser_cross(&clip, clip_rect, head);
        let Some(dxf) = self.dxf.as_ref() else {
            return;
        };
        let stroke_width = (self.zoom * 0.15).clamp(1.0, 3.0);
        let bed_world = [0.0_f64, -(area_h as f64), area_w as f64, 0.0];
        let paint_line = |line: [f64; 4], color: egui::Color32, width: f32| {
            let world = |x: f64, y: f64| -> (f64, f64) {
                (
                    x * k as f64 + tx as f64,
                    -y * k as f64 + ty as f64,
                )
            };
            let (wx1, wy1) = world(line[0], line[1]);
            let (wx2, wy2) = world(line[2], line[3]);
            let clipped = clip_segment_rect(wx1, wy1, wx2, wy2, bed_world);
            let partial = match clipped {
                None => true,
                Some(c) => {
                    (c[0] - wx1).abs() > 1e-6
                        || (c[1] - wy1).abs() > 1e-6
                        || (c[2] - wx2).abs() > 1e-6
                        || (c[3] - wy2).abs() > 1e-6
                }
            };
            if partial {
                let gray = egui::Stroke::new(width, outside_area_color());
                clip.line_segment(
                    [
                        to_screen((wx1 as f32, wy1 as f32)),
                        to_screen((wx2 as f32, wy2 as f32)),
                    ],
                    gray,
                );
            }
            if let Some(c) = clipped {
                let a = to_screen((c[0] as f32, c[1] as f32));
                let b = to_screen((c[2] as f32, c[3] as f32));
                clip.line_segment([a, b], egui::Stroke::new(width, color));
            }
        };
        if self.view_engrave {
            for line in &dxf.engrave_lines {
                paint_line(
                    *line,
                    egui::Color32::from_rgb(0x15, 0x5e, 0xc2),
                    stroke_width,
                );
            }
        }
        if self.view_cut {
            for line in &dxf.cut_lines {
                paint_line(
                    *line,
                    egui::Color32::from_rgb(0xe1, 0x1d, 0x1d),
                    stroke_width * 1.3,
                );
            }
        }
    }

    /// Red crosshair at the laser head position, shared by all views.
    fn paint_laser_cross(&self, clip: &egui::Painter, clip_rect: egui::Rect, head: egui::Pos2) {
        if !clip_rect.contains(head) {
            return;
        }
        let col = egui::Color32::from_rgba_unmultiplied(217, 45, 32, 195);
        let stroke = egui::Stroke::new(1.5, col);
        clip.line_segment(
            [
                egui::pos2(head.x - 7.0, head.y),
                egui::pos2(head.x + 7.0, head.y),
            ],
            stroke,
        );
        clip.line_segment(
            [
                egui::pos2(head.x, head.y - 7.0),
                egui::pos2(head.x, head.y + 7.0),
            ],
            stroke,
        );
    }

    /// Opens the simulation window and rebuilds its path on the next frame.
    fn open_simulation(&mut self) {
        self.sim.show = true;
        self.sim.dirty = true;
        self.sim.playing = false;
        self.sim.time = 0.0;
        self.sim.last_tick = None;
    }

    /// Builds the timed simulation path of the loaded design in bed mm.
    fn build_sim_job(&self) -> Result<SimJob, K40Error> {
        let area_w = self.laser_area_x_mm as f32;
        let area_h = self.laser_area_y_mm as f32;
        let (builder, page_rect_mm) = if let Some(job) = self.job.as_ref() {
            let data = self
                .svg_data
                .as_ref()
                .ok_or_else(|| K40Error::msg(tr("No hay diseño cargado.")))?;
            let mut clipped = job.clone();
            clipped.clip_rect_mm = self.svg_clip_rect(job.width_mm, job.height_mm);
            let page_w = job.width_mm as f32;
            let page_h = job.height_mm as f32;
            let (sx, sy) = self.design_shift_mm(page_w);
            let height_mm = job.height_mm as f32;
            let mut b = SimBuilder::new((sx, sy));
            let to_bed = |e: &ECoord| -> (f32, f32) {
                (
                    e.x as f32 * 25.4 + sx,
                    height_mm - e.y as f32 * 25.4 + sy,
                )
            };
            // Raster image content: one burn line between the dark extents of
            // each scan line (hull_points), in scan order.
            if job.has_raster_content {
                let step = raster_step_mils(self.settings.raster_step_in);
                if step >= 1.0 {
                    if let Ok(image) = raster_for_job(data, &clipped, &self.settings) {
                        if let Ok(raster) = raster_ecoords(
                            &image,
                            self.settings.raster_dpi,
                            step,
                            false,
                        ) {
                            let img_h_in = image.height as f64 / self.settings.raster_dpi;
                            let feed = self.settings.raster_feed;
                            for _ in 0..self.settings.raster_passes.max(1) {
                                for pair in raster.hull_points.chunks_exact(2) {
                                    let a = (
                                        pair[0][0] as f32 * 25.4 + sx,
                                        (img_h_in - pair[0][1]) as f32 * 25.4 + sy,
                                    );
                                    let p = (
                                        pair[1][0] as f32 * 25.4 + sx,
                                        (img_h_in - pair[1][1]) as f32 * 25.4 + sy,
                                    );
                                    b.burn(a, p, SimKind::Raster, feed);
                                }
                            }
                        }
                    }
                }
            }
            // Vector raster engrave lines (Grabado profile).
            let mut raster = make_ecoords(
                &svg_lines_y_up(&clipped.raster_lines, &clipped),
                1.0 / 25.4,
            );
            if self.settings.inside_first && !raster.is_empty() {
                raster = optimize_paths(&raster, false);
            }
            b.add_ecoords(
                &raster,
                &to_bed,
                SimKind::Raster,
                self.settings.raster_feed,
                self.settings.raster_passes,
            );
            // Vector engrave lines.
            let mut engrave = make_ecoords(
                &svg_lines_y_up(&clipped.engrave_lines, &clipped),
                1.0 / 25.4,
            );
            if self.settings.inside_first && !engrave.is_empty() {
                engrave = optimize_paths(&engrave, false);
            }
            b.add_ecoords(
                &engrave,
                &to_bed,
                SimKind::Engrave,
                self.settings.engrave_feed,
                self.settings.engrave_passes,
            );
            // Vector cut lines.
            let mut cut = make_ecoords(
                &svg_lines_y_up(&clipped.cut_lines, &clipped),
                1.0 / 25.4,
            );
            if self.settings.inside_first && !cut.is_empty() {
                cut = optimize_paths(&cut, true);
            }
            b.add_ecoords(
                &cut,
                &to_bed,
                SimKind::Cut,
                self.settings.cut_feed,
                self.settings.cut_passes,
            );
            (b, Some([sx, sy, page_w, page_h]))
        } else if let Some(dxf) = self.dxf.as_ref() {
            let k = dxf.scale * 25.4;
            let (mut minx, mut maxx, mut miny, mut maxy) = (
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
            );
            for line in dxf.cut_lines.iter().chain(dxf.engrave_lines.iter()) {
                for (x, y) in [(line[0], line[1]), (line[2], line[3])] {
                    let px = (x * k) as f32;
                    let py = (-y * k) as f32;
                    minx = minx.min(px);
                    maxx = maxx.max(px);
                    miny = miny.min(py);
                    maxy = maxy.max(py);
                }
            }
            if !minx.is_finite() {
                return Err(K40Error::msg(tr("No hay recorrido para simular.")));
            }
            let design_w = (maxx - minx).max(0.001);
            let design_h = (maxy - miny).max(0.001);
            let (sx, sy) = self.design_shift_mm(design_w);
            let tx = sx - minx;
            let ty = sy - miny;
            let mut b = SimBuilder::new((sx, sy));
            let to_bed = |e: &ECoord| -> (f32, f32) {
                (e.x as f32 * 25.4 + tx, -(e.y as f32 * 25.4) + ty)
            };
            let (cut_lines, engrave_lines) = match self.dxf_clip_rect(dxf) {
                Some(rect) => (
                    clip_lines_to_rect(&dxf.cut_lines, rect),
                    clip_lines_to_rect(&dxf.engrave_lines, rect),
                ),
                None => (dxf.cut_lines.clone(), dxf.engrave_lines.clone()),
            };
            let mut engrave = make_ecoords(&engrave_lines, dxf.scale);
            if self.settings.inside_first && !engrave.is_empty() {
                engrave = optimize_paths(&engrave, false);
            }
            b.add_ecoords(
                &engrave,
                &to_bed,
                SimKind::Engrave,
                self.settings.engrave_feed,
                self.settings.engrave_passes,
            );
            let mut cut = make_ecoords(&cut_lines, dxf.scale);
            if self.settings.inside_first && !cut.is_empty() {
                cut = optimize_paths(&cut, true);
            }
            b.add_ecoords(
                &cut,
                &to_bed,
                SimKind::Cut,
                self.settings.cut_feed,
                self.settings.cut_passes,
            );
            (b, Some([sx, sy, design_w, design_h]))
        } else if let Some(g) = self.gcode.as_ref() {
            let (minx, maxx, miny, maxy) = gcode_point_bounds(&g.ecoords);
            if !minx.is_finite() {
                return Err(K40Error::msg(tr("No hay recorrido para simular.")));
            }
            let design_w = ((maxx - minx) * 25.4) as f32;
            let design_h = ((maxy - miny) * 25.4) as f32;
            let (sx, sy) = self.design_shift_mm(design_w);
            let mut b = SimBuilder::new((sx, sy));
            let to_bed = |e: &ECoord| -> (f32, f32) {
                (
                    ((e.x - minx) * 25.4) as f32 + sx,
                    ((maxy - e.y) * 25.4) as f32 + sy,
                )
            };
            let points = match self.gcode_clip_rect(g) {
                Some(rect) => clip_gcode_ecoords(&g.ecoords, rect),
                None => g.ecoords.clone(),
            };
            b.add_gcode(&points, &to_bed, self.settings.gcode_passes);
            (b, Some([sx, sy, design_w.max(0.001), design_h.max(0.001)]))
        } else {
            return Err(K40Error::msg(tr("No hay diseño cargado.")));
        };
        if builder.segs.is_empty() {
            return Err(K40Error::msg(tr("No hay recorrido para simular.")));
        }
        Ok(SimJob {
            segs: builder.segs,
            total: builder.t,
            area_w,
            area_h,
            page_rect_mm,
        })
    }

    /// Window with the animated preview of the job and its options.
    fn simulation_window(&mut self, ctx: &egui::Context) {
        if !self.sim.show {
            return;
        }
        if self.sim.dirty {
            self.sim.job = None;
            self.sim.error = None;
            match self.build_sim_job() {
                Ok(job) => {
                    self.sim.job = Some(job);
                    self.sim.time = 0.0;
                    self.sim.playing = false;
                    self.sim.last_tick = None;
                }
                Err(e) => self.sim.error = Some(e.to_string()),
            }
            self.sim.dirty = false;
        }
        let total = self.sim.job.as_ref().map(|j| j.total).unwrap_or(0.0);
        if self.sim.playing && total > 0.0 {
            let now = Instant::now();
            let dt = self
                .sim
                .last_tick
                .map(|t| (now - t).as_secs_f64().clamp(0.0, 0.1))
                .unwrap_or(0.0);
            self.sim.last_tick = Some(now);
            self.sim.time = (self.sim.time + dt * self.sim.speed).min(total);
            if self.sim.time >= total {
                self.sim.playing = false;
            }
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if !self.sim.playing {
            self.sim.last_tick = None;
        }
        let mut open = true;
        let sim = &mut self.sim;
        let preview = self.preview.as_ref();
        let max_h = (ctx.content_rect().height() - 80.0).max(280.0);
        egui::Window::new(tr("Simulación"))
            .open(&mut open)
            .resizable(true)
            .collapsible(false)
            .default_size([760.0, 620.0])
            .min_size([520.0, 420.0])
            .max_height(max_h)
            .vscroll(true)
            .show(ctx, |ui| {
                if let Some(err) = sim.error.as_ref() {
                    ui.centered_and_justified(|ui| {
                        ui.label(egui::RichText::new(err.clone()).color(TEXT_MUTED));
                    });
                    return;
                }
                let Some(job) = sim.job.as_ref() else {
                    ui.label(tr("No hay recorrido para simular."));
                    return;
                };
                let total = job.total;
                ui.horizontal(|ui| {
                    let play_text = if sim.playing {
                        tr("Pausar")
                    } else {
                        tr("Reproducir")
                    };
                    if ui.button(play_text).clicked() {
                        if sim.playing {
                            sim.playing = false;
                            sim.last_tick = None;
                        } else {
                            if total > 0.0 && sim.time >= total {
                                sim.time = 0.0;
                            }
                            sim.playing = true;
                            sim.last_tick = Some(Instant::now());
                        }
                    }
                    if ui.button(tr("Reiniciar")).clicked() {
                        sim.time = 0.0;
                        sim.playing = false;
                        sim.last_tick = None;
                    }
                    ui.separator();
                    ui.label(tr("Velocidad"));
                    ui.add(
                        egui::Slider::new(&mut sim.speed, 1.0..=100.0)
                            .logarithmic(true)
                            .suffix("x"),
                    );
                });
                ui.horizontal(|ui| {
                    styled_checkbox(ui, &mut sim.show_travel, tr("Mostrar recorrido"), 13.0);
                    styled_checkbox(ui, &mut sim.show_path, tr("Mostrar trazado"), 13.0);
                    styled_checkbox(ui, &mut sim.show_image, tr("Mostrar imagen"), 13.0);
                });
                if total > 0.0 {
                    let mut t = sim.time;
                    if ui
                        .add(
                            egui::Slider::new(&mut t, 0.0..=total)
                                .show_value(false),
                        )
                        .changed()
                    {
                        sim.time = t;
                        sim.last_tick = Some(Instant::now());
                    }
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{} / {}",
                            format_time(sim.time),
                            format_time(total)
                        ));
                        ui.separator();
                        let kind = job.activity_at(sim.time);
                        ui.label(tr_fmt!("Ahora: {}", kind.label()));
                    });
                }
                ui.separator();
                if let Some(head) = draw_sim_canvas(
                    ui,
                    job,
                    sim.time,
                    sim.show_travel,
                    sim.show_path,
                    sim.show_image,
                    preview,
                ) {
                    ui.label(tr_fmt!(
                        "Cabezal: X={} mm Y={} mm",
                        format!("{:.1}", head.0),
                        format!("{:.1}", head.1)
                    ));
                }
            });
        self.sim.show = open;
        if !open {
            self.sim.playing = false;
            self.sim.last_tick = None;
        }
    }

    fn general_window(&mut self, ctx: &egui::Context) {
        if !self.show_general {
            return;
        }
        if self.general_baseline.is_none() {
            self.general_baseline = Some(self.snapshot_settings());
        }
        let mut open = true;
        let mut close = false;
        let max_h = (ctx.content_rect().height() - 80.0).max(280.0);
        egui::Window::new(tr("Ajustes generales"))
            .open(&mut open)
            .resizable(false)
            .default_size([340.0, max_h])
            .collapsible(false)
            .show(ctx, |ui| {
            window_scroll(ui, "general_scroll", (max_h - 96.0).max(160.0), |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                egui::Grid::new("general_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(tr("Unidades"));
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.units_mm, true, "mm");
                            ui.radio_value(&mut self.units_mm, false, "inch");
                        });
                        ui.end_row();

                        ui.label(tr("Idioma"));
                        let before_lang = self.language.clone();
                        egui::ComboBox::from_id_salt("language")
                            .selected_text(if self.language == "en" {
                                "English"
                            } else {
                                "Español"
                            })
                            .show_ui(ui, |ui| {
                                popup_menu_style(ui.style_mut());
                                scrollable_menu(ui, |ui| {
                                    ui.selectable_value(&mut self.language, "es".to_string(), "Español");
                                    ui.selectable_value(&mut self.language, "en".to_string(), "English");
                                });
                            });
                        if self.language != before_lang {
                            k40_i18n::set_language(Language::from_code(&self.language));
                            self.times_dirty = true;
                        }
                        ui.end_row();

                        ui.label(tr("Ir a inicio al inicializar"));
                        styled_checkbox(ui, &mut self.init_home, "", 13.0);
                        ui.end_row();

                        ui.label(tr("Ir a inicio en esquina superior derecha"));
                        styled_checkbox(ui, &mut self.settings.home_ur, "", 13.0);
                        ui.end_row();

                        ui.label(tr("Preprocesar datos CRC"));
                        styled_checkbox(ui, &mut self.preprocess_crc, "", 13.0);
                        ui.end_row();

                        ui.label(tr("Esperar a que termine el láser"));
                        styled_checkbox(ui, &mut self.wait_for_laser, "", 13.0);
                        ui.end_row();

                        ui.label(tr("Reducir uso de memoria"));
                        let mem = styled_checkbox(ui, &mut self.reduced_mem, "", 13.0);
                        if mem.changed() && self.reduced_mem {
                            self.settings.halftone_dpi = match self.settings.halftone_dpi as u32 {
                                1000 | 333 => 500.0,
                                200 => 250.0,
                                143 => 167.0,
                                _ => self.settings.halftone_dpi,
                            };
                        }
                        ui.end_row();
                    });
                ui.separator();
                ui.label(tr("Carpeta predeterminada para abrir diseños"));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.default_open_dir)
                            .desired_width(260.0)
                            .hint_text(tr("Ruta de la carpeta")),
                    );
                    if ui.button(tr("Elegir carpeta…")).clicked() {
                        let mut dialog = rfd::FileDialog::new();
                        if let Some(dir) = self.default_open_dir_path() {
                            dialog = dialog.set_directory(dir);
                        }
                        if let Some(dir) = dialog.pick_folder() {
                            self.default_open_dir = dir.display().to_string();
                            self.save_general_settings();
                        }
                    }
                    if ui
                        .add_enabled(
                            !self.default_open_dir.trim().is_empty(),
                            egui::Button::new(tr("Quitar")),
                        )
                        .clicked()
                    {
                        self.default_open_dir.clear();
                        self.save_general_settings();
                    }
                });
                if !self.default_open_dir.trim().is_empty()
                    && !PathBuf::from(self.default_open_dir.trim()).is_dir()
                {
                    ui.label(
                        egui::RichText::new(tr("La carpeta no existe."))
                            .size(11.0)
                            .color(AMBER),
                    );
                }
                ui.separator();
                ui.label(
                    egui::RichText::new(tr("Integración con TraceDraw"))
                        .strong()
                        .color(TEXT_MAIN)
                        .size(13.5),
                );
                ui.horizontal_wrapped(|ui| {
                    if styled_checkbox(
                        ui,
                        &mut self.tracedraw_enabled,
                        tr("Recibir trabajos de TraceDraw"),
                        13.0,
                    )
                    .changed()
                    {
                        self.save_general_settings();
                    }
                    if styled_checkbox(
                        ui,
                        &mut self.tracedraw_auto_send,
                        tr("Enviar al láser automáticamente"),
                        13.0,
                    )
                    .changed()
                    {
                        self.save_general_settings();
                    }
                });
                let default_dir = default_spool_dir()
                    .map(|dir| dir.display().to_string())
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.tracedraw_dir)
                            .desired_width(260.0)
                            .hint_text(if default_dir.is_empty() {
                                tr("Carpeta de intercambio")
                            } else {
                                default_dir.as_str()
                            }),
                    );
                    if ui.button(tr("Elegir carpeta…")).clicked() {
                        let mut dialog = rfd::FileDialog::new();
                        if let Some(dir) = self.tracedraw_dir_path() {
                            if dir.is_dir() {
                                dialog = dialog.set_directory(dir);
                            }
                        }
                        if let Some(dir) = dialog.pick_folder() {
                            self.tracedraw_dir = dir.display().to_string();
                            self.save_general_settings();
                        }
                    }
                    if ui
                        .add_enabled(
                            !self.tracedraw_dir.trim().is_empty(),
                            egui::Button::new(tr("Quitar")),
                        )
                        .clicked()
                    {
                        self.tracedraw_dir.clear();
                        self.save_general_settings();
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .button(tr("Generar plugin para TraceDraw…"))
                        .clicked()
                    {
                        self.save_tracedraw_plugin();
                    }
                    let current_dir = self
                        .tracedraw_dir_path()
                        .map(|dir| dir.display().to_string())
                        .unwrap_or_default();
                    if ui
                        .add_enabled(
                            !current_dir.is_empty(),
                            egui::Button::new(tr("Copiar ruta")),
                        )
                        .clicked()
                    {
                        ctx.copy_text(current_dir.clone());
                        self.set_message(
                            tr_fmt!("Ruta copiada: {}", current_dir),
                            StatusKind::Normal,
                        );
                    }
                });
                ui.label(
                    egui::RichText::new(tr(
                        "Genera el plugin con esta carpeta y en TraceDraw usa Tools > Plugins > Install Plugin… con el archivo generado.",
                    ))
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
                if self.tracedraw_enabled {
                    match self.tracedraw_watch.as_ref() {
                        Some(watcher) => {
                            ui.label(
                                egui::RichText::new(tr_fmt!(
                                    "Escuchando: {}",
                                    watcher.dir().display()
                                ))
                                .size(11.0)
                                .color(TEXT_MUTED),
                            );
                        }
                        None => {
                            ui.label(
                                egui::RichText::new(tr("El vigilante no está activo."))
                                    .size(11.0)
                                    .color(AMBER),
                            );
                        }
                    }
                }
                ui.separator();
                ui.label(tr("Después de terminar el trabajo:"));
                ui.horizontal_wrapped(|ui| {
                    styled_checkbox(ui, &mut self.post_home, tr("Desbloquear riel"), 13.0);
                    styled_checkbox(ui, &mut self.post_beep, tr("Sonido"), 13.0);
                    styled_checkbox(ui, &mut self.post_disp, tr("Informe"), 13.0);
                    styled_checkbox(ui, &mut self.post_exec, tr("Ejecutar archivo por lotes"), 13.0);
                });
                ui.add_enabled_ui(self.post_exec, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.batch_path)
                            .desired_width(330.0)
                            .hint_text(tr("Ruta del archivo por lotes")),
                    );
                });
                ui.separator();
                egui::Grid::new("general_machine_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(tr("Nombre de placa"));
                        egui::ComboBox::from_id_salt("board")
                            .selected_text(self.settings.board_name.clone())
                            .show_ui(ui, |ui| {
                                popup_menu_style(ui.style_mut());
                                scrollable_menu(ui, |ui| {
                                    for board in BOARDS {
                                        ui.selectable_value(
                                            &mut self.settings.board_name,
                                            board.to_string(),
                                            board,
                                        );
                                    }
                                });
                            });
                        ui.end_row();

                        ui.label(tr("Ancho del área láser"));
                        ui.horizontal(|ui| {
                            unit_entry(
                                ui,
                                &mut self.laser_area_x_mm,
                                self.units_mm,
                                BG_WINDOW,
                                76.0,
                                28.0,
                                1.0,
                                1.0..=1000.0,
                            );
                            ui.label(length_unit_label(self.units_mm));
                        });
                        ui.end_row();

                        ui.label(tr("Alto del área láser"));
                        ui.horizontal(|ui| {
                            unit_entry(
                                ui,
                                &mut self.laser_area_y_mm,
                                self.units_mm,
                                BG_WINDOW,
                                76.0,
                                28.0,
                                1.0,
                                1.0..=1000.0,
                            );
                            ui.label(length_unit_label(self.units_mm));
                        });
                        ui.end_row();

                        ui.label(tr("Factor de escala X"));
                        pill_drag_f64(
                            ui,
                            &mut self.settings.laser_x_scale,
                            76.0,
                            28.0,
                            BG_WINDOW,
                            TEXT_MAIN,
                            0.01,
                            0.01..=100.0,
                            2,
                            3,
                        );
                        ui.end_row();

                        ui.label(tr("Factor de escala Y"));
                        pill_drag_f64(
                            ui,
                            &mut self.settings.laser_y_scale,
                            76.0,
                            28.0,
                            BG_WINDOW,
                            TEXT_MAIN,
                            0.01,
                            0.01..=100.0,
                            2,
                            3,
                        );
                        ui.end_row();
                    });
                ui.separator();
                ui.label(
                    egui::RichText::new(tr("Opciones de Laser-M3"))
                        .strong()
                        .color(TEXT_MAIN)
                        .size(13.5),
                );
                let is_m3 = self.is_m3();
                ui.add_enabled_ui(is_m3, |ui| {
                    egui::Grid::new("general_m3_grid")
                        .num_columns(2)
                        .spacing([14.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(tr("PWM de hardware (M3)"));
                            styled_checkbox(ui, &mut self.settings.pwm_hardware, "", 13.0);
                            ui.end_row();

                            ui.label(tr("Usar potencia en códigos de velocidad (Wxxx)"));
                            styled_checkbox(ui, &mut self.settings.pwm_speedcode, "", 13.0);
                            ui.end_row();

                            ui.label(tr("Mostrar ajustes de potencia"));
                            styled_checkbox(ui, &mut self.settings.show_power, "", 13.0);
                            ui.end_row();

                            ui.label(tr("Mostrar botón de disparo de prueba"));
                            styled_checkbox(ui, &mut self.settings.show_test, "", 13.0);
                            ui.end_row();

                            ui.label(tr("Potencia máxima (%)"));
                            ui.horizontal(|ui| {
                                pill_drag_f64(
                                    ui,
                                    &mut self.settings.max_power,
                                    76.0,
                                    28.0,
                                    BG_WINDOW,
                                    TEXT_MAIN,
                                    1.0,
                                    0.0..=100.0,
                                    0,
                                    1,
                                );
                                ui.label(
                                    egui::RichText::new(tr("(demasiado alta puede dañar el tubo láser)"))
                                        .size(11.0)
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.end_row();
                        });
                    if self.settings.pwm_hardware {
                        ui.label(
                            egui::RichText::new(tr(
                                "Solo M3 con firmware 2024.01.18g o posterior. Las M3 anteriores son M2+.",
                            ))
                            .size(11.0)
                            .color(AMBER),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(tr(
                                "Solo M3 con firmware 2024.01.18g o posterior. Las M3 anteriores son M2+.",
                            ))
                            .size(11.0)
                            .color(TEXT_MUTED),
                        );
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(tr("Archivo de configuración"));
                    let row_w = ui.available_width();
                    ui.allocate_ui_with_layout(
                        egui::vec2(row_w, 30.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if pill_button(
                                ui,
                                88.0,
                                30.0,
                                15.0,
                                BtnKind::Light,
                                Icon::None,
                                tr("Guardar"),
                                12.5,
                            ) {
                                self.save_general_settings();
                            }
                        },
                    );
                });
                ui.separator();
                let row_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(row_w, 32.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if pill_button(
                            ui,
                            88.0,
                            32.0,
                            16.0,
                            BtnKind::Dark,
                            Icon::None,
                            tr("Cerrar"),
                            12.5,
                        ) {
                            close = true;
                        }
                    },
                );
            });
            });
        if open && !close {
            self.show_general = true;
        } else if self
            .general_baseline
            .as_ref()
            .is_some_and(|base| *base != self.snapshot_settings())
        {
            self.save_prompt = Some(SettingsKind::General);
            self.show_general = true;
        } else {
            self.show_general = false;
            self.general_baseline = None;
        }
    }

    fn raster_window(&mut self, ctx: &egui::Context) {
        if !self.show_raster {
            return;
        }
        if self.raster_baseline.is_none() {
            self.raster_baseline = Some(self.settings.clone());
        }
        let mut open = true;
        let mut close = false;
        let mut reset = false;
        let max_h = (ctx.content_rect().height() - 80.0).max(280.0);
        egui::Window::new(tr("Ajustes de raster"))
            .open(&mut open)
            .resizable(false)
            .default_size([340.0, max_h])
            .collapsible(false)
            .show(ctx, |ui| {
            window_scroll(ui, "raster_scroll", (max_h - 96.0).max(160.0), |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                egui::Grid::new("raster_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(tr("Paso de barrido"));
                        ui.horizontal(|ui| {
                            pill_drag_f64(
                                ui,
                                &mut self.settings.raster_step_in,
                                78.0,
                                28.0,
                                BG_WINDOW,
                                TEXT_MAIN,
                                0.0005,
                                0.001..=0.05,
                                4,
                                4,
                            );
                            ui.label("in");
                        });
                        ui.end_row();

                        ui.label(tr("Resolución"));
                        ui.horizontal(|ui| {
                            pill_drag_f64(
                                ui,
                                &mut self.settings.raster_dpi,
                                78.0,
                                28.0,
                                BG_WINDOW,
                                TEXT_MAIN,
                                10.0,
                                100.0..=1200.0,
                                0,
                                1,
                            );
                            ui.label("dpi");
                        });
                        ui.end_row();

                        ui.label(tr("Semitonos (dither)"));
                        styled_checkbox(ui, &mut self.settings.halftone, "", 13.0);
                        ui.end_row();

                        ui.label(tr("Resolución de semitonos"));
                        ui.horizontal(|ui| {
                            let current = format!("{}", self.settings.halftone_dpi as u32);
                            egui::ComboBox::from_id_salt("halftone_dpi")
                                .selected_text(current)
                                .show_ui(ui, |ui| {
                                    popup_menu_style(ui.style_mut());
                                    scrollable_menu(ui, |ui| {
                                        let choices: &[f64] = if self.reduced_mem {
                                            &[500.0, 250.0, 167.0, 125.0]
                                        } else {
                                            &[
                                                1000.0, 500.0, 333.0, 250.0, 200.0, 167.0, 143.0,
                                                125.0,
                                            ]
                                        };
                                        for &dpi in choices {
                                            ui.selectable_value(
                                                &mut self.settings.halftone_dpi,
                                                dpi,
                                                format!("{}", dpi as u32),
                                            );
                                        }
                                    });
                                });
                            ui.label("dpi");
                        });
                        ui.end_row();

                        ui.label(tr_fmt!(
                            "Pendiente, negro ({})",
                            format!("{:.1}", self.settings.bezier_m1)
                        ));
                        ui.add(
                            egui::Slider::new(&mut self.settings.bezier_m1, 1.0..=50.0)
                                .fixed_decimals(1)
                                .handle_shape(egui::style::HandleShape::Circle),
                        );
                        ui.end_row();

                        ui.label(tr_fmt!(
                            "Pendiente, blanco ({})",
                            format!("{:.2}", self.settings.bezier_m2)
                        ));
                        ui.add(
                            egui::Slider::new(&mut self.settings.bezier_m2, 0.0..=1.0)
                                .fixed_decimals(2)
                                .handle_shape(egui::style::HandleShape::Circle),
                        );
                        ui.end_row();

                        ui.label(tr_fmt!(
                            "Transición ({})",
                            format!("{:.1}", self.settings.bezier_weight)
                        ));
                        ui.add(
                            egui::Slider::new(&mut self.settings.bezier_weight, 0.0..=10.0)
                                .fixed_decimals(1)
                                .handle_shape(egui::style::HandleShape::Circle),
                        );
                        ui.end_row();
                    });
                // Tone curve of the halftone (`generate_bezier`).
                let (curve_x, curve_y) = k40_core::job::generate_bezier(
                    self.settings.bezier_m1,
                    self.settings.bezier_m2,
                    self.settings.bezier_weight,
                    64,
                );
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(220.0, 140.0), egui::Sense::hover());
                let painter = ui.painter_at(rect);
                painter.rect(
                    rect,
                    4.0,
                    egui::Color32::WHITE,
                    egui::Stroke::new(1.0, BORDER),
                    egui::StrokeKind::Inside,
                );
                painter.line_segment(
                    [rect.left_bottom(), rect.right_top()],
                    egui::Stroke::new(1.0, egui::Color32::from_gray(190)),
                );
                let points: Vec<egui::Pos2> = curve_x
                    .iter()
                    .zip(curve_y.iter())
                    .map(|(&x, &y)| {
                        egui::pos2(
                            rect.left() + (x / 255.0) as f32 * rect.width(),
                            rect.bottom() - (y / 255.0) as f32 * rect.height(),
                        )
                    })
                    .collect();
                if points.len() >= 2 {
                    painter.add(egui::Shape::line(
                        points,
                        egui::Stroke::new(2.0, TEXT_MAIN),
                    ));
                }
                styled_checkbox(
                    ui,
                    &mut self.settings.engrave_up,
                    tr("Grabar de abajo hacia arriba"),
                    13.0,
                );
                ui.separator();
                let row_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(row_w, 32.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if pill_button(
                            ui,
                            88.0,
                            32.0,
                            16.0,
                            BtnKind::Dark,
                            Icon::None,
                            tr("Cerrar"),
                            12.5,
                        ) {
                            close = true;
                        }
                        if pill_button(
                            ui,
                            88.0,
                            32.0,
                            16.0,
                            BtnKind::Light,
                            Icon::None,
                            tr("Guardar"),
                            12.5,
                        ) {
                            self.save_settings();
                            self.raster_baseline = Some(self.settings.clone());
                        }
                        if pill_button(
                            ui,
                            112.0,
                            32.0,
                            16.0,
                            BtnKind::Light,
                            Icon::Reload,
                            tr("Restablecer"),
                            12.5,
                        ) {
                            reset = true;
                        }
                    },
                );
            });
            });
        if reset {
            let defaults = JobSettings::default();
            self.settings.raster_step_in = defaults.raster_step_in;
            self.settings.raster_dpi = defaults.raster_dpi;
            self.settings.halftone = defaults.halftone;
            self.settings.halftone_dpi = defaults.halftone_dpi;
            self.settings.bezier_m1 = defaults.bezier_m1;
            self.settings.bezier_m2 = defaults.bezier_m2;
            self.settings.bezier_weight = defaults.bezier_weight;
            self.settings.engrave_up = defaults.engrave_up;
            self.raster_length = None;
            self.times_dirty = true;
        }
        if open && !close {
            self.show_raster = true;
        } else if self
            .raster_baseline
            .as_ref()
            .is_some_and(|base| raster_settings_differ(base, &self.settings))
        {
            self.save_prompt = Some(SettingsKind::Raster);
            self.show_raster = true;
        } else {
            self.show_raster = false;
            self.raster_baseline = None;
        }
    }

    fn rotary_window(&mut self, ctx: &egui::Context) {
        if !self.show_rotary {
            return;
        }
        if self.rotary_baseline.is_none() {
            self.rotary_baseline = Some(self.settings.clone());
        }
        let mut open = true;
        let mut close = false;
        let max_h = (ctx.content_rect().height() - 80.0).max(280.0);
        egui::Window::new(tr("Ajustes rotativos"))
            .open(&mut open)
            .resizable(false)
            .default_size([340.0, max_h])
            .collapsible(false)
            .show(ctx, |ui| {
            window_scroll(ui, "rotary_scroll", (max_h - 96.0).max(160.0), |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                egui::Grid::new("rotary_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(tr("Usar ajustes rotativos (eje Y)"));
                        styled_checkbox(ui, &mut self.settings.rotary, "", 13.0);
                        ui.end_row();

                        ui.label(tr("Factor de escala rotativo (eje Y)"));
                        pill_drag_f64(
                            ui,
                            &mut self.settings.rotary_scale,
                            78.0,
                            28.0,
                            BG_WINDOW,
                            TEXT_MAIN,
                            0.01,
                            0.01..=100.0,
                            2,
                            3,
                        );
                        ui.end_row();

                        ui.label(tr("Velocidad rápida (0 por defecto)"));
                        ui.horizontal(|ui| {
                            let factor = if self.units_mm { 1.0 } else { 25.4 / 60.0 };
                            let mut shown = self.settings.rotary_rapid_speed / factor;
                            let changed = pill_drag_f64(
                                ui,
                                &mut shown,
                                78.0,
                                28.0,
                                BG_WINDOW,
                                TEXT_MAIN,
                                0.5,
                                0.0..=240.0 / factor,
                                0,
                                1,
                            );
                            if changed {
                                self.settings.rotary_rapid_speed =
                                    py_round(shown * factor, 3);
                            }
                            ui.label(feed_unit_label(self.units_mm));
                        });
                        ui.end_row();
                    });
                ui.separator();
                let row_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(row_w, 32.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if pill_button(
                            ui,
                            88.0,
                            32.0,
                            16.0,
                            BtnKind::Dark,
                            Icon::None,
                            tr("Cerrar"),
                            12.5,
                        ) {
                            close = true;
                        }
                        if pill_button(
                            ui,
                            88.0,
                            32.0,
                            16.0,
                            BtnKind::Light,
                            Icon::None,
                            tr("Guardar"),
                            12.5,
                        ) {
                            self.save_settings();
                            self.rotary_baseline = Some(self.settings.clone());
                        }
                    },
                );
            });
            });
        if open && !close {
            self.show_rotary = true;
        } else if self
            .rotary_baseline
            .as_ref()
            .is_some_and(|base| rotary_settings_differ(base, &self.settings))
        {
            self.save_prompt = Some(SettingsKind::Rotary);
            self.show_rotary = true;
        } else {
            self.show_rotary = false;
            self.rotary_baseline = None;
        }
    }

    fn report_window(&mut self, ctx: &egui::Context) {
        let Some(text) = self.report_text.clone() else {
            return;
        };
        let mut close = false;
        let max_h = (ctx.content_rect().height() - 80.0).max(280.0);
        egui::Window::new(tr("Informe del trabajo"))
            .resizable(false)
            .default_size([340.0, max_h])
            .collapsible(false)
            .show(ctx, |ui| {
            window_scroll(ui, "report_scroll", (max_h - 96.0).max(160.0), |ui| {
                ui.label(text);
                ui.separator();
                let row_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(row_w, 32.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if pill_button(
                            ui,
                            88.0,
                            32.0,
                            16.0,
                            BtnKind::Dark,
                            Icon::None,
                            tr("Cerrar"),
                            12.5,
                        ) {
                            close = true;
                        }
                    },
                );
            });
            });
        if close {
            self.report_text = None;
        }
    }

    /// After Job Finishes: unlock rail, beep, batch file and report popup.
    fn finish_job(&mut self) {
        if self.post_home {
            self.unlock_rail();
        }
        if self.post_beep {
            beep();
        }
        let mut stdout = String::new();
        let mut stderr = String::new();
        if self.post_exec && !self.batch_path.trim().is_empty() {
            match std::process::Command::new(self.batch_path.trim()).output() {
                Ok(output) => {
                    stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                }
                Err(e) => {
                    stderr = tr_fmt!("No se pudo ejecutar el archivo por lotes: {}", e);
                }
            }
        }
        if self.post_disp || !stderr.is_empty() {
            let mut text = String::from(tr("Trabajo terminado."));
            if !stdout.is_empty() {
                text.push_str(&tr_fmt!("\n\nSalida del archivo por lotes:\n{}", stdout));
            }
            if !stderr.is_empty() {
                text.push_str(&tr_fmt!("\n\nErrores del archivo por lotes:\n{}", stderr));
            }
            self.report_text = Some(text);
        }
    }

    /// Herramientas > USB > Reiniciar USB.
    fn reset_usb(&mut self) {
        match k40_usb::reset_usb() {
            Ok(()) => self.set_message(tr("USB reiniciado."), StatusKind::Normal),
            Err(e) => self.set_message(tr_fmt!("Reiniciar USB: {}", e), StatusKind::Error),
        }
    }

    /// Herramientas > USB > Liberar USB. The device is opened only during each
    /// action, so no USB handle stays open between actions.
    fn release_usb(&mut self) {
        self.set_message(tr("USB liberado."), StatusKind::Normal);
    }

    /// Data for the boundary trace: raw vector ecoords, the dark extents of
    /// the raster scan lines and the design bounds, all in inches.
    fn trace_inputs(&self) -> Result<(Vec<Vec<ECoord>>, Vec<[f64; 2]>, [f64; 4]), K40Error> {
        if let Some(job) = self.job.as_ref() {
            let data = self
                .svg_data
                .as_ref()
                .ok_or_else(|| K40Error::msg(tr("No hay diseño SVG cargado.")))?;
            let mut clipped = job.clone();
            clipped.clip_rect_mm = self.svg_clip_rect(job.width_mm, job.height_mm);
            let cut = make_ecoords(&svg_lines_y_up(&clipped.cut_lines, &clipped), 1.0 / 25.4);
            let engrave =
                make_ecoords(&svg_lines_y_up(&clipped.engrave_lines, &clipped), 1.0 / 25.4);
            let mut hull: Vec<[f64; 2]> = Vec::new();
            if job.has_raster_content {
                let step = raster_step_mils(self.settings.raster_step_in);
                if step >= 1.0 {
                    let image = raster_for_job(data, &clipped, &self.settings)?;
                    let raster = raster_ecoords(&image, self.settings.raster_dpi, step, false)?;
                    hull = raster.hull_points;
                }
            }
            let design = if self.settings.input_csys && !job.has_raster_content {
                [0.0; 4]
            } else {
                [0.0, job.width_mm / 25.4, 0.0, job.height_mm / 25.4]
            };
            return Ok((vec![cut, engrave], hull, design));
        }
        if let Some(dxf) = self.dxf.as_ref() {
            let bounds_of = |lines: &[[f64; 4]]| -> [f64; 4] {
                let coords = make_ecoords(lines, dxf.scale);
                if coords.is_empty() {
                    return [1e10, -1e10, 1e10, -1e10];
                }
                let mut b = [
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                ];
                for c in &coords {
                    b[0] = b[0].min(c.x);
                    b[1] = b[1].max(c.x);
                    b[2] = b[2].min(c.y);
                    b[3] = b[3].max(c.y);
                }
                b
            };
            let cb = bounds_of(&dxf.cut_lines);
            let eb = bounds_of(&dxf.engrave_lines);
            let design = if self.settings.input_csys {
                [0.0; 4]
            } else {
                [
                    cb[0].min(eb[0]),
                    cb[1].max(eb[1]),
                    cb[2].min(eb[2]),
                    cb[3].max(eb[3]),
                ]
            };
            let (cut_lines, engrave_lines) = match self.dxf_clip_rect(dxf) {
                Some(rect) => (
                    clip_lines_to_rect(&dxf.cut_lines, rect),
                    clip_lines_to_rect(&dxf.engrave_lines, rect),
                ),
                None => (dxf.cut_lines.clone(), dxf.engrave_lines.clone()),
            };
            let cut = make_ecoords(&cut_lines, dxf.scale);
            let engrave = make_ecoords(&engrave_lines, dxf.scale);
            return Ok((vec![cut, engrave], Vec::new(), design));
        }
        if let Some(g) = self.gcode.as_ref() {
            let design = if self.settings.input_csys {
                [0.0; 4]
            } else {
                g.bounds
            };
            let points = match self.gcode_clip_rect(g) {
                Some(rect) => clip_gcode_ecoords(&g.ecoords, rect),
                None => g.ecoords.clone(),
            };
            return Ok((vec![points], Vec::new(), design));
        }
        Err(K40Error::msg(tr("No hay diseño cargado.")))
    }

    /// Builds the trace boundary EGV and sends it to the laser.
    fn send_trace(&mut self, ctx: &egui::Context) {
        if !self.can_start_job(true) || !self.prepare_for_job() {
            return;
        }
        let result = self
            .trace_inputs()
            .and_then(|(sets, hull, design)| build_trace_egv(&sets, &hull, design, &self.settings));
        match result {
            Ok(egv) => {
                let power = if self.display_power() && !self.settings.pwm_speedcode {
                    Some(self.power_level(self.settings.trace_power))
                } else {
                    None
                };
                self.active_op = None;
                self.start_sending(ctx, vec![(egv, power)]);
            }
            Err(e) => {
                if e.to_string() == "No trace data to follow" {
                    self.set_message(tr("No hay datos para trazar."), StatusKind::Warn);
                } else {
                    self.set_message(
                        tr_fmt!("Error al preparar el trazado: {}", e),
                        StatusKind::Error,
                    );
                }
            }
        }
    }

    fn trace_window(&mut self, ctx: &egui::Context) {
        if !self.show_trace {
            return;
        }
        let display_power = self.display_power();
        let mut open = true;
        let mut start = false;
        let mut cancel = false;
        let max_h = (ctx.content_rect().height() - 80.0).max(280.0);
        egui::Window::new(tr("Trazar contorno"))
            .open(&mut open)
            .resizable(false)
            .default_size([340.0, max_h])
            .collapsible(false)
            .show(ctx, |ui| {
            window_scroll(ui, "trace_scroll", (max_h - 96.0).max(160.0), |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                egui::Grid::new("trace_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(tr("Láser encendido al trazar"));
                        styled_checkbox(ui, &mut self.settings.trace_w_laser, "", 13.0);
                        ui.end_row();

                        ui.label(tr("Separación diseño-trazo"));
                        ui.horizontal(|ui| {
                            unit_entry(
                                ui,
                                &mut self.settings.trace_gap_mm,
                                self.units_mm,
                                BG_WINDOW,
                                78.0,
                                28.0,
                                0.5,
                                0.0..=100.0,
                            );
                            ui.label(length_unit_label(self.units_mm));
                        });
                        ui.end_row();

                        ui.label(tr("Velocidad de trazado"));
                        ui.horizontal(|ui| {
                            feed_entry(
                                ui,
                                &mut self.settings.trace_speed,
                                self.units_mm,
                                TEXT_MAIN,
                                78.0,
                                28.0,
                            );
                            ui.label(feed_unit_label(self.units_mm));
                        });
                        ui.end_row();

                        if display_power {
                            ui.label(tr("Potencia durante el trazado (0–1)"));
                            ui.horizontal(|ui| {
                                ui.add_enabled_ui(self.settings.trace_w_laser, |ui| {
                                    pill_drag_f64(
                                        ui,
                                        &mut self.settings.trace_power,
                                        78.0,
                                        28.0,
                                        BG_WINDOW,
                                        GREEN,
                                        0.01,
                                        0.0..=1.0,
                                        0,
                                        2,
                                    );
                                });
                            });
                            ui.end_row();
                        }
                    });
                ui.separator();
                let row_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::vec2(row_w, 32.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if pill_button(
                            ui,
                            124.0,
                            32.0,
                            16.0,
                            BtnKind::Dark,
                            Icon::Target,
                            tr("Trazar contorno"),
                            12.5,
                        ) {
                            start = true;
                        }
                        if pill_button(
                            ui,
                            88.0,
                            32.0,
                            16.0,
                            BtnKind::Light,
                            Icon::None,
                            tr("Cancelar"),
                            12.5,
                        ) {
                            cancel = true;
                        }
                    },
                );
            });
            });
        if cancel {
            open = false;
        }
        if start {
            self.show_trace = false;
            self.send_trace(ctx);
            return;
        }
        self.show_trace = open;
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let mut open = true;
        let max_h = (ctx.content_rect().height() - 80.0).max(280.0);
        egui::Window::new(tr("Acerca de K40 Úngula"))
            .open(&mut open)
            .resizable(false)
            .default_size([340.0, max_h])
            .collapsible(false)
            .show(ctx, |ui| {
            window_scroll(ui, "about_scroll", (max_h - 96.0).max(160.0), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if let Some(logo) = &self.logo {
                    let size = logo.resolution_vec2();
                    let height = 112.0;
                    let width = height * size.x / size.y.max(1.0);
                    ui.add(egui::Image::new((logo.id(), egui::vec2(width, height))));
                }
                ui.label(
                    egui::RichText::new(format!("K40 Úngula {}", VERSION))
                        .strong()
                        .size(14.0),
                );
                ui.label(tr(
                    "Portado a Rust desde K40 Whisperer de Scorch (www.scorchworks.com).",
                ));
                ui.label(egui::RichText::new(tr("Licencia GPL-3.0.")).color(TEXT_MUTED));
            });
            });
        self.show_about = open;
    }

    /// Small dialog shown when a settings window closes with unsaved changes.
    fn save_prompt_dialog(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.save_prompt else {
            return;
        };
        let mut choice: Option<bool> = None;
        egui::Modal::new(egui::Id::unique("settings_save_prompt"))
            .frame(
                egui::Frame::popup(&ctx.global_style())
                    .inner_margin(egui::Margin::same(22))
                    .corner_radius(14.0),
            )
            .show(ctx, |ui| {
            ui.set_width(360.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label(
                egui::RichText::new(tr("¿Guardar los cambios realizados?"))
                    .strong()
                    .color(TEXT_MAIN)
                    .size(14.0),
            );
            ui.label(
                egui::RichText::new(tr(
                    "Si los descartas, los ajustes vuelven a como estaban antes de abrir esta ventana.",
                ))
                .size(12.0)
                .color(TEXT_MUTED),
            );
            ui.add_space(10.0);
            let row_w = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(row_w, 32.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if pill_button(
                        ui,
                        96.0,
                        32.0,
                        16.0,
                        BtnKind::Dark,
                        Icon::None,
                        tr("Guardar"),
                        12.5,
                    ) {
                        choice = Some(true);
                    }
                    if pill_button(
                        ui,
                        100.0,
                        32.0,
                        16.0,
                        BtnKind::Light,
                        Icon::None,
                        tr("Descartar"),
                        12.5,
                    ) {
                        choice = Some(false);
                    }
                },
            );
        });
        let Some(save) = choice else {
            return;
        };
        match kind {
            SettingsKind::General => {
                if save {
                    self.save_settings();
                } else if let Some(base) = self.general_baseline.take() {
                    self.apply_settings(base);
                }
                self.general_baseline = None;
                self.show_general = false;
            }
            SettingsKind::Raster => {
                if save {
                    self.save_settings();
                } else if let Some(base) = self.raster_baseline.take() {
                    restore_raster_settings(&mut self.settings, &base);
                    self.raster_length = None;
                }
                self.raster_baseline = None;
                self.show_raster = false;
            }
            SettingsKind::Rotary => {
                if save {
                    self.save_settings();
                } else if let Some(base) = self.rotary_baseline.take() {
                    restore_rotary_settings(&mut self.settings, &base);
                }
                self.rotary_baseline = None;
                self.show_rotary = false;
            }
        }
        self.times_dirty = true;
        self.sim.dirty = true;
        self.save_prompt = None;
    }
}

impl eframe::App for K40App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Drag and drop of design files (SVG, DXF, G-code) onto the window.
        let dropped: Option<PathBuf> = ctx.input(|i| {
            i.raw.dropped_files.iter().find_map(|f| {
                let path = f.path();
                if path.as_os_str().is_empty() {
                    None
                } else {
                    Some(path.to_path_buf())
                }
            })
        });
        if let Some(path) = dropped {
            self.open_design(&ctx, path);
        }

        self.handle_shortcuts(&ctx);
        self.poll_send(&ctx);
        self.sync_tracedraw(&ctx);
        self.poll_tracedraw(&ctx);
        self.poll_connection(&ctx);
        self.update_title(&ctx);

        let before_settings = self.settings.clone();
        let before_raster = self.raster_fingerprint();

        self.top_menu(&ctx, ui);
        self.status_bar(ui);
        self.profile_palette(ui);
        self.left_panel(&ctx, ui);
        if self.show_advanced {
            self.advanced_panel(ui);
        }
        egui::CentralPanel::no_frame()
            .frame(
                egui::Frame::new()
                    .fill(BG_WINDOW)
                    .inner_margin(egui::Margin {
                        left: 8,
                        right: 18,
                        top: 14,
                        bottom: 14,
                    }),
            )
            .show(ui, |ui| {
                self.canvas(ui);
            });

        self.general_window(&ctx);
        self.raster_window(&ctx);
        self.rotary_window(&ctx);
        self.trace_window(&ctx);
        self.report_window(&ctx);
        self.about_window(&ctx);
        self.simulation_window(&ctx);
        self.save_prompt_dialog(&ctx);

        let after_raster = self.raster_fingerprint();
        if after_raster != before_raster {
            self.raster_length = None;
            self.times_dirty = true;
            self.sim.dirty = true;
        }
        if self.settings != before_settings {
            self.times_dirty = true;
            self.sim.dirty = true;
        }
        if self.times_dirty {
            self.refresh_times();
            self.times_dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn design_must_fit_inside_work_area() {
        let area_x = 325.0 / 25.4;
        let area_y = 220.0 / 25.4;
        let design = 100.0 / 25.4;
        // Origin at home, design in the middle of the bed.
        assert!(design_fits_in_area((0.0, 0.0), design, design, area_x, area_y));
        // Near the right edge: origin + width passes the bed limit.
        assert!(!design_fits_in_area((area_x - design + 0.01, 0.0), design, design, area_x, area_y));
        // Near the front edge: origin - height passes the bed limit.
        assert!(!design_fits_in_area((0.0, -area_y + design - 0.01), design, design, area_x, area_y));
        // A design bigger than the bed never fits.
        assert!(!design_fits_in_area((0.0, 0.0), area_x + 0.1, design, area_x, area_y));
        // Small rounding of the mill precision is accepted.
        assert!(design_fits_in_area((area_x - design + 0.001, 0.0), design, design, area_x, area_y));
    }

    #[test]
    fn corner_buttons_move_only_the_head_offset() {
        let area_x = 8.0;
        let area_y = 5.0;
        let laser = (0.0, 0.0);
        let (w, h) = (2.0, 1.0);
        // Home at upper-left: offsets are relative to the design origin.
        assert_eq!(
            design_spot_offset_mils(DesignSpot::UpperLeft, false, laser, w, h, area_x, area_y),
            Some((0, 0))
        );
        assert_eq!(
            design_spot_offset_mils(DesignSpot::UpperRight, false, laser, w, h, area_x, area_y),
            Some((2000, 0))
        );
        assert_eq!(
            design_spot_offset_mils(DesignSpot::LowerRight, false, laser, w, h, area_x, area_y),
            Some((2000, -1000))
        );
        assert_eq!(
            design_spot_offset_mils(DesignSpot::LowerLeft, false, laser, w, h, area_x, area_y),
            Some((0, -1000))
        );
        assert_eq!(
            design_spot_offset_mils(DesignSpot::Center, false, laser, w, h, area_x, area_y),
            Some((1000, -500))
        );
        // Home at upper-right: left and right corners swap.
        assert_eq!(
            design_spot_offset_mils(DesignSpot::UpperLeft, true, laser, w, h, area_x, area_y),
            Some((2000, 0))
        );
        assert_eq!(
            design_spot_offset_mils(DesignSpot::UpperRight, true, laser, w, h, area_x, area_y),
            Some((0, 0))
        );
        assert_eq!(
            design_spot_offset_mils(DesignSpot::LowerRight, true, laser, w, h, area_x, area_y),
            Some((0, -1000))
        );
        assert_eq!(
            design_spot_offset_mils(DesignSpot::LowerLeft, true, laser, w, h, area_x, area_y),
            Some((2000, -1000))
        );
        // A corner that would leave the work area does nothing.
        assert_eq!(
            design_spot_offset_mils(DesignSpot::UpperRight, false, (7.0, 0.0), w, h, area_x, area_y),
            None
        );
    }

    #[test]
    fn head_marker_follows_offset_and_home_orientation() {
        assert_eq!(head_marker_offset_mm(false, (2000, -1000), 50.8), (50.8, 25.4));
        assert_eq!(head_marker_offset_mm(true, (2000, -1000), 50.8), (0.0, 25.4));
        assert_eq!(head_marker_offset_mm(true, (1000, 0), 50.8), (25.4, 0.0));
    }

    #[test]
    fn recovery_target_is_converted_to_mils_from_home() {
        assert_eq!(recovery_move_mils((0.0, 0.0)), (0.0, 0.0));
        assert_eq!(recovery_move_mils((1.0, -2.345)), (1000.0, -2345.0));
        // Coordinates are truncated toward zero, like the original rapid move.
        assert_eq!(recovery_move_mils((0.0009, -0.0009)), (0.0, 0.0));
    }

    #[test]
    fn imported_colors_map_to_profile_kinds() {
        assert_eq!(PROFILES[profile_index_for_color([255, 0, 0])].kind, ProfileKind::Corte);
        assert_eq!(PROFILES[profile_index_for_color([0, 0, 255])].kind, ProfileKind::Delineado);
        assert_eq!(PROFILES[profile_index_for_color([0, 0, 0])].kind, ProfileKind::Grabado);
        assert_eq!(PROFILES[0].kind.letter(), "D");
        assert_eq!(PROFILES[2].kind.letter(), "C");
        assert_eq!(PROFILES[4].kind.letter(), "G");
    }

    #[test]
    fn profiles_rebuild_cut_engrave_and_raster_lines() {
        let parts = vec![
            VectorPart {
                color: [0, 0, 255],
                lines: vec![[0.0, 0.0, 1.0, 0.0]],
            },
            VectorPart {
                color: [255, 0, 0],
                lines: vec![[0.0, 1.0, 1.0, 1.0]],
            },
            VectorPart {
                color: [0, 0, 0],
                lines: vec![[0.0, 2.0, 1.0, 2.0]],
            },
        ];
        let (cut, engrave, raster) = lines_for_profiles(&parts, &[0, 2, 4]);
        assert_eq!(engrave, parts[0].lines);
        assert_eq!(cut, parts[1].lines);
        assert_eq!(raster, parts[2].lines);
        // Moving a part to another profile changes only its destination list.
        let (cut, engrave, raster) = lines_for_profiles(&parts, &[0, 3, 1]);
        assert_eq!(engrave, vec![parts[0].lines[0], parts[2].lines[0]]);
        assert_eq!(cut, parts[1].lines);
        assert!(raster.is_empty());
    }

    #[test]
    fn goto_target_uses_machine_inches_and_home_orientation() {
        assert_eq!(goto_target_in(25.4, -50.8, false), (1.0, -2.0));
        assert_eq!(goto_target_in(25.4, -50.8, true), (-1.0, -2.0));
    }

    #[test]
    fn simulation_head_moves_with_time() {
        let mut b = SimBuilder::new((0.0, 0.0));
        b.travel_to((10.0, 0.0));
        b.burn((10.0, 0.0), (20.0, 0.0), SimKind::Cut, 10.0);
        let job = SimJob {
            segs: b.segs,
            total: b.t,
            area_w: 100.0,
            area_h: 50.0,
            page_rect_mm: None,
        };
        let burn_start = job
            .segs
            .iter()
            .find(|s| s.kind == SimKind::Cut)
            .unwrap()
            .t0;
        assert_eq!(job.activity_at(burn_start + 0.5), SimKind::Cut);
        let head = job.head_at(burn_start + 0.5).unwrap();
        assert!((head.0 - 15.0).abs() < 0.01, "head={head:?}");
        assert_eq!(job.head_at(job.total), Some((20.0, 0.0)));
    }

    #[test]
    fn gcode_points_clip_to_the_work_area() {
        let mut a = ECoord::new(0.0, 0.0, 1);
        a.feed = Some(10.0);
        a.spindle = Some(1.0);
        let mut b = ECoord::new(20.0, 0.0, 1);
        b.feed = Some(10.0);
        b.spindle = Some(1.0);
        let clipped = clip_gcode_ecoords(&[a, b], [5.0, -1.0, 15.0, 1.0]);
        assert_eq!(clipped.len(), 2);
        assert_eq!(clipped[0].x, 5.0);
        assert_eq!(clipped[1].x, 15.0);
        assert_eq!(clipped[0].loop_id, clipped[1].loop_id);
        // A segment completely outside is removed.
        let far = ECoord::new(30.0, 0.0, 1);
        assert!(clip_gcode_ecoords(&[b, far], [5.0, -1.0, 15.0, 1.0]).is_empty());
    }

    #[test]
    fn vector_parts_are_selected_by_click_distance() {
        let parts = vec![
            VectorPart {
                color: [255, 0, 0],
                lines: vec![[0.0, 0.0, 10.0, 0.0]],
            },
            VectorPart {
                color: [0, 0, 255],
                lines: vec![[20.0, 0.0, 20.0, 10.0]],
            },
        ];
        assert_eq!(hit_test_parts(&parts, 5.0, 0.5, 1.0), Some(0));
        assert_eq!(hit_test_parts(&parts, 19.5, 7.0, 1.0), Some(1));
        assert_eq!(hit_test_parts(&parts, 12.0, 0.0, 1.0), None);
        assert_eq!(hit_test_parts(&parts, 12.0, 0.0, 3.0), Some(0));
    }
}
