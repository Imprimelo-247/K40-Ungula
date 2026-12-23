//! SVG loader based on `usvg` and `resvg`.
//!
//! Replaces `svg_reader.py` (lxml + Inkscape). Same rules as K40 Whisperer:
//! - stroke close to red (255, 0, 0) -> vector cut
//! - stroke close to blue (0, 0, 255) -> vector engrave
//! - everything else -> raster image
//!
//! Coordinates of the vector lines are in mm, origin at the top-left corner
//! of the page, Y down (same as `svg_reader.py` after its transform).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::borrow::Cow;
use std::io::Read;
use std::path::{Component, Path};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use usvg::tiny_skia_path::{PathSegment, Transform};

use crate::{K40Error, Result};

/// Pixels per mm with the usvg default DPI of 96.
pub const MM_PER_PX: f64 = 25.4 / 96.0;

/// Color tolerance of `svg_reader.py` (`delta = 10`).
const DELTA: u8 = 10;

/// Curve flattening tolerance in mm (same as `svg_reader.py`).
const FLATTEN_TOLERANCE_MM: f64 = 0.01;

/// Largest accepted SVG or SVGZ file.
const MAX_SVG_BYTES: usize = 64 * 1024 * 1024;
/// Largest decoded SVGZ file.
const MAX_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
/// Largest external image loaded from the SVG folder.
const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

const WARN_NO_SIZE: &str =
    "El SVG no tiene ancho o alto explícito. Se usa el tamaño del viewBox.";
const WARN_BLOCKED_IMAGE: &str = "Se ignoró una imagen externa no permitida.";
const WARN_LARGE_IMAGE: &str = "Se ignoró una imagen demasiado grande.";

static FONT_RESOLVER: LazyLock<usvg::FontdbResolver> = LazyLock::new(usvg::FontdbResolver::system);

struct ParsedSvg {
    tree: usvg::Tree,
    warnings: Vec<String>,
}

fn push_warning(list: &mut Vec<String>, warning: &str) {
    if !list.iter().any(|w| w == warning) {
        list.push(warning.to_string());
    }
}

fn push_shared_warning(list: &Arc<Mutex<Vec<String>>>, warning: &str) {
    let mut list = list.lock().unwrap_or_else(|e| e.into_inner());
    push_warning(&mut list, warning);
}

/// Decodes gzip input with a size limit. Plain SVG input also has a limit.
fn decode_svg<'a>(data: &'a [u8], limit: usize) -> Result<Cow<'a, [u8]>> {
    if data.len() > limit {
        return Err(K40Error::msg(format!(
            "SVG file is too large: {} bytes (limit {} bytes)",
            data.len(),
            limit
        )));
    }
    if data.starts_with(&[0x1f, 0x8b]) {
        let mut decoded = Vec::new();
        let mut decoder = flate2::read::GzDecoder::new(data);
        decoder
            .by_ref()
            .take(limit as u64 + 1)
            .read_to_end(&mut decoded)
            .map_err(|_| K40Error::msg("SVGZ error: malformed gzip data"))?;
        if decoded.len() > limit {
            return Err(K40Error::msg(format!(
                "SVGZ file is too large after decompression (limit {} bytes)",
                limit
            )));
        }
        Ok(Cow::Owned(decoded))
    } else {
        Ok(Cow::Borrowed(data))
    }
}

/// True when the root `<svg>` has numeric width and height attributes.
fn has_explicit_size(text: &str) -> bool {
    let Ok(doc) = usvg::roxmltree::Document::parse(text) else {
        return true;
    };
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return true;
    }
    let valid = |name: &str| {
        root.attribute(name).is_some_and(|value| {
            let value = value.trim();
            !value.is_empty() && !value.ends_with('%')
        })
    };
    valid("width") && valid("height")
}

/// Resolves an external image path inside the SVG resources folder.
fn load_safe_image(
    href: &str,
    options: &usvg::Options,
    resolvers: &usvg::Resolvers,
    default_string: &usvg::ImageHrefStringResolverFn,
) -> Option<usvg::ImageKind> {
    // URLs, absolute paths, Windows drive paths and parent traversal are blocked.
    if href.is_empty()
        || href.contains(':')
        || href.contains('\\')
        || href.starts_with('/')
    {
        return None;
    }
    let base = options.resources_dir.as_ref()?;
    let rel = Path::new(href);
    if rel.is_absolute()
        || !rel
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let base = std::fs::canonicalize(base).ok()?;
    let path = std::fs::canonicalize(base.join(rel)).ok()?;
    if !path.starts_with(&base) || !path.is_file() {
        return None;
    }
    if std::fs::metadata(&path).ok()?.len() > MAX_IMAGE_BYTES as u64 {
        return None;
    }
    default_string(href, options, resolvers)
}

