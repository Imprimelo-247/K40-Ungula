//! Port of `LaserSpeed.py`.
//!
//! Original: MIT License, LHYMICRO-GL speed code library used by K40 Whisperer.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::{K40Error, Result};

/// Default diagonal ratio used by K40 Whisperer.
pub const DEFAULT_D_RATIO: f64 = 0.261199033289;

/// Short board codes accepted by the K40 speed library.
pub const BOARDS: [&str; 8] = ["M3", "M2", "M1", "M", "B2", "B1", "B", "A"];

/// Accepts a short code (`M2`) or a K40 Whisperer name (`LASER-M2`), in any
/// case, and returns the short code. Returns `None` for an unknown board.
pub fn normalize_board(board: &str) -> Option<&'static str> {
    let upper = board.trim().to_ascii_uppercase();
    let code = upper.strip_prefix("LASER-").unwrap_or(&upper);
    BOARDS.iter().copied().find(|b| *b == code)
}

/// Values decoded from a LaserSpeed code. Same tuple that
/// `LaserSpeed.parse_speed_code` returns in Python.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParsedSpeedCode {
    pub code_value: i64,
    pub gear: i32,
    pub step_value: i32,
    pub diagonal: i64,
    pub raster_step: i32,
    pub raster_step_second: i32,
    pub power_value: Option<u16>,
}

/// Advanced options of a LaserSpeed code (from MeerK40t).
#[derive(Debug, Clone, PartialEq)]
pub struct SpeedOptions {
    /// Diagonal ratio for vector moves.
    pub d_ratio: f64,
    /// Force a gear (0 uses the C-suffix notation).
    pub gear: Option<i32>,
    /// Force an acceleration value (1..=4).
    pub acceleration: Option<i32>,
    /// Second raster step for `GxxxGxxx` (unidirectional raster).
    pub raster_step_second: Option<f64>,
    /// Horizontal raster (lighter head) or vertical raster (heavier bar).
    pub raster_horizontal: bool,
    /// Correct the rated speed to the real speed (92 %).
    pub fix_speeds: bool,
    /// Remove the 240 mm/s vector speed limit.
    pub fix_limit: bool,
    /// Clamp low speeds to zero and clamp the diagonal value.
    pub fix_lows: bool,
    /// Power value 0..=999 for the M3 `Wxxx` suffix (none for >= 1000).
    pub power_value: Option<u16>,
}

impl Default for SpeedOptions {
    fn default() -> Self {
        Self {
            d_ratio: DEFAULT_D_RATIO,
            gear: None,
            acceleration: None,
            raster_step_second: None,
            raster_horizontal: true,
            fix_speeds: false,
            fix_limit: false,
            fix_lows: false,
            power_value: None,
        }
    }
}

/// Namespace for the LaserSpeed conversions.
pub struct LaserSpeed;

impl LaserSpeed {
    /// Decode a speed code to mm/s.
    pub fn get_speed_from_code(speed_code: &str, board: &str) -> Result<f64> {
        let parsed = Self::parse_speed_code(speed_code)?;
        let (b, m, _gear) = Self::get_gearing(
            board,
            None,
            parsed.raster_step != 0,
            Some(parsed.gear),
        )?;
        Ok(Self::get_speed_from_value(parsed.code_value as f64, b, m))
    }

    /// Encode a speed in mm/s as a speed code.
    ///
    /// `raster_step` is the raster step in mils (thousandths of an inch), `0` for
    /// vector mode. `gear = Some(0)` forces the C-suffix notation.
    pub fn get_code_from_speed(
        mm_per_second: f64,
        raster_step: f64,
        board: &str,
        d_ratio: f64,
        gear: Option<i32>,
    ) -> Result<String> {
        let options = SpeedOptions {
            d_ratio,
            gear,
            ..SpeedOptions::default()
        };
        Self::get_code_from_speed_with_options(mm_per_second, raster_step, board, &options)
    }

