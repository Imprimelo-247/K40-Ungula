//! G-code reader: port of `G_Code_Rip.Read_G_Code` and
//! `generate_laser_paths` in `g_code_library.py`, with the options that
//! K40 Whisperer uses for "Run G-Code": `XYarc2line=True, arc_angle=2,
//! units="in", Accuracy=""`.
//!
//! The extra G-code tools of the original (split, probe, scale, rotate,
//! generate) are not ported.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use crate::egv::ECoord;
use crate::{K40Error, Result};

/// `G_Code_Rip.Zero`
const ZERO: f64 = 0.0000001;
/// Angle step used to convert arcs to lines (degrees).
const ARC_ANGLE: f64 = 2.0;
/// Largest accepted G-code file.
pub const MAX_GCODE_BYTES: usize = 64 * 1024 * 1024;
const MAX_GCODE_LINES: usize = 2_000_000;
const MAX_GCODE_LINE_BYTES: usize = 1024 * 1024;
const MAX_GCODE_VARIABLES: usize = 100_000;
const MAX_GCODE_MOVES: usize = 500_000;
const MAX_GCODE_WARNINGS: usize = 10_000;
const MAX_EXPR_DEPTH: u32 = 64;
/// Result of reading a G-code file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GcodeJob {
    /// Points with `feed` and `spindle` set, as `generate_laser_paths` makes them.
    pub ecoords: Vec<ECoord>,
    /// `(xmin, xmax, ymin, ymax)` in inches, as `computeEcoordsLen` makes it.
    pub bounds: [f64; 4],
    /// Warnings and messages returned by `Read_G_Code`.
    pub warnings: Vec<String>,
}

/// A coordinate that can be "not set yet" (the `complex(0,1)` marker of the
/// Python code). Arithmetic with an unset value keeps it unset.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Coord {
    Num(f64),
    Unset,
}

impl Coord {
    fn value(self) -> f64 {
        match self {
            Coord::Num(v) => v,
            Coord::Unset => 0.0,
        }
    }

    fn add(self, other: Coord) -> Coord {
        match (self, other) {
            (Coord::Num(a), Coord::Num(b)) => Coord::Num(a + b),
            _ => Coord::Unset,
        }
    }
}

