//! Regression tests for the SVG loader (geometry and classification).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use k40_core::job::{JobSettings, clip_segment_rect, raster_for_job};
use k40_core::svg::{load_svg, load_svg_with_resources, render_grayscale};

const DEMO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
  <rect x="4" y="4" width="30" height="20" fill="none" stroke="#ff0000" stroke-width="0.2"/>
  <circle cx="10" cy="10" r="3" fill="none" stroke="#ff0000" stroke-width="0.2"/>
  <line x1="38" y1="6" x2="54" y2="6" stroke="#0000ff" stroke-width="0.3"/>
  <rect x="8" y="28" width="16" height="8" fill="#000000"/>
</svg>"##;

#[test]
fn page_size_and_classes() {
    let job = load_svg(DEMO.as_bytes()).expect("valid svg");
    assert!((job.width_mm - 60.0).abs() < 0.05, "width {}", job.width_mm);
    assert!((job.height_mm - 40.0).abs() < 0.05, "height {}", job.height_mm);
    assert!(job.has_raster_content);
    assert_eq!(job.engrave_lines.len(), 1);
    assert!(!job.cut_lines.is_empty());
}

#[test]
fn vector_fill_stays_in_the_raster_image() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <rect x="2" y="2" width="16" height="16" fill="#ff0000" stroke="#ff0000" stroke-width="0.3"/>
</svg>"##;
    let job = load_svg(svg.as_bytes()).unwrap();
    assert!(!job.cut_lines.is_empty());
    let image = render_grayscale(svg.as_bytes(), 254.0).unwrap();
    assert_eq!((image.width, image.height), (200, 200));
    let px = |x: usize, y: usize| image.gray[y * image.width + x];
    // Center is dark (the red fill), the page margin is white.
    assert!(px(100, 100) < 100, "center {}", px(100, 100));
    assert!(px(5, 5) > 240, "corner {}", px(5, 5));

    // A vector path without fill draws no pixels in the raster.
    let no_fill = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <rect x="2" y="2" width="16" height="16" fill="none" stroke="#0000ff" stroke-width="1"/>
</svg>"##;
    let job2 = load_svg(no_fill.as_bytes()).unwrap();
    assert!(!job2.engrave_lines.is_empty());
    assert!(!job2.has_raster_content);
    let image2 = render_grayscale(no_fill.as_bytes(), 254.0).unwrap();
    assert!(
        image2.gray.iter().all(|&g| g > 240),
        "the stroke of a vector path was rasterized"
    );
}

#[test]
fn circle_stays_on_the_circle() {
    let job = load_svg(DEMO.as_bytes()).expect("valid svg");
    // The circle is centered at (10, 10) mm with radius 3 mm. Every cut line
    // that is not part of the rectangle must lie on the circle.
    let mut circle_segments = 0;
    for line in &job.cut_lines {
        let in_rect = |x: f64, y: f64| {
            (3.9..=34.1).contains(&x) && (3.9..=24.1).contains(&y) && {
                let on_x = (x - 4.0).abs() < 0.05 || (x - 34.0).abs() < 0.05;
                let on_y = (y - 4.0).abs() < 0.05 || (y - 24.0).abs() < 0.05;
                on_x || on_y
            }
        };
        if in_rect(line[0], line[1]) && in_rect(line[2], line[3]) {
            continue;
        }
        circle_segments += 1;
        for (x, y) in [(line[0], line[1]), (line[2], line[3])] {
            let r = ((x - 10.0).powi(2) + (y - 10.0).powi(2)).sqrt();
            assert!(
                (r - 3.0).abs() < 0.05,
                "point ({}, {}) is at radius {} (segment {:?})",
                x,
                y,
                r,
                line
            );
        }
        let len = ((line[2] - line[0]).powi(2) + (line[3] - line[1]).powi(2)).sqrt();
        assert!(len < 1.0, "circle segment too long: {:?}", line);
    }
    assert!(circle_segments > 8, "circle has {} segments", circle_segments);
}

#[test]
fn vector_parts_split_by_color_and_subpath() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="20mm" viewBox="0 0 30 20">
  <path d="M 2 2 L 8 2 L 8 8 Z M 12 2 L 18 2" fill="none" stroke="#ff0000" stroke-width="0.2"/>
  <line x1="2" y1="15" x2="20" y2="15" stroke="#00aa00" stroke-width="0.2"/>