    /// Encode a speed in mm/s with the advanced MeerK40t options.
    pub fn get_code_from_speed_with_options(
        mm_per_second: f64,
        raster_step: f64,
        board: &str,
        options: &SpeedOptions,
    ) -> Result<String> {
        let mut mm_per_second = mm_per_second;
        if !options.fix_limit && mm_per_second > 240.0 && raster_step == 0.0 {
            // Arbitrary default speed for out of range value.
            mm_per_second = 19.05;
        }
        let board_code = normalize_board(board).ok_or_else(|| {
            K40Error::msg(format!(
                "placa desconocida: {:?} (usa M3, M2, M1, M, B2, B1, B o A, con o sin el prefijo LASER-)",
                board
            ))
        })?;
        let forced = options.acceleration.or(options.gear);
        let gear = match forced {
            Some(gear) => gear,
            None => Self::get_gear_for_speed_opts(
                mm_per_second,
                raster_step != 0.0,
                options.raster_horizontal,
                options.fix_speeds,
            )
            .ok_or_else(|| K40Error::msg("gear not defined for this speed"))?,
        };
        let (b, m, gear) = Self::get_gearing_opts(
            board,
            Some(mm_per_second),
            raster_step != 0.0,
            Some(gear),
            options.fix_speeds,
        )?;

        let mut speed_value = Self::get_value_from_speed(mm_per_second, b, m);
        if (speed_value - speed_value.round_ties_even()) > 0.005 {
            speed_value = speed_value.ceil();
        }
        let mut speed_value = speed_value.round_ties_even();
        if options.fix_lows && speed_value < 0.0 {
            speed_value = 0.0;
        }
        let encoded_speed = Self::encode_value(speed_value);
        let power_suffix = match options.power_value {
            Some(power) if power < 1000 => format!("W{:03}", power),
            _ => String::new(),
        };

        if raster_step != 0.0 {
            let mut gear = gear;
            if gear == 0 {
                // There is no C suffix notation for gear raster step.
                gear = 1;
            }
            let step = raster_step.abs().trunc() as i64;
            if let Some(second) = options.raster_step_second {
                let step2 = second.abs().trunc() as i64;
                return Ok(format!(
                    "V{}{}G{:03}G{:03}{}",
                    encoded_speed, gear, step, step2, power_suffix
                ));
            }
            return Ok(format!(
                "V{}{}G{:03}{}",
                encoded_speed, gear, step, power_suffix
            ));
        }

        if options.d_ratio == 0.0 || board_code == "A" || board_code == "B" || board_code == "M" {
            // We do not need the diagonal code.
            if gear == 0 {
                Ok(format!("CV{}1C{}", encoded_speed, power_suffix))
            } else {
                Ok(format!("CV{}{}{}", encoded_speed, gear, power_suffix))
            }
        } else {
            let step_value = (mm_per_second.floor() + 1.0).min(128.0);
            if step_value == 0.0 {
                return Err(K40Error::msg(
                    "float division by zero in get_code_from_speed",
                ));
            }
            let frequency_khz = mm_per_second / 25.4;
            let period_in_ms = if frequency_khz == 0.0 {
                0.0
            } else {
                1.0 / frequency_khz
            };
            let mut d_value = options.d_ratio * -m * period_in_ms / step_value;
            if options.fix_lows {
                d_value = d_value.clamp(0.0, 65535.0);
            }
            let encoded_diagonal = Self::encode_value(d_value);
            if gear == 0 {
                Ok(format!(
                    "CV{}1{:03}{}C{}",
                    encoded_speed, step_value as i64, encoded_diagonal, power_suffix
                ))
            } else {
                Ok(format!(
                    "CV{}{}{:03}{}{}",
                    encoded_speed, gear, step_value as i64, encoded_diagonal, power_suffix
                ))
            }
        }
    }

