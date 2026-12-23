//! Builds the complete EGV job for a loaded SVG (raster + vector engrave +
//! vector cut), the same way `k40_whisperer.py` joins its data blocks.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::dxf::DxfJob;
use crate::egv::{ECoord, Egv, EgvOptions, Units, strip_redundant_codes};
use crate::gcode::GcodeJob;
use crate::laser_speed::{DEFAULT_D_RATIO, SpeedOptions, normalize_board};
use crate::paths::optimize_paths;
use crate::svg::{RasterImage, SvgJob, render_grayscale};
use crate::{K40Error, Result, py_round};

/// Convert `[x1, y1, x2, y2]` lines to ecoords (port of `ecoords.make_ecoords`).
///
/// `scale` converts the line units to the working unit (inches in this app).
pub fn make_ecoords(lines: &[[f64; 4]], scale: f64) -> Vec<ECoord> {
    let acc = 0.001;
    let mut oldx = -99990.0_f64;
    let mut oldy = -99990.0_f64;
    let mut first_stroke = true;
    let mut loop_id = 0_i32;
    let mut ecoords = Vec::new();
    for line in lines {
        let x1 = line[0] * scale;
        let y1 = line[1] * scale;
        let x2 = line[2] * scale;
        let y2 = line[3] * scale;
        let dxline = x2 - x1;
        let dyline = y2 - y1;
        let len_line = (dxline * dxline + dyline * dyline).sqrt();
        if len_line == 0.0 {
            continue;
        }
        let dx = oldx - x1;
        let dy = oldy - y1;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > acc || first_stroke {
            loop_id += 1;
            ecoords.push(ECoord::new(x1, y1, loop_id));
            first_stroke = false;
        }
        ecoords.push(ECoord::new(x2, y2, loop_id));
        oldx = x2;
        oldy = y2;
    }
    ecoords
}

/// Result of the raster scan line generation.
#[derive(Debug, Clone, Default)]
pub struct RasterEcoords {
    pub ecoords: Vec<ECoord>,
    pub length_in: f64,
    pub n_scanlines: u32,
    /// Left and right end of the dark pixels of each scan line, in inches.
    pub hull_points: Vec<[f64; 2]>,
}

/// Port of the raster part of `make_raster_coords` in `k40_whisperer.py`.
///
/// `raster_step_mils` is positive (mils). The generated rows go from the top
/// of the image to the bottom.
pub fn raster_ecoords(
    image: &RasterImage,
    dpi: f64,
    raster_step_mils: f64,
    negate: bool,
) -> Result<RasterEcoords> {
    let w = image.width;
    let h = image.height;
    if w < 2 || h < 1 {
        return Err(K40Error::msg("raster image is too small"));
    }
    if raster_step_mils < 1.0 {
        return Err(K40Error::msg("raster step must be at least 1 mil"));
    }
    let raster_step = raster_step_mils.trunc() as i64;
    let im_height_mils = (h as f64 / dpi * 1000.0) as i64;
    let bignumber: i64 = 9_999_999;
    let mut ecoords = Vec::new();
    let mut length = 0.0_f64;
    let mut n_scanlines = 0_u32;
    let mut hull_points = Vec::new();
    let mut loop_id = 1_i32;

    let dark_at = |px: usize, py: usize| -> bool {
        let v = image.gray[py * w + px];
        let v = if negate { 255 - v } else { v };
        v < 128
    };

    let mut i_step: i64 = 0;
    while i_step < im_height_mils {
        let i = (i_step as f64 * dpi / 1000.0).floor() as usize;
        let i = i.min(h - 1);
        let mut cnt: i64 = 1;
        let mut left = bignumber;
        let mut right = -bignumber;
        // (count, is_dark) runs, in the same order as the original.
        let mut line: Vec<(i64, bool)> = Vec::new();
        for j in 1..w {
            if dark_at(j, i) == dark_at(j - 1, i) {
                cnt += 1;
            } else {
                let dark = dark_at(j - 1, i);
                if dark {
                    left = left.min(j as i64 - cnt);
                    right = right.max(j as i64);
                }
                line.push((cnt, dark));
                cnt = 1;
            }
        }
        // Tail of the row: the original uses pixel (j-1) with j = width-1.
        let j = w - 1;
        let dark = dark_at(j - 1, i);
        if dark {
            left = left.min(j as i64 - cnt);
            right = right.max(j as i64);
        }
        line.push((cnt, dark));

        if left != bignumber && right != -bignumber {
            length += (right - left) as f64 / dpi;
            n_scanlines += 1;
        }

        let y = (im_height_mils - i_step) as f64 / 1000.0;
        if left != bignumber && right != -bignumber {
            hull_points.push([left as f64 / dpi, y]);
            hull_points.push([right as f64 / dpi, y]);
        }
        let mut x = 0.0_f64;
        for (count, is_dark) in line {
            let delta = count as f64 / dpi;
            if is_dark {
                loop_id += 1;
                ecoords.push(ECoord::new(x, y, loop_id));
                ecoords.push(ECoord::new(x + delta, y, loop_id));
            }
            x += delta;
        }
        i_step += raster_step;
    }

    Ok(RasterEcoords {
        ecoords,
        length_in: length,
        n_scanlines,
        hull_points,
    })
}