/// Builds image resolvers that allow data URLs and safe relative files only.
fn safe_image_resolvers(warnings: Arc<Mutex<Vec<String>>>) -> usvg::ImageHrefResolver<'static> {
    let default_data = usvg::ImageHrefResolver::default_data_resolver();
    let data_warnings = warnings.clone();
    let resolve_data: usvg::ImageHrefDataResolverFn<'static> =
        Box::new(move |mime, data, options, resolvers| {
            if data.len() > MAX_IMAGE_BYTES {
                push_shared_warning(&data_warnings, WARN_LARGE_IMAGE);
                return None;
            }
            default_data(mime, data, options, resolvers)
        });
    let default_string = usvg::ImageHrefResolver::default_string_resolver();
    let string_warnings = warnings;
    let resolve_string: usvg::ImageHrefStringResolverFn<'static> =
        Box::new(move |href, options, resolvers| {
            let image = load_safe_image(href, options, resolvers, &default_string);
            if image.is_none() {
                push_shared_warning(&string_warnings, WARN_BLOCKED_IMAGE);
            }
            image
        });
    usvg::ImageHrefResolver {
        resolve_data,
        resolve_string,
    }
}

fn parse_tree_with_resources(
    data: &[u8],
    resources_dir: Option<&Path>,
) -> Result<ParsedSvg> {
    let decoded = decode_svg(data, MAX_SVG_BYTES.min(MAX_DECOMPRESSED_BYTES))?;
    let text = std::str::from_utf8(&decoded)
        .map_err(|_| K40Error::msg("SVG error: file is not UTF-8"))?;
    let mut warnings = Vec::new();
    if !has_explicit_size(text) {
        push_warning(&mut warnings, WARN_NO_SIZE);
    }
    let shared = Arc::new(Mutex::new(Vec::new()));
    let options = usvg::Options {
        resources_dir: resources_dir.map(Path::to_path_buf),
        ..Default::default()
    };
    let resolvers = usvg::Resolvers {
        font: &*FONT_RESOLVER,
        image_href: safe_image_resolvers(shared.clone()),
    };
    let tree = usvg::Tree::from_str(text, &options, &resolvers)
        .map_err(|e| K40Error::msg(format!("SVG error: {}", e)))?;
    for warning in shared.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
        push_warning(&mut warnings, &warning);
    }
    Ok(ParsedSvg { tree, warnings })
}

fn parse_tree(data: &[u8]) -> Result<usvg::Tree> {
    parse_tree_with_resources(data, None).map(|parsed| parsed.tree)
}

/// Vector class of a path, by stroke color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineClass {
    Cut,
    Engrave,
}

fn classify_color(color: [u8; 3]) -> Option<LineClass> {
    let (r, g, b) = (color[0], color[1], color[2]);
    if r >= 255 - DELTA && g <= DELTA && b <= DELTA {
        Some(LineClass::Cut)
    } else if r <= DELTA && g <= DELTA && b >= 255 - DELTA {
        Some(LineClass::Engrave)
    } else {
        None
    }
}

fn stroke_color(path: &usvg::Path) -> Option<[u8; 3]> {
    let stroke = path.stroke()?;
    let usvg::Paint::Color(color) = stroke.paint() else {
        return None;
    };
    Some([color.red, color.green, color.blue])
}

/// A stroked subpath with its original color. The GUI assigns a profile to
/// each part and rebuilds the cut, engrave and raster line lists from them.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorPart {
    pub color: [u8; 3],
    /// Segments `[x1, y1, x2, y2]` in mm.
    pub lines: Vec<[f64; 4]>,
}