    /// Split a speed code into its parts.
    pub fn parse_speed_code(speed_code: &str) -> Result<ParsedSpeedCode> {
        if !speed_code.is_ascii() || speed_code.is_empty() {
            return Err(K40Error::msg(format!(
                "invalid speed code: {:?}",
                speed_code
            )));
        }
        let mut is_shortened = false;
        let mut normal = false;
        let mut code = speed_code;
        let mut power_value = None;
        if let Some(pos) = code.rfind('W') {
            let tail = &code[pos + 1..];
            if tail.len() == 3 && tail.bytes().all(|b| b.is_ascii_digit()) {
                power_value = tail.parse::<u16>().ok();
                code = &code[..pos];
            }
        }
        if code.starts_with('C') {
            code = &code[1..];
            normal = true;
        }
        if code.ends_with('C') {
            code = &code[..code.len() - 1];
            is_shortened = true;
            // This is an error speed.
        }

        // Work on bytes: the code is ASCII. Slice with Python-like clamping.
        let bytes = code.as_bytes();
        let slice = |start: usize, end: usize| -> &str {
            let start = start.min(bytes.len());
            let end = end.min(bytes.len());
            if start >= end {
                ""
            } else {
                &code[start..end]
            }
        };

        let (code_value, rest) = if code.contains("V1677") || code.contains("V1676") {
            // The 4th character can only be 0,1,2 except for error speeds.
            let value = Self::decode_value(slice(1, 12))?;
            (value, slice(12, bytes.len()))
        } else {
            let value = Self::decode_value(slice(1, 7))?;
            (value, slice(7, bytes.len()))
        };

        let rest_bytes = rest.as_bytes();
        let gear_char = rest.get(0..1).unwrap_or("");
        let gear: i32 = gear_char.parse::<i32>().map_err(|_| {
            K40Error::msg(format!("invalid gear in speed code: {:?}", speed_code))
        })?;
        let rest = if rest_bytes.is_empty() {
            rest
        } else {
            &rest[1..]
        };

        let gear = if is_shortened { 0 } else { gear };
        let mut raster_step = 0;
        let mut raster_step_second = 0;

        if normal {
            let mut step_value = 0;
            let mut diagonal = 0;
            if rest.len() > 1 {
                let step_text = rest.get(0..3).unwrap_or(rest);
                step_value = step_text.parse::<i32>().map_err(|_| {
                    K40Error::msg(format!("invalid step in speed code: {:?}", speed_code))
                })?;
                let diag_text = if rest.len() > 3 { &rest[3..] } else { "" };
                diagonal = Self::decode_value(diag_text)?.try_into().map_err(|_| {
                    K40Error::msg(format!("invalid diagonal in speed code: {:?}", speed_code))
                })?;
            }
            Ok(ParsedSpeedCode {
                code_value,
                gear,
                step_value,
                diagonal,
                raster_step,
                raster_step_second,
                power_value,
            })
        } else {
            if rest.contains('G') {
                let mut steps = Vec::new();
                for part in rest.split('G').skip(1) {
                    let digits: String = part
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    if digits.len() >= 3 {
                        steps.push(digits[..3].parse::<i32>().map_err(|_| {
                            K40Error::msg(format!(
                                "invalid raster step in speed code: {:?}",
                                speed_code
                            ))
                        })?);
                    }
                }
                if let Some(step) = steps.first() {
                    raster_step = *step;
                }
                if let Some(step) = steps.get(1) {
                    raster_step_second = *step;
                }
            }
            Ok(ParsedSpeedCode {
                code_value,
                gear,
                step_value: 1,
                diagonal: 1,
                raster_step,
                raster_step_second,
                power_value,
            })
        }
    }

    /// Speed in mm/s to speed value.
    pub fn get_value_from_speed(mm_per_second: f64, b: f64, m: f64) -> f64 {
        let frequency_khz = mm_per_second / 25.4;
        if frequency_khz == 0.0 {
            return b;
        }
        let period_in_ms = 1.0 / frequency_khz;
        Self::get_value_from_period(period_in_ms, b, m)
    }

    /// Period in ms to speed value (linear relation).
    pub fn get_value_from_period(x: f64, b: f64, m: f64) -> f64 {
        m * x + b
    }

    /// Speed value to speed in mm/s.
    pub fn get_speed_from_value(value: f64, b: f64, m: f64) -> f64 {
        let period_in_ms = Self::get_period_from_value(value, b, m);
        if period_in_ms == 0.0 {
            return 0.0;
        }
        let frequency_khz = 1.0 / period_in_ms;
        25.4 * frequency_khz
    }

    /// Speed value to period in ms.
    pub fn get_period_from_value(y: f64, b: f64, m: f64) -> f64 {
        if m == 0.0 {
            return f64::INFINITY;
        }
        (y - b) / m
    }

    /// Decode a value split as `bbbbbblll` (two base-255 encoded groups).
    pub fn decode_value(code: &str) -> Result<i64> {
        if code.len() < 4 {
            return Err(K40Error::msg(format!("invalid value code: {:?}", code)));
        }
        let split = code.len() - 3;
        let mut b1 = code[..split]
            .parse::<i64>()
            .map_err(|_| K40Error::msg(format!("invalid value code: {:?}", code)))?;
        if b1 > 16000000 {
            // Decode error negative numbers.
            b1 -= 16777216;
        }
        let b2 = code[split..]
            .parse::<i64>()
            .map_err(|_| K40Error::msg(format!("invalid value code: {:?}", code)))?;
        Ok((b1 << 8) + b2)
    }

    /// Encode a value as two 3-digit groups. Truncates the value like Python `int()`.
    pub fn encode_value(value: f64) -> String {
        let value = value.trunc() as i64;
        let b0 = value & 255;
        // Unsigned shift, to emulate the bugged form of the original.
        let b1 = (value >> 8) & 0xFFFFFF;
        format!("{:03}{:03}", b1, b0)
    }

