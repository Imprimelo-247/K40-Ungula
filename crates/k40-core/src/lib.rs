//! Core library of K40 Whisperer, ported to Rust.
//!
//! Source of the port: <https://github.com/stephenhouser/k40-whisperer>
//! (K40 Whisperer, Copyright (C) Scorch www.scorchworks.com, GPL-3.0-or-later).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

pub mod dxf;
pub mod egv;
pub mod gcode;
pub mod job;
pub mod laser_speed;
pub mod paths;
pub mod svg;

pub use dxf::{DxfJob, dxf_scale, load_dxf};
pub use egv::{ECoord, Egv, EgvOptions, Units, strip_redundant_codes};
pub use gcode::{GcodeJob, load_gcode};
pub use job::{
    JobSettings, build_dxf_egv, build_egv, build_gcode_egv, clip_segment_rect, ecoords_lengths,
    egv_file_text, estimate_raster_time, estimate_vector_time, format_time, gcode_time,
    raster_for_job, strip_egv_header, svg_lines_y_up,
};
pub use paths::{optimize_paths, point_inside_polygon, sort_paths};
pub use laser_speed::{LaserSpeed, ParsedSpeedCode, SpeedOptions};
pub use svg::{SvgJob, VectorPart, load_svg};

use std::fmt;

/// Errors that the Python reference raises as exceptions.
#[derive(Debug, Clone, PartialEq)]
pub enum K40Error {
    /// Invalid or unexpected value, with the same meaning as the Python `Exception`.
    Message(String),
}

pub type Result<T> = std::result::Result<T, K40Error>;

impl K40Error {
    pub fn msg(text: impl Into<String>) -> Self {
        K40Error::Message(text.into())
    }
}

impl fmt::Display for K40Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            K40Error::Message(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for K40Error {}

/// Mimics Python `round(x, digits)` for floats: rounds the exact binary value,
/// ties to even, to `digits` decimal places.
pub fn py_round(x: f64, digits: usize) -> f64 {
    format!("{:.*}", digits, x).parse::<f64>().unwrap_or(x)
}

/// Mimics Python `round(x)` (no digits): integer nearest, ties to even.
pub fn py_round_int(x: f64) -> i64 {
    x.round_ties_even() as i64
}