/// Vector paths and page size of an SVG file.
#[derive(Debug, Clone, Default)]
pub struct SvgJob {
    pub width_mm: f64,
    pub height_mm: f64,
    /// Segments `[x1, y1, x2, y2]` in mm.
    pub cut_lines: Vec<[f64; 4]>,
    /// Segments `[x1, y1, x2, y2]` in mm.
    pub engrave_lines: Vec<[f64; 4]>,
    /// Segments marked as raster engrave (`Grabado`) in the GUI.
    pub raster_lines: Vec<[f64; 4]>,
    /// Every stroked subpath, separated by path and subpath.
    pub parts: Vec<VectorPart>,
    /// Page area inside the work area: `[xmin, ymin, xmax, ymax]` in mm,
    /// origin at the top-left corner of the page, Y down.
    pub clip_rect_mm: Option<[f64; 4]>,
    /// True when the SVG has content for the raster operation.
    pub has_raster_content: bool,
    /// Non-fatal notices (missing page size, blocked external images).
    pub warnings: Vec<String>,
    /// Parsed tree, shared by clones to avoid parsing the same file again.
    tree: Option<Arc<usvg::Tree>>,
    /// Tree with vector strokes removed, built once and shared by clones.
    raster_tree: Arc<OnceLock<std::result::Result<Arc<usvg::Tree>, String>>>,
}

impl SvgJob {
    pub(crate) fn has_cached_tree(&self) -> bool {
        self.tree.is_some()
    }

    fn raster_tree(&self) -> Result<Arc<usvg::Tree>> {
        let cached = self.raster_tree.get_or_init(|| {
            let tree = self
                .tree
                .as_deref()
                .ok_or_else(|| "SVG tree is not loaded".to_string())?;
            build_raster_tree(tree)
                .map(Arc::new)
                .map_err(|e| e.to_string())
        });
        match cached {
            Ok(tree) => Ok(tree.clone()),
            Err(e) => Err(K40Error::msg(e.clone())),
        }
    }

    /// Renders the non-vector content of this SVG as a grayscale image.
    pub fn render_grayscale(&self, dpi: f64) -> Result<RasterImage> {
        let tree = self.raster_tree()?;
        render_grayscale_tree(&tree, dpi)
    }

    /// Renders the whole SVG as RGBA for the preview.
    pub fn render_preview(&self, max_side: u32) -> Result<(u32, u32, Vec<u8>)> {
        let tree = self
            .tree
            .as_deref()
            .ok_or_else(|| K40Error::msg("SVG tree is not loaded"))?;
        render_preview_tree(tree, max_side)
    }
}

/// Loads the vector data of an SVG.
pub fn load_svg(data: &[u8]) -> Result<SvgJob> {
    load_svg_with_resources(data, None)
}

/// Loads the vector data of an SVG. Relative images are read only from
/// `resources_dir` (the folder of the SVG file).
pub fn load_svg_with_resources(data: &[u8], resources_dir: Option<&Path>) -> Result<SvgJob> {
    let parsed = parse_tree_with_resources(data, resources_dir)?;
    let width_mm = parsed.tree.size().width() as f64 * MM_PER_PX;
    let height_mm = parsed.tree.size().height() as f64 * MM_PER_PX;
    let tree = Arc::new(parsed.tree);
    let mut job = SvgJob {
        width_mm,
        height_mm,
        warnings: parsed.warnings,
        tree: Some(tree.clone()),
        ..Default::default()
    };
    let mut raster = false;
    collect_node(tree.root(), &mut job, &mut raster);
    job.has_raster_content = raster;
    Ok(job)
}

fn has_fill(path: &usvg::Path) -> bool {
    if !path.fill().is_some_and(|f| f.opacity().get() > 0.0) {
        return false;
    }
    // A line with the SVG default fill has a zero-area box and paints no fill.
    let bounds = path.data().bounds();
    bounds.width() > 0.0 && bounds.height() > 0.0
}

fn collect_node(group: &usvg::Group, job: &mut SvgJob, raster: &mut bool) {
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => collect_node(g, job, raster),
            usvg::Node::Path(path) => {
                if !path.is_visible() {
                    continue;
                }
                let Some(color) = stroke_color(path) else {
                    if has_fill(path) || path.stroke().is_some() {
                        *raster = true;
                    }
                    continue;
                };
                // The fill of a vector path is still raster content.
                if has_fill(path) {
                    *raster = true;
                }
                let subpaths = flatten_subpaths(path.data(), path.abs_transform());
                for lines in subpaths {
                    if lines.is_empty() {
                        continue;
                    }
                    match classify_color(color) {
                        Some(LineClass::Cut) => job.cut_lines.extend(lines.iter().copied()),
                        Some(LineClass::Engrave) => {
                            job.engrave_lines.extend(lines.iter().copied())
                        }
                        None => {}
                    }
                    job.parts.push(VectorPart { color, lines });
                }
            }
            // Flattened text is made of paths. Red/blue stroked text becomes
            // vector lines; the rest stays in the raster image.
            usvg::Node::Text(text) => collect_node(text.flattened(), job, raster),
            usvg::Node::Image(_) => *raster = true,
        }
    }
}