/// Settings of a laser job, as the main window shows them.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct JobSettings {
    pub board_name: String,
    /// Vector cut feed in mm/s.
    pub cut_feed: f64,
    /// Vector engrave feed in mm/s.
    pub engrave_feed: f64,
    /// Raster engrave feed in mm/s.
    pub raster_feed: f64,
    /// Raster step in inches (0.002 by default in K40 Whisperer).
    pub raster_step_in: f64,
    /// Raster rendering resolution in DPI (500 or 1000 in K40 Whisperer).
    pub raster_dpi: f64,
    /// Engrave from bottom to top.
    pub engrave_up: bool,
    /// Halftone (dither) the raster image, as K40 Whisperer does by default.
    pub halftone: bool,
    /// Halftone dot resolution in DPI (500 in K40 Whisperer).
    pub halftone_dpi: f64,
    /// Darkness curve of the halftone (port of `bezier_M1`, `bezier_M2`, `bezier_weight`).
    pub bezier_m1: f64,
    pub bezier_m2: f64,
    pub bezier_weight: f64,
    /// Horizontal and vertical scale of the raster image (`LaserXscale`, `LaserYscale`).
    pub laser_x_scale: f64,
    pub laser_y_scale: f64,
    /// Rotary fixture: multiplies the vertical scale by `rotary_scale`.
    pub rotary: bool,
    pub rotary_scale: f64,
    /// Rapid feed with the rotary fixture on, in mm/s (0 = default speed).
    pub rotary_rapid_speed: f64,
    /// Machine homed at the upper right corner (`HomeUR`): mirrors X.
    pub home_ur: bool,
    /// Trace boundary: laser on while tracing, gap to the design (mm) and feed (mm/s).
    pub trace_w_laser: bool,
    pub trace_gap_mm: f64,
    pub trace_speed: f64,
    /// Invert the raster image.
    pub negate: bool,
    /// Mirror the design horizontally.
    pub mirror: bool,
    /// Use the input coordinate system (`Use Input CSYS`): the design page
    /// bounds are not used for the start point, mirror or moves.
    pub input_csys: bool,
    /// Rotate the design 90 degrees.
    pub rotate: bool,
    /// Order the vector paths and cut inner loops first.
    pub inside_first: bool,
    pub do_cut: bool,
    pub do_engrave: bool,
    pub do_raster: bool,
    pub cut_passes: u32,
    pub engrave_passes: u32,
    pub raster_passes: u32,
    pub gcode_passes: u32,
    /// LASER-M3 power options (K40 Whisperer 0.69+).
    pub show_power: bool,
    pub show_test: bool,
    /// Hardware PWM on M3. Only M3 boards with firmware >= 2024.01.18g
    /// support it; earlier M3 boards are M2+. Off by default.
    pub pwm_hardware: bool,
    /// Put the power in the speed code (`Wxxx`) instead of an `AT1` packet.
    pub pwm_speedcode: bool,
    /// Advanced speed code options from MeerK40t.
    pub fix_speeds: bool,
    pub fix_limit: bool,
    pub fix_lows: bool,
    /// 0 = automatic; 1..=4 forces the acceleration value.
    pub acceleration: u32,
    /// Horizontal raster (true) or vertical raster with the heavier bar (false).
    pub raster_horizontal: bool,
    /// Maximum power percent sent to the laser (0..100).
    pub max_power: f64,
    /// Power fraction (0..1) of each operation.
    pub raster_power: f64,
    pub engrave_power: f64,
    pub cut_power: f64,
    pub gcode_power: f64,
    pub trace_power: f64,
    /// Test fire: power fraction (0..1) and burst time in milliseconds (0..9999).
    pub test_power: f64,
    pub test_time_ms: u32,
}

impl Default for JobSettings {
    fn default() -> Self {
        Self {
            board_name: "LASER-M2".to_string(),
            cut_feed: 10.0,
            engrave_feed: 20.0,
            raster_feed: 100.0,
            raster_step_in: 0.002,
            raster_dpi: 500.0,
            engrave_up: false,
            halftone: true,
            halftone_dpi: 500.0,
            bezier_m1: 2.5,
            bezier_m2: 0.5,
            bezier_weight: 3.5,
            laser_x_scale: 1.0,
            laser_y_scale: 1.0,
            rotary: false,
            rotary_scale: 1.0,
            rotary_rapid_speed: 0.0,
            home_ur: false,
            trace_w_laser: false,
            trace_gap_mm: 0.0,
            trace_speed: 50.0,
            negate: false,
            mirror: false,
            input_csys: false,
            rotate: false,
            inside_first: true,
            do_cut: true,
            do_engrave: true,
            do_raster: true,
            cut_passes: 1,
            engrave_passes: 1,
            raster_passes: 1,
            gcode_passes: 1,
            show_power: true,
            show_test: true,
            pwm_hardware: false,
            pwm_speedcode: false,
            fix_speeds: false,
            fix_limit: false,
            fix_lows: false,
            acceleration: 0,
            raster_horizontal: true,
            max_power: 30.0,
            raster_power: 0.5,
            engrave_power: 0.5,
            cut_power: 0.5,
            gcode_power: 0.5,
            trace_power: 0.5,
            test_power: 0.5,
            test_time_ms: 250,
        }
    }
}

/// `get_raster_step_1000in` of `k40_whisperer.py`.
pub fn raster_step_mils(step_in: f64) -> f64 {
    py_round(step_in * 1000.0, 1).trunc()
}

/// Empirical raster time formula of `refreshTime` in `k40_whisperer.py`.
/// Returns the estimated time in seconds.
pub fn estimate_raster_time(
    length_in: f64,
    n_scanlines: u32,
    raster_feed_mm_s: f64,
    passes: u32,
) -> f64 {
    // The original works with the feed in inches per second.
    let feed_in_s = raster_feed_mm_s / 25.4;
    if feed_in_s <= 0.0 {
        return 0.0;
    }
    let rate = feed_in_s * 60.0;
    let accel_time = if rate <= 300.0 {
        8.3264 * rate.powf(-0.7451)
    } else {
        2.5913 * rate.powf(-0.4795)
    };
    let t_accel = n_scanlines as f64 * accel_time;
    (length_in / feed_in_s) * passes as f64 + t_accel
}

/// Vector time formula of `refreshTime` in `k40_whisperer.py`.
/// `length_in` and `move_in` are in inches. Returns seconds.
pub fn estimate_vector_time(
    length_in: f64,
    move_in: f64,
    feed_mm_s: f64,
    passes: u32,
) -> f64 {
    let feed_in_s = feed_mm_s / 25.4;
    if feed_in_s <= 0.0 {
        return 0.0;
    }
    let rapid_in_s = 100.0 / 25.4;
    ((length_in / feed_in_s) + (move_in / rapid_in_s)) * passes as f64
}

/// Port of `computeEcoordsLen` (ecoords.py): total laser-on length and
/// rapid move length, in the units of the coordinates.
pub fn ecoords_lengths(ecoords: &[ECoord]) -> (f64, f64) {
    if ecoords.is_empty() {
        return (0.0, 0.0);
    }
    let mut on = 0.0;
    let mut mv = 0.0;
    for i in 2..ecoords.len() {
        let dx = ecoords[i].x - ecoords[i - 1].x;
        let dy = ecoords[i].y - ecoords[i - 1].y;
        let dist = (dx * dx + dy * dy).sqrt();
        if ecoords[i].loop_id == ecoords[i - 1].loop_id {
            on += dist;
        } else {
            mv += dist;
        }
    }
    (on, mv)
}

