//! DXF import, ported from `dxf.py` (DXF Utilities, Copyright (C) Scorch,
//! www.scorchworks.com) of K40 Whisperer.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::PI;

use crate::{K40Error, Result};

/// Tolerance used to decide that a length is zero (Python `Zero`).
const ZERO: f64 = 0.00001;

/// Linear tolerance in inches, as `Open_DXF` in `k40_whisperer.py`.
pub const LIN_TOL_IN: f64 = 0.0005;

/// Largest accepted DXF file.
pub const MAX_DXF_BYTES: usize = 64 * 1024 * 1024;
const MAX_DXF_PAIRS: usize = 4_000_000;
const MAX_DXF_ENTITIES: usize = 500_000;
const MAX_DXF_SEGMENTS: usize = 2_000_000;
const MAX_DXF_ARC_SEGMENTS: f64 = 100_000.0;

/// Unit names of the DXF `$INSUNITS` variable, by index.
pub const UNIT_NAMES: [&str; 10] = [
    "Unitless",
    "Inches",
    "Feet",
    "Miles",
    "Millimeters",
    "Centimeters",
    "Meters",
    "Kilometers",
    "Microinches",
    "Mils",
];

/// Factor from a DXF unit to inches, as `Open_DXF` in `k40_whisperer.py`.
/// Returns `None` for `Unitless` and unknown names.
pub fn dxf_scale(units: &str) -> Option<f64> {
    match units {
        "Inches" => Some(1.0),
        "Feet" => Some(12.0),
        "Miles" => Some(5280.0 * 12.0),
        "Millimeters" => Some(1.0 / 25.4),
        "Centimeters" => Some(1.0 / 2.54),
        "Meters" => Some(1.0 / 254.0),
        "Kilometers" => Some(1.0 / 254000.0),
        "Microinches" => Some(1.0 / 1_000_000.0),
        "Mils" => Some(1.0 / 1000.0),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Val {
    S(String),
    F(f64),
    I(i64),
    Nil,
}

impl Val {
    fn as_num(&self) -> Option<f64> {
        let value = match self {
            Val::F(v) => *v,
            Val::I(v) => *v as f64,
            _ => return None,
        };
        value.is_finite().then_some(value)
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            Val::I(v) => Some(*v),
            Val::F(v) if v.is_finite() => Some(*v as i64),
            _ => None,
        }
    }
}

fn is_str(value: &Val, text: &str) -> bool {
    matches!(value, Val::S(s) if s == text)
}

#[derive(Debug, Clone)]
enum Field {
    One(Val),
    Many(Vec<Val>),
}

impl Field {
    fn push(&mut self, value: Val) {
        match self {
            Field::One(old) => {
                let old = old.clone();
                *self = Field::Many(vec![old, value]);
            }
            Field::Many(items) => items.push(value),
        }
    }
}

#[derive(Debug, Clone)]
struct Entity {
    etype: String,
    data: BTreeMap<i32, Field>,
}

impl Entity {
    fn new(etype: impl Into<String>) -> Self {
        Self {
            etype: etype.into(),
            data: BTreeMap::new(),
        }
    }

    fn update(&mut self, code: i32, value: Val) {
        match self.data.get_mut(&code) {
            Some(field) => field.push(value),
            None => {
                self.data.insert(code, Field::One(value));
            }
        }
    }

    fn one(&self, code: i32) -> Option<&Val> {
        match self.data.get(&code)? {
            Field::One(value) => Some(value),
            Field::Many(_) => None,
        }
    }

    fn many(&self, code: i32) -> Option<&[Val]> {
        match self.data.get(&code)? {
            Field::Many(items) => Some(items),
            Field::One(_) => None,
        }
    }

    fn num(&self, code: i32) -> Option<f64> {
        self.one(code)?.as_num()
    }

    fn int(&self, code: i32) -> Option<i64> {
        self.one(code)?.as_i64()
    }

    fn text(&self, code: i32) -> Option<&str> {
        match self.one(code)? {
            Val::S(s) => Some(s),
            _ => None,
        }
    }

    fn need_num(&self, code: i32) -> Result<f64> {
        self.num(code).ok_or_else(|| key_error(code))
    }

    fn need_int(&self, code: i32) -> Result<i64> {
        self.int(code).ok_or_else(|| key_error(code))
    }
}

fn key_error(code: i32) -> K40Error {
    K40Error::msg(format!("'{}'", code))
}

#[derive(Default)]
struct Header {
    vars: HashMap<String, HashMap<i32, Val>>,
    last: Option<String>,
}

impl Header {
    fn new_var(&mut self, name: String) {
        self.vars.entry(name.clone()).or_default();
        self.last = Some(name);
    }

    fn new_val(&mut self, code: i32, value: Val) {
        if let Some(name) = &self.last {
            if let Some(map) = self.vars.get_mut(name) {
                map.insert(code, value);
            }
        }
    }
}

#[derive(Default, Clone)]
struct Block {
    data: HashMap<i32, Val>,
    entities: Vec<Entity>,
}

#[derive(Default)]
struct Blocks {
    map: HashMap<String, usize>,
    list: Vec<Block>,
    last_block: Option<usize>,
    /// `None` while the block header (BLOCK ...) is being read.
    last_le: Option<usize>,
}

impl Blocks {
    fn new_block(&mut self) {
        self.list.push(Block::default());
        self.last_block = Some(self.list.len() - 1);
        self.last_le = None;
    }

    fn new_entity(&mut self, etype: String) {
        if let Some(index) = self.last_block {
            self.list[index].entities.push(Entity::new(etype));
            self.last_le = Some(self.list[index].entities.len() - 1);
        }
    }

    fn update(&mut self, code: i32, value: Val) {
        let Some(index) = self.last_block else {
            return;
        };
        match self.last_le {
            Some(entity) => self.list[index].entities[entity].update(code, value),
            None => {
                if code == 2 {
                    if let Val::S(name) = &value {
                        let name = name.clone();
                        self.map.insert(name, index);
                        self.list[index].data.insert(code, value.clone());
                        return;
                    }
                }
                self.list[index].data.insert(code, value);
            }
        }
    }
}

/// Group code kind of `read_dxf_data`: string, float, integer or none.
enum Kind {
    Str,
    Float,
    Int,
    None,
}

fn code_kind(code: i32) -> Kind {
    match code {
        0..=9 | 100 | 102 | 105 | 300..=319 | 320..=329 | 330..=368 | 999 | 1000..=1009 => {
            Kind::Str
        }
        10..=59 | 140..=147 | 1010..=1059 => Kind::Float,
        60..=79 | 90..=99 | 170..=175 | 280..=289 | 1060..=1070 | 1071 => Kind::Int,
        _ => Kind::None,
    }
}

/// Port of `read_dxf_data`: reads the text of a DXF file into (code, value)
/// pairs. Lines before the first SECTION are skipped.
fn parse_pairs(text: &str) -> Result<Vec<(i32, Val)>> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut data = Vec::new();
    let mut skip = true;
    let mut i = 0usize;
    while i < lines.len() {
        let code_line = lines[i];
        i += 1;
        let Ok(code) = code_line.trim().parse::<i32>() else {
            continue;
        };
        if i >= lines.len() {
            break;
        }
        let raw = lines[i].trim_matches(|c| c == '\r' || c == '\n' || c == ' ');
        i += 1;
        let value = match code_kind(code) {
            Kind::Str => Val::S(raw.to_string()),
            Kind::Float => match raw.parse::<f64>() {
                Ok(v) => Val::F(v),
                Err(_) => continue,
            },
            Kind::Int => match raw.parse::<f64>() {
                Ok(v) if v.is_finite() => Val::I(v as i64),
                _ => continue,
            },
            Kind::None => Val::Nil,
        };
        if skip {
            if !is_str(&value, "SECTION") {
                continue;
            }
            skip = false;
        }
        if data.len() >= MAX_DXF_PAIRS {
            return Err(K40Error::msg(format!(
                "DXF file has too many pairs (limit {})",
                MAX_DXF_PAIRS
            )));
        }
        data.push((code, value));
    }
    Ok(data)
}