#[derive(Debug, Clone)]
struct MoveRec {
    /// 0 = rapid (G0), 1 = linear (G1, also the lines of converted arcs).
    kind: u8,
    p1: [Coord; 3],
    p2: [Coord; 3],
    feed: f64,
    spindle: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PosMode {
    Absolute,
    Incremental,
}

/// Removes the characters from `s` to `e` (both included) of `line`.
/// Port of `rm_text`.
fn rm_text(line: &str, s: usize, e: isize) -> String {
    let e = if e == -1 { line.len() as isize } else { e };
    let temp1 = if s <= line.len() { &line[..s] } else { "" };
    let start = e + 1;
    let temp2 = if start >= 0 && (start as usize) <= line.len() {
        &line[start as usize..]
    } else {
        ""
    };
    format!("{}{}", temp1, temp2)
}

/// Port of `insert_text`.
fn insert_text(line: &str, itext: &str, s: usize) -> String {
    let s = s.min(line.len());
    format!("{}{}{}", &line[..s], itext, &line[s..])
}

/// Mimics Python `"%g" % value` (6 significant digits) for G and M numbers.
fn format_g(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    let abs = value.abs();
    if !(1e-4..1e6).contains(&abs) {
        return format!("{:e}", value);
    }
    let exponent = abs.log10().floor() as i32;
    let decimals = (5 - exponent).max(0) as usize;
    let mut text = format!("{:.*}", decimals, value);
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

fn parse_float(value: &str) -> Result<f64> {
    let parsed = value.trim().parse::<f64>().map_err(|_| {
        K40Error::msg(format!("could not convert string to float: '{}'", value))
    })?;
    if !parsed.is_finite() {
        return Err(K40Error::msg(format!(
            "non-finite number in G-code: '{}'",
            value
        )));
    }
    Ok(parsed)
}

/// Removes `(...)` comments, including nested parentheses and comments
/// without a closing `)`. Stray `)` characters are ignored.
fn strip_parentheses_comments(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut depth = 0usize;
    for ch in line.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Math expressions ([ ... ]) of the G-code file
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Func(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Pow,
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    And,
    Xor,
}

fn tokenize(text: &str, line_in: &str) -> std::result::Result<Vec<Tok>, String> {
    let err = || format!("ERROR EXP-2: Unable to evaluate expression: {}", line_in);
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut toks = Vec::new();
    while i < bytes.len() {
        let c = bytes[i];
        if c == b' ' || c == b'\t' {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || c == b'.' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let num: f64 = text[start..i].parse().map_err(|_| err())?;
            toks.push(Tok::Num(num));
            continue;
        }
        if c.is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word = &text[start..i];
            let tok = match word {
                "MOD" => Tok::Percent,
                "AND" => Tok::And,
                "XOR" => Tok::Xor,
                "EQ" => Tok::Eq,
                "NE" => Tok::Ne,
                "GT" => Tok::Gt,
                "GE" => Tok::Ge,
                "LT" => Tok::Lt,
                "LE" => Tok::Le,
                "ABS" | "ACOS" | "ASIN" | "ATAN" | "COS" | "EXP" | "FIX" | "FUP" | "ROUND"
                | "LN" | "SIN" | "SQRT" | "TAN" | "EXISTS" => Tok::Func(word.to_string()),
                _ => return Err(err()),
            };
            toks.push(tok);
            continue;
        }
        let tok = match c {
            b'(' => Tok::LParen,
            b')' => Tok::RParen,
            b'[' => Tok::LBracket,
            b']' => Tok::RBracket,
            b'+' => Tok::Plus,
            b'-' => Tok::Minus,
            b'*' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    i += 1;
                    Tok::Pow
                } else {
                    Tok::Star
                }
            }
            b'/' => Tok::Slash,
            b'%' => Tok::Percent,
            b'^' => Tok::Pow,
            b'=' => Tok::Eq,
            b'!' => Tok::Ne,
            b'>' => Tok::Gt,
            b'<' => Tok::Lt,
            b'&' => Tok::And,
            b'|' => Tok::Xor,
            _ => return Err(err()),
        };
        toks.push(tok);
        i += 1;
    }
    Ok(toks)
}

struct ExprParser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    line_in: &'a str,
    depth: u32,
}