fn map_point(x: f64, y: f64, t: Transform) -> (f64, f64) {
    let px = t.sx as f64 * x + t.kx as f64 * y + t.tx as f64;
    let py = t.ky as f64 * x + t.sy as f64 * y + t.ty as f64;
    (px * MM_PER_PX, py * MM_PER_PX)
}

fn push_line(out: &mut Vec<[f64; 4]>, from: (f64, f64), to: (f64, f64)) {
    if from != to {
        out.push([from.0, from.1, to.0, to.1]);
    }
}

/// Flattens each subpath (each `MoveTo`) into line segments in mm.
fn flatten_subpaths(
    path: &usvg::tiny_skia_path::Path,
    transform: Transform,
) -> Vec<Vec<[f64; 4]>> {
    let mut out = Vec::new();
    let mut lines = Vec::new();
    let mut current = (0.0_f64, 0.0_f64);
    let mut start = (0.0_f64, 0.0_f64);
    let mut it = path.segments();
    while let Some(segment) = it.next() {
        match segment {
            PathSegment::MoveTo(p) => {
                if !lines.is_empty() {
                    out.push(std::mem::take(&mut lines));
                }
                let mapped = map_point(p.x as f64, p.y as f64, transform);
                current = mapped;
                start = mapped;
            }
            PathSegment::LineTo(p) => {
                let mapped = map_point(p.x as f64, p.y as f64, transform);
                push_line(&mut lines, current, mapped);
                current = mapped;
            }
            PathSegment::QuadTo(p1, p) => {
                // Flatten in page coordinates (mm) so all points share one frame.
                let p1 = map_point(p1.x as f64, p1.y as f64, transform);
                let p2 = map_point(p.x as f64, p.y as f64, transform);
                let mut points = Vec::new();
                flatten_quad(current, p1, p2, FLATTEN_TOLERANCE_MM, 0, &mut points);
                for q in points {
                    push_line(&mut lines, current, q);
                    current = q;
                }
            }
            PathSegment::CubicTo(p1, p2, p) => {
                let p1 = map_point(p1.x as f64, p1.y as f64, transform);
                let p2 = map_point(p2.x as f64, p2.y as f64, transform);
                let p3 = map_point(p.x as f64, p.y as f64, transform);
                let mut points = Vec::new();
                flatten_cubic(
                    current,
                    p1,
                    p2,
                    p3,
                    FLATTEN_TOLERANCE_MM,
                    0,
                    &mut points,
                );
                for q in points {
                    push_line(&mut lines, current, q);
                    current = q;
                }
            }
            PathSegment::Close => {
                push_line(&mut lines, current, start);
                current = start;
            }
        }
    }
    if !lines.is_empty() {
        out.push(lines);
    }
    out
}