/// G-code time of `computeEcoordsLen`: sum of `dist / feed * 60` for the
/// points that have a feed. Returns seconds.
pub fn gcode_time(ecoords: &[ECoord]) -> f64 {
    let mut time = 0.0;
    for i in 2..ecoords.len() {
        if let Some(feed) = ecoords[i].feed {
            if feed > 0.0 {
                let dx = ecoords[i].x - ecoords[i - 1].x;
                let dy = ecoords[i].y - ecoords[i - 1].y;
                let dist = (dx * dx + dy * dy).sqrt();
                time += dist / feed * 60.0;
            }
        }
    }
    time
}

/// Formats a time in seconds as `refreshTime` does (`1h 2m 3s`, `1m 5s`,
/// `7s `). A negative time is shown as `?`.
pub fn format_time(seconds: f64) -> String {
    if seconds < 0.0 {
        return "?".to_string();
    }
    let total = seconds.round() as u64;
    let m = total / 60;
    let h = m / 60;
    let mut res = String::new();
    if h > 0 {
        res += &format!("{}h ", h);
    }
    if m > 0 {
        res += &format!("{}m ", m);
    }
    if h == 0 {
        res += &format!("{}s ", total % 60);
    }
    res
}

/// Port of `mirror_rotate_vector_coords`: mirrors around the page center
/// and/or rotates 90 degrees (counter-clockwise in page coordinates).
/// `design_bounds` is `[xmin, xmax, ymin, ymax]` in inches.
pub fn mirror_rotate_vector(coords: &mut [ECoord], design_bounds: [f64; 4], mirror: bool, rotate: bool) {
    if !mirror && !rotate {
        return;
    }
    for c in coords.iter_mut() {
        if mirror {
            c.x = design_bounds[0] + design_bounds[1] - c.x;
        }
        if rotate {
            let x = c.x;
            let y = c.y;
            c.x = -y;
            c.y = x;
        }
    }
}

/// Port of `ImageOps.mirror`: flips the raster image horizontally.
pub fn mirror_image(image: &RasterImage) -> RasterImage {
    let (w, h) = (image.width, image.height);
    let mut gray = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            gray[y * w + x] = image.gray[y * w + (w - 1 - x)];
        }
    }
    RasterImage {
        width: w,
        height: h,
        gray,
    }
}

/// Port of `rotate_raster`: turns the image 90 degrees. Like the original,
/// row 0 and column 0 of the source stay white.
pub fn rotate_raster_image(image: &RasterImage) -> RasterImage {
    let wim = image.width;
    let him = image.height;
    let mut gray = vec![255u8; him * wim];
    for i in 1..him {
        for j in 1..wim {
            gray[(wim - j) * him + i] = image.gray[i * wim + j];
        }
    }
    RasterImage {
        width: him,
        height: wim,
        gray,
    }
}

/// Port of `ImageOps.invert`: turns a grayscale image into its negative.
pub fn negate_image(image: &RasterImage) -> RasterImage {
    RasterImage {
        width: image.width,
        height: image.height,
        gray: image.gray.iter().map(|&v| 255 - v).collect(),
    }
}

/// Bilinear resize of a grayscale image (approximation of Pillow's resize).
pub fn resize_image(image: &RasterImage, nw: usize, nh: usize) -> RasterImage {
    let (w, h) = (image.width, image.height);
    let mut gray = vec![255u8; nw * nh];
    if w == 0 || h == 0 || nw == 0 || nh == 0 {
        return RasterImage {
            width: nw,
            height: nh,
            gray,
        };
    }
    for y in 0..nh {
        let fy = (((y as f64 + 0.5) * h as f64 / nh as f64) - 0.5).clamp(0.0, (h - 1) as f64);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(h - 1);
        let ty = fy - y0 as f64;
        for x in 0..nw {
            let fx = (((x as f64 + 0.5) * w as f64 / nw as f64) - 0.5).clamp(0.0, (w - 1) as f64);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(w - 1);
            let tx = fx - x0 as f64;
            let p00 = image.gray[y0 * w + x0] as f64;
            let p10 = image.gray[y0 * w + x1] as f64;
            let p01 = image.gray[y1 * w + x0] as f64;
            let p11 = image.gray[y1 * w + x1] as f64;
            let top = p00 + (p10 - p00) * tx;
            let bottom = p01 + (p11 - p01) * tx;
            gray[y * nw + x] = (top + (bottom - top) * ty).round().clamp(0.0, 255.0) as u8;
        }
    }
    RasterImage {
        width: nw,
        height: nh,
        gray,
    }
}

/// Nearest-neighbor resize, used to scale a 1-bit image (as Pillow does).
fn resize_nearest(image: &RasterImage, nw: usize, nh: usize) -> RasterImage {
    let (w, h) = (image.width, image.height);
    let mut gray = vec![255u8; nw * nh];
    if w == 0 || h == 0 || nw == 0 || nh == 0 {
        return RasterImage {
            width: nw,
            height: nh,
            gray,
        };
    }
    for y in 0..nh {
        let sy = (((y as f64 + 0.5) * h as f64 / nh as f64).floor() as usize).min(h - 1);
        for x in 0..nw {
            let sx = (((x as f64 + 0.5) * w as f64 / nw as f64).floor() as usize).min(w - 1);
            gray[y * nw + x] = image.gray[sy * w + sx];
        }
    }
    RasterImage {
        width: nw,
        height: nh,
        gray,
    }
}

/// Converts a grayscale image to black and white with a fixed threshold of 128.
pub fn threshold_image(image: &RasterImage) -> RasterImage {
    RasterImage {
        width: image.width,
        height: image.height,
        gray: image
            .gray
            .iter()
            .map(|&v| if v < 128 { 0 } else { 255 })
            .collect(),
    }
}

/// Converts a grayscale image to black and white with Floyd-Steinberg error
/// diffusion, the dithering of Pillow `convert('1')`.
pub fn dither_image(image: &RasterImage) -> RasterImage {
    let (w, h) = (image.width, image.height);
    let mut buf: Vec<i32> = image.gray.iter().map(|&v| v as i32).collect();
    let mut gray = vec![0u8; w * h];
    let share = |err: i32, mult: i32| (err * mult + 7) >> 4;
    for y in 0..h {
        for x in 0..w {
            let v = buf[y * w + x].clamp(0, 255);
            let nv = if v < 128 { 0 } else { 255 };
            gray[y * w + x] = nv as u8;
            let err = v - nv;
            if x + 1 < w {
                buf[y * w + x + 1] += share(err, 7);
            }
            if y + 1 < h {
                if x > 0 {
                    buf[(y + 1) * w + x - 1] += share(err, 3);
                }
                buf[(y + 1) * w + x] += share(err, 5);
                if x + 1 < w {
                    buf[(y + 1) * w + x + 1] += share(err, 1);
                }
            }
        }
    }
    RasterImage {
        width: w,
        height: h,
        gray,
    }
}

