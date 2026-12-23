//! Tests for the boundary trace: convex hull, offset and trace EGV.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use k40_core::egv::ECoord;
use k40_core::job::{
    JobSettings, build_trace_egv, convex_hull_ecoords, offset_hull_ecoords, trace_coords,
};

fn rect_ecoords(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<ECoord> {
    vec![
        ECoord::new(x0, y0, 1),
        ECoord::new(x1, y0, 1),
        ECoord::new(x1, y1, 1),
        ECoord::new(x0, y1, 1),
        ECoord::new(x0, y0, 1),
    ]
}

fn bounds(coords: &[ECoord]) -> (f64, f64, f64, f64) {
    let mut b = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for c in coords {
        b.0 = b.0.min(c.x);
        b.1 = b.1.max(c.x);
        b.2 = b.2.min(c.y);
        b.3 = b.3.max(c.y);
    }
    b
}

#[test]
fn convex_hull_of_rectangle_is_closed_loop() {
    let mut pts: Vec<(f64, f64)> = vec![(0.2, 0.5), (0.5, 0.5)];
    for p in rect_ecoords(0.0, 0.0, 1.0, 1.0) {
        pts.push((p.x, p.y));
    }
    let hull = convex_hull_ecoords(&pts);
    // 4 corners plus the closing point.
    assert_eq!(hull.len(), 5);
    assert_eq!((hull[0].x, hull[0].y), (hull[4].x, hull[4].y));
    assert!(hull.iter().all(|c| c.loop_id == 1));
    let (xmin, xmax, ymin, ymax) = bounds(&hull);
    assert_eq!((xmin, xmax, ymin, ymax), (0.0, 1.0, 0.0, 1.0));
    // Interior points (0.2, 0.5) and (0.5, 0.5) are not vertices.
    assert!(hull.iter().all(|c| !(c.x == 0.5 && c.y == 0.5)));
}

#[test]
fn offset_keeps_distance_and_rounds_corners() {
    let hull = convex_hull_ecoords(
        &rect_ecoords(0.0, 0.0, 1.0, 1.0)
            .iter()
            .map(|c| (c.x, c.y))
            .collect::<Vec<_>>(),
    );
    let gap = 0.1;
    let out = offset_hull_ecoords(&hull, gap);
    assert!(out.len() > hull.len());
    assert_eq!((out[0].x, out[0].y), (out[out.len() - 1].x, out[out.len() - 1].y));
    let (xmin, xmax, ymin, ymax) = bounds(&out);
    assert!((xmin + gap).abs() < 1e-9, "xmin {}", xmin);
    assert!((xmax - (1.0 + gap)).abs() < 1e-9, "xmax {}", xmax);
    assert!((ymin + gap).abs() < 1e-9, "ymin {}", ymin);
    assert!((ymax - (1.0 + gap)).abs() < 1e-9, "ymax {}", ymax);
    // Every point is outside the original square and not inside it.
    for c in &out {
        let inside = c.x > 0.0 + 1e-9 && c.x < 1.0 - 1e-9 && c.y > 0.0 + 1e-9 && c.y < 1.0 - 1e-9;
        assert!(!inside, "point inside the design: ({}, {})", c.x, c.y);
    }
    // The corner is rounded around the square vertex (0, 0): the point at
    // 45 degrees is at distance gap from the vertex.
    let corner = out
        .iter()
        .min_by(|a, b| {
            let da = (a.x + gap).powi(2) + (a.y + gap).powi(2);
            let db = (b.x + gap).powi(2) + (b.y + gap).powi(2);
            da.total_cmp(&db)
        })
        .unwrap();
    let r = (corner.x.powi(2) + corner.y.powi(2)).sqrt();
    assert!((r - gap).abs() < 1e-6, "arc radius {} at ({}, {})", r, corner.x, corner.y);
    // No output point is farther from the square vertex than the gap.
    for c in &out {
        let d = (c.x.min(0.0).powi(2) + c.y.min(0.0).powi(2)).sqrt();
        assert!(d <= gap + 1e-9, "point too far: ({}, {})", c.x, c.y);
    }
    // Gap zero gives the hull unchanged.
    assert_eq!(offset_hull_ecoords(&hull, 0.0).len(), hull.len());
}

#[test]
fn trace_coords_around_vectors_and_raster() {
    let settings = JobSettings {
        trace_gap_mm: 25.4 * 0.05,
        ..JobSettings::default()
    };
    let design = [0.0, 1.0, 0.0, 1.0];
    let coords = trace_coords(
        &[rect_ecoords(0.1, 0.1, 0.9, 0.9)],
        &[],
        design,
        (0.0, 1.0),
        &settings,
    );
    assert!(!coords.is_empty());
    let (xmin, xmax, _ymin, _ymax) = bounds(&coords);
    assert!((xmin - 0.05).abs() < 1e-6, "xmin {}", xmin);
    assert!((xmax - 0.95).abs() < 1e-6, "xmax {}", xmax);

    // Raster extents alone also give a trace boundary; the raster hull is
    // divided by the laser scale before the hull and scaled again after.
    let hull_points = [[0.2, 0.2], [0.8, 0.2], [0.2, 0.8], [0.8, 0.8]];
    let scaled = JobSettings {
        trace_gap_mm: 0.0,
        laser_x_scale: 2.0,
        ..JobSettings::default()
    };
    let raster_trace = trace_coords(&[], &hull_points, design, (0.0, 1.0), &scaled);
    let (rx0, rx1, _, ry1) = bounds(&raster_trace);
    // After the final scale the raster boundary returns to its page position.
    assert!((rx0 - 0.2).abs() < 1e-6, "rx0 {}", rx0);
    assert!((rx1 - 0.8).abs() < 1e-6, "rx1 {}", rx1);
    assert!((ry1 - 0.8).abs() < 1e-6, "ry1 {}", ry1);

    // No data: no trace.
    assert!(trace_coords(&[], &[], design, (0.0, 1.0), &settings).is_empty());
}

#[test]
fn build_trace_egv_makes_data() {
    let settings = JobSettings::default();
    let design = [0.0, 1.0, 0.0, 1.0];
    let sets = vec![rect_ecoords(0.1, 0.1, 0.9, 0.9)];
    let egv = build_trace_egv(&sets, &[], design, &settings).unwrap();
    assert!(egv.starts_with(b"I"));
    assert!(egv.len() > 10);
    let laser_on = JobSettings {
        trace_w_laser: true,
        ..JobSettings::default()
    };
    let egv_on = build_trace_egv(&sets, &[], design, &laser_on).unwrap();
    assert_ne!(egv, egv_on);
    // Nothing to trace.
    assert!(build_trace_egv(&[], &[], design, &settings).is_err());
}

#[test]
fn laser_scale_applies_to_vector_jobs() {
    // LaserXscale/LaserYscale scale the vector coordinates and the start
    // point in the original `send_data`.
    let job = k40_core::gcode::GcodeJob {
        ecoords: vec![
            ECoord {
                x: 0.5,
                y: 0.5,
                loop_id: 1,
                feed: Some(100.0),
                spindle: Some(1.0),
            },
            ECoord {
                x: 1.0,
                y: 1.0,
                loop_id: 1,
                feed: Some(100.0),
                spindle: Some(1.0),
            },
        ],
        bounds: [0.5, 1.0, 0.5, 1.0],
        warnings: Vec::new(),
    };
    let normal = k40_core::job::build_gcode_egv(&job, &JobSettings::default()).unwrap();
    let scaled = k40_core::job::build_gcode_egv(
        &job,
        &JobSettings {
            laser_x_scale: 2.0,
            laser_y_scale: 1.5,
            ..JobSettings::default()
        },
    )
    .unwrap();
    assert_ne!(normal, scaled);
}
