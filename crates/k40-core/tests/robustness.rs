//! Regression tests for malformed, huge and nested G-code and DXF input.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use k40_core::dxf::load_dxf;
use k40_core::gcode::load_gcode;

fn assert_close(got: f64, want: f64, what: &str) {
    assert!(
        (got - want).abs() <= 1e-6,
        "{}: got {}, want {}",
        what,
        got,
        want
    );
}

// ---------------------------------------------------------------- G-code

#[test]
fn gcode_comments_do_not_loop() {
    // The old scanner looped forever on a comment that starts with `)` and `(`.
    let job = load_gcode(") ( G1 X1 Y1\nG1 X2 Y2\n").unwrap();
    assert_eq!(job.ecoords.len(), 1);

    // Nested comments end at the matching closing parenthesis.
    let job = load_gcode("G21\n(a (b) c) G1 X1 Y1\n").unwrap();
    assert_eq!(job.ecoords.len(), 1);
    assert_close(job.ecoords[0].x, 1.0 / 25.4, "x");
    assert_close(job.ecoords[0].y, 1.0 / 25.4, "y");
}

#[test]
fn gcode_rejects_non_finite_coordinates() {
    let huge = format!("G1 X{} Y0\n", "9".repeat(400));
    let err = load_gcode(&huge).unwrap_err().to_string();
    assert!(err.contains("non-finite"), "{}", err);
    let huge_y = format!("G1 X0 Y{} \n", "9".repeat(400));
    let err = load_gcode(&huge_y).unwrap_err().to_string();
    assert!(err.contains("non-finite"), "{}", err);
}

#[test]
fn gcode_expression_depth_is_limited() {
    let open = "[".repeat(100);
    let close = "]".repeat(100);
    let text = format!("#1={}1{}\nG1 X#1 Y0\n", open, close);
    let err = load_gcode(&text).unwrap_err().to_string();
    assert!(err.contains("EXP-6"), "{}", err);
}

#[test]
fn gcode_g_code_rounding_uses_six_significant_digits() {
    let text = "G21\nG90\nG1 X1 Y0\nG91\nG1 X5 Y0\nG90.0000001\nG1 X10 Y0\n";
    let job = load_gcode(text).unwrap();
    // The last move is absolute: X10, not incremental X15.
    let last = job.ecoords.last().expect("ecoords");
    assert_close(last.x, 10.0 / 25.4, "x");
}

#[test]
fn gcode_variable_uses_last_definition() {
    let text = "#1=10\n#1=20\nG21\nG1 X#1 Y0\n";
    let job = load_gcode(text).unwrap();
    assert_close(job.ecoords[0].x, 20.0 / 25.4, "x");
}

// ------------------------------------------------------------------- DXF

fn dxf_text(sections: &[&str]) -> String {
    let mut out = String::new();
    for section in sections {
        out.push_str("0\nSECTION\n2\n");
        out.push_str(section);
    }
    out.push_str("0\nEOF\n");
    out
}

fn entities(body: &str) -> String {
    format!("ENTITIES\n{}0\nENDSEC\n", body)
}

#[test]
fn dxf_rejects_huge_arc() {
    let text = dxf_text(&[&entities(
        "0\nARC\n8\n0\n10\n0\n20\n0\n40\n1e15\n50\n0\n51\n90\n",
    )]);
    let err = load_dxf(text.as_bytes(), None).unwrap_err().to_string();
    assert!(err.contains("ARC/CIRCLE") || err.contains("segment"), "{}", err);
}

#[test]
fn dxf_rejects_binary_empty_and_missing_section() {
    let binary = b"AutoCAD Binary DXF\r\n\x1a\x00";
    assert!(load_dxf(binary, None).is_err());
    assert!(load_dxf(b"  \r\n\t", None).is_err());
    assert!(load_dxf(b"0\nLINE\n8\n0\n0\nEOF\n", None).is_err());
}

#[test]
fn dxf_lwpolyline_without_flag_is_valid() {
    let text = dxf_text(&[&entities(
        "0\nLWPOLYLINE\n8\n0\n90\n2\n10\n0\n20\n0\n10\n10\n20\n0\n",
    )]);
    let job = load_dxf(text.as_bytes(), None).unwrap();
    assert_eq!(job.cut_lines.len(), 1);
    assert_eq!(job.cut_lines[0], [0.0, 0.0, 10.0, 0.0]);
}

