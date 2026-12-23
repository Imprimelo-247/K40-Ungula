//! Tests for the options added for parity with the original:
//! rotary rapid speed and `HomeUR` (horizontal mirror in the EGV).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use k40_core::egv::{ECoord, Egv};
use k40_core::gcode::GcodeJob;
use k40_core::job::{JobSettings, build_egv, build_gcode_egv};
use k40_core::laser_speed::{DEFAULT_D_RATIO, LaserSpeed, SpeedOptions};
use k40_core::svg::load_svg;

fn point(x: f64, y: f64, feed: f64) -> ECoord {
    ECoord {
        x,
        y,
        loop_id: 1,
        feed: Some(feed),
        spindle: Some(1.0),
    }
}

fn gcode_job() -> GcodeJob {
    GcodeJob {
        ecoords: vec![point(0.5, 0.5, 100.0), point(1.0, 1.0, 100.0)],
        bounds: [0.5, 1.0, 0.5, 1.0],
        warnings: Vec::new(),
    }
}

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <rect x="2" y="2" width="16" height="16" fill="none" stroke="#ff0000" stroke-width="0.3"/>
</svg>"##;

#[test]
fn rotary_rapid_speed_only_applies_with_rotary() {
    let job = gcode_job();
    let fast = JobSettings {
        rotary: true,
        rotary_rapid_speed: 40.0,
        ..JobSettings::default()
    };
    let slow = JobSettings {
        rotary: true,
        rotary_rapid_speed: 0.0,
        ..JobSettings::default()
    };
    let off = JobSettings {
        rotary: false,
        rotary_rapid_speed: 40.0,
        ..JobSettings::default()
    };
    let default = JobSettings::default();
    let fast_egv = build_gcode_egv(&job, &fast).unwrap();
    let slow_egv = build_gcode_egv(&job, &slow).unwrap();
    let off_egv = build_gcode_egv(&job, &off).unwrap();
    let default_egv = build_gcode_egv(&job, &default).unwrap();
    assert_ne!(fast_egv, slow_egv);
    // Without the rotary fixture the rapid speed is ignored.
    assert_eq!(off_egv, default_egv);
    // Same with SVG vectors.
    let svg = load_svg(SVG.as_bytes()).unwrap();
    let fast_egv = build_egv(SVG.as_bytes(), &svg, &fast).unwrap();
    let slow_egv = build_egv(SVG.as_bytes(), &svg, &slow).unwrap();
    assert_ne!(fast_egv, slow_egv);
}

#[test]
fn home_ur_mirrors_the_x_axis() {
    let job = gcode_job();
    let normal = build_gcode_egv(&job, &JobSettings::default()).unwrap();
    let home_ur = build_gcode_egv(
        &job,
        &JobSettings {
            home_ur: true,
            ..JobSettings::default()
        },
    )
    .unwrap();
    assert_ne!(normal, home_ur);
    // The mirrored job is valid EGV data.
    assert!(home_ur.starts_with(b"I"));
    assert!(home_ur.len() > 4);

    // SVG vectors and raster also change with HomeUR.
    let svg = load_svg(SVG.as_bytes()).unwrap();
    let normal_svg = build_egv(SVG.as_bytes(), &svg, &JobSettings::default()).unwrap();
    let home_svg = build_egv(
        SVG.as_bytes(),
        &svg,
        &JobSettings {
            home_ur: true,
            ..JobSettings::default()
        },
    )
    .unwrap();
    assert_ne!(normal_svg, home_svg);
}

#[test]
fn advanced_speed_options_match_meerk40t_rules() {
    let mut opts = SpeedOptions {
        raster_step_second: Some(0.0),
        power_value: Some(500),
        ..SpeedOptions::default()
    };
    let code =
        LaserSpeed::get_code_from_speed_with_options(12.7, 2.0, "M3", &opts).unwrap();
    assert!(code.contains("G002G000W500"), "{}", code);
    let parsed = LaserSpeed::parse_speed_code(&code).unwrap();
    assert_eq!(parsed.raster_step, 2);
    assert_eq!(parsed.raster_step_second, 0);
    assert_eq!(parsed.power_value, Some(500));

    // fix_speeds uses the 11148 slope instead of 12120.
    let normal = LaserSpeed::get_code_from_speed(12.7, 0.0, "M2", DEFAULT_D_RATIO, None).unwrap();
    opts.power_value = None;
    opts.fix_speeds = true;
    let corrected =
        LaserSpeed::get_code_from_speed_with_options(12.7, 0.0, "M2", &opts).unwrap();
    assert_ne!(corrected, normal);

    // fix_limit keeps a speed over 240 mm/s instead of using 19.05.
    opts.fix_speeds = false;
    opts.fix_limit = true;
    let fast = LaserSpeed::get_code_from_speed_with_options(300.0, 0.0, "M2", &opts).unwrap();
    let limited = LaserSpeed::get_code_from_speed(300.0, 0.0, "M2", DEFAULT_D_RATIO, None).unwrap();
    assert_ne!(fast, limited);
    let fast_speed = LaserSpeed::get_speed_from_code(&fast, "M2").unwrap();
    assert!((fast_speed - 300.0).abs() < 0.05, "{}", fast_speed);

    // A forced acceleration 4 changes the code.
    opts.fix_limit = false;
    opts.acceleration = Some(4);
    let forced = LaserSpeed::get_code_from_speed_with_options(100.0, 0.0, "M2", &opts).unwrap();
    assert_ne!(forced, normal);
}