/// Distance from point `p` to the line `a`-`b`.
fn dist_to_line(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len == 0.0 {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    ((p.0 - a.0) * dy - (p.1 - a.1) * dx).abs() / len
}

fn flatten_quad(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    tolerance: f64,
    depth: u32,
    out: &mut Vec<(f64, f64)>,
) {
    if depth >= 16 || dist_to_line(p1, p0, p2) <= tolerance {
        out.push(p2);
        return;
    }
    let mid = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
    let p01 = mid(p0, p1);
    let p12 = mid(p1, p2);
    let p012 = mid(p01, p12);
    flatten_quad(p0, p01, p012, tolerance, depth + 1, out);
    flatten_quad(p012, p12, p2, tolerance, depth + 1, out);
}

fn flatten_cubic(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    tolerance: f64,
    depth: u32,
    out: &mut Vec<(f64, f64)>,
) {
    let flat = dist_to_line(p1, p0, p3).max(dist_to_line(p2, p0, p3));
    if depth >= 16 || flat <= tolerance {
        out.push(p3);
        return;
    }
    let mid = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
    let p01 = mid(p0, p1);
    let p12 = mid(p1, p2);
    let p23 = mid(p2, p3);
    let p012 = mid(p01, p12);
    let p123 = mid(p12, p23);
    let p0123 = mid(p012, p123);
    flatten_cubic(p0, p01, p012, p0123, tolerance, depth + 1, out);
    flatten_cubic(p0123, p123, p23, p3, tolerance, depth + 1, out);
}

/// Grayscale image (0 = black, 255 = white).
#[derive(Debug, Clone)]
pub struct RasterImage {
    pub width: usize,
    pub height: usize,
    pub gray: Vec<u8>,
}

/// Renders the non-vector content of the SVG as a grayscale image.
///
/// `dpi` is the number of pixels per inch (K40 Whisperer uses 1000, or 500
/// with reduced memory).
pub fn render_grayscale(data: &[u8], dpi: f64) -> Result<RasterImage> {
    render_grayscale_with_resources(data, dpi, None)
}

/// Same as [`render_grayscale`], with a folder for relative images.
pub fn render_grayscale_with_resources(
    data: &[u8],
    dpi: f64,
    resources_dir: Option<&Path>,
) -> Result<RasterImage> {
    let parsed = parse_tree_with_resources(data, resources_dir)?;
    let raster = build_raster_tree(&parsed.tree)?;
    render_grayscale_tree(&raster, dpi)
}

fn render_grayscale_tree(tree: &usvg::Tree, dpi: f64) -> Result<RasterImage> {
    let scale = dpi / 96.0;
    let w = ((tree.size().width() as f64 * scale).round() as u32).max(1);
    let h = ((tree.size().height() as f64 * scale).round() as u32).max(1);
    if w as u64 * h as u64 > 200_000_000 {
        return Err(K40Error::msg(format!(
            "raster image too large: {}x{} px at {} dpi",
            w, h, dpi
        )));
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| K40Error::msg("cannot allocate raster image"))?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    resvg::render(
        tree,
        Transform::from_scale(scale as f32, scale as f32),
        &mut pixmap.as_mut(),
    );
    let mut gray = Vec::with_capacity((w * h) as usize);
    for pixel in pixmap.pixels() {
        let (r, g, b) = (
            pixel.red() as u32,
            pixel.green() as u32,
            pixel.blue() as u32,
        );
        gray.push(((r * 299 + g * 587 + b * 114 + 500) / 1000) as u8);
    }
    Ok(RasterImage {
        width: w as usize,
        height: h as usize,
        gray,
    })
}

/// Builds a copy of the tree for raster work: keeps the full document
/// structure (groups, clips, masks, opacity, filters, gradient and pattern
/// fills) and removes only the solid color strokes that become vector lines.
/// Text is flattened to paths, so stroked text follows the same rule.
fn build_raster_tree(tree: &usvg::Tree) -> Result<usvg::Tree> {
    let mut write_options = usvg::WriteOptions::default();
    write_options.indent = usvg::Indent::None;
    let svg = tree.to_string(&write_options);
    let svg = strip_solid_strokes(&svg);
    let options = usvg::Options::default();
    let resolvers = usvg::Resolvers::default();
    usvg::Tree::from_str(&svg, &options, &resolvers)
        .map_err(|e| K40Error::msg(format!("SVG raster tree error: {}", e)))
}

/// Removes plain color `stroke` attributes from `<path>` elements outside
/// `<defs>`. Strokes with gradients or patterns stay in the raster image.
fn strip_solid_strokes(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut i = 0;
    let mut in_defs = false;
    while i < svg.len() {
        let Some(rel) = svg[i..].find('<') else {
            out.push_str(&svg[i..]);
            break;
        };
        let start = i + rel;
        out.push_str(&svg[i..start]);
        let Some(end_rel) = svg[start..].find('>') else {
            out.push_str(&svg[start..]);
            break;
        };
        let end = start + end_rel;
        let tag = &svg[start..=end];
        let inside = tag[1..].trim_start();
        let is_end = inside.starts_with('/');
        let name: String = inside
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == ':' || *c == '-' || *c == '_')
            .collect();
        if name == "defs" {
            if is_end {
                in_defs = false;
            } else if !tag.ends_with("/>") {
                in_defs = true;
            }
        }
        if name == "path" && !is_end && !in_defs {
            out.push_str(&strip_path_stroke(tag));
        } else {
            out.push_str(tag);
        }
        i = end + 1;
    }
    out
}