fn next_pair(pairs: &[(i32, Val)], pos: &mut usize) -> Option<(i32, Val)> {
    let pair = pairs.get(*pos)?.clone();
    *pos += 1;
    Some(pair)
}

/// How the layer of an entity is given: one name, a list of names, or no
/// usable name (the original uses the integer 0 when code 8 is missing).
#[derive(Clone)]
enum LayerRef {
    One(Option<String>),
    Many(Vec<Option<String>>),
    Other,
}

fn layer_ref(entity: &Entity) -> LayerRef {
    match entity.data.get(&8) {
        None => LayerRef::Other,
        Some(Field::One(value)) => match value {
            Val::S(s) => LayerRef::One(Some(s.clone())),
            _ => LayerRef::Other,
        },
        Some(Field::Many(items)) => LayerRef::Many(
            items
                .iter()
                .map(|v| match v {
                    Val::S(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
        ),
    }
}

fn layer_engrave(layer: &LayerRef) -> bool {
    match layer {
        LayerRef::One(Some(name)) => name.to_uppercase().contains("ENGRAVE"),
        LayerRef::Many(items) => items
            .iter()
            .filter_map(|item| item.as_ref())
            .any(|name| name.to_uppercase().contains("ENGRAVE")),
        _ => false,
    }
}

/// The final state of a DXF file: vector lines in inches after the unit
/// scale is applied, and the messages of the import.
#[derive(Debug, Clone, Default)]
pub struct DxfJob {
    /// Unit name used for the scale (after the Unitless choice).
    pub units: String,
    /// Unit name written in the DXF header (`$INSUNITS`).
    pub declared_units: String,
    /// Inches per DXF unit.
    pub scale: f64,
    /// Segments `[x1, y1, x2, y2]` in DXF units (cut).
    pub cut_lines: Vec<[f64; 4]>,
    /// Segments `[x1, y1, x2, y2]` in DXF units (engrave).
    pub engrave_lines: Vec<[f64; 4]>,
    /// Import messages, one per ignored entity.
    pub messages: Vec<String>,
    /// True when the header had no units and `Millimeters` was assumed.
    pub units_assumed: bool,
    /// Original design bounds `[xmin, xmax, ymin, ymax]` in inches before
    /// clipping. `None` uses the bounds of the current lines.
    pub design_bounds: Option<[f64; 4]>,
}

impl DxfJob {
    /// Text report of the import messages, like the original message box.
    pub fn message_summary(&self) -> String {
        let mut sorted = self.messages.clone();
        sorted.sort();
        let mut out = String::new();
        let mut index = 0usize;
        while index < sorted.len() {
            let mut count = 1usize;
            while index + count < sorted.len() && sorted[index + count] == sorted[index] {
                count += 1;
            }
            out.push_str(&format!("{} ({} places)\n", sorted[index], count));
            index += count;
        }
        out
    }

    /// Bounds `(xmin, xmax, ymin, ymax)` of the lines in millimetres.
    pub fn bounds_mm(&self) -> Option<(f64, f64, f64, f64)> {
        let mut found = false;
        let (mut xmin, mut xmax, mut ymin, mut ymax) =
            (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for line in self.cut_lines.iter().chain(self.engrave_lines.iter()) {
            for x in [line[0], line[2]] {
                xmin = xmin.min(x);
                xmax = xmax.max(x);
            }
            for y in [line[1], line[3]] {
                ymin = ymin.min(y);
                ymax = ymax.max(y);
            }
            found = true;
        }
        if !found {
            return None;
        }
        let k = self.scale * 25.4;
        Some((xmin * k, xmax * k, ymin * k, ymax * k))
    }
}

/// 2D affine transform: `x' = a*x + c*y + tx`, `y' = b*x + d*y + ty`.
#[derive(Clone, Copy)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

impl LayerRef {
    /// True when the layer is `0` (duplicated `8` codes are common in blocks).
    fn is_zero(&self) -> bool {
        match self {
            LayerRef::One(Some(name)) => name == "0",
            LayerRef::Many(items) => {
                let mut any = false;
                for item in items {
                    if let Some(name) = item {
                        any = true;
                        if name != "0" {
                            return false;
                        }
                    }
                }
                any
            }
            _ => false,
        }
    }
}

impl Affine {
    fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            tx: 0.0,
            ty: 0.0,
        }
    }

    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.tx,
            self.b * x + self.d * y + self.ty,
        )
    }

    /// Returns `self` after `local`: `self(local(p))`.
    fn compose(&self, local: &Affine) -> Affine {
        Affine {
            a: self.a * local.a + self.c * local.b,
            b: self.b * local.a + self.d * local.b,
            c: self.a * local.c + self.c * local.d,
            d: self.b * local.c + self.d * local.d,
            tx: self.a * local.tx + self.c * local.ty + self.tx,
            ty: self.b * local.tx + self.d * local.ty + self.ty,
        }
    }
}