#[test]
fn old_settings_load_with_defaults_for_new_fields() {
    let json = r#"{"board_name":"LASER-M2","cut_feed":10.0}"#;
    let settings: JobSettings = serde_json::from_str(json).unwrap();
    assert!(!settings.home_ur);
    assert_eq!(settings.rotary_rapid_speed, 0.0);
    assert!(!settings.rotary);
    assert!(settings.show_power);
    assert!(settings.show_test);
    assert_eq!(settings.max_power, 30.0);
    assert_eq!(settings.raster_power, 0.5);
    assert_eq!(settings.engrave_power, 0.5);
    assert_eq!(settings.cut_power, 0.5);
    assert_eq!(settings.gcode_power, 0.5);
    assert_eq!(settings.trace_power, 0.5);
    assert_eq!(settings.test_power, 0.5);
    assert_eq!(settings.test_time_ms, 250);
    assert!(!settings.pwm_hardware);
    assert!(!settings.pwm_speedcode);
    assert!(!settings.fix_speeds);
    assert!(!settings.fix_limit);
    assert!(!settings.fix_lows);
    assert_eq!(settings.acceleration, 0);
    assert!(settings.raster_horizontal);
}

#[test]
fn m3_speed_code_power_needs_hardware_and_speedcode_options() {
    let job = gcode_job();
    let base = JobSettings {
        board_name: "LASER-M3".to_string(),
        pwm_hardware: true,
        pwm_speedcode: true,
        max_power: 30.0,
        gcode_power: 0.5,
        ..JobSettings::default()
    };
    let with_w = build_gcode_egv(&job, &base).unwrap();
    assert!(
        String::from_utf8_lossy(&with_w).contains("W150"),
        "missing W150"
    );
    let without_hardware = build_gcode_egv(
        &job,
        &JobSettings {
            pwm_hardware: false,
            ..base.clone()
        },
    )
    .unwrap();
    assert!(!String::from_utf8_lossy(&without_hardware).contains('W'));
    let without_speedcode = build_gcode_egv(
        &job,
        &JobSettings {
            pwm_speedcode: false,
            ..base
        },
    )
    .unwrap();
    assert!(!String::from_utf8_lossy(&without_speedcode).contains('W'));
}

#[test]
fn board_names_accept_short_and_laser_forms_and_reject_unknown() {
    let short = LaserSpeed::get_code_from_speed(12.7, 0.0, "M2", DEFAULT_D_RATIO, None).unwrap();
    let long = LaserSpeed::get_code_from_speed(12.7, 0.0, "LASER-M2", DEFAULT_D_RATIO, None).unwrap();
    let lower = LaserSpeed::get_code_from_speed(12.7, 0.0, "laser-m2", DEFAULT_D_RATIO, None).unwrap();
    assert_eq!(short, "CV1410801013001231");
    assert_eq!(long, short);
    assert_eq!(lower, short);
    assert_eq!(
        LaserSpeed::get_speed_from_code(&short, "LASER-M2").unwrap(),
        12.7
    );
    assert!(LaserSpeed::get_code_from_speed(12.7, 0.0, "X9", DEFAULT_D_RATIO, None).is_err());
    assert!(LaserSpeed::get_speed_from_code(&short, "X9").is_err());
    let egv = Egv::new();
    assert_eq!(egv.make_speed(Some(12.7), "M2", 0.0).unwrap(), short.as_bytes());
    assert_eq!(
        egv.make_speed(Some(12.7), "LASER-M2", 0.0).unwrap(),
        short.as_bytes()
    );
    assert!(egv.make_speed(Some(12.7), "X9", 0.0).is_err());
    // LASER-M3 uses the LASER-M2 speed codes, as `egv.py` does.
    let m3 = LaserSpeed::get_code_from_speed(12.7, 0.0, "LASER-M3", DEFAULT_D_RATIO, None).unwrap();
    assert_eq!(m3, short);
    assert_eq!(
        LaserSpeed::get_code_from_speed(12.7, 0.0, "M3", DEFAULT_D_RATIO, None).unwrap(),
        short
    );
    assert_eq!(
        LaserSpeed::get_speed_from_code(&short, "LASER-M3").unwrap(),
        12.7
    );
    assert_eq!(
        egv.make_speed(Some(12.7), "M3", 0.0).unwrap(),
        short.as_bytes()
    );
    assert_eq!(
        egv.make_speed(Some(12.7), "LASER-M3", 0.0).unwrap(),
        short.as_bytes()
    );
}
