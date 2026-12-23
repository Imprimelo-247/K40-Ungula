//! Tests for job options that change the start point and mirror of a job:
//! `input_csys` (`Use Input CSYS`).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use k40_core::egv::ECoord;
use k40_core::gcode::GcodeJob;
use k40_core::job::{JobSettings, build_gcode_egv};

fn gcode_job() -> GcodeJob {
    let mut a = ECoord::new(0.5, 0.5, 1);
    a.feed = Some(100.0);
    a.spindle = Some(1.0);
    let mut b = ECoord::new(1.0, 1.0, 1);
    b.feed = Some(100.0);
    b.spindle = Some(1.0);
    GcodeJob {
        ecoords: vec![a, b],
        bounds: [0.5, 1.0, 0.5, 1.0],
        warnings: Vec::new(),
    }
}

#[test]
fn input_csys_defaults_to_off() {
    let loaded: JobSettings = serde_json::from_str("{}").unwrap();
    assert!(!loaded.input_csys);
}

#[test]
fn input_csys_changes_gcode_start_point() {
    let job = gcode_job();
    let normal = build_gcode_egv(&job, &JobSettings::default()).unwrap();
    let csys = build_gcode_egv(
        &job,
        &JobSettings {
            input_csys: true,
            ..JobSettings::default()
        },
    )
    .unwrap();
    // Without the page bounds the job starts at (0, 0) instead of (xmin, ymax)
    // and moves to the same points.
    assert_ne!(normal, csys);
}

#[test]
fn input_csys_mirrors_around_zero() {
    let job = gcode_job();
    let base = JobSettings {
        mirror: true,
        ..JobSettings::default()
    };
    let with_bounds = build_gcode_egv(&job, &base).unwrap();
    let around_zero = build_gcode_egv(
        &job,
        &JobSettings {
            input_csys: true,
            ..base
        },
    )
    .unwrap();
    assert_ne!(with_bounds, around_zero);
}