/// Layer and color inherited by entities inside an INSERT.
#[derive(Clone)]
struct Inherited {
    layer: LayerRef,
    color: Option<i64>,
}

struct Ctx {
    layer_color: HashMap<Option<String>, Option<i64>>,
    blocks: HashMap<String, usize>,
    block_list: Vec<Block>,
    cut_lines: Vec<[f64; 4]>,
    engrave_lines: Vec<[f64; 4]>,
    coords: Vec<[f64; 4]>,
    messages: Vec<String>,
    segments: usize,
    // State of POLYLINE / VERTEX / SEQEND.
    poly_flag: Option<i64>,
    poly_closed: i64,
    px: f64,
    py: f64,
    px0: f64,
    py0: f64,
    bulge: f64,
}

impl Ctx {
    fn message(&mut self, text: impl Into<String>) {
        self.messages.push(text.into());
    }

    fn slcolor(&self, layer: &LayerRef) -> Option<i64> {
        let mut slcolor: Option<i64> = Some(0);
        match layer {
            LayerRef::One(name) => {
                if let Some(key) = match name {
                    Some(s) => Some(Some(s.clone())),
                    None => None,
                } {
                    if let Some(color) = self.layer_color.get(&key) {
                        slcolor = *color;
                    }
                }
            }
            LayerRef::Many(items) => {
                for item in items {
                    if let Some(name) = item {
                        if let Some(color) = self.layer_color.get(&Some(name.clone())) {
                            slcolor = *color;
                        }
                    }
                }
            }
            LayerRef::Other => {}
        }
        let _ = layer;
        slcolor
    }

    /// Port of `add_coords`, with a full affine transform.
    fn add_coords(
        &mut self,
        line: [f64; 4],
        xf: Affine,
        color: Option<i64>,
        layer: &LayerRef,
    ) -> Result<()> {
        let slcolor = self.slcolor(layer);
        if slcolor.is_some_and(|c| c < 0) {
            return Ok(());
        }
        let color = match color {
            None | Some(256) => slcolor,
            Some(c) => Some(c),
        };
        if color.is_some_and(|c| c < 0) {
            return Ok(());
        }

        let (x0, y0) = xf.apply(line[0], line[1]);
        let (x1, y1) = xf.apply(line[2], line[3]);
        let out = [x0, y0, x1, y1];
        if !out.iter().all(|v| v.is_finite()) {
            return Err(K40Error::msg("DXF: non-finite coordinate"));
        }
        if self.segments >= MAX_DXF_SEGMENTS {
            return Err(K40Error::msg(format!(
                "DXF has too many segments (limit {})",
                MAX_DXF_SEGMENTS
            )));
        }
        self.segments += 1;

        let color_blue = color == Some(5) || matches!(color, Some(c) if (140..=180).contains(&c));
        if color_blue || layer_engrave(layer) {
            self.engrave_lines.push(out);
        } else {
            self.cut_lines.push(out);
        }
        self.coords.push(out);
        Ok(())
    }