</svg>"##;
    let job = load_svg(svg.as_bytes()).unwrap();
    // Two subpaths in red plus one green line: three separate parts.
    assert_eq!(job.parts.len(), 3);
    assert_eq!(job.parts[0].color, [255, 0, 0]);
    assert_eq!(job.parts[1].color, [255, 0, 0]);
    assert_eq!(job.parts[2].color, [0, 170, 0]);
    assert!(!job.cut_lines.is_empty());
    // Non red/blue strokes stay out of the default K40 lists, but they are
    // available as parts for the profile palette.
    assert_eq!(job.engrave_lines.len(), 0);
    assert_eq!(job.cut_lines.len(), job.parts[0].lines.len() + job.parts[1].lines.len());
    assert!(!job.has_raster_content);
}

#[test]
fn raster_fill_keeps_page_position_with_viewbox() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <g transform="translate(5,5)">
    <rect x="5" y="5" width="10" height="10" fill="#000000"/>
  </g>
</svg>"##;
    let image = render_grayscale(svg.as_bytes(), 254.0).unwrap();
    assert_eq!((image.width, image.height), (200, 200));
    let px = |x: usize, y: usize| image.gray[y * image.width + x];
    assert!(px(150, 150) < 100, "lower-right pixel {}", px(150, 150));
    assert!(px(50, 50) > 240, "upper-left pixel {}", px(50, 50));
}

#[test]
fn segments_are_clipped_to_the_work_area() {
    let rect = [0.0, 0.0, 10.0, 10.0];
    assert_eq!(
        clip_segment_rect(-5.0, 5.0, 5.0, 5.0, rect),
        Some([0.0, 5.0, 5.0, 5.0])
    );
    assert_eq!(
        clip_segment_rect(20.0, 0.0, 20.0, 10.0, rect),
        None
    );
    assert_eq!(
        clip_segment_rect(-5.0, -5.0, 15.0, 15.0, rect),
        Some([0.0, 0.0, 10.0, 10.0])
    );
}

#[test]
fn raster_outside_the_work_area_is_white() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
  <rect x="0" y="0" width="40" height="20" fill="#ff0000" stroke="#ff0000" stroke-width="0.2"/>
</svg>"##;
    let mut job = load_svg(svg.as_bytes()).unwrap();
    let settings = JobSettings {
        halftone: false,
        ..JobSettings::default()
    };
    // Only the left 20 mm of the page are inside the work area.
    job.clip_rect_mm = Some([0.0, 0.0, 20.0, 20.0]);
    let image = raster_for_job(svg.as_bytes(), &job, &settings).unwrap();
    let w = image.width;
    let left = image.gray[(image.height / 2) * w + w / 4];
    let right = image.gray[(image.height / 2) * w + (w * 3) / 4];
    assert!(left < 100, "inside the area is dark: {}", left);
    assert!(right > 240, "outside the area is white: {}", right);
}

#[test]
fn raster_keeps_group_clip_and_opacity() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <defs><clipPath id="half"><rect x="0" y="0" width="10" height="20"/></clipPath></defs>
  <g clip-path="url(#half)" opacity="0.5">
    <rect x="0" y="0" width="20" height="20" fill="#000000"/>
  </g>
</svg>"##;
    let image = render_grayscale(svg.as_bytes(), 254.0).unwrap();
    let px = |x: usize, y: usize| image.gray[y * image.width + x];
    let left = px(50, 100);
    assert!(
        (80..=180).contains(&left),
        "left half has group opacity: {}",
        left
    );
    assert!(px(150, 100) > 240, "clip removes the right half");
}

#[test]
fn raster_keeps_group_mask() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <defs><mask id="half"><rect x="0" y="0" width="10" height="20" fill="#ffffff"/></mask></defs>
  <rect x="0" y="0" width="20" height="20" fill="#000000" mask="url(#half)"/>
</svg>"##;
    let image = render_grayscale(svg.as_bytes(), 254.0).unwrap();
    let px = |x: usize, y: usize| image.gray[y * image.width + x];
    assert!(px(50, 100) < 100, "mask keeps the left half");
    assert!(px(150, 100) > 240, "mask hides the right half");
}

#[test]
fn gradient_fill_of_vector_path_stays_in_raster() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0" stop-color="#000000"/>
      <stop offset="1" stop-color="#ffffff"/>
    </linearGradient>
  </defs>
  <rect x="0" y="0" width="20" height="20" fill="url(#g)" stroke="#ff0000" stroke-width="0.2"/>
</svg>"##;
    let job = load_svg(svg.as_bytes()).unwrap();
    assert!(!job.cut_lines.is_empty());
    assert!(job.has_raster_content);
    let image = job.render_grayscale(254.0).unwrap();
    let px = |x: usize, y: usize| image.gray[y * image.width + x];
    let left = px(20, 100);
    let right = px(180, 100);
    assert!(left + 20 < right, "gradient goes from dark to light: {} / {}", left, right);
    assert!(right < 245, "the white end is not outside the gradient: {}", right);
}