/// Port of `generate_bezier` in `k40_whisperer.py`: tone curve of the halftone.
pub fn generate_bezier(m1: f64, m2: f64, weight: f64, n: usize) -> (Vec<f64>, Vec<f64>) {
    let (x1, y1) = if m1 == m2 {
        (0.0, 0.0)
    } else {
        let x1 = 255.0 * (1.0 - m2) / (m1 - m2);
        (x1, m1 * x1)
    };
    let mut xs = Vec::with_capacity(n + 1);
    let mut ys = Vec::with_capacity(n + 1);
    for step in 0..=n {
        let t = step as f64 / n as f64;
        let ct = 1.0 / ((1.0 - t).powi(2) + 2.0 * (1.0 - t) * t * weight + t * t);
        xs.push(ct * (2.0 * (1.0 - t) * t * weight * x1 + t * t * 255.0));
        ys.push(ct * (2.0 * (1.0 - t) * t * weight * y1 + t * t * 255.0));
    }
    (xs, ys)
}

/// Lookup table of the halftone darkness curve (`val_map` in `convert_halftoning`).
/// Returns the identity map when the curve cannot be built.
pub fn halftone_val_map(m1: f64, m2: f64, weight: f64) -> [u8; 256] {
    let mut map = [0u8; 256];
    for (v, slot) in map.iter_mut().enumerate() {
        *slot = v as u8;
    }
    if weight <= 0.0 {
        return map;
    }
    let (xs, ys) = generate_bezier(m1, m2, weight, 100);
    let mut slopes = Vec::with_capacity(xs.len() - 1);
    for i in 0..xs.len() - 1 {
        if !(xs[i + 1] > xs[i]) {
            return map;
        }
        slopes.push((ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]));
    }
    let last = xs.len() - 1;
    for (v, slot) in map.iter_mut().enumerate() {
        let x = v as f64;
        let y = if x <= xs[0] {
            ys[0]
        } else if x >= xs[last] {
            ys[last]
        } else {
            let idx = xs.partition_point(|&c| c < x);
            let i = idx.saturating_sub(1);
            ys[i] + slopes[i] * (x - xs[i])
        };
        *slot = y.round_ties_even().clamp(0.0, 255.0) as u8;
    }
    map
}

/// Applies the raster options to a grayscale image in the same order as
/// `make_raster_coords` in `k40_whisperer.py`: negate, mirror, rotate, scale,
/// halftone (or threshold). The result is a black and white image where 0 is
/// a laser-on pixel.
pub fn prepare_raster_image(image: &RasterImage, settings: &JobSettings) -> Result<RasterImage> {
    let mut img = image.clone();
    if settings.negate {
        img = negate_image(&img);
    }
    if settings.mirror {
        img = mirror_image(&img);
    }
    if settings.rotate {
        img = rotate_raster_image(&img);
    }
    let xs = settings.laser_x_scale;
    let mut ys = settings.laser_y_scale;
    if settings.rotary {
        ys *= settings.rotary_scale;
    }
    if xs > 0.0 && ys > 0.0 && (xs != 1.0 || ys != 1.0) {
        let nw = (img.width as f64 * xs).trunc().max(1.0) as usize;
        let nh = (img.height as f64 * ys).trunc().max(1.0) as usize;
        if nw != img.width || nh != img.height {
            img = resize_image(&img, nw, nh);
        }
    }
    if !settings.halftone {
        return Ok(threshold_image(&img));
    }
    // `npixels` is the size in input pixels of one halftone dot.
    let ht_size = settings.halftone_dpi.max(1.0);
    let npixels = py_round(settings.raster_dpi / ht_size, 1).round_ties_even() as i64;
    if npixels < 1 {
        return Ok(threshold_image(&img));
    }
    let npixels = npixels as usize;
    let (wim, him) = (img.width, img.height);
    let nw = (wim / npixels).max(1);
    let nh = (him / npixels).max(1);
    let mut small = if nw == wim && nh == him {
        img.clone()
    } else {
        resize_image(&img, nw, nh)
    };
    if settings.bezier_weight > 0.0 {
        let map = halftone_val_map(settings.bezier_m1, settings.bezier_m2, settings.bezier_weight);
        // The original skips row 0 and column 0.
        for y in 1..small.height {
            for x in 1..small.width {
                let idx = y * small.width + x;
                small.gray[idx] = map[small.gray[idx] as usize];
            }
        }
    }
    let dithered = dither_image(&small);
    Ok(if nw == wim && nh == him {
        dithered
    } else {
        resize_nearest(&dithered, wim, him)
    })
}

/// Joins data blocks the same way `send_data` does: `I` header and each block
/// appended after replacing the `F` of the previous footer with `@`.
fn append_block(data: &mut Vec<u8>, block: &[u8], passes: u32) {
    for _ in 0..passes {
        if data.len() > 4 {
            let index = data.len() - 4;
            data[index] = b'@';
        }
        data.extend_from_slice(block);
    }
}

/// Speed options of one operation. With M3 hardware PWM and speed-code power
/// on, the power of the operation goes in the `Wxxx` suffix of every code.
fn speed_options_for(settings: &JobSettings, power_fraction: f64) -> SpeedOptions {
    let m3_pwm = normalize_board(&settings.board_name) == Some("M3")
        && settings.show_power
        && settings.pwm_hardware;
    let power_value = if m3_pwm && settings.pwm_speedcode {
        let fraction = if power_fraction > 1.0 {
            0.0
        } else {
            power_fraction.max(0.0)
        };
        let percent = fraction * settings.max_power.clamp(0.0, 100.0);
        let value = (percent * 10.0).trunc() as i64;
        if (0..1000).contains(&value) {
            Some(value as u16)
        } else {
            None
        }
    } else {
        None
    };
    SpeedOptions {
        d_ratio: DEFAULT_D_RATIO,
        gear: None,
        acceleration: if settings.acceleration == 0 {
            None
        } else {
            Some(settings.acceleration.min(4) as i32)
        },
        raster_step_second: None,
        raster_horizontal: settings.raster_horizontal,
        fix_speeds: settings.fix_speeds,
        fix_limit: settings.fix_limit,
        fix_lows: settings.fix_lows,
        power_value,
    }
}