    fn eval_entity(
        &mut self,
        entity: &Entity,
        lin_tol: f64,
        xf: Affine,
        inherited: Option<&Inherited>,
        depth: usize,
    ) -> Result<()> {
        if depth > 200 {
            return Err(K40Error::msg("maximum recursion depth exceeded"));
        }
        let raw_color: Option<i64> = entity.int(62);
        if raw_color.is_some_and(|c| c < 0) {
            return Ok(());
        }
        let own_layer = layer_ref(entity);
        let layer = if own_layer.is_zero() {
            inherited.map(|i| i.layer.clone()).unwrap_or(own_layer)
        } else {
            own_layer
        };
        let slcolor = self.slcolor(&layer);
        if slcolor.is_some_and(|c| c < 0) {
            return Ok(());
        }
        let inherited_color = inherited.and_then(|i| i.color);
        let color = match raw_color {
            Some(0) => inherited_color.or(slcolor),
            None | Some(256) => slcolor,
            Some(c) => Some(c),
        };
        if color.is_some_and(|c| c < 0) {
            return Ok(());
        }

        match entity.etype.as_str() {
            "LINE" => {
                let x0 = entity.need_num(10)?;
                let y0 = entity.need_num(20)?;
                let x1 = entity.need_num(11)?;
                let y1 = entity.need_num(21)?;
                self.add_coords([x0, y0, x1, y1], xf, color, &layer)?;
            }
            "ARC" => {
                let x = entity.need_num(10)?;
                let y = entity.need_num(20)?;
                let r = entity.need_num(40)?;
                let start = entity.need_num(50)?;
                let mut end = entity.need_num(51)?;
                if end < start {
                    end += 360.0;
                }
                self.arc_lines(x, y, r, start, end, lin_tol, xf, color, &layer)?;
            }
            "CIRCLE" => {
                let x = entity.need_num(10)?;
                let y = entity.need_num(20)?;
                let r = entity.need_num(40)?;
                self.arc_lines(x, y, r, 0.0, 360.0, lin_tol, xf, color, &layer)?;
            }
            "LWPOLYLINE" => {
                // Vertex list: zip of the 10 and 20 lists, or a single point.
                let pairs: Vec<(f64, f64)> = if let (Some(xs), Some(ys)) =
                    (entity.many(10), entity.many(20))
                {
                    let mut out = Vec::new();
                    for (xv, yv) in xs.iter().zip(ys.iter()) {
                        if let (Some(x), Some(y)) = (xv.as_num(), yv.as_num()) {
                            out.push((x, y));
                        }
                    }
                    out
                } else if let (Some(x), Some(y)) = (entity.num(10), entity.num(20)) {
                    vec![(x, y)]
                } else {
                    self.message("DXF Import zero length LWPOLYLINE Ignored");
                    Vec::new()
                };
                let mut flag = 0;
                let mut lpcnt: i64 = -1;
                let (mut x0, mut y0, mut bulge0) = (0.0_f64, 0.0_f64, 0.0_f64);
                let mut bulge1 = 0.0_f64;
                for (x1, y1) in pairs {
                    lpcnt += 1;
                    bulge1 = entity
                        .many(42)
                        .and_then(|items| items.get(lpcnt.max(0) as usize))
                        .and_then(|v| v.as_num())
                        .unwrap_or(0.0);
                    if flag == 0 {
                        x0 = x1;
                        y0 = y1;
                        bulge0 = bulge1;
                        flag = 1;
                    } else {
                        if bulge0 != 0.0 {
                            for line in bulge_coords(x0, y0, x1, y1, bulge0, lin_tol)? {
                                self.add_coords(line, xf, color, &layer)?;
                            }
                        } else {
                            self.add_coords([x0, y0, x1, y1], xf, color, &layer)?;
                        }
                        x0 = x1;
                        y0 = y1;
                        bulge0 = bulge1;
                    }
                }
                if entity.int(70).unwrap_or(0) & 1 != 0 {
                    let (x1, y1) = match (entity.many(10), entity.many(20)) {
                        (Some(xs), Some(ys)) => (
                            xs.first().and_then(|v| v.as_num()),
                            ys.first().and_then(|v| v.as_num()),
                        ),
                        _ => (entity.num(10), entity.num(20)),
                    };
                    let x1 = x1.ok_or_else(|| key_error(10))?;
                    let y1 = y1.ok_or_else(|| key_error(20))?;
                    if bulge0 != 0.0 {
                        for line in bulge_coords(x0, y0, x1, y1, bulge1, lin_tol)? {
                            self.add_coords(line, xf, color, &layer)?;
                        }
                    } else {
                        self.add_coords([x0, y0, x1, y1], xf, color, &layer)?;
                    }
                }
            }
            "SPLINE" => {
                let degree = entity.need_int(71)?;
                let knots_val = entity
                    .data
                    .get(&40)
                    .ok_or_else(|| key_error(40))?
                    .clone();
                let mut knots: Vec<f64> = match knots_val {
                    Field::Many(items) => {
                        let mut out = Vec::with_capacity(items.len());
                        for item in &items {
                            out.push(item.as_num().ok_or_else(|| key_error(40))?);
                        }
                        out
                    }
                    Field::One(_) => {
                        return Err(K40Error::msg("invalid SPLINE knot vector"));
                    }
                };
                let weights: Vec<f64> = match entity.data.get(&41) {
                    None => vec![1.0; knots.len()],
                    Some(Field::Many(items)) => {
                        let mut out = Vec::with_capacity(items.len());
                        for item in items {
                            out.push(item.as_num().ok_or_else(|| key_error(41))?);
                        }
                        out
                    }
                    Some(Field::One(_)) => {
                        return Err(K40Error::msg("invalid SPLINE weight vector"));
                    }
                };
                let kmin = knots.iter().cloned().fold(f64::INFINITY, f64::min);
                let kmax = knots.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                if kmax - kmin == 0.0 {
                    return Err(K40Error::msg("float division by zero"));
                }
                for k in knots.iter_mut() {
                    *k = (*k - kmin) / (kmax - kmin);
                }
                let points: Vec<(f64, f64)> = match (entity.many(10), entity.many(20)) {
                    (Some(xs), Some(ys)) => {
                        let mut out = Vec::new();
                        for (xv, yv) in xs.iter().zip(ys.iter()) {
                            if let (Some(x), Some(y)) = (xv.as_num(), yv.as_num()) {
                                out.push((x, y));
                            }
                        }
                        out
                    }
                    _ => {
                        self.message("DXF Import zero length SPLINE Ignored");
                        Vec::new()
                    }
                };
                if !points.is_empty() {
                    let nurbs = Nurbs {
                        degree: degree as usize,
                        knots,
                        weights,
                        cpoints: points,
                    };
                    let curve = nurbs.calc_curve(lin_tol)?;
                    let mut first = true;
                    let (mut x0, mut y0) = (0.0_f64, 0.0_f64);
                    for (x1, y1) in curve {
                        if first {
                            x0 = x1;
                            y0 = y1;
                            first = false;
                        } else {
                            self.add_coords([x0, y0, x1, y1], xf, color, &layer)?;
                            x0 = x1;
                            y0 = y1;
                        }
                    }
                }
            }
            "ELLIPSE" => {
                let xcp = entity.need_num(10)?;
                let ycp = entity.need_num(20)?;
                let xma = entity.need_num(11)?;
                let yma = entity.need_num(21)?;
                let ratio = entity.need_num(40)?;
                let start = entity.need_num(41)?.to_degrees();
                let mut end = entity.need_num(42)?.to_degrees();
                let rotation = yma.atan2(xma);
                let a = (xma * xma + yma * yma).sqrt();
                let b = a * ratio;
                if end < start {
                    end += 360.0;
                }
                let start_r = start.to_radians();
                let end_r = end.to_radians();
                let tol = 2.0_f64.to_radians();
                let point = |phi: f64| -> (f64, f64) {
                    (
                        xcp + (a * phi.cos() * rotation.cos() - b * phi.sin() * rotation.sin()),
                        ycp + (a * phi.cos() * rotation.sin() + b * phi.sin() * rotation.cos()),
                    )
                };
                let mut phi = start_r;
                let (mut x1, mut y1) = point(phi);
                let mut step = tol;
                let mut guard = 0u64;
                while phi < end_r {
                    if phi + step > end_r {
                        step = end_r - phi;
                    }
                    let (x2, y2) = point(phi + step);
                    let (x_test, y_test) = point(phi + step / 2.0);
                    let dx_mid = (x1 + x2) / 2.0 - x_test;
                    let dy_mid = (y1 + y2) / 2.0 - y_test;
                    let delta = (dx_mid * dx_mid + dy_mid * dy_mid).sqrt();
                    if delta > lin_tol {
                        step /= 2.0;
                    } else {
                        phi += step;
                        self.add_coords([x1, y1, x2, y2], xf, color, &layer)?;
                        step *= 2.0;
                        x1 = x2;
                        y1 = y2;
                    }
                    guard += 1;
                    if guard > 2_000_000 {
                        return Err(K40Error::msg("ELLIPSE conversion did not converge"));
                    }
                }
            }
            "LEADER" => {
                let pairs: Vec<(f64, f64)> = if let (Some(xs), Some(ys)) =
                    (entity.many(10), entity.many(20))
                {
                    let mut out = Vec::new();
                    for (xv, yv) in xs.iter().zip(ys.iter()) {
                        if let (Some(x), Some(y)) = (xv.as_num(), yv.as_num()) {
                            out.push((x, y));
                        }
                    }
                    out
                } else {
                    self.message("DXF Import zero length LEADER Ignored");
                    Vec::new()
                };
                let mut first = true;
                let (mut x0, mut y0) = (0.0_f64, 0.0_f64);
                for (x1, y1) in pairs {
                    if first {
                        x0 = x1;
                        y0 = y1;
                        first = false;
                    } else {
                        self.add_coords([x0, y0, x1, y1], xf, color, &layer)?;
                        x0 = x1;
                        y0 = y1;
                    }
                }
            }
            "POLYLINE" => {
                self.poly_closed = 0;
                self.poly_flag = Some(-1);
                if let Some(mut ty) = entity.int(70) {
                    if ty >= 128 {
                        ty -= 128;
                    }
                    if ty >= 64 {
                        ty -= 64;
                    }
                    if ty >= 32 {
                        ty -= 32;
                    }
                    if ty >= 16 {
                        ty -= 16;
                    }
                    if ty >= 8 {
                        ty -= 8;
                    }
                    if ty >= 4 {
                        ty -= 4;
                    }
                    if ty >= 2 {
                        ty -= 2;
                    }
                    if ty >= 1 {
                        self.poly_closed = 1;
                    }
                }
            }
            "SEQEND" => {
                if self.poly_flag == Some(1) {
                    self.poly_flag = None;
                    if self.poly_closed == 1 {
                        let (x0, y0) = (self.px, self.py);
                        let (x1, y1) = (self.px0, self.py0);
                        if self.bulge != 0.0 {
                            for line in bulge_coords(x0, y0, x1, y1, self.bulge, lin_tol)? {
                                self.add_coords(line, xf, color, &layer)?;
                            }
                        } else {
                            self.add_coords([x0, y0, x1, y1], xf, color, &layer)?;
                        }
                    }
                } else {
                    self.message("DXF Import Ignored: - SEQEND - Entity");
                }
            }
            "VERTEX" => {
                let mut skip = false;
                if let Some(mut ty) = entity.int(70) {
                    if ty >= 128 {
                        ty -= 128;
                    }
                    if ty >= 64 {
                        ty -= 64;
                    }
                    if ty >= 32 {
                        ty -= 32;
                    }
                    // Bit 16 marks a spline frame control point (skipped).
                    // The lower bits do not change the path.
                    if ty >= 16 {
                        skip = true;
                    }
                }
                if self.poly_flag == Some(1) && !skip {
                    let x0 = self.px;
                    let y0 = self.py;
                    let x1 = entity.need_num(10)?;
                    let y1 = entity.need_num(20)?;
                    self.px = x1;
                    self.py = y1;
                    if self.bulge != 0.0 {
                        for line in bulge_coords(x0, y0, x1, y1, self.bulge, lin_tol)? {
                            self.add_coords(line, xf, color, &layer)?;
                        }
                    } else {
                        self.add_coords([x0, y0, x1, y1], xf, color, &layer)?;
                    }
                    self.bulge = entity.num(42).unwrap_or(0.0);
                } else if self.poly_flag == Some(-1) && !skip {
                    self.px = entity.need_num(10)?;
                    self.py = entity.need_num(20)?;
                    self.px0 = self.px;
                    self.py0 = self.py;
                    self.bulge = entity.num(42).unwrap_or(0.0);
                    self.poly_flag = Some(1);
                } else {
                    self.message(format!("DXF Import Ignored: - {} - Entity", entity.etype));
                }
            }
            "INSERT" => {
                let key = match entity.one(2) {
                    Some(Val::S(s)) => s.clone(),
                    _ => return Err(key_error(2)),
                };
                let insert_x = entity.need_num(10)?;
                let insert_y = entity.need_num(20)?;
                let xscale = entity.num(41).unwrap_or(1.0);
                let yscale = entity.num(42).unwrap_or(1.0);
                let rotate = entity.num(50).unwrap_or(0.0).to_radians();
                let index = *self.map_key(&key)?;
                let block = self.block_list[index].clone();
                // A missing base point uses the block origin.
                let base_x = block
                    .data
                    .get(&10)
                    .and_then(|v| v.as_num())
                    .unwrap_or(0.0);
                let base_y = block
                    .data
                    .get(&20)
                    .and_then(|v| v.as_num())
                    .unwrap_or(0.0);
                let (sin, cos) = rotate.sin_cos();
                let a = cos * xscale;
                let b = sin * xscale;
                let c = -sin * yscale;
                let d = cos * yscale;
                let local = Affine {
                    a,
                    b,
                    c,
                    d,
                    tx: insert_x - (a * base_x + c * base_y),
                    ty: insert_y - (b * base_x + d * base_y),
                };
                let child_xf = xf.compose(&local);
                let child_inherited = Inherited {
                    layer: layer.clone(),
                    color,
                };
                for inner in &block.entities {
                    self.eval_entity(
                        inner,
                        lin_tol,
                        child_xf,
                        Some(&child_inherited),
                        depth + 1,
                    )?;
                }
            }
            "SOLID" => {
                let x0 = entity.need_num(10)?;
                let y0 = entity.need_num(20)?;
                let x1 = entity.need_num(11)?;
                let y1 = entity.need_num(21)?;
                let x2 = entity.need_num(12)?;
                let y2 = entity.need_num(22)?;
                let (x3, y3) = match (entity.num(13), entity.num(23)) {
                    (Some(x), Some(y)) => (x, y),
                    _ => (x2, y2),
                };
                self.add_coords([x0, y0, x1, y1], xf, color, &layer)?;
                self.add_coords([x1, y1, x3, y3], xf, color, &layer)?;
                self.add_coords([x3, y3, x2, y2], xf, color, &layer)?;
                self.add_coords([x2, y2, x0, y0], xf, color, &layer)?;
            }
            "HATCH" => {}
            other => {
                self.message(format!("DXF Import Ignored: {} Entity", other));
            }
        }
        Ok(())
    }