impl ExprParser<'_> {
    fn err(&self) -> String {
        format!(
            "ERROR EXP-3: Unable to evaluate expression: {}",
            self.line_in
        )
    }

    fn enter_group(&mut self) -> std::result::Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_EXPR_DEPTH {
            return Err(format!(
                "ERROR EXP-6: Expression too deeply nested: {}",
                self.line_in
            ));
        }
        Ok(())
    }

    fn leave_group(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn take(&mut self) -> Option<Tok> {
        let tok = self.toks.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn parse_expr(&mut self) -> std::result::Result<f64, String> {
        self.parse_xor()
    }

    fn parse_xor(&mut self) -> std::result::Result<f64, String> {
        let mut a = self.parse_and()?;
        while self.peek() == Some(&Tok::Xor) {
            self.take();
            let b = self.parse_and()?;
            a = if (a != 0.0) ^ (b != 0.0) { 1.0 } else { 0.0 };
        }
        Ok(a)
    }

    fn parse_and(&mut self) -> std::result::Result<f64, String> {
        let mut a = self.parse_cmp()?;
        while self.peek() == Some(&Tok::And) {
            self.take();
            let b = self.parse_cmp()?;
            a = if a != 0.0 && b != 0.0 { 1.0 } else { 0.0 };
        }
        Ok(a)
    }

    fn parse_cmp(&mut self) -> std::result::Result<f64, String> {
        let mut a = self.parse_add()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Eq) => 0,
                Some(Tok::Ne) => 1,
                Some(Tok::Gt) => 2,
                Some(Tok::Ge) => 3,
                Some(Tok::Lt) => 4,
                Some(Tok::Le) => 5,
                _ => break,
            };
            self.take();
            let b = self.parse_add()?;
            let result = match op {
                0 => a == b,
                1 => a != b,
                2 => a > b,
                3 => a >= b,
                4 => a < b,
                _ => a <= b,
            };
            a = if result { 1.0 } else { 0.0 };
        }
        Ok(a)
    }

    fn parse_add(&mut self) -> std::result::Result<f64, String> {
        let mut a = self.parse_mul()?;
        loop {
            match self.peek() {
                Some(Tok::Plus) => {
                    self.take();
                    a += self.parse_mul()?;
                }
                Some(Tok::Minus) => {
                    self.take();
                    a -= self.parse_mul()?;
                }
                _ => break,
            }
        }
        Ok(a)
    }

    fn parse_mul(&mut self) -> std::result::Result<f64, String> {
        let mut a = self.parse_power()?;
        loop {
            match self.peek() {
                Some(Tok::Star) => {
                    self.take();
                    a *= self.parse_power()?;
                }
                Some(Tok::Slash) => {
                    self.take();
                    a /= self.parse_power()?;
                }
                Some(Tok::Percent) => {
                    self.take();
                    let b = self.parse_power()?;
                    // Python `%` follows the sign of the divisor.
                    a = if b == 0.0 { f64::NAN } else { a - (a / b).floor() * b };
                }
                _ => break,
            }
        }
        Ok(a)
    }

    fn parse_power(&mut self) -> std::result::Result<f64, String> {
        let mut a = self.parse_unary()?;
        while self.peek() == Some(&Tok::Pow) {
            self.take();
            let b = self.parse_unary()?;
            a = a.powf(b);
        }
        Ok(a)
    }

    fn parse_unary(&mut self) -> std::result::Result<f64, String> {
        let mut sign = 1.0_f64;
        loop {
            match self.peek() {
                Some(Tok::Plus) => {
                    self.take();
                }
                Some(Tok::Minus) => {
                    self.take();
                    sign = -sign;
                }
                _ => break,
            }
        }
        Ok(sign * self.parse_primary()?)
    }

    fn parse_bracket_expr(&mut self) -> std::result::Result<f64, String> {
        match self.take() {
            Some(Tok::LBracket) | Some(Tok::LParen) => {}
            _ => return Err(self.err()),
        }
        self.enter_group()?;
        let v = self.parse_expr()?;
        self.leave_group();
        match self.take() {
            Some(Tok::RBracket) | Some(Tok::RParen) => Ok(v),
            _ => Err(self.err()),
        }
    }

    fn apply_function(&self, name: &str, v: f64) -> std::result::Result<f64, String> {
        let r = match name {
            "ABS" => v.abs(),
            "ACOS" => v.acos().to_degrees(),
            "ASIN" => v.asin().to_degrees(),
            "COS" => v.to_radians().cos(),
            "EXP" => v.exp(),
            "FIX" => v.floor(),
            "FUP" => v.ceil(),
            "ROUND" => v.round_ties_even(),
            "LN" => v.ln(),
            "SIN" => v.to_radians().sin(),
            "SQRT" => v.sqrt(),
            "TAN" => v.to_radians().tan(),
            "EXISTS" => return Err(self.err()),
            _ => return Err(self.err()),
        };
        Ok(r)
    }

    fn parse_primary(&mut self) -> std::result::Result<f64, String> {
        match self.take() {
            Some(Tok::Num(v)) => Ok(v),
            Some(Tok::LBracket) | Some(Tok::LParen) => {
                self.enter_group()?;
                let v = self.parse_expr()?;
                self.leave_group();
                match self.take() {
                    Some(Tok::RBracket) | Some(Tok::RParen) => Ok(v),
                    _ => Err(self.err()),
                }
            }
            Some(Tok::Func(name)) => {
                let a = self.parse_bracket_expr()?;
                if name == "ATAN" {
                    // G-code ATAN[Y]/[X].
                    if self.peek() == Some(&Tok::Slash) {
                        self.take();
                        let b = self.parse_bracket_expr()?;
                        return Ok(a.atan2(b).to_degrees());
                    }
                }
                self.apply_function(&name, a)
            }
            _ => Err(self.err()),
        }
    }
}