fn make_vector_block(
    coords: &[ECoord],
    feed: f64,
    start_x_in: f64,
    start_y_in: f64,
    board_name: &str,
    rapid_feed_rate: f64,
    flip_x_offset: f64,
    speed_options: &SpeedOptions,
) -> Result<Vec<u8>> {
    let mut egv = Egv::new();
    egv.set_speed_options(speed_options.clone());
    let opts = EgvOptions {
        start_x: start_x_in,
        start_y: start_y_in,
        units: Units::In,
        feed: Some(feed),
        board_name: board_name.to_string(),
        raster_step: 0.0,
        flip_x_offset,
        rapid_feed_rate,
        use_laser: true,
    };
    egv.make_egv_data(coords, &opts)?;
    Ok(egv.into_bytes())
}

/// Orders the ecoords of a vector operation: `optimize_paths` when
/// `inside_first` is on, then mirror and rotation.
fn order_vector_coords(
    coords: Vec<ECoord>,
    settings: &JobSettings,
    design_bounds: [f64; 4],
    inside_check: bool,
) -> Vec<ECoord> {
    if coords.is_empty() {
        return coords;
    }
    let mut coords = if settings.inside_first {
        optimize_paths(&coords, inside_check)
    } else {
        coords
    };
    mirror_rotate_vector(&mut coords, design_bounds, settings.mirror, settings.rotate);
    coords
}

fn vector_coords(
    lines: &[[f64; 4]],
    settings: &JobSettings,
    design_bounds: [f64; 4],
    inside_check: bool,
) -> Vec<ECoord> {
    let coords = make_ecoords(lines, 1.0 / 25.4);
    order_vector_coords(coords, settings, design_bounds, inside_check)
}

/// `Get_Design_Bounds`: returns `(xmin, xmax, ymin, ymax)` of the design,
/// adjusted for the 90 degree rotation.
fn get_design_bounds(design: [f64; 4], rotate: bool) -> [f64; 4] {
    if rotate {
        [
            -design[3],
            -design[2],
            design[0],
            design[1],
        ]
    } else {
        design
    }
}

/// Effective laser scale of the operations. With the rotary fixture the
/// vertical scale is multiplied by `rotary_scale`.
fn laser_scales(settings: &JobSettings) -> (f64, f64) {
    let xs = settings.laser_x_scale;
    let ys = if settings.rotary {
        settings.laser_y_scale * settings.rotary_scale
    } else {
        settings.laser_y_scale
    };
    (xs, ys)
}

/// Port of `scale_vector_coords`: scales the coordinates and the start point.
fn scale_vector_coords(
    coords: &mut [ECoord],
    start_x: &mut f64,
    start_y: &mut f64,
    settings: &JobSettings,
) {
    let (xs, ys) = laser_scales(settings);
    if xs == 1.0 && ys == 1.0 {
        return;
    }
    for c in coords.iter_mut() {
        c.x *= xs;
        c.y *= ys;
    }
    *start_x *= xs;
    *start_y *= ys;
}

/// Rapid feed of the job: only used when the rotary fixture is on (port of
/// `Rapid_Feed` in `send_data`).
fn rapid_feed_rate(settings: &JobSettings) -> f64 {
    if settings.rotary {
        settings.rotary_rapid_speed
    } else {
        0.0
    }
}

/// Horizontal mirror offset of `HomeUR` (`FlipXoffset` in `send_data`).
fn flip_x_offset(settings: &JobSettings, rotated: [f64; 4]) -> f64 {
    if settings.home_ur {
        let (xs, _) = laser_scales(settings);
        xs * (rotated[1] - rotated[0]).abs()
    } else {
        0.0
    }
}

/// Start X of a block (`startx` in `send_data`, with the `HomeUR` + rotate case).
fn start_x_of(settings: &JobSettings, rotated: [f64; 4]) -> f64 {
    if settings.home_ur && settings.rotate {
        -rotated[0]
    } else {
        rotated[0]
    }
}