    fn map_key(&self, key: &str) -> Result<&usize> {
        self.blocks
            .get(key)
            .ok_or_else(|| K40Error::msg(format!("DXF INSERT: block '{}' not found", key)))
    }

    fn arc_lines(
        &mut self,
        x: f64,
        y: f64,
        r: f64,
        start: f64,
        end: f64,
        lin_tol: f64,
        xf: Affine,
        color: Option<i64>,
        layer: &LayerRef,
    ) -> Result<()> {
        if ![x, y, r, start, end, lin_tol].iter().all(|v| v.is_finite()) {
            return Err(K40Error::msg("DXF: non-finite ARC/CIRCLE value"));
        }
        let delta = end - start;
        let step_deg = if lin_tol < r {
            2.0 * ((r - lin_tol) / r).acos() * 180.0 / PI
        } else {
            45.0
        };
        let angle_steps = (delta / step_deg).floor().max(2.0);
        if !angle_steps.is_finite() || angle_steps > MAX_DXF_ARC_SEGMENTS {
            return Err(K40Error::msg(format!(
                "DXF: ARC/CIRCLE needs too many segments (limit {})",
                MAX_DXF_ARC_SEGMENTS as usize
            )));
        }
        let start_r = start.to_radians();
        let step_phi = (delta / angle_steps).to_radians();
        let mut x0 = x + r * start_r.cos();
        let mut y0 = y + r * start_r.sin();
        let total = angle_steps as i64;
        for pcnt in 1..=total {
            let phi = start_r + pcnt as f64 * step_phi;
            let x1 = x + r * phi.cos();
            let y1 = y + r * phi.sin();
            self.add_coords([x0, y0, x1, y1], xf, color, layer)?;
            x0 = x1;
            y0 = y1;
        }
        Ok(())
    }
}