#[test]
fn dxf_insert_without_base_point_uses_origin() {
    let blocks = "BLOCKS\n0\nBLOCK\n8\n0\n2\nNB\n70\n0\n\
                  0\nLINE\n8\n0\n10\n0\n20\n0\n11\n10\n21\n0\n\
                  0\nENDBLK\n8\n0\n0\nENDSEC\n";
    let text = dxf_text(&[
        blocks,
        &entities("0\nINSERT\n8\n0\n2\nNB\n10\n5\n20\n5\n"),
    ]);
    let job = load_dxf(text.as_bytes(), None).unwrap();
    assert_eq!(job.cut_lines.len(), 1);
    assert_eq!(job.cut_lines[0], [5.0, 5.0, 15.0, 5.0]);
}

#[test]
fn dxf_nested_insert_composes_transforms() {
    let blocks = "BLOCKS\n\
        0\nBLOCK\n8\n0\n2\nINNER\n70\n0\n10\n0\n20\n0\n\
        0\nLINE\n8\n0\n10\n0\n20\n0\n11\n10\n21\n0\n\
        0\nENDBLK\n8\n0\n\
        0\nBLOCK\n8\n0\n2\nOUTER\n70\n0\n10\n0\n20\n0\n\
        0\nINSERT\n8\n0\n2\nINNER\n10\n5\n20\n0\n41\n2\n42\n2\n\
        0\nENDBLK\n8\n0\n0\nENDSEC\n";
    let text = dxf_text(&[
        blocks,
        &entities("0\nINSERT\n8\n0\n2\nOUTER\n10\n0\n20\n10\n50\n90\n"),
    ]);
    let job = load_dxf(text.as_bytes(), None).unwrap();
    assert_eq!(job.cut_lines.len(), 1);
    let line = job.cut_lines[0];
    assert_close(line[0], 0.0, "x0");
    assert_close(line[1], 15.0, "y0");
    assert_close(line[2], 0.0, "x1");
    assert_close(line[3], 35.0, "y1");
}

fn layer_table(layers: &[(&str, i64)]) -> String {
    let mut out = String::from("TABLES\n0\nTABLE\n2\nLAYER\n");
    for (name, color) in layers {
        out.push_str(&format!("0\nLAYER\n2\n{}\n70\n0\n62\n{}\n", name, color));
    }
    out.push_str("0\nENDTAB\n0\nENDSEC\n");
    out
}

#[test]
fn dxf_block_layer_zero_inherits_layer_and_byblock_color() {
    let blocks = "BLOCKS\n\
        0\nBLOCK\n8\n0\n2\nBLK\n70\n0\n10\n0\n20\n0\n\
        0\nLINE\n8\n0\n62\n0\n10\n0\n20\n0\n11\n10\n21\n0\n\
        0\nENDBLK\n8\n0\n0\nENDSEC\n";

    // Insert on an ENGRAVE layer: the block line becomes an engrave line.
    let table = layer_table(&[("Cut", 7), ("Engrave", 7), ("Hidden", -1)]);
    let text = dxf_text(&[
        &table,
        blocks,
        &entities("0\nINSERT\n8\nEngrave\n2\nBLK\n10\n0\n20\n0\n"),
    ]);
    let job = load_dxf(text.as_bytes(), None).unwrap();
    assert_eq!(job.cut_lines.len(), 0);
    assert_eq!(job.engrave_lines.len(), 1);

    // Insert on a hidden layer: the block line is omitted.
    let text = dxf_text(&[
        &table,
        blocks,
        &entities("0\nINSERT\n8\nHidden\n2\nBLK\n10\n0\n20\n0\n"),
    ]);
    let job = load_dxf(text.as_bytes(), None).unwrap();
    assert_eq!(job.cut_lines.len(), 0);
    assert_eq!(job.engrave_lines.len(), 0);

    // BYBLOCK color takes the color of the INSERT (5 = blue = engrave).
    let text = dxf_text(&[
        &table,
        blocks,
        &entities("0\nINSERT\n8\nCut\n62\n5\n2\nBLK\n10\n0\n20\n0\n"),
    ]);
    let job = load_dxf(text.as_bytes(), None).unwrap();
    assert_eq!(job.cut_lines.len(), 0);
    assert_eq!(job.engrave_lines.len(), 1);
}