/// Port of `EXPRESSION_EVAL`: returns the value with 4 decimals, as a string.
fn eval_expression(line: &str) -> std::result::Result<String, String> {
    let line_in = line;
    let trimmed: String = line.chars().filter(|c| *c != ' ').collect();
    if trimmed.len() < 2 {
        return Err(format!(
            "ERROR EXP-1: Unable to evaluate expression: {}\n",
            line_in
        ));
    }
    let toks = tokenize(&trimmed, line_in)?;
    let mut parser = ExprParser {
        toks,
        pos: 0,
        line_in,
        depth: 0,
    };
    let value = parser.parse_expr()?;
    if parser.pos < parser.toks.len() {
        return Err(format!(
            "ERROR EXP-5: Unable to evaluate expression: {}",
            line_in
        ));
    }
    if !value.is_finite() {
        return Err(format!(
            "ERROR EXP-6: Non-finite expression result: {}",
            line_in
        ));
    }
    Ok(format!("{:.4}", value))
}

// ---------------------------------------------------------------------------
// Arcs
// ---------------------------------------------------------------------------

/// Port of `Transform`: rotates the point by `angle` radians.
fn transform(x: f64, y: f64, angle: f64) -> (f64, f64) {
    (
        x * angle.cos() - y * angle.sin(),
        x * angle.sin() + y * angle.cos(),
    )
}

/// Port of `Get_Angle2` (without the G2 code argument).
fn get_angle2(x: f64, y: f64) -> f64 {
    let mut angle = 90.0 - x.atan2(y).to_degrees();
    if angle < 0.0 {
        angle += 360.0;
    }
    angle
}

fn plane_indices(plane: u8) -> (usize, usize, usize) {
    match plane {
        18 => (2, 0, 1),
        19 => (1, 2, 0),
        _ => (0, 1, 2),
    }
}

/// Port of `get_center` (arc center from the radius `R`).
fn get_center(
    pos: &[Coord; 3],
    pos_last: &[Coord; 3],
    rin: f64,
    mvtype: u8,
    plane: u8,
) -> Result<[Coord; 3]> {
    let (xind, yind, zind) = plane_indices(plane);
    let dx = pos[xind].value() - pos_last[xind].value();
    let dy = pos[yind].value() - pos_last[yind].value();
    let cord = (dx * dx + dy * dy).sqrt();
    let v1 = cord / 2.0;
    let mut v2_sq = rin * rin - v1 * v1;
    if v2_sq < 0.0 {
        v2_sq = 0.0;
    }
    let v2 = v2_sq.sqrt();
    let theta = get_angle2(dx, dy);
    let (dxc, dyc) = if mvtype == 3 {
        transform(-v2, v1, (theta - 90.0).to_radians())
    } else if mvtype == 2 {
        transform(v2, v1, (theta - 90.0).to_radians())
    } else {
        return Err(K40Error::msg("Center Error"));
    };
    let mut center = [Coord::Unset; 3];
    center[xind] = Coord::Num(pos_last[xind].value() + dxc);
    center[yind] = Coord::Num(pos_last[yind].value() + dyc);
    center[zind] = pos_last[zind];
    Ok(center)
}

