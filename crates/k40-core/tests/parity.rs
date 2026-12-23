//! Parity tests against fixtures generated from the Python reference
//! (`scripts/gen_fixtures.py`).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use k40_core::dxf::load_dxf;
use k40_core::egv::{ECoord, Egv, EgvOptions, Units, strip_redundant_codes};
use k40_core::gcode::load_gcode;
use k40_core::job::{JobSettings, build_dxf_egv, mirror_rotate_vector, raster_ecoords};
use k40_core::laser_speed::LaserSpeed;
use k40_core::paths::optimize_paths;
use k40_core::svg::RasterImage;

fn fixture(name: &str) -> serde_json::Value {
    let path = format!("{}/tests/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {}", path, e));
    serde_json::from_str(&text).expect("valid fixture JSON")
}

#[test]
fn speed_codes_match_python() {
    let cases = fixture("speed_cases.json");
    let cases = cases.as_array().expect("array");
    assert!(!cases.is_empty());
    for case in cases {
        let speed = case["mm_per_second"].as_f64().unwrap();
        let raster_step = case["raster_step"].as_f64().unwrap();
        let board = case["board"].as_str().unwrap();
        let gear = case["gear"].as_i64().map(|g| g as i32);
        let d_ratio = case["d_ratio"].as_f64().unwrap();
        let expected = case["expected"].as_str().unwrap();
        let decoded = case["decoded"].as_f64().unwrap();

        let code = LaserSpeed::get_code_from_speed(speed, raster_step.abs(), board, d_ratio, gear)
            .unwrap_or_else(|e| panic!("{:?}: {}", case, e));
        assert_eq!(&code, expected, "case {:?}", case);

        let back = LaserSpeed::get_speed_from_code(expected, board)
            .unwrap_or_else(|e| panic!("decode {:?}: {}", expected, e));
        let tolerance = 1e-9 * decoded.abs().max(1.0);
        assert!(
            (back - decoded).abs() <= tolerance,
            "decode {}: got {} expected {}",
            expected,
            back,
            decoded
        );
    }
}

fn ecoords_from_json(value: &serde_json::Value) -> Vec<ECoord> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let row = row.as_array().unwrap();
            let mut point = ECoord::new(
                row[0].as_f64().unwrap(),
                row[1].as_f64().unwrap(),
                row[2].as_i64().unwrap() as i32,
            );
            if row.len() == 5 {
                point.feed = Some(row[3].as_f64().unwrap());
                point.spindle = Some(row[4].as_f64().unwrap());
            }
            point
        })
        .collect()
}

#[test]
fn raster_matches_python() {
    let cases = fixture("raster_cases.json");
    let cases = cases.as_array().expect("array");
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let width = case["width"].as_u64().unwrap() as usize;
        let height = case["height"].as_u64().unwrap() as usize;
        let dpi = case["dpi"].as_f64().unwrap();
        let gray: Vec<u8> = case["gray"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u8)
            .collect();
        let step = case["raster_step_mils"].as_f64().unwrap();
        let negate = case["negate"].as_bool().unwrap();
        let engrave_up = case["engrave_up"].as_bool().unwrap();
        let feed = case["feed"].as_f64().unwrap();
        let start_y = case["start_y_in"].as_f64().unwrap();
        let expected_coords = ecoords_from_json(&case["ecoords"]);
        let expected_egv = case["expected"].as_str().unwrap().as_bytes();

        let image = RasterImage {
            width,
            height,
            gray,
        };
        let raster = raster_ecoords(&image, dpi, step, negate)
            .unwrap_or_else(|e| panic!("{}: {}", name, e));
        assert_eq!(raster.ecoords.len(), expected_coords.len(), "{}", name);
        for (i, (got, exp)) in raster
            .ecoords
            .iter()
            .zip(expected_coords.iter())
            .enumerate()
        {
            // Tolerance of 1e-9: serde_json (without the float_roundtrip
            // feature) can differ from Python by 1 ULP when reading decimals.
            assert_eq!(got.loop_id, exp.loop_id, "{}: ecoord {}", name, i);
            assert!(
                (got.x - exp.x).abs() <= 1e-9 && (got.y - exp.y).abs() <= 1e-9,
                "{}: ecoord {} position ({}, {}) vs ({}, {})",
                name,
                i,
                got.x,
                got.y,
                exp.x,
                exp.y
            );
        }
        let tol = 1e-9 * case["length_in"].as_f64().unwrap().abs().max(1.0);
        assert!(
            (raster.length_in - case["length_in"].as_f64().unwrap()).abs() <= tol,
            "{}: length {} vs {}",
            name,
            raster.length_in,
            case["length_in"]
        );
        assert_eq!(
            raster.n_scanlines as u64,
            case["n_scanlines"].as_u64().unwrap(),
            "{}",
            name
        );

        let mut egv = Egv::new();
        let opts = EgvOptions {
            start_x: 0.0,
            start_y,
            units: Units::In,
            feed: Some(feed),
            board_name: "LASER-M2".to_string(),
            raster_step: if engrave_up { step } else { -step },
            flip_x_offset: 0.0,
            rapid_feed_rate: 0.0,
            use_laser: true,
        };
        egv.make_egv_data(&raster.ecoords, &opts)
            .unwrap_or_else(|e| panic!("{}: {}", name, e));
        let data = strip_redundant_codes(&egv.into_bytes());
        assert_eq!(
            String::from_utf8_lossy(&data),
            String::from_utf8_lossy(expected_egv),
            "{}",
            name
        );
    }
}