    /// Default gear for a speed.
    pub fn get_gear_for_speed(mm_per_second: f64, uses_raster_step: bool) -> Option<i32> {
        Self::get_gear_for_speed_opts(mm_per_second, uses_raster_step, true, false)
    }

    fn get_gear_for_speed_opts(
        mm_per_second: f64,
        uses_raster_step: bool,
        raster_horizontal: bool,
        fix_speeds: bool,
    ) -> Option<i32> {
        let mut mm = mm_per_second;
        if fix_speeds {
            mm /= 0.919493599053179;
        }
        if mm <= 25.4 {
            return Some(1);
        }
        if 25.4 < mm && mm <= 60.0 {
            return Some(2);
        }
        if uses_raster_step && raster_horizontal {
            if 60.0 < mm && mm < 127.0 {
                return Some(2);
            }
            if 127.0 <= mm && mm <= 320.0 {
                return Some(3);
            }
            if 320.0 <= mm {
                return Some(4);
            }
        } else {
            if 60.0 < mm && mm < 127.0 {
                return Some(3);
            }
            if 127.0 <= mm {
                return Some(4);
            }
        }
        None
    }

    /// Stepper parameters `(b, m, gear)` for a board and speed.
    pub fn get_gearing(
        board: &str,
        mm_per_second: Option<f64>,
        uses_raster_step: bool,
        gear: Option<i32>,
    ) -> Result<(f64, f64, i32)> {
        Self::get_gearing_opts(board, mm_per_second, uses_raster_step, gear, false)
    }

    fn get_gearing_opts(
        board: &str,
        mm_per_second: Option<f64>,
        uses_raster_step: bool,
        gear: Option<i32>,
        fix_speeds: bool,
    ) -> Result<(f64, f64, i32)> {
        let board = normalize_board(board).ok_or_else(|| {
            K40Error::msg(format!(
                "placa desconocida: {:?} (usa M3, M2, M1, M, B2, B1, B o A, con o sin el prefijo LASER-)",
                board
            ))
        })?;
        // LASER-M3 uses the same speed codes as LASER-M2 (as `egv.py` does).
        let board = if board == "M3" { "M2" } else { board };
        let gear = match gear {
            Some(gear) => gear,
            None => Self::get_gear_for_speed_opts(
                mm_per_second.unwrap_or(f64::NAN),
                uses_raster_step,
                true,
                fix_speeds,
            )
            .ok_or_else(|| K40Error::msg("gear not defined for this speed"))?,
        };
        // A, B, B1, B2
        let mut b_values = [64752.0, 64752.0, 64640.0, 64512.0];
        let mut m = -2000.0;
        let m_base = if fix_speeds { -11148.0 } else { -12120.0 };
        if board.starts_with('M') {
            // Any M series board.
            b_values = [60416.0, 60416.0, 59904.0, 59392.0];
            m = m_base;
        }
        if board == "B2" {
            m = m_base * 2.0;
        }
        if gear == 0 {
            if board == "B2" {
                if uses_raster_step {
                    return Ok((b_values[0], m / 12.0, 1));
                } else {
                    return Ok((b_values[0], m / 12.0, 0));
                }
            } else if board == "M" || board == "M1" {
                return Ok((b_values[0], m, 0));
            } else if board == "M2" {
                return Ok((65528.0, m / 12.0, 0));
            }
        } else if let Some(mm) = mm_per_second {
            if board == "B2" {
                if mm < 7.0 {
                    if uses_raster_step {
                        return Ok((b_values[0], m / 12.0, 1));
                    } else {
                        return Ok((b_values[0], m / 12.0, 0));
                    }
                }
            } else if board == "M" {
                if mm < 6.0 {
                    return Ok((b_values[0], m, 0));
                }
            } else if board == "M1" {
                if mm < 6.0 || (!uses_raster_step && mm < 7.0) {
                    return Ok((b_values[0], m, 0));
                }
            } else if board == "M2" {
                if mm < 7.0 {
                    return Ok((65528.0, m / 12.0, 0));
                }
            }
        }
        // Python indexes b_values[gear - 1]; gear 0 uses the last entry
        // (index -1), the same as the original.
        if gear == 0 {
            return Ok((b_values[3], m, 0));
        }
        if !(1..=4).contains(&gear) {
            return Err(K40Error::msg(format!("gear out of range: {}", gear)));
        }
        Ok((b_values[(gear - 1) as usize], m, gear))
    }
}
