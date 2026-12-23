//! Tests for the raster preparation: halftone (dither), tone curve and scales.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use k40_core::job::{
    JobSettings, halftone_val_map, prepare_raster_image, raster_ecoords,
};
use k40_core::svg::RasterImage;

fn solid(w: usize, h: usize, value: u8) -> RasterImage {
    RasterImage {
        width: w,
        height: h,
        gray: vec![value; w * h],
    }
}

fn no_halftone() -> JobSettings {
    JobSettings {
        halftone: false,
        ..JobSettings::default()
    }
}

#[test]
fn tone_curve_matches_python_reference() {
    // Values computed with the reference `generate_bezier` and `interpolate`.
    let map = halftone_val_map(2.5, 0.5, 3.5);
    for (v, expected) in [
        (0usize, 0u8),
        (32, 77),
        (64, 136),
        (128, 188),
        (192, 223),
        (224, 239),
        (255, 255),
    ] {
        assert_eq!(map[v], expected, "val_map[{}]", v);
    }
    // Monotonic and identity when the curve is disabled.
    assert!(map.windows(2).all(|p| p[0] <= p[1]));
    let identity = halftone_val_map(2.5, 0.5, 0.0);
    assert!(identity.iter().enumerate().all(|(i, &v)| v == i as u8));
}

#[test]
fn threshold_without_halftone() {
    let image = RasterImage {
        width: 4,
        height: 1,
        gray: vec![0, 127, 128, 255],
    };
    let out = prepare_raster_image(&image, &no_halftone()).unwrap();
    assert_eq!(out.gray, vec![0, 0, 255, 255]);
    let inverted = prepare_raster_image(
        &image,
        &JobSettings {
            negate: true,
            ..no_halftone()
        },
    )
    .unwrap();
    assert_eq!(inverted.gray, vec![255, 255, 0, 0]);
}

#[test]
fn halftone_keeps_solids_and_dithers_gray() {
    let settings = JobSettings::default();
    assert!(settings.halftone);
    let black = prepare_raster_image(&solid(16, 16, 0), &settings).unwrap();
    assert!(black.gray.iter().all(|&v| v == 0));
    let white = prepare_raster_image(&solid(16, 16, 255), &settings).unwrap();
    assert!(white.gray.iter().all(|&v| v == 255));

    let gray = prepare_raster_image(&solid(16, 16, 128), &settings).unwrap();
    assert!(gray.gray.iter().all(|&v| v == 0 || v == 255));
    let dark = gray.gray.iter().filter(|&&v| v == 0).count();
    // The tone curve makes 128 lighter (188), so only the dark minority
    // stays black, but not zero.
    assert!(dark > 10 && dark < 128, "dark pixels: {}", dark);
}

#[test]
fn halftone_dpi_groups_pixels() {
    let image = RasterImage {
        width: 8,
        height: 8,
        gray: (0..64)
            .map(|i| {
                let x = i % 8;
                let y = i / 8;
                ((x * 30 + y * 7) % 256) as u8
            })
            .collect(),
    };
    let fine = JobSettings {
        raster_dpi: 500.0,
        halftone_dpi: 500.0,
        ..JobSettings::default()
    };
    let coarse = JobSettings {
        raster_dpi: 500.0,
        halftone_dpi: 250.0,
        ..JobSettings::default()
    };
    let a = prepare_raster_image(&image, &fine).unwrap();
    let b = prepare_raster_image(&image, &coarse).unwrap();
    assert_eq!((a.width, a.height), (8, 8));
    assert_eq!((b.width, b.height), (8, 8));
    assert!(a.gray.iter().all(|&v| v == 0 || v == 255));
    assert!(b.gray.iter().all(|&v| v == 0 || v == 255));
    assert_ne!(a.gray, b.gray);
    // A dot of 2 input pixels gives 2x2 blocks of the same value.
    for y in (0..8).step_by(2) {
        for x in (0..8).step_by(2) {
            let v = b.gray[y * 8 + x];
            assert_eq!(b.gray[y * 8 + x + 1], v);
            assert_eq!(b.gray[(y + 1) * 8 + x], v);
            assert_eq!(b.gray[(y + 1) * 8 + x + 1], v);
        }
    }
}

#[test]
fn scales_and_rotary_change_the_image_size() {
    let base = no_halftone();
    let image = solid(10, 10, 255);
    let x2 = JobSettings {
        laser_x_scale: 2.0,
        ..base.clone()
    };
    let out = prepare_raster_image(&image, &x2).unwrap();
    assert_eq!((out.width, out.height), (20, 10));

    let y15 = JobSettings {
        laser_y_scale: 1.5,
        ..base.clone()
    };
    let out = prepare_raster_image(&image, &y15).unwrap();
    assert_eq!((out.width, out.height), (10, 15));

    // Rotary off: the rotary scale has no effect.
    let off = JobSettings {
        rotary: false,
        rotary_scale: 2.0,
        ..base.clone()
    };
    let out = prepare_raster_image(&image, &off).unwrap();
    assert_eq!((out.width, out.height), (10, 10));

    // Rotary on: vertical scale is multiplied by the rotary scale.
    let on = JobSettings {
        rotary: true,
        rotary_scale: 2.0,
        ..base
    };
    let out = prepare_raster_image(&image, &on).unwrap();
    assert_eq!((out.width, out.height), (10, 20));
}

#[test]
fn raster_ecoords_over_halftone_image() {
    let settings = JobSettings::default();
    let image = prepare_raster_image(&solid(20, 20, 128), &settings).unwrap();
    let step = 2.0;
    let raster = raster_ecoords(&image, settings.raster_dpi, step, false).unwrap();
    assert!(!raster.ecoords.is_empty());
    assert!(raster.n_scanlines > 0);
    assert!(raster.length_in > 0.0);
}

#[test]
fn old_settings_json_uses_new_defaults() {
    let loaded: JobSettings = serde_json::from_str("{}").unwrap();
    assert!(loaded.halftone);
    assert_eq!(loaded.halftone_dpi, 500.0);
    assert_eq!(loaded.bezier_m1, 2.5);
    assert_eq!(loaded.bezier_m2, 0.5);
    assert_eq!(loaded.bezier_weight, 3.5);
    assert_eq!(loaded.laser_x_scale, 1.0);
    assert_eq!(loaded.laser_y_scale, 1.0);
    assert!(!loaded.rotary);
    assert_eq!(loaded.rotary_scale, 1.0);
}