#[test]
fn egv_data_matches_python() {
    let cases = fixture("egv_cases.json");
    let cases = cases.as_array().expect("array");
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let coords = ecoords_from_json(&case["ecoords"]);
        let opts_json = &case["opts"];
        let opts = EgvOptions {
            start_x: opts_json["start_x"].as_f64().unwrap(),
            start_y: opts_json["start_y"].as_f64().unwrap(),
            units: match opts_json["units"].as_str().unwrap() {
                "in" => Units::In,
                "mm" => Units::Mm,
                other => panic!("unit {}", other),
            },
            feed: opts_json["feed"].as_f64(),
            board_name: opts_json["board_name"].as_str().unwrap().to_string(),
            raster_step: opts_json["raster_step"].as_f64().unwrap(),
            flip_x_offset: opts_json["flip_x_offset"].as_f64().unwrap(),
            rapid_feed_rate: opts_json["rapid_feed_rate"].as_f64().unwrap(),
            use_laser: opts_json["use_laser"].as_bool().unwrap(),
        };
        let expected = case["expected"].as_str().unwrap().as_bytes();

        let mut egv = Egv::new();
        egv.make_egv_data(&coords, &opts)
            .unwrap_or_else(|e| panic!("{}: {}", name, e));
        let mut data = egv.into_bytes();
        if case["strip_redundant"].as_bool().unwrap() {
            data = strip_redundant_codes(&data);
        }
        if data != expected {
            let position = data
                .iter()
                .zip(expected.iter())
                .position(|(a, b)| a != b)
                .unwrap_or(data.len().min(expected.len()));
            let start = position.saturating_sub(20);
            panic!(
                "{}: mismatch at byte {} (got {} bytes, expected {} bytes)\n got: {:?}\n exp: {:?}",
                name,
                position,
                data.len(),
                expected.len(),
                String::from_utf8_lossy(&data[start..(start + 60).min(data.len())]),
                String::from_utf8_lossy(&expected[start..(start + 60).min(expected.len())]),
            );
        }
    }
}

fn plain_coords(value: &serde_json::Value) -> Vec<ECoord> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let row = row.as_array().unwrap();
            ECoord::new(
                row[0].as_f64().unwrap(),
                row[1].as_f64().unwrap(),
                row[2].as_i64().unwrap() as i32,
            )
        })
        .collect()
}

fn assert_same_coords(got: &[ECoord], expected: &[ECoord], context: &str) {
    assert_eq!(got.len(), expected.len(), "{}: length", context);
    for (i, (g, e)) in got.iter().zip(expected.iter()).enumerate() {
        assert_eq!(g.loop_id, e.loop_id, "{}: item {} loop", context, i);
        assert!(
            (g.x - e.x).abs() <= 1e-12 && (g.y - e.y).abs() <= 1e-12,
            "{}: item {}: got ({}, {}) expected ({}, {})",
            context,
            i,
            g.x,
            g.y,
            e.x,
            e.y
        );
    }
}