fn strip_path_stroke(tag: &str) -> String {
    const ATTR: &str = " stroke=\"";
    let mut out = String::with_capacity(tag.len());
    let mut rest = tag;
    while let Some(pos) = rest.find(ATTR) {
        out.push_str(&rest[..pos]);
        let value_start = pos + ATTR.len();
        let Some(quote) = rest[value_start..].find('"') else {
            out.push_str(&rest[pos..]);
            return out;
        };
        let value_end = value_start + quote;
        let value = &rest[value_start..value_end];
        let keep = value == "none" || value.starts_with("url(");
        if keep {
            out.push_str(&rest[pos..=value_end]);
        }
        rest = &rest[value_end + 1..];
    }
    out.push_str(rest);
    out
}

/// Renders the whole SVG as RGBA (straight alpha) on a transparent background.
/// Used for the application icon and logo.
pub fn render_icon(data: &[u8], size: u32) -> Result<(u32, u32, Vec<u8>)> {
    let tree = parse_tree(data)?;
    let tree_w = tree.size().width();
    let tree_h = tree.size().height();
    if tree_w <= 0.0 || tree_h <= 0.0 {
        return Err(K40Error::msg("SVG has no size"));
    }
    let scale = (size as f32 / tree_w.max(tree_h)).max(1.0 / 256.0);
    let w = ((tree_w * scale).round() as u32).max(1);
    let h = ((tree_h * scale).round() as u32).max(1);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| K40Error::msg("cannot allocate icon image"))?;
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for pixel in pixmap.pixels() {
        let a = pixel.alpha();
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            // The pixmap holds premultiplied alpha; undo it.
            let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            rgba.push(un(pixel.red()));
            rgba.push(un(pixel.green()));
            rgba.push(un(pixel.blue()));
            rgba.push(a);
        }
    }
    Ok((w, h, rgba))
}

/// Renders the whole SVG as RGBA (straight alpha) for the preview.
pub fn render_preview(data: &[u8], max_side: u32) -> Result<(u32, u32, Vec<u8>)> {
    render_preview_with_resources(data, max_side, None)
}

/// Same as [`render_preview`], with a folder for relative images.
pub fn render_preview_with_resources(
    data: &[u8],
    max_side: u32,
    resources_dir: Option<&Path>,
) -> Result<(u32, u32, Vec<u8>)> {
    let parsed = parse_tree_with_resources(data, resources_dir)?;
    render_preview_tree(&parsed.tree, max_side)
}

fn render_preview_tree(tree: &usvg::Tree, max_side: u32) -> Result<(u32, u32, Vec<u8>)> {
    let tree_w = tree.size().width();
    let tree_h = tree.size().height();
    if tree_w <= 0.0 || tree_h <= 0.0 {
        return Err(K40Error::msg("SVG has no size"));
    }
    let scale = (max_side as f32 / tree_w.max(tree_h)).max(1.0 / 256.0);
    let w = ((tree_w * scale).round() as u32).max(1);
    let h = ((tree_h * scale).round() as u32).max(1);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| K40Error::msg("cannot allocate preview image"))?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    resvg::render(
        tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for pixel in pixmap.pixels() {
        rgba.push(pixel.red());
        rgba.push(pixel.green());
        rgba.push(pixel.blue());
        rgba.push(pixel.alpha());
    }
    Ok((w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn gzip_decoding_respects_the_size_limit() {
        let data = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/> ";
        let gz = gzip(data);
        assert_eq!(decode_svg(&gz, 1024).unwrap().as_ref(), data);
        assert!(decode_svg(&gz, 8).is_err());
        assert!(decode_svg(data, 8).is_err());
    }

    #[test]
    fn raster_tree_removes_only_solid_strokes_outside_defs() {
        let svg = concat!(
            "<svg>",
            "<defs><path stroke=\"#ff0000\" d=\"M0 0\"/></defs>",
            "<path stroke=\"#ff0000\" fill=\"#00ff00\" d=\"M0 0\"/>",
            "<path stroke=\"url(#g)\" d=\"M0 0\"/>",
            "<path stroke=\"none\" d=\"M0 0\"/>",
            "</svg>"
        );
        let out = strip_solid_strokes(svg);
        assert!(out.contains("<defs><path stroke=\"#ff0000\" d=\"M0 0\"/></defs>"));
        assert!(out.contains("<path fill=\"#00ff00\" d=\"M0 0\"/>"));
        assert!(out.contains("<path stroke=\"url(#g)\" d=\"M0 0\"/>"));
        assert!(out.contains("<path stroke=\"none\" d=\"M0 0\"/>"));
    }
}