/// Port of `arc2lines`: returns lines as `[x1, y1, z1, x2, y2, z2]`.
fn arc2lines(p1: &[Coord; 3], p2: &[Coord; 3], cent: &[Coord; 3], code: u8, plane: u8) -> Vec<[f64; 6]> {
    let (xind, yind, zind) = plane_indices(plane);
    let p1x = p1[xind].value();
    let p1y = p1[yind].value();
    let p2x = p2[xind].value();
    let p2y = p2[yind].value();
    let cx = cent[xind].value();
    let cy = cent[yind].value();
    let r = ((cx - p1x).powi(2) + (cy - p1y).powi(2)).sqrt();

    let mut theta = 0.0;
    let mut xbeta = 0.0;
    let mut ybeta = 0.0;
    let mut x1 = 0.0;
    let mut y1 = 0.0;
    let mut z1 = 0.0;
    let mut zend = 0.0;
    if code == 3 {
        theta = get_angle2(p1x - cx, p1y - cy);
        (xbeta, ybeta) = transform(p2x - cx, p2y - cy, (-theta).to_radians());
        x1 = p1x;
        y1 = p1y;
        z1 = p1[zind].value();
        zend = p2[zind].value();
    }
    if code == 2 {
        theta = get_angle2(p2x - cx, p2y - cy);
        (xbeta, ybeta) = transform(p1x - cx, p1y - cy, (-theta).to_radians());
        x1 = p2x;
        y1 = p2y;
        z1 = p2[zind].value();
        zend = p1[zind].value();
    }
    let zstart = z1;
    let mut beta = get_angle2(xbeta, ybeta);
    if beta.abs() <= ZERO {
        beta = 360.0;
    }

    let mut my_range = Vec::new();
    let mut at = ARC_ANGLE;
    while at < beta {
        my_range.push(at);
        at += ARC_ANGLE;
    }
    my_range.push(beta);

    let mut new_lines: Vec<[f64; 6]> = Vec::new();
    for at in my_range {
        let (xt, yt) = transform(r, 0.0, (theta + at).to_radians());
        let x2 = cx + xt;
        let y2 = cy + yt;
        let z2 = zstart + at * (zend - zstart) / beta;
        let mut data = [0.0_f64; 6];
        if code == 3 {
            data[xind] = x1;
            data[yind] = y1;
            data[zind] = z1;
            data[3 + xind] = x2;
            data[3 + yind] = y2;
            data[3 + zind] = z2;
            new_lines.push(data);
        } else {
            data[xind] = x2;
            data[yind] = y2;
            data[zind] = z2;
            data[3 + xind] = x1;
            data[3 + yind] = y1;
            data[3 + zind] = z1;
            new_lines.insert(0, data);
        }
        x1 = x2;
        y1 = y2;
        z1 = z2;
    }
    new_lines
}

// ---------------------------------------------------------------------------
// Reader
// ---------------------------------------------------------------------------

/// Finds the first integer token (`[-+]?\d+`) of `rest`, like the regex
/// `r'[-+]?\d+'` of the variable code.
fn first_int_token(rest: &str) -> Option<String> {
    let bytes = rest.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            return Some(rest[start..i].to_string());
        }
        if (c == b'-' || c == b'+') && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            return Some(rest[start..i].to_string());
        }
        i += 1;
    }
    None
}