#[test]
fn optimize_paths_matches_python() {
    let cases = fixture("paths_cases.json");
    let cases = cases.as_array().expect("array");
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let coords = plain_coords(&case["ecoords"]);
        let inside = optimize_paths(&coords, true);
        let expected = plain_coords(&case["inside_check_true"]);
        assert_same_coords(&inside, &expected, &format!("{} (inside_check=true)", name));
        let plain = optimize_paths(&coords, false);
        let expected = plain_coords(&case["inside_check_false"]);
        assert_same_coords(&plain, &expected, &format!("{} (inside_check=false)", name));
    }
}

#[test]
fn mirror_rotate_matches_python() {
    let cases = fixture("mirror_cases.json");
    let cases = cases.as_array().expect("array");
    assert!(!cases.is_empty());
    for case in cases {
        let mut coords = plain_coords(&case["coords"]);
        let bounds: Vec<f64> = case["design_bounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        let design = [bounds[0], bounds[1], bounds[2], bounds[3]];
        let mirror = case["mirror"].as_bool().unwrap();
        let rotate = case["rotate"].as_bool().unwrap();
        mirror_rotate_vector(&mut coords, design, mirror, rotate);
        let expected = plain_coords(&case["expected"]);
        assert_same_coords(
            &coords,
            &expected,
            &format!("mirror={} rotate={}", mirror, rotate),
        );
    }
}

fn assert_close(got: f64, exp: f64, what: &str) {
    let tol = 1e-9 * exp.abs().max(1.0);
    assert!(
        (got - exp).abs() <= tol,
        "{}: got {} expected {}",
        what,
        got,
        exp
    );
}

#[test]
fn gcode_matches_python() {
    let cases = fixture("gcode_cases.json");
    let cases = cases.as_array().expect("array");
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let text = case["text"].as_str().unwrap();
        let job = load_gcode(text).unwrap_or_else(|e| panic!("{}: {}", name, e));
        let expected = case["ecoords"].as_array().unwrap();
        assert_eq!(
            job.ecoords.len(),
            expected.len(),
            "{}: number of ecoords",
            name
        );
        for (i, (got, exp)) in job.ecoords.iter().zip(expected.iter()).enumerate() {
            let exp = exp.as_array().unwrap();
            let what = format!("{} ecoord {}", name, i);
            assert_eq!(
                got.loop_id,
                exp[2].as_i64().unwrap() as i32,
                "{}: loop",
                what
            );
            assert_close(got.x, exp[0].as_f64().unwrap(), &format!("{} x", what));
            assert_close(got.y, exp[1].as_f64().unwrap(), &format!("{} y", what));
            assert_close(
                got.feed.unwrap_or(0.0),
                exp[3].as_f64().unwrap(),
                &format!("{} feed", what),
            );
            assert_close(
                got.spindle.unwrap_or(0.0),
                exp[4].as_f64().unwrap(),
                &format!("{} spindle", what),
            );
        }
        let bounds = case["bounds"].as_array().unwrap();
        for (k, bound) in bounds.iter().enumerate() {
            assert_close(
                job.bounds[k],
                bound.as_f64().unwrap(),
                &format!("{} bounds[{}]", name, k),
            );
        }
        let messages: Vec<&str> = case["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m.as_str().unwrap())
            .collect();
        assert_eq!(job.warnings, messages, "{}: messages", name);
    }
}

#[test]
fn gcode_variables_and_expressions() {
    // The Python 3.11 reference fails on expressions (bad regex escape in
    // re.split), so this test checks the intended G-code math directly.
    let text = "#1=10\n#2=[#1*2+5]\nG21\nG1 X#1 Y#1 F100\n\
                G1 X#2 Y[ABS[-2]]\nG1 X[SIN[30]+COS[60]] Y1\n";
    let job = load_gcode(text).unwrap();
    let mm = |v: f64| v / 25.4;
    assert_eq!(job.ecoords.len(), 3);
    assert_close(job.ecoords[0].x, mm(10.0), "p0 x");
    assert_close(job.ecoords[0].y, mm(10.0), "p0 y");
    assert_close(job.ecoords[1].x, mm(25.0), "p1 x");
    assert_close(job.ecoords[1].y, mm(2.0), "p1 y");
    assert_close(job.ecoords[2].x, mm(1.0), "p2 x");
    assert_close(job.ecoords[2].y, mm(1.0), "p2 y");
    assert_eq!(job.ecoords[0].loop_id, 2);
    // Feed is scaled to inches like the original: F100 with G21 is 100/25.4 in/min.
    assert_close(
        job.ecoords[1].feed.unwrap_or(0.0),
        100.0 / 25.4,
        "feed",
    );
}

#[test]
fn gcode_p_word_aborts_with_error() {
    let text = "G0 X0 Y0\nG2 X1 Y1 I0.5 J0.5 P2\n";
    let err = load_gcode(text).unwrap_err().to_string();
    assert!(err.contains("Aborting G-Code Reading"), "{}", err);
}

// `mixed_mm` expected cut lines for the INSERT block were regenerated with
// the corrected affine transform (the Python reference misplaces scaled and
// rotated block entities). All other lines match the Python reference.
#[test]
fn dxf_matches_python() {
    let data: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/dxf_cases.json")).unwrap();
    for case in data.as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let text = case["text"].as_str().unwrap();
        let job = load_dxf(text.as_bytes(), None).unwrap_or_else(|e| panic!("{}: {}", name, e));
        assert_eq!(
            job.declared_units,
            case["declared_units"].as_str().unwrap(),
            "{}: declared units",
            name
        );
        assert_eq!(job.units, case["units"].as_str().unwrap(), "{}: units", name);
        assert_close(
            job.scale,
            case["scale"].as_f64().unwrap(),
            &format!("{} scale", name),
        );
        for (key, got) in [("cut", &job.cut_lines), ("engrave", &job.engrave_lines)] {
            let expected = case[key].as_array().unwrap();
            assert_eq!(
                got.len(),
                expected.len(),
                "{}: number of {} lines",
                name,
                key
            );
            for (i, (line, exp)) in got.iter().zip(expected.iter()).enumerate() {
                let exp = exp.as_array().unwrap();
                for k in 0..4 {
                    assert_close(
                        line[k],
                        exp[k].as_f64().unwrap(),
                        &format!("{} {}[{}][{}]", name, key, i, k),
                    );
                }
            }
        }
        let mut got_messages = job.messages.clone();
        got_messages.sort();
        let mut exp_messages: Vec<String> = case["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m.as_str().unwrap().to_string())
            .collect();
        exp_messages.sort();
        assert_eq!(got_messages, exp_messages, "{}: messages", name);
    }
}

#[test]
fn dxf_builds_egv() {
    let data: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/dxf_cases.json")).unwrap();
    let cases = data.as_array().unwrap();
    let mixed = &cases[0];
    let text = mixed["text"].as_str().unwrap();
    let job = load_dxf(text.as_bytes(), None).unwrap();
    let settings = JobSettings::default();
    let egv = build_dxf_egv(&job, &settings).unwrap();
    assert!(egv.len() > 4);
    assert_eq!(egv[0], b'I');
    assert_eq!(*egv.last().unwrap(), b'E');
    // Mirror and rotate change the data but keep it valid.
    let mirrored = build_dxf_egv(
        &job,
        &JobSettings {
            mirror: true,
            ..JobSettings::default()
        },
    )
    .unwrap();
    assert!(mirrored.len() > 4);
    assert_ne!(egv, mirrored);
    let rotated = build_dxf_egv(
        &job,
        &JobSettings {
            rotate: true,
            ..JobSettings::default()
        },
    )
    .unwrap();
    assert!(rotated.len() > 4);
    assert_ne!(egv, rotated);
    // Only hidden lines give no laser data.
    let hidden = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nHidden\n62\n-1\n10\n0\n20\n0\n11\n5\n21\n5\n\
0\nENDSEC\n0\nEOF\n";
    let empty_job = load_dxf(hidden.as_bytes(), None).unwrap();
    assert!(empty_job.cut_lines.is_empty());
    assert!(build_dxf_egv(&empty_job, &settings).is_err());
    // Unitless with an explicit choice uses that scale.
    let unitless = &cases[1];
    let text = unitless["text"].as_str().unwrap();
    let job = load_dxf(text.as_bytes(), Some("Inches")).unwrap();
    assert_eq!(job.units, "Inches");
    assert_eq!(job.scale, 1.0);
    assert!(!job.units_assumed);
    let assumed = load_dxf(text.as_bytes(), None).unwrap();
    assert!(assumed.units_assumed);
    assert_eq!(assumed.units, "Millimeters");
}