fn get_angle(y: f64, x: f64) -> f64 {
    let angle = 90.0 - x.atan2(y).to_degrees();
    if angle < 0.0 { 360.0 + angle } else { angle }
}

fn transform_xy(x: f64, y: f64, angle: f64) -> (f64, f64) {
    (x * angle.cos() - y * angle.sin(), x * angle.sin() + y * angle.cos())
}

/// Port of `bulge_coords`: turns a polyline segment with bulge into lines.
fn bulge_coords(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    bulge: f64,
    lin_tol: f64,
) -> Result<Vec<[f64; 4]>> {
    if ![x0, y0, x1, y1, bulge, lin_tol]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err(K40Error::msg("DXF: non-finite bulge value"));
    }
    let mut bcoords = Vec::new();
    let mut bulge = bulge;
    let sign = if bulge < 0.0 {
        bulge = bulge.abs();
        1.0
    } else {
        -1.0
    };
    let dx = x1 - x0;
    let dy = y1 - y0;
    let c = (dx * dx + dy * dy).sqrt();
    let alpha = 2.0 * bulge.atan();
    let r = c / (2.0 * alpha.sin());
    let l = r * alpha.cos();
    let step_deg = if lin_tol < r {
        2.0 * ((r - lin_tol) / r).acos() * 180.0 / PI
    } else {
        45.0
    };
    let steps = (2.0 * alpha / step_deg.to_radians()).ceil();
    if !steps.is_finite() || steps > MAX_DXF_ARC_SEGMENTS {
        return Err(K40Error::msg(format!(
            "DXF: bulge needs too many segments (limit {})",
            MAX_DXF_ARC_SEGMENTS as usize
        )));
    }
    if c.abs() < ZERO {
        bcoords.push([x0, y0, x1, y1]);
        return Ok(bcoords);
    }
    let seg_sin = dy / c;
    let seg_cos = dx / c;
    let phi = get_angle(seg_sin, seg_cos);
    let d_theta = 2.0 * alpha / steps;
    let mut theta = alpha - d_theta;
    let (mut xa, mut ya) = (x0, y0);
    let count = steps as i64;
    let mut i = 1i64;
    while i < count {
        let xp = c / 2.0 - r * theta.sin();
        let yp = r * theta.cos() - l;
        let (xb, yb) = transform_xy(xp, yp * sign, phi.to_radians());
        let xb = xb + x0;
        let yb = yb + y0;
        bcoords.push([xa, ya, xb, yb]);
        xa = xb;
        ya = yb;
        theta -= d_theta;
        i += 1;
    }
    bcoords.push([xa, ya, x1, y1]);
    Ok(bcoords)
}

/// NURBS curve of a SPLINE entity (port of `NURBSClass` / `BSplineClass`).
struct Nurbs {
    degree: usize,
    knots: Vec<f64>,
    weights: Vec<f64>,
    cpoints: Vec<(f64, f64)>,
}

impl Nurbs {
    fn homogeneous(&self) -> Result<Vec<[f64; 3]>> {
        let mut out = Vec::with_capacity(self.cpoints.len());
        for (i, (x, y)) in self.cpoints.iter().enumerate() {
            let w = self
                .weights
                .get(i)
                .cloned()
                .ok_or_else(|| key_error(41))?;
            out.push([x * w, y * w, w]);
        }
        Ok(out)
    }

    fn evaluate(&self, u: f64) -> Result<(f64, f64)> {
        let hcpts = self.homogeneous()?;
        let knots_len = self.knots.len();
        let cpts_len = hcpts.len();
        if knots_len < self.degree + 1 {
            return Err(K40Error::msg(
                "SPLINE: degree greater than number of control points.",
            ));
        }
        if knots_len != cpts_len + self.degree + 1 {
            return Err(K40Error::msg(
                "SPLINE: Knot/Control Point/degree number error.",
            ));
        }
        let span = self.find_span(u)?;
        let basis = self.basis_functions(span, u)?;
        let p = self.degree;
        let mut h = [0.0_f64; 3];
        let first = span
            .checked_sub(p)
            .ok_or_else(|| K40Error::msg("SPLINE: bad control point index"))?;
        for j in 0..=p {
            let point = hcpts
                .get(first + j)
                .copied()
                .ok_or_else(|| K40Error::msg("SPLINE: bad control point index"))?;
            for i in 0..3 {
                h[i] += basis[j] * point[i];
            }
        }
        if h[2] == 0.0 {
            return Err(K40Error::msg("SPLINE: float division by zero"));
        }
        Ok((h[0] / h[2], h[1] / h[2]))
    }