#[test]
fn red_stroke_text_becomes_vector_and_keeps_its_fill() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="20mm" viewBox="0 0 30 20">
  <text x="2" y="15" font-family="sans-serif" font-size="12" fill="#000000" stroke="#ff0000" stroke-width="0.1">H</text>
</svg>"##;
    let job = load_svg(svg.as_bytes()).unwrap();
    assert!(!job.cut_lines.is_empty(), "red stroked text is vector cut");
    assert!(job.has_raster_content, "text fill stays in the raster");
    let image = job.render_grayscale(254.0).unwrap();
    assert!(
        image.gray.iter().any(|&g| g < 100),
        "the text fill is painted in the raster image"
    );
}

#[test]
fn relative_image_is_loaded_only_from_resources_dir() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("k40_svg_test_{}_{}", std::process::id(), stamp));
    let res = root.join("res");
    fs::create_dir_all(&res).unwrap();
    let inside = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20"><rect width="20" height="20" fill="#000000"/></svg>"##;
    fs::write(res.join("inside.svg"), inside).unwrap();
    fs::write(root.join("outside.svg"), inside).unwrap();

    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <image href="./inside.svg" x="0" y="0" width="20" height="20"/>
</svg>"##;
    let job = load_svg_with_resources(svg.as_bytes(), Some(&res)).unwrap();
    let image = job.render_grayscale(254.0).unwrap();
    assert!(
        image.gray[100 * image.width + 100] < 100,
        "relative image inside the folder is painted"
    );
    assert!(job.warnings.is_empty(), "warnings: {:?}", job.warnings);

    let blocked = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <image href="../outside.svg" x="0" y="0" width="20" height="20"/>
</svg>"##;
    let job = load_svg_with_resources(blocked.as_bytes(), Some(&res)).unwrap();
    let image = job.render_grayscale(254.0).unwrap();
    assert!(
        image.gray.iter().all(|&g| g > 240),
        "parent folder image is not painted"
    );
    assert!(
        job.warnings.iter().any(|w| w.contains("imagen externa")),
        "blocked image warning: {:?}",
        job.warnings
    );

    let no_dir = load_svg(svg.as_bytes()).unwrap();
    let image = no_dir.render_grayscale(254.0).unwrap();
    assert!(image.gray.iter().all(|&g| g > 240));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn svg_without_size_warns_and_uses_the_viewbox() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
  <rect width="10" height="10" fill="#000000"/>
</svg>"##;
    let job = load_svg(svg.as_bytes()).unwrap();
    assert!(
        job.warnings.iter().any(|w| w.contains("ancho o alto")),
        "missing size warning: {:?}",
        job.warnings
    );
    assert!(job.width_mm > 0.0 && job.height_mm > 0.0);
}

#[test]
fn raster_keeps_group_filter() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <defs>
    <filter id="blur" x="-20%" y="-20%" width="140%" height="140%">
      <feGaussianBlur stdDeviation="1"/>
    </filter>
  </defs>
  <g filter="url(#blur)">
    <rect x="6" y="6" width="8" height="8" fill="#000000"/>
  </g>
</svg>"##;
    let image = render_grayscale(svg.as_bytes(), 254.0).unwrap();
    let px = |x: usize, y: usize| image.gray[y * image.width + x];
    assert!(px(100, 100) < 50, "filtered rect center: {}", px(100, 100));
    assert!(px(100, 45) > 120, "filtered edge is gray: {}", px(100, 45));
    assert!(px(5, 5) > 240, "far corner stays white: {}", px(5, 5));
}

#[test]
fn pattern_fill_of_vector_path_stays_in_raster() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20">
  <defs>
    <pattern id="p" width="4" height="4" patternUnits="userSpaceOnUse">
      <rect x="0" y="0" width="2" height="2" fill="#000000"/>
    </pattern>
  </defs>
  <rect x="0" y="0" width="20" height="20" fill="url(#p)" stroke="#ff0000" stroke-width="0.2"/>
</svg>"##;
    let job = load_svg(svg.as_bytes()).unwrap();
    assert!(!job.cut_lines.is_empty());
    assert!(job.has_raster_content);
    let image = job.render_grayscale(254.0).unwrap();
    let dark = image.gray.iter().filter(|&&g| g < 100).count();
    let light = image.gray.iter().filter(|&&g| g > 240).count();
    assert!(dark > 1000, "pattern dark squares: {}", dark);
    assert!(light > 1000, "pattern gaps: {}", light);
}

#[test]
fn svgz_file_loads() {
    use std::io::Write;
    let mut encoder =
        flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(DEMO.as_bytes()).unwrap();
    let gz = encoder.finish().unwrap();
    let job = load_svg(&gz).unwrap();
    assert!((job.width_mm - 60.0).abs() < 0.05);
    assert!(!job.cut_lines.is_empty());
}