/// Clips a segment to a rectangle `[xmin, ymin, xmax, ymax]` (Liang-Barsky).
/// Returns `None` when the segment is outside or only touches one point.
pub fn clip_segment_rect(
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    rect: [f64; 4],
) -> Option<[f64; 4]> {
    let [rx0, ry0, rx1, ry1] = rect;
    if rx1 < rx0 || ry1 < ry0 {
        return None;
    }
    let dx = x2 - x1;
    let dy = y2 - y1;
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    for (p, q) in [
        (-dx, x1 - rx0),
        (dx, rx1 - x1),
        (-dy, y1 - ry0),
        (dy, ry1 - y1),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    if t0 > t1 {
        return None;
    }
    let ax = x1 + t0 * dx;
    let ay = y1 + t0 * dy;
    let bx = x1 + t1 * dx;
    let by = y1 + t1 * dy;
    if (ax - bx).abs() < 1e-12 && (ay - by).abs() < 1e-12 {
        return None;
    }
    Some([ax, ay, bx, by])
}

/// SVG lines for a job: clips them to the page area inside the work area and
/// converts Y from page-down to the Y-up coordinates used by the EGV builder.
pub fn svg_lines_y_up(lines: &[[f64; 4]], job: &SvgJob) -> Vec<[f64; 4]> {
    let h = job.height_mm;
    let mut out = Vec::new();
    for line in lines {
        let clipped = match job.clip_rect_mm {
            Some(rect) => match clip_segment_rect(line[0], line[1], line[2], line[3], rect) {
                Some(part) => part,
                None => continue,
            },
            None => *line,
        };
        out.push([
            clipped[0],
            h - clipped[1],
            clipped[2],
            h - clipped[3],
        ]);
    }
    out
}

/// Blanks the prepared raster image outside the page area inside the work
/// area. The image keeps its size, so the position and scale do not change.
fn mask_raster_outside(
    image: &mut RasterImage,
    page_w_mm: f64,
    page_h_mm: f64,
    clip: [f64; 4],
    settings: &JobSettings,
    orig_w: usize,
    orig_h: usize,
) {
    if page_w_mm <= 0.0 || page_h_mm <= 0.0 || orig_w == 0 || orig_h == 0 {
        return;
    }
    let mut x0 = (clip[0].clamp(0.0, page_w_mm) / page_w_mm) * orig_w as f64;
    let mut x1 = (clip[2].clamp(0.0, page_w_mm) / page_w_mm) * orig_w as f64;
    let mut y0 = (clip[1].clamp(0.0, page_h_mm) / page_h_mm) * orig_h as f64;
    let mut y1 = (clip[3].clamp(0.0, page_h_mm) / page_h_mm) * orig_h as f64;
    let mut w = orig_w as f64;
    let mut h = orig_h as f64;
    if settings.mirror {
        let nx0 = w - x1;
        let nx1 = w - x0;
        x0 = nx0;
        x1 = nx1;
    }
    if settings.rotate {
        // rotate_raster_image: output x = input y, output y = input width - input x.
        let nx0 = y0;
        let nx1 = y1;
        let ny0 = w - x1;
        let ny1 = w - x0;
        x0 = nx0;
        x1 = nx1;
        y0 = ny0;
        y1 = ny1;
        std::mem::swap(&mut w, &mut h);
    }
    let (xs, ys) = laser_scales(settings);
    if xs > 0.0 && ys > 0.0 && (xs != 1.0 || ys != 1.0) {
        x0 *= xs;
        x1 *= xs;
        y0 *= ys;
        y1 *= ys;
        w *= xs;
        h *= ys;
    }
    let out_w = image.width;
    let out_h = image.height;
    if out_w == 0 || out_h == 0 || w <= 0.0 || h <= 0.0 {
        return;
    }
    let fx = out_w as f64 / w;
    let fy = out_h as f64 / h;
    let px0 = (x0 * fx).floor().clamp(0.0, out_w as f64) as usize;
    let px1 = (x1 * fx).ceil().clamp(0.0, out_w as f64) as usize;
    let py0 = (y0 * fy).floor().clamp(0.0, out_h as f64) as usize;
    let py1 = (y1 * fy).ceil().clamp(0.0, out_h as f64) as usize;
    for y in 0..out_h {
        let row = &mut image.gray[y * out_w..(y + 1) * out_w];
        if y < py0 || y >= py1 {
            row.fill(255);
        } else {
            if px0 > 0 {
                row[..px0].fill(255);
            }
            if px1 < out_w {
                row[px1..].fill(255);
            }
        }
    }
}

/// Renders and prepares the raster image of an SVG, with the part outside the
/// work area blanked to white (laser off).
pub fn raster_for_job(
    svg_data: &[u8],
    job: &SvgJob,
    settings: &JobSettings,
) -> Result<RasterImage> {
    let original = if job.has_cached_tree() {
        job.render_grayscale(settings.raster_dpi)?
    } else {
        render_grayscale(svg_data, settings.raster_dpi)?
    };
    let (orig_w, orig_h) = (original.width, original.height);
    let mut prepared = prepare_raster_image(&original, settings)?;
    if let Some(clip) = job.clip_rect_mm {
        mask_raster_outside(
            &mut prepared,
            job.width_mm,
            job.height_mm,
            clip,
            settings,
            orig_w,
            orig_h,
        );
    }
    Ok(prepared)
}

/// Generates the complete EGV data for the loaded SVG.
pub fn build_egv(svg_data: &[u8], job: &SvgJob, settings: &JobSettings) -> Result<Vec<u8>> {
    let width_in = job.width_mm / 25.4;
    let height_in = job.height_mm / 25.4;
    // `Design_bounds` = (xmin, xmax, ymin, ymax) of the page. With
    // `inputCSYS` and no raster image the bounds are all zero, as in the original.
    let design = if settings.input_csys && !job.has_raster_content {
        [0.0_f64; 4]
    } else {
        [0.0_f64, width_in, 0.0, height_in]
    };
    // Start point of the job: (xmin, ymax) of `Get_Design_Bounds`.
    let rotated = get_design_bounds(design, settings.rotate);
    let (start_x, start_y) = (start_x_of(settings, rotated), rotated[3]);
    let flip = flip_x_offset(settings, rotated);
    let rapid = rapid_feed_rate(settings);

    let mut data: Vec<u8> = vec![b'I'];

    // Raster engrave.
    if settings.do_raster && job.has_raster_content {
        let step = raster_step_mils(settings.raster_step_in);
        if step < 1.0 {
            return Err(K40Error::msg("raster step must be at least 1 mil (0.001 in)"));
        }
        let image = raster_for_job(svg_data, job, settings)?;
        let raster = raster_ecoords(&image, settings.raster_dpi, step, false)?;
        if !raster.ecoords.is_empty() {
            let mut egv = Egv::new();
            egv.set_speed_options(speed_options_for(settings, settings.raster_power));
            let (_, ys) = laser_scales(settings);
            let opts = EgvOptions {
                start_x: 0.0,
                start_y: start_y * ys,
                units: Units::In,
                feed: Some(settings.raster_feed),
                board_name: settings.board_name.clone(),
                raster_step: if settings.engrave_up { step } else { -step },
                flip_x_offset: flip,
                rapid_feed_rate: rapid,
                use_laser: true,
            };
            egv.make_egv_data(&raster.ecoords, &opts)?;
            let block = strip_redundant_codes(&egv.into_bytes());
            append_block(&mut data, &block, settings.raster_passes.max(1));
        }
    }

    // Vector lines marked as raster engrave (`Grabado`). They run with the
    // raster operation, feed and power.
    let raster_lines = svg_lines_y_up(&job.raster_lines, job);
    if settings.do_raster && !raster_lines.is_empty() {
        let mut coords = vector_coords(&raster_lines, settings, design, false);
        if !coords.is_empty() {
            let (mut sx, mut sy) = (start_x, start_y);
            scale_vector_coords(&mut coords, &mut sx, &mut sy, settings);
            let speed = speed_options_for(settings, settings.raster_power);
            let block = make_vector_block(
                &coords,
                settings.raster_feed,
                sx,
                sy,
                &settings.board_name,
                rapid,
                flip,
                &speed,
            )?;
            append_block(&mut data, &block, settings.raster_passes.max(1));
        }
    }

    // Vector engrave.
    let engrave_lines = svg_lines_y_up(&job.engrave_lines, job);
    if settings.do_engrave && !engrave_lines.is_empty() {
        let mut coords = vector_coords(&engrave_lines, settings, design, false);
        if !coords.is_empty() {
            let (mut sx, mut sy) = (start_x, start_y);
            scale_vector_coords(&mut coords, &mut sx, &mut sy, settings);
            let speed = speed_options_for(settings, settings.engrave_power);
            let block = make_vector_block(
                &coords,
                settings.engrave_feed,
                sx,
                sy,
                &settings.board_name,
                rapid,
                flip,
                &speed,
            )?;
            append_block(&mut data, &block, settings.engrave_passes.max(1));
        }
    }

    // Vector cut.
    let cut_lines = svg_lines_y_up(&job.cut_lines, job);
    if settings.do_cut && !cut_lines.is_empty() {
        let mut coords = vector_coords(&cut_lines, settings, design, true);
        if !coords.is_empty() {
            let (mut sx, mut sy) = (start_x, start_y);
            scale_vector_coords(&mut coords, &mut sx, &mut sy, settings);
            let speed = speed_options_for(settings, settings.cut_power);
            let block = make_vector_block(
                &coords,
                settings.cut_feed,
                sx,
                sy,
                &settings.board_name,
                rapid,
                flip,
                &speed,
            )?;
            append_block(&mut data, &block, settings.cut_passes.max(1));
        }
    }

    if data.len() < 4 {
        return Err(K40Error::msg("No laser data was generated."));
    }
    Ok(data)
}

/// Generates the EGV data of a DXF job: the vector engrave and cut blocks
/// with the same rules as an SVG job (`Open_DXF` in `k40_whisperer.py`).
pub fn build_dxf_egv(job: &DxfJob, settings: &JobSettings) -> Result<Vec<u8>> {
    let cut = make_ecoords(&job.cut_lines, job.scale);
    let engrave = make_ecoords(&job.engrave_lines, job.scale);
    // `make_ecoords` bounds: sentinels when there are no ecoords.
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
    let cut_b = bounds_of(&cut);
    let engrave_b = bounds_of(&engrave);
    let design = if settings.input_csys {
        [0.0_f64; 4]
    } else if let Some(bounds) = job.design_bounds {
        bounds
    } else {
        [
            cut_b[0].min(engrave_b[0]),
            cut_b[1].max(engrave_b[1]),
            cut_b[2].min(engrave_b[2]),
            cut_b[3].max(engrave_b[3]),
        ]
    };
    let rotated = get_design_bounds(design, settings.rotate);
    let (start_x, start_y) = (start_x_of(settings, rotated), rotated[3]);
    let flip = flip_x_offset(settings, rotated);
    let rapid = rapid_feed_rate(settings);

    let mut data: Vec<u8> = vec![b'I'];

    // Vector engrave.
    if settings.do_engrave && !engrave.is_empty() {
        let mut coords = order_vector_coords(engrave, settings, design, false);
        if !coords.is_empty() {
            let (mut sx, mut sy) = (start_x, start_y);
            scale_vector_coords(&mut coords, &mut sx, &mut sy, settings);
            let speed = speed_options_for(settings, settings.engrave_power);
            let block = make_vector_block(
                &coords,
                settings.engrave_feed,
                sx,
                sy,
                &settings.board_name,
                rapid,
                flip,
                &speed,
            )?;
            append_block(&mut data, &block, settings.engrave_passes.max(1));
        }
    }

    // Vector cut.
    if settings.do_cut && !cut.is_empty() {
        let mut coords = order_vector_coords(cut, settings, design, true);
        if !coords.is_empty() {
            let (mut sx, mut sy) = (start_x, start_y);
            scale_vector_coords(&mut coords, &mut sx, &mut sy, settings);
            let speed = speed_options_for(settings, settings.cut_power);
            let block = make_vector_block(
                &coords,
                settings.cut_feed,
                sx,
                sy,
                &settings.board_name,
                rapid,
                flip,
                &speed,
            )?;
            append_block(&mut data, &block, settings.cut_passes.max(1));
        }
    }

    if data.len() < 4 {
        return Err(K40Error::msg("No laser data was generated."));
    }
    Ok(data)
}

/// Generates the EGV data of a G-code job (the "Run G-Code" operation of
/// `k40_whisperer.py`). The feed of each path point is used, as in the
/// original, so `feed` of the EGV options is `None`.
pub fn build_gcode_egv(job: &GcodeJob, settings: &JobSettings) -> Result<Vec<u8>> {
    if job.ecoords.is_empty() {
        return Err(K40Error::msg("No laser data was generated."));
    }
    let design = if settings.input_csys {
        [0.0_f64; 4]
    } else {
        job.bounds
    };
    let rotated = get_design_bounds(design, settings.rotate);
    let (start_x, start_y) = (start_x_of(settings, rotated), rotated[3]);
    let flip = flip_x_offset(settings, rotated);
    let rapid = rapid_feed_rate(settings);
    let mut coords = job.ecoords.clone();
    mirror_rotate_vector(&mut coords, design, settings.mirror, settings.rotate);
    let (mut sx, mut sy) = (start_x, start_y);
    scale_vector_coords(&mut coords, &mut sx, &mut sy, settings);
    let mut egv = Egv::new();
    egv.set_speed_options(speed_options_for(settings, settings.gcode_power));
    let opts = EgvOptions {
        start_x: sx,
        start_y: sy,
        units: Units::In,
        feed: None,
        board_name: settings.board_name.clone(),
        raster_step: 0.0,
        flip_x_offset: flip,
        rapid_feed_rate: rapid,
        use_laser: true,
    };
    egv.make_egv_data(&coords, &opts)?;
    let block = egv.into_bytes();
    let mut data: Vec<u8> = vec![b'I'];
    append_block(&mut data, &block, settings.gcode_passes.max(1));
    Ok(data)
}

/// Andrew monotone chain convex hull (port of `convexHullecoords` in
/// `convex_hull.py`): a closed ecoords loop with loop id 1.
pub fn convex_hull_ecoords(points: &[(f64, f64)]) -> Vec<ECoord> {
    let mut pts: Vec<(f64, f64)> = points
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    if pts.len() < 2 {
        return Vec::new();
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2
            && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0
        {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2
            && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0
        {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    if lower.len() < 2 {
        return Vec::new();
    }
    let mut out: Vec<ECoord> = lower.iter().map(|&(x, y)| ECoord::new(x, y, 1)).collect();
    out.push(ECoord::new(lower[0].0, lower[0].1, 1));
    out
}

/// Offsets a closed convex loop outward by `gap` with round joins. This
/// replaces the Pyclipper offset of `offset_eccords` in the original.
pub fn offset_hull_ecoords(hull: &[ECoord], gap: f64) -> Vec<ECoord> {
    if hull.is_empty() || gap <= 0.0 {
        return hull.to_vec();
    }
    let mut v: Vec<(f64, f64)> = hull.iter().map(|c| (c.x, c.y)).collect();
    if v.len() >= 2 && v[0] == *v.last().unwrap() {
        v.pop();
    }
    let n = v.len();
    if n < 3 {
        return hull.to_vec();
    }
    let loop_id = hull[0].loop_id;
    let mut area = 0.0;
    for i in 0..n {
        let (x1, y1) = v[i];
        let (x2, y2) = v[(i + 1) % n];
        area += x1 * y2 - x2 * y1;
    }
    let ccw = area > 0.0;
    let mut normals: Vec<(f64, f64)> = Vec::with_capacity(n);
    for i in 0..n {
        let (x1, y1) = v[i];
        let (x2, y2) = v[(i + 1) % n];
        let (dx, dy) = (x2 - x1, y2 - y1);
        let len = (dx * dx + dy * dy).sqrt();
        if len == 0.0 {
            normals.push((0.0, 0.0));
        } else if ccw {
            normals.push((dy / len, -dx / len));
        } else {
            normals.push((-dy / len, dx / len));
        }
    }
    // Arc tolerance (inches) and angle step of the round joins.
    let tol = 0.00025_f64;
    let tau = std::f64::consts::TAU;
    let mut out: Vec<(f64, f64)> = Vec::new();
    for i in 0..n {
        let prev = normals[(i + n - 1) % n];
        let cur = normals[i];
        let a0 = prev.1.atan2(prev.0);
        let a1 = cur.1.atan2(cur.0);
        let mut delta = a1 - a0;
        if ccw {
            while delta < 0.0 {
                delta += tau;
            }
            while delta > tau {
                delta -= tau;
            }
        } else {
            while delta > 0.0 {
                delta -= tau;
            }
            while delta < -tau {
                delta += tau;
            }
        }
        let step = if gap > tol {
            (2.0 * (1.0 - (tol / gap).min(1.0)).acos()).max(1e-3)
        } else {
            std::f64::consts::PI / 16.0
        };
        let steps = ((delta.abs() / step).ceil() as usize).clamp(1, 64);
        for s in 0..=steps {
            let a = a0 + delta * (s as f64 / steps as f64);
            out.push((v[i].0 + a.cos() * gap, v[i].1 + a.sin() * gap));
        }
        let next = (i + 1) % n;
        out.push((v[next].0 + cur.0 * gap, v[next].1 + cur.1 * gap));
    }
    if let Some(first) = out.first().copied() {
        out.push(first);
    }
    out.into_iter()
        .map(|(x, y)| ECoord::new(x, y, loop_id))
        .collect()
}

/// Coordinates of the trace boundary (port of `make_trace_path`).
///
/// `vector_sets` are the unmodified design ecoords in inches (cut, engrave
/// and G-code points). `raster_hull` are the dark extents of the raster scan
/// lines (`RasterEcoords::hull_points`). `design` is the design bounds
/// without rotation.
pub fn trace_coords(
    vector_sets: &[Vec<ECoord>],
    raster_hull: &[[f64; 2]],
    design: [f64; 4],
    start: (f64, f64),
    settings: &JobSettings,
) -> Vec<ECoord> {
    let rotated = get_design_bounds(design, settings.rotate);
    let mut points: Vec<(f64, f64)> = Vec::new();
    for set in vector_sets {
        let mut coords = set.clone();
        mirror_rotate_vector(&mut coords, design, settings.mirror, settings.rotate);
        points.extend(coords.iter().map(|c| (c.x, c.y)));
    }
    let (xs, ys) = laser_scales(settings);
    let xs = if xs == 0.0 { 1.0 } else { xs };
    let ys = if ys == 0.0 { 1.0 } else { ys };
    for p in raster_hull {
        points.push((p[0] / xs + rotated[0], p[1] / ys));
    }
    if points.is_empty() {
        return Vec::new();
    }
    let hull = convex_hull_ecoords(&points);
    if hull.is_empty() {
        return Vec::new();
    }
    let mut trace = offset_hull_ecoords(&hull, settings.trace_gap_mm / 25.4);
    let (mut sx, mut sy) = start;
    scale_vector_coords(&mut trace, &mut sx, &mut sy, settings);
    trace
}

/// Generates the EGV data of the boundary trace operation (port of
/// `Trace_Eng` and the trace block of `send_data`).
pub fn build_trace_egv(
    vector_sets: &[Vec<ECoord>],
    raster_hull: &[[f64; 2]],
    design: [f64; 4],
    settings: &JobSettings,
) -> Result<Vec<u8>> {
    let rotated = get_design_bounds(design, settings.rotate);
    let (start_x, start_y) = (start_x_of(settings, rotated), rotated[3]);
    let coords = trace_coords(
        vector_sets,
        raster_hull,
        design,
        (start_x, start_y),
        settings,
    );
    if coords.is_empty() {
        return Err(K40Error::msg("No trace data to follow"));
    }
    let mut egv = Egv::new();
    egv.set_speed_options(speed_options_for(settings, settings.trace_power));
    let opts = EgvOptions {
        start_x,
        start_y,
        units: Units::In,
        feed: Some(settings.trace_speed),
        board_name: settings.board_name.clone(),
        raster_step: 0.0,
        flip_x_offset: flip_x_offset(settings, rotated),
        rapid_feed_rate: rapid_feed_rate(settings),
        use_laser: settings.trace_w_laser,
    };
    egv.make_egv_data(&coords, &opts)?;
    let block = egv.into_bytes();
    let mut data: Vec<u8> = vec![b'I'];
    append_block(&mut data, &block, 1);
    Ok(data)
}

/// Removes the text header of a K40 Whisperer EGV file, if present.
pub fn strip_egv_header(bytes: &[u8]) -> &[u8] {
    const MARKER: &[u8] = b"%0%0%0%0%";
    if bytes.starts_with(b"Document type") {
        if let Some(pos) = bytes.windows(MARKER.len()).position(|w| w == MARKER) {
            return &bytes[pos + MARKER.len()..];
        }
    }
    bytes
}

/// Writes the EGV data in the same text format as
/// `write_egv_to_file` in `k40_whisperer.py`.
pub fn egv_file_text(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 80);
    out.extend_from_slice(b"Document type : LHYMICRO-GL file\n");
    out.extend_from_slice(b"Creator-Software: K40 Whisperer\n");
    out.extend_from_slice(b"\n");
    out.extend_from_slice(b"%0%0%0%0%");
    out.extend_from_slice(data);
    out
}