/// Reads G-code `text` and returns the laser paths.
///
/// `XYarc2line` is always true and the units are always inches, as in
/// `Open_G_Code` of `k40_whisperer.py`.
pub fn load_gcode(text: &str) -> Result<GcodeJob> {
    if text.len() > MAX_GCODE_BYTES {
        return Err(K40Error::msg(format!(
            "G-code file is too large: {} bytes (limit {} bytes)",
            text.len(),
            MAX_GCODE_BYTES
        )));
    }
    let mut warnings: Vec<String> = Vec::new();
    let mut warnings_out = |text: String| {
        if warnings.len() < MAX_GCODE_WARNINGS {
            warnings.push(text);
        }
    };

    let mut scale = 1.0_f64;
    let mut variables: HashMap<String, String> = HashMap::new();
    let mut line_number = 0usize;

    let mut mode_arc = PosMode::Incremental;
    let mut mode_pos = PosMode::Absolute;
    let mut mvtype = 1u8;
    let mut plane = 17u8;
    let mut pos = [Coord::Unset; 3];
    let mut feed = 0.0_f64;
    let mut spindle = 0.0_f64;

    let mut moves: Vec<MoveRec> = Vec::new();

    for raw in text.lines() {
        line_number += 1;
        if line_number > MAX_GCODE_LINES {
            return Err(K40Error::msg(format!(
                "G-code file has too many lines (limit {})",
                MAX_GCODE_LINES
            )));
        }
        let raw = raw.trim_end_matches('\r');
        if raw.len() > MAX_GCODE_LINE_BYTES {
            return Err(K40Error::msg(format!(
                "G-code line {} is too long (limit {} bytes)",
                line_number, MAX_GCODE_LINE_BYTES
            )));
        }
        let mut line = strip_parentheses_comments(raw);

        // Comments from a semicolon to the end of the line.
        if let Some(s) = line.find(';') {
            line.truncate(s);
        }

        line = line.to_uppercase().replace(' ', "");

        // Variables (#1, #<name>).
        if line.contains('#') {
            let mut next_s = line.rfind('#');
            while let Some(s) = next_s {
                let bytes = line.as_bytes();
                let (vname, e): (String, usize);
                if s + 1 < line.len() && bytes[s + 1] == b'<' {
                    let mut e2 = s + 2;
                    while e2 < line.len() && bytes[e2] != b'>' {
                        e2 += 1;
                    }
                    e2 = (e2 + 1).min(line.len());
                    vname = line[s..e2].to_lowercase();
                    e = e2;
                } else {
                    let Some(digits) = first_int_token(&line[s + 1..]) else {
                        return Err(K40Error::msg(
                            "could not find a variable number after '#'",
                        ));
                    };
                    e = s + 1 + digits.len();
                    vname = line[s..e].to_string();
                }
                let define = e < line.len() && bytes[e] == b'=';
                if define {
                    let expr = line[e + 1..].to_string();
                    let vval = match expr.trim().parse::<f64>() {
                        Ok(v) if v.is_finite() => format!("{:.4}", v),
                        Ok(_) => {
                            return Err(K40Error::msg(format!(
                                "non-finite variable value: {}",
                                expr
                            )))
                        }
                        Err(_) => match eval_expression(&expr) {
                            Ok(v) => v,
                            Err(message) => return Err(K40Error::msg(message)),
                        },
                    };
                    if !variables.contains_key(&vname) && variables.len() >= MAX_GCODE_VARIABLES {
                        return Err(K40Error::msg(format!(
                            "too many G-code variables (limit {})",
                            MAX_GCODE_VARIABLES
                        )));
                    }
                    variables.insert(vname, vval);
                    line = String::new();
                } else {
                    line = rm_text(&line, s, e as isize - 1);
                    let value = variables.get(&vname).cloned().unwrap_or_default();
                    line = insert_text(&line, &value, s);
                }
                next_s = line.rfind('#');
            }
        }

        // Math regions in square brackets.
        if line.contains('[') && !line.starts_with('[') {
            while let Some(s) = line.find('[') {
                let mut e = s + 1;
                let mut val = 1i32;
                while val > 0 {
                    if e >= line.len() {
                        return Err(K40Error::msg(format!(
                            "ERROR: Unable to evaluate expression: G-Code Line {}",
                            line_number
                        )));
                    }
                    let c = line.as_bytes()[e];
                    if c == b'[' {
                        val += 1;
                    } else if c == b']' {
                        val -= 1;
                    }
                    e += 1;
                }
                let new_val = eval_expression(&line[s..e]).map_err(K40Error::msg)?;
                line = rm_text(&line, s, e as isize - 1);
                line = insert_text(&line, &new_val, s);
            }
        }

        // Unsupported codes (the UCODES tuple of the original).
        const UCODES: &[char] = &['A', 'B', 'C', 'D', 'E', 'L', 'O', 'Q', 'U', 'V', 'W'];
        let mut skip = false;
        for code in UCODES {
            if line.contains(*code) {
                warnings_out(format!(
                    "Warning: {} Codes are not supported ( G-Code File Line: {} )",
                    code, line_number
                ));
                skip = true;
            }
        }
        if skip {
            continue;
        }

        // Split the line into (code, value) pairs.
        let mut temp: Vec<(u8, usize)> = Vec::new();
        for code in b'A'..=b'Z' {
            let c = code as char;
            let mut from = 0usize;
            while let Some(rel) = line[from..].find(c) {
                let index = from + rel;
                temp.push((code, index));
                from = index + 1;
            }
        }
        for code in [b'#', b'='] {
            let c = code as char;
            let mut from = 0usize;
            while let Some(rel) = line[from..].find(c) {
                let index = from + rel;
                temp.push((code, index));
                from = index + 1;
            }
        }
        temp.sort_by_key(|&(_, index)| index);

        let mut code_line: Vec<(u8, String)> = Vec::new();
        for x in 0..temp.len() {
            let s = temp[x].1 + 1;
            let e = if x == temp.len() - 1 {
                line.len()
            } else {
                temp[x + 1].1
            };
            let value = if s <= e && e <= line.len() {
                line[s..e].to_string()
            } else {
                String::new()
            };
            code_line.push((temp[x].0, value));
        }

        let mut mv_flag = false;
        let pos_last = pos;
        let mut center = pos_last;

        for (com, value) in &code_line {
            match *com {
                b'G' => {
                    let gnum = format_g(parse_float(value)?);
                    match gnum.as_str() {
                        "0" => mvtype = 0,
                        "1" => mvtype = 1,
                        "2" => mvtype = 2,
                        "3" => mvtype = 3,
                        "17" => plane = 17,
                        "18" => plane = 18,
                        "19" => plane = 19,
                        "20" => scale = 1.0,
                        "21" => scale = 1.0 / 25.4,
                        "81" | "92" | "38.2" => warnings_out(format!(
                            "Warning: G{} Codes are not supported ( G-Code File Line: {} )",
                            gnum, line_number
                        )),
                        "90.1" => mode_arc = PosMode::Absolute,
                        "90" => mode_pos = PosMode::Absolute,
                        "91" => mode_pos = PosMode::Incremental,
                        "91.1" => mode_arc = PosMode::Incremental,
                        _ => {}
                    }
                }
                b'X' | b'Y' | b'Z' => {
                    let index = match *com {
                        b'X' => 0,
                        b'Y' => 1,
                        _ => 2,
                    };
                    let v = parse_float(value)? * scale;
                    pos[index] = match mode_pos {
                        PosMode::Absolute => Coord::Num(v),
                        PosMode::Incremental => Coord::Num(v).add(pos_last[index]),
                    };
                    mv_flag = true;
                }
                b'I' | b'J' | b'K' => {
                    let index = match *com {
                        b'I' => 0,
                        b'J' => 1,
                        _ => 2,
                    };
                    let v = parse_float(value)? * scale;
                    center[index] = match mode_arc {
                        PosMode::Absolute => Coord::Num(v),
                        PosMode::Incremental => Coord::Num(v).add(pos_last[index]),
                    };
                    if mvtype == 2 || mvtype == 3 {
                        mv_flag = true;
                    }
                }
                b'R' => {
                    let rin = parse_float(value)? * scale;
                    center = get_center(&pos, &pos_last, rin, mvtype, plane)?;
                }
                b'F' => {
                    feed = parse_float(value)? * scale;
                }
                b'S' => {
                    spindle = parse_float(value)?;
                }
                b';' => {}
                b'P' if mv_flag && mvtype > 1 => {
                    return Err(K40Error::msg(
                        "Aborting G-Code Reading: P word specifying the number of full or partial turns of arc are not supported",
                    ));
                }
                b'M' | b'N' => {}
                _ => {}
            }
        }

        if mv_flag {
            match mvtype {
                0 => {
                    if moves.len() >= MAX_GCODE_MOVES {
                        return Err(K40Error::msg(format!(
                            "too many G-code moves (limit {})",
                            MAX_GCODE_MOVES
                        )));
                    }
                    moves.push(MoveRec {
                        kind: 0,
                        p1: pos_last,
                        p2: pos,
                        feed,
                        spindle,
                    });
                }
                1 => {
                    if moves.len() >= MAX_GCODE_MOVES {
                        return Err(K40Error::msg(format!(
                            "too many G-code moves (limit {})",
                            MAX_GCODE_MOVES
                        )));
                    }
                    moves.push(MoveRec {
                        kind: 1,
                        p1: pos_last,
                        p2: pos,
                        feed,
                        spindle,
                    });
                }
                2 | 3 => {
                    // Arcs are always converted to lines (XYarc2line=True for
                    // the XY plane; planes 18 and 19 are always converted).
                    let data = arc2lines(&pos_last, &pos, &center, mvtype, plane);
                    if moves.len().saturating_add(data.len()) > MAX_GCODE_MOVES {
                        return Err(K40Error::msg(format!(
                            "too many G-code moves (limit {})",
                            MAX_GCODE_MOVES
                        )));
                    }
                    for xy in data {
                        moves.push(MoveRec {
                            kind: 1,
                            p1: [
                                Coord::Num(xy[0]),
                                Coord::Num(xy[1]),
                                Coord::Num(xy[2]),
                            ],
                            p2: [
                                Coord::Num(xy[3]),
                                Coord::Num(xy[4]),
                                Coord::Num(xy[5]),
                            ],
                            feed,
                            spindle,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    // Post-process: remove ambiguous coordinates.
    let mut first = [Coord::Unset; 3];
    let mut cnt = 0usize;
    while cnt < moves.len() && first.iter().any(|c| matches!(c, Coord::Unset)) {
        let m = &moves[cnt];
        for k in 0..3 {
            if matches!(first[k], Coord::Unset) {
                if let Coord::Num(v) = m.p2[k] {
                    first[k] = Coord::Num(v);
                }
            }
        }
        cnt += 1;
    }
    let max_cnt = cnt;
    for m in moves.iter_mut().take(max_cnt) {
        if m.kind >= 1 && m.kind <= 3 {
            for side in [&mut m.p1, &mut m.p2] {
                for k in 0..3 {
                    if matches!(side[k], Coord::Unset) {
                        if let Coord::Num(v) = first[k] {
                            side[k] = Coord::Num(v);
                        }
                    }
                }
            }
        }
    }

    // generate_laser_paths
    let mut ecoords: Vec<ECoord> = Vec::new();
    let mut xlast = -99999.0_f64;
    let mut ylast = -99999.0_f64;
    let mut loop_id = 1i32;
    for m in &moves {
        if m.kind != 1 {
            continue;
        }
        let x1 = m.p1[0].value();
        let y1 = m.p1[1].value();
        let x2 = m.p2[0].value();
        let y2 = m.p2[1].value();
        if xlast != x1 || ylast != y1 {
            loop_id += 1;
            let mut e = ECoord::new(x1, y1, loop_id);
            e.feed = Some(m.feed);
            e.spindle = Some(m.spindle);
            ecoords.push(e);
        }
        if x2 != x1 || y2 != y1 {
            let mut e = ECoord::new(x2, y2, loop_id);
            e.feed = Some(m.feed);
            e.spindle = Some(m.spindle);
            ecoords.push(e);
        }
        xlast = x2;
        ylast = y2;
    }

    // computeEcoordsLen: bounds only (same quirks as the original).
    let bounds = if ecoords.is_empty() {
        [0.0; 4]
    } else {
        let mut xmax = -1e10_f64;
        let mut ymax = -1e10_f64;
        let mut xmin = 1e10_f64;
        let mut ymin = 1e10_f64;
        for i in 2..ecoords.len() {
            let x1 = ecoords[i - 1].x;
            let y1 = ecoords[i - 1].y;
            let x2 = ecoords[i].x;
            let y2 = ecoords[i].y;
            xmax = xmax.max(x1).max(x2);
            ymax = ymax.max(y1).max(y2);
            xmin = xmin.min(x1).min(x2);
            ymin = ymin.min(y1).min(y2);
        }
        [xmin, xmax, ymin, ymax]
    };

    Ok(GcodeJob {
        ecoords,
        bounds,
        warnings,
    })
}