    /// Port of `findspan` (Algorithm A2.1 of The NURBS Book).
    fn find_span(&self, u: f64) -> Result<usize> {
        let knots_len = self.knots.len();
        let last = *self.knots.last().ok_or_else(|| key_error(40))?;
        if u == last {
            return knots_len
                .checked_sub(self.degree + 2)
                .ok_or_else(|| K40Error::msg("SPLINE: bad knot vector"));
        }
        let mut low = self.degree;
        let mut high = knots_len;
        let mut mid = (low + high) / 2;
        loop {
            let km = *self
                .knots
                .get(mid)
                .ok_or_else(|| K40Error::msg("SPLINE: bad knot vector"))?;
            let km1 = *self
                .knots
                .get(mid + 1)
                .ok_or_else(|| K40Error::msg("SPLINE: bad knot vector"))?;
            if !(u < km || u >= km1) {
                break;
            }
            if u < km {
                high = mid;
            } else {
                low = mid;
            }
            mid = (low + high) / 2;
            if low == high {
                break;
            }
        }
        Ok(mid)
    }

    /// Basis functions `N_{i,p}(u)` for the span (the n = 0 case of
    /// `ders_basis_functions`).
    fn basis_functions(&self, span: usize, u: f64) -> Result<Vec<f64>> {
        let d = self.degree;
        let size = d + 1;
        let mut ndu = vec![vec![0.0_f64; size]; size];
        ndu[0][0] = 1.0;
        let mut left = vec![0.0_f64; size];
        let mut right = vec![0.0_f64; size];
        for j in 1..=d {
            let k_left = *self
                .knots
                .get(span + 1 - j)
                .ok_or_else(|| K40Error::msg("SPLINE: bad knot vector"))?;
            let k_right = *self
                .knots
                .get(span + j)
                .ok_or_else(|| K40Error::msg("SPLINE: bad knot vector"))?;
            left[j] = u - k_left;
            right[j] = k_right - u;
            let mut saved = 0.0;
            for r in 0..j {
                ndu[j][r] = right[r + 1] + left[j - r];
                let temp = ndu[r][j - 1] / ndu[j][r];
                ndu[r][j] = saved + right[r + 1] * temp;
                saved = left[j - r] * temp;
            }
            ndu[j][j] = saved;
        }
        let mut out = vec![0.0_f64; size];
        for j in 0..=d {
            out[j] = ndu[j][d];
        }
        Ok(out)
    }

    /// Port of `calc_curve`: samples the curve with the linear tolerance.
    fn calc_curve(&self, lin_tol: f64) -> Result<Vec<(f64, f64)>> {
        let mut u = 0.0_f64;
        let mut points = Vec::new();
        let last = *self.knots.last().ok_or_else(|| key_error(40))?;
        let mut i = 1usize;
        while i < self.knots.len() && self.knots[i] == 0.0 {
            i += 1;
        }
        let first = *self
            .knots
            .get(i)
            .ok_or_else(|| K40Error::msg("SPLINE: bad knot vector"))?;
        let mut step = first / 3.0;
        if step <= 0.0 {
            return Err(K40Error::msg("SPLINE: bad knot vector"));
        }
        let mut pt1 = self.evaluate(0.0)?;
        points.push(pt1);
        let mut guard = 0u64;
        while u < last {
            if u + step > last {
                step = last - u;
            }
            let pt2 = self.evaluate(u + step)?;
            let pt_test = self.evaluate(u + step / 2.0)?;
            let dx_test = pt_test.0 - (pt1.0 + pt2.0) / 2.0;
            let dy_test = pt_test.1 - (pt1.1 + pt2.1) / 2.0;
            let t = (dx_test * dx_test + dy_test * dy_test).sqrt();
            if t > lin_tol {
                step /= 2.0;
            } else {
                u += step;
                points.push(pt2);
                step *= 2.0;
                pt1 = pt2;
            }
            guard += 1;
            if guard > 2_000_000 {
                return Err(K40Error::msg("SPLINE conversion did not converge"));
            }
        }
        Ok(points)
    }
}

/// Loads a DXF file (port of `DXF_CLASS.GET_DXF_DATA` plus `Open_DXF`).
///
/// `units_override` is used when the DXF header has no units (`Unitless`),
/// like the units dialog of the original. When it is `None`, millimetres are
/// assumed and `DxfJob::units_assumed` is set.
pub fn load_dxf(data: &[u8], units_override: Option<&str>) -> Result<DxfJob> {
    if data.len() > MAX_DXF_BYTES {
        return Err(K40Error::msg(format!(
            "DXF file is too large: {} bytes (limit {} bytes)",
            data.len(),
            MAX_DXF_BYTES
        )));
    }
    if data.starts_with(b"AutoCAD Binary DXF") {
        return Err(K40Error::msg(
            "DXF error: binary DXF is not supported; save the file as text DXF",
        ));
    }
    if data.iter().all(|b| b.is_ascii_whitespace()) {
        return Err(K40Error::msg("DXF error: file is empty"));
    }
    let text = String::from_utf8_lossy(data);
    let pairs = parse_pairs(&text)?;
    if !pairs
        .iter()
        .any(|(code, value)| *code == 0 && is_str(value, "SECTION"))
    {
        return Err(K40Error::msg(
            "DXF error: no SECTION found; the file is not a valid text DXF",
        ));
    }
    let mut pos = 0usize;
    let mut g_code: i32 = 0;
    let mut value = Val::Nil;
    let mut header = Header::default();
    let mut bl = Blocks::default();
    let mut la: Vec<Entity> = Vec::new();
    let mut entities: Vec<Entity> = Vec::new();
    let mut total_entities = 0usize;

    while !is_str(&value, "EOF") {
        let Some((g, v)) = next_pair(&pairs, &mut pos) else {
            break;
        };
        g_code = g;
        value = v;
        if is_str(&value, "SECTION") {
            let Some((_g, v)) = next_pair(&pairs, &mut pos) else {
                break;
            };
            value = v;
            while !is_str(&value, "ENDSEC") {
                if is_str(&value, "HEADER") {
                    loop {
                        let Some((g, v)) = next_pair(&pairs, &mut pos) else {
                            break;
                        };
                        g_code = g;
                        value = v;
                        if is_str(&value, "ENDSEC") {
                            break;
                        }
                        if g_code == 9 {
                            let name = match &value {
                                Val::S(s) => s.clone(),
                                _ => format!("{:?}", value),
                            };
                            header.new_var(name);
                        } else {
                            header.new_val(g_code, value.clone());
                        }
                    }
                } else if is_str(&value, "BLOCKS") {
                    loop {
                        let Some((g, v)) = next_pair(&pairs, &mut pos) else {
                            break;
                        };
                        g_code = g;
                        value = v;
                        if is_str(&value, "ENDSEC") {
                            break;
                        }
                        if is_str(&value, "ENDBLK") {
                            continue;
                        }
                        if is_str(&value, "BLOCK") {
                            bl.new_block();
                        } else if g_code == 0 {
                            let etype = match &value {
                                Val::S(s) => s.clone(),
                                _ => String::new(),
                            };
                            total_entities += 1;
                            if total_entities > MAX_DXF_ENTITIES {
                                return Err(K40Error::msg(format!(
                                    "DXF has too many entities (limit {})",
                                    MAX_DXF_ENTITIES
                                )));
                            }
                            bl.new_entity(etype);
                        } else {
                            bl.update(g_code, value.clone());
                        }
                    }
                } else if is_str(&value, "ENTITIES") {
                    let mut etype = String::new();
                    let mut g_code_last = -1i32;
                    loop {
                        let Some((g, v)) = next_pair(&pairs, &mut pos) else {
                            break;
                        };
                        g_code = g;
                        value = v;
                        if g_code == 0 {
                            etype = match &value {
                                Val::S(s) => s.clone(),
                                _ => String::new(),
                            };
                        }
                        if etype == "LWPOLYLINE" && g_code == 10 && g_code_last == 20 {
                            if let Some(last) = entities.last_mut() {
                                last.update(42, Val::F(0.0));
                            }
                        }
                        g_code_last = g_code;
                        if is_str(&value, "ENDSEC") {
                            break;
                        }
                        if g_code == 0 {
                            total_entities += 1;
                            if total_entities > MAX_DXF_ENTITIES {
                                return Err(K40Error::msg(format!(
                                    "DXF has too many entities (limit {})",
                                    MAX_DXF_ENTITIES
                                )));
                            }
                            entities.push(Entity::new(etype.clone()));
                        } else if let Some(last) = entities.last_mut() {
                            last.update(g_code, value.clone());
                        }
                    }
                } else if is_str(&value, "TABLE") {
                    loop {
                        let Some((g, v)) = next_pair(&pairs, &mut pos) else {
                            break;
                        };
                        g_code = g;
                        value = v;
                        if is_str(&value, "AcDbLayerTableRecord") || is_str(&value, "LAYER") {
                            la.push(Entity::new("LAYER"));
                            loop {
                                let Some((g, v)) = next_pair(&pairs, &mut pos) else {
                                    break;
                                };
                                g_code = g;
                                value = v;
                                if g_code == 0 {
                                    if is_str(&value, "AcDbLayerTableRecord")
                                        || is_str(&value, "LAYER")
                                    {
                                        la.push(Entity::new("LAYER"));
                                    } else {
                                        break;
                                    }
                                }
                                if let Some(last) = la.last_mut() {
                                    last.update(g_code, value.clone());
                                }
                            }
                        }
                        if is_str(&value, "ENDTAB") {
                            break;
                        }
                    }
                }
                if is_str(&value, "EOF") {
                    break;
                }
                let Some((g, v)) = next_pair(&pairs, &mut pos) else {
                    break;
                };
                g_code = g;
                value = v;
            }
        }
    }
    let _ = g_code;

    // Units from the header.
    let unit_val = header
        .vars
        .get("$INSUNITS")
        .and_then(|map| map.get(&70))
        .and_then(|v| v.as_i64());
    let declared_units = match unit_val {
        Some(index) if (-10..10).contains(&index) => {
            UNIT_NAMES[index.rem_euclid(10) as usize].to_string()
        }
        _ => UNIT_NAMES[0].to_string(),
    };
    let (units, units_assumed) = if declared_units == "Unitless" {
        match units_override {
            Some(choice) => (choice.to_string(), false),
            None => ("Millimeters".to_string(), true),
        }
    } else {
        (declared_units.clone(), false)
    };
    let scale = dxf_scale(&units).ok_or_else(|| K40Error::msg(format!("Unknown DXF units: {}", units)))?;
    let lin_tol = LIN_TOL_IN / scale;

    // Layers.
    let mut layer_color: HashMap<Option<String>, Option<i64>> = HashMap::new();
    for layer in &la {
        let color = layer.int(62);
        let name = layer.text(2).map(|s| s.to_string());
        layer_color.insert(name, color);
    }

    let mut ctx = Ctx {
        layer_color,
        blocks: bl.map,
        block_list: bl.list,
        cut_lines: Vec::new(),
        engrave_lines: Vec::new(),
        coords: Vec::new(),
        messages: Vec::new(),
        segments: 0,
        poly_flag: None,
        poly_closed: 0,
        px: 0.0,
        py: 0.0,
        px0: 0.0,
        py0: 0.0,
        bulge: 0.0,
    };
    for entity in &entities {
        ctx.eval_entity(entity, lin_tol, Affine::identity(), None, 0)?;
    }

    Ok(DxfJob {
        units,
        declared_units,
        scale,
        cut_lines: ctx.cut_lines,
        engrave_lines: ctx.engrave_lines,
        messages: ctx.messages,
        units_assumed,
        design_bounds: None,
    })
}
