//! `k40`: command line tool for K40 laser cutters.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use k40_i18n::{Language, tr, tr_fmt};
use k40_core::egv::{ECoord, Egv, EgvOptions, Units, strip_redundant_codes};
use k40_core::dxf::{MAX_DXF_BYTES, load_dxf};
use k40_core::gcode::{MAX_GCODE_BYTES, load_gcode};
use k40_core::job::{JobSettings, build_dxf_egv, build_egv, build_gcode_egv, egv_file_text};
use k40_core::laser_speed::{DEFAULT_D_RATIO, LaserSpeed, SpeedOptions};
use k40_core::strip_egv_header;
use k40_core::svg::load_svg_with_resources;
use k40_usb::{K40Device, SendEvent, SendOptions, UsbFilter};

#[derive(Parser)]
#[command(
    name = "k40",
    version,
    about = "K40 laser cutter tool (Rust port of K40 Whisperer)"
)]
struct Cli {
    /// Interface language: es or en.
    #[arg(long, global = true, value_enum, default_value_t = LangArg::Es)]
    lang: LangArg,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum LangArg {
    Es,
    En,
}

#[derive(Subcommand)]
enum Commands {
    /// Encode a speed in mm/s as a LaserSpeed code.
    Speed {
        /// Speed in mm/s.
        speed: f64,
        /// Board: M3, M2, M1, M, B2, B1, B, A (LASER- prefix accepted).
        #[arg(long, default_value = "M2")]
        board: String,
        /// Raster step in mils (0 = vector mode).
        #[arg(long, default_value_t = 0.0)]
        raster_step: f64,
        /// Force a gear (0 uses the C-suffix notation).
        #[arg(long)]
        gear: Option<i32>,
        /// Diagonal ratio.
        #[arg(long, default_value_t = DEFAULT_D_RATIO)]
        d_ratio: f64,
        /// Correct the rated speed to the real speed (92 %).
        #[arg(long)]
        fix_speeds: bool,
        /// Remove the 240 mm/s vector speed limit.
        #[arg(long)]
        fix_limit: bool,
        /// Clamp low speeds and the diagonal value.
        #[arg(long)]
        fix_lows: bool,
        /// Force the acceleration value (1..=4).
        #[arg(long)]
        accel: Option<i32>,
        /// Use the acceleration of a vertical raster (heavier bar).
        #[arg(long)]
        raster_vertical: bool,
        /// Second raster step (mils) for GxxxGxxx (unidirectional raster).
        #[arg(long)]
        second_raster_step: Option<f64>,
        /// Power value 0..=999 for the M3 Wxxx suffix.
        #[arg(long)]
        power: Option<u16>,
    },
    /// Decode a LaserSpeed code to mm/s.
    Decode {
        /// Speed code, for example CV1410801.
        code: String,
        /// Board: M3, M2, M1, M, B2, B1, B, A (LASER- prefix accepted).
        #[arg(long, default_value = "M2")]
        board: String,
    },
    /// Generate an EGV file from a JSON list of ecoords.
    Egv {
        /// Input JSON: array of [x, y, loop] or [x, y, loop, feed, spindle].
        input: PathBuf,
        /// Output EGV file.
        #[arg(short, long)]
        output: PathBuf,
        /// Board name, for example M2 or LASER-M2 (LASER-M3 uses M2 speed codes).
        #[arg(long, default_value = "LASER-M2")]
        board: String,
        /// Feed in mm/s. Omit to use the feed of each ecoord (G-code mode).
        #[arg(long)]
        feed: Option<f64>,
        /// Start X in the input units.
        #[arg(long, default_value_t = 0.0)]
        start_x: f64,
        /// Start Y in the input units.
        #[arg(long, default_value_t = 0.0)]
        start_y: f64,
        /// Units of the coordinates: in or mm.
        #[arg(long, value_enum, default_value_t = UnitArg::In)]
        units: UnitArg,
        /// Raster step in mils (0 = vector mode, negative = raster up).
        #[arg(long, default_value_t = 0.0)]
        raster_step: f64,
        /// Feed in mm/s for rapid moves (0 = use rapid moves without speed change).
        #[arg(long, default_value_t = 0.0)]
        rapid_feed: f64,
        /// Flip X coordinates around this offset (input units).
        #[arg(long, default_value_t = 0.0)]
        flip_x_offset: f64,
        /// Do not turn the laser on.
        #[arg(long)]
        no_laser: bool,
        /// Remove repeated modal direction codes.
        #[arg(long)]
        strip_redundant: bool,
        /// Correct the rated speed to the real speed (92 %).
        #[arg(long)]
        fix_speeds: bool,
        /// Remove the 240 mm/s vector speed limit.
        #[arg(long)]
        fix_limit: bool,
        /// Clamp low speeds and the diagonal value.
        #[arg(long)]
        fix_lows: bool,
        /// Force the acceleration value (1..=4).
        #[arg(long)]
        accel: Option<i32>,
        /// Power value 0..=999 for the M3 Wxxx suffix.
        #[arg(long)]
        power: Option<u16>,
        /// Write the raw EGV bytes without the K40 Whisperer file header.
        #[arg(long)]
        raw: bool,
    },
    /// Generate an EGV file directly from an SVG (red = cut, blue = engrave, rest = raster).
    Svg {
        /// Input SVG file.
        input: PathBuf,
        /// Output EGV file.
        #[arg(short, long)]
        output: PathBuf,
        /// Board name, for example M2 or LASER-M2 (LASER-M3 uses M2 speed codes).
        #[arg(long, default_value = "LASER-M2")]
        board: String,
        /// Vector cut feed in mm/s.
        #[arg(long, default_value_t = 10.0)]
        cut_feed: f64,
        /// Vector engrave feed in mm/s.
        #[arg(long, default_value_t = 20.0)]
        engrave_feed: f64,
        /// Raster engrave feed in mm/s.
        #[arg(long, default_value_t = 100.0)]
        raster_feed: f64,
        /// Raster step in inches.
        #[arg(long, default_value_t = 0.002)]
        raster_step: f64,
        /// Raster resolution in DPI.
        #[arg(long, default_value_t = 500.0)]
        raster_dpi: f64,
        /// Engrave raster from bottom to top.
        #[arg(long)]
        engrave_up: bool,
        /// Invert the raster image.
        #[arg(long)]
        negate: bool,
        /// Do not do the vector cut operation.
        #[arg(long)]
        no_cut: bool,
        /// Do not do the vector engrave operation.
        #[arg(long)]
        no_engrave: bool,
        /// Do not do the raster engrave operation.
        #[arg(long)]
        no_raster: bool,
        /// Number of passes of each operation.
        #[arg(long, default_value_t = 1)]
        passes: u32,
        /// Do not reorder the vector paths or cut inner loops first.
        #[arg(long)]
        no_inside_first: bool,
        /// Mirror the design horizontally.
        #[arg(long)]
        mirror: bool,
        /// Rotate the design 90 degrees.
        #[arg(long)]
        rotate: bool,
        /// Write the raw EGV bytes without the K40 Whisperer file header.
        #[arg(long)]
        raw: bool,
        /// Send the generated EGV data to the laser after writing the file.
        #[arg(long)]
        send: bool,
        /// Wait until the laser reports that the task is complete.
        #[arg(long)]
        wait: bool,
    },
    /// USB diagnostics: status, M3 board information and serial confirmation.
    Usb {
        /// Request M3Nano+ board information (`AT01`).
        #[arg(long)]
        m3_info: bool,
        /// Confirm the board with the MD5 serial challenge.
        #[arg(long)]
        serial: Option<String>,
        /// Select the device by USB bus identifier.
        #[arg(long)]
        bus: Option<String>,
        /// Select the device by USB address on the bus.
        #[arg(long)]
        address: Option<u8>,
        /// Select the device by CH341 chip version (for example 48).
        #[arg(long)]
        chip_version: Option<u16>,
    },
    /// Generate an EGV file from a G-code file (G0/G1/G2/G3, G17-G19, G20/G21, G90/G91).
    Gcode {
        /// Input G-code file.
        input: PathBuf,
        /// Output EGV file.
        #[arg(short, long)]
        output: PathBuf,
        /// Board name, for example M2 or LASER-M2 (LASER-M3 uses M2 speed codes).
        #[arg(long, default_value = "LASER-M2")]
        board: String,
        /// Mirror the design horizontally.
        #[arg(long)]
        mirror: bool,
        /// Rotate the design 90 degrees.
        #[arg(long)]
        rotate: bool,
        /// Write the raw EGV bytes without the K40 Whisperer file header.
        #[arg(long)]
        raw: bool,
        /// Send the generated EGV data to the laser after writing the file.
        #[arg(long)]
        send: bool,
        /// Wait until the laser reports that the task is complete.
        #[arg(long)]
        wait: bool,
    },
    /// Generate an EGV file from a DXF file.
    Dxf {
        /// Input DXF file.
        input: PathBuf,
        /// Output EGV file.
        #[arg(short, long)]
        output: PathBuf,
        /// Units to use when the DXF has no units: mm or in.
        #[arg(long, value_enum)]
        units: Option<UnitArg>,
        /// Board name, for example M2 or LASER-M2 (LASER-M3 uses M2 speed codes).
        #[arg(long, default_value = "LASER-M2")]
        board: String,
        /// Mirror the design horizontally.
        #[arg(long)]
        mirror: bool,
        /// Rotate the design 90 degrees.
        #[arg(long)]
        rotate: bool,
        /// Write the raw EGV bytes without the K40 Whisperer file header.
        #[arg(long)]
        raw: bool,
        /// Send the generated EGV data to the laser after writing the file.
        #[arg(long)]
        send: bool,
        /// Wait until the laser reports that the task is complete.
        #[arg(long)]
        wait: bool,
    },
    /// Send an EGV file to the laser cutter over USB.
    Send {
        /// Input EGV file (with the K40 Whisperer header or raw).
        input: PathBuf,
        /// Number of passes over the data.
        #[arg(long, default_value_t = 1)]
        passes: u32,
        /// Wait until the laser reports that the task is complete.
        #[arg(long)]
        wait: bool,
        /// Send each packet as soon as it is built (skip CRC preprocessing).
        #[arg(long)]
        no_preprocess_crc: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum UnitArg {
    In,
    Mm,
}

impl From<UnitArg> for Units {
    fn from(value: UnitArg) -> Self {
        match value {
            UnitArg::In => Units::In,
            UnitArg::Mm => Units::Mm,
        }
    }
}

/// Sends EGV data to the laser cutter and prints the progress.
fn send_to_laser(data: &[u8], passes: u32, wait: bool, preprocess_crc: bool) -> Result<(), String> {
    let mut device = K40Device::open().map_err(|e| e.to_string())?;
    let options = SendOptions {
        passes,
        wait_for_laser: wait,
        preprocess_crc,
    };
    let stop = || false;
    let mut last_percent: Option<u32> = None;
    let mut last_message = String::new();
    let mut waiting = false;
    let mut on_event = |event: SendEvent| match event {
        SendEvent::Ready => println!(
            "{}",
            tr_fmt!(
                "Paquetes listos; enviando {} bytes al láser.",
                data.len()
            )
        ),
        SendEvent::Sending(percent) => {
            if last_percent != Some(percent) {
                last_percent = Some(percent);
                println!("{}", tr_fmt!("Enviando al láser: {}%", percent));
            }
        }
        SendEvent::Waiting => {
            if !waiting {
                waiting = true;
                println!("{}", tr("Esperando a que termine el láser…"));
            }
        }
        SendEvent::Message(message) => {
            if message != last_message {
                println!("{}", message);
                last_message = message;
            }
        }
    };
    device
        .send_egv(data, &options, &stop, &mut on_event)
        .map_err(|e| e.to_string())
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Commands::Speed {
            speed,
            board,
            raster_step,
            gear,
            d_ratio,
            fix_speeds,
            fix_limit,
            fix_lows,
            accel,
            raster_vertical,
            second_raster_step,
            power,
        } => {
            let options = SpeedOptions {
                d_ratio,
                gear,
                acceleration: accel,
                raster_step_second: second_raster_step,
                raster_horizontal: !raster_vertical,
                fix_speeds,
                fix_limit,
                fix_lows,
                power_value: power,
            };
            let code =
                LaserSpeed::get_code_from_speed_with_options(speed, raster_step, &board, &options)
                    .map_err(|e| e.to_string())?;
            println!("{}", code);
        }
        Commands::Decode { code, board } => {
            let speed = LaserSpeed::get_speed_from_code(&code, &board).map_err(|e| e.to_string())?;
            println!("{:.4}", speed);
        }
        Commands::Egv {
            input,
            output,
            board,
            feed,
            start_x,
            start_y,
            units,
            raster_step,
            rapid_feed,
            flip_x_offset,
            no_laser,
            strip_redundant,
            fix_speeds,
            fix_limit,
            fix_lows,
            accel,
            power,
            raw,
        } => {
            let text = fs::read_to_string(&input)
                .map_err(|e| tr_fmt!("no se pudo leer {}: {}", input.display(), e))?;
            let rows: Vec<Vec<f64>> = serde_json::from_str(&text)
                .map_err(|e| tr_fmt!("JSON no válido en {}: {}", input.display(), e))?;
            let mut coords = Vec::with_capacity(rows.len());
            for (index, row) in rows.into_iter().enumerate() {
                if row.len() != 3 && row.len() != 5 {
                    return Err(tr_fmt!(
                        "el ecoord {} debe tener 3 o 5 valores; tiene {}",
                        index,
                        row.len()
                    ));
                }
                let mut point = ECoord::new(row[0], row[1], row[2] as i32);
                if row.len() == 5 {
                    point.feed = Some(row[3]);
                    point.spindle = Some(row[4]);
                }
                coords.push(point);
            }
            let opts = EgvOptions {
                start_x,
                start_y,
                units: units.into(),
                feed,
                board_name: board,
                raster_step,
                flip_x_offset,
                rapid_feed_rate: rapid_feed,
                use_laser: !no_laser,
            };
            let mut egv = Egv::new();
            egv.set_speed_options(SpeedOptions {
                acceleration: accel,
                fix_speeds,
                fix_limit,
                fix_lows,
                power_value: power,
                ..SpeedOptions::default()
            });
            egv.make_egv_data(&coords, &opts)
                .map_err(|e| e.to_string())?;
            let mut data = egv.into_bytes();
            if strip_redundant {
                data = strip_redundant_codes(&data);
            }
            let file_bytes = if raw { data.clone() } else { egv_file_text(&data) };
            fs::write(&output, &file_bytes)
                .map_err(|e| tr_fmt!("no se pudo escribir {}: {}", output.display(), e))?;
            println!(
                "{}",
                tr_fmt!(
                    "Se escribieron {} bytes en {} ({} puntos)",
                    data.len(),
                    output.display(),
                    coords.len()
                )
            );
        }
        Commands::Svg {
            input,
            output,
            board,
            cut_feed,
            engrave_feed,
            raster_feed,
            raster_step,
            raster_dpi,
            engrave_up,
            negate,
            no_cut,
            no_engrave,
            no_raster,
            passes,
            no_inside_first,
            mirror,
            rotate,
            raw,
            send,
            wait,
        } => {
            let data = fs::read(&input)
                .map_err(|e| tr_fmt!("no se pudo leer {}: {}", input.display(), e))?;
            let job = load_svg_with_resources(&data, input.parent())
                .map_err(|e| e.to_string())?;
            for warning in &job.warnings {
                eprintln!("{}", tr_fmt!("aviso: {}", warning));
            }
            let settings = JobSettings {
                board_name: board,
                cut_feed,
                engrave_feed,
                raster_feed,
                raster_step_in: raster_step,
                raster_dpi,
                engrave_up,
                negate,
                mirror,
                rotate,
                inside_first: !no_inside_first,
                do_cut: !no_cut,
                do_engrave: !no_engrave,
                do_raster: !no_raster,
                cut_passes: passes,
                engrave_passes: passes,
                raster_passes: passes,
                gcode_passes: passes,
                ..JobSettings::default()
            };
            let egv = build_egv(&data, &job, &settings).map_err(|e| e.to_string())?;
            let file_bytes = if raw {
                egv.clone()
            } else {
                egv_file_text(&egv)
            };
            fs::write(&output, &file_bytes)
                .map_err(|e| tr_fmt!("no se pudo escribir {}: {}", output.display(), e))?;
            println!(
                "{}",
                tr_fmt!(
                    "{}: {} x {} mm, {} líneas de corte, {} de grabado, raster: {}",
                    input.display(),
                    format!("{:.1}", job.width_mm),
                    format!("{:.1}", job.height_mm),
                    job.cut_lines.len(),
                    job.engrave_lines.len(),
                    job.has_raster_content
                )
            );
            println!(
                "{}",
                tr_fmt!("Se escribieron {} bytes EGV en {}", egv.len(), output.display())
            );
            if send {
                send_to_laser(&egv, 1, wait, true)?;
                println!("{}", tr("Listo."));
            }
        }
        Commands::Gcode {
            input,
            output,
            board,
            mirror,
            rotate,
            raw,
            send,
            wait,
        } => {
            if let Ok(meta) = fs::metadata(&input) {
                if meta.len() > MAX_GCODE_BYTES as u64 {
                    return Err(tr("El archivo es demasiado grande (máximo 64 MiB).").to_string());
                }
            }
            let bytes = fs::read(&input)
                .map_err(|e| format!("cannot read {}: {}", input.display(), e))?;
            let text = String::from_utf8_lossy(&bytes);
            let job = load_gcode(&text).map_err(|e| e.to_string())?;
            for warning in &job.warnings {
                eprintln!("{}", tr_fmt!("aviso: {}", warning));
            }
            let settings = JobSettings {
                board_name: board,
                mirror,
                rotate,
                ..JobSettings::default()
            };
            let egv = build_gcode_egv(&job, &settings).map_err(|e| e.to_string())?;
            let file_bytes = if raw {
                egv.clone()
            } else {
                egv_file_text(&egv)
            };
            fs::write(&output, &file_bytes)
                .map_err(|e| tr_fmt!("no se pudo escribir {}: {}", output.display(), e))?;
            println!(
                "{}",
                tr_fmt!(
                    "{}: {} puntos G-code, {} avisos",
                    input.display(),
                    job.ecoords.len(),
                    job.warnings.len()
                )
            );
            println!(
                "{}",
                tr_fmt!("Se escribieron {} bytes EGV en {}", egv.len(), output.display())
            );
            if send {
                send_to_laser(&egv, 1, wait, true)?;
                println!("{}", tr("Listo."));
            }
        }
        Commands::Dxf {
            input,
            output,
            units,
            board,
            mirror,
            rotate,
            raw,
            send,
            wait,
        } => {
            if let Ok(meta) = fs::metadata(&input) {
                if meta.len() > MAX_DXF_BYTES as u64 {
                    return Err(tr("El archivo es demasiado grande (máximo 64 MiB).").to_string());
                }
            }
            let bytes = fs::read(&input)
                .map_err(|e| tr_fmt!("no se pudo leer {}: {}", input.display(), e))?;
            let units_choice = units.map(|u| match u {
                UnitArg::In => "Inches",
                UnitArg::Mm => "Millimeters",
            });
            let job = load_dxf(&bytes, units_choice).map_err(|e| e.to_string())?;
            if job.units_assumed {
                eprintln!(
                    "{}",
                    tr("aviso: el DXF no indica unidades; se usan milímetros")
                );
            }
            let report = job.message_summary();
            for line in report.lines() {
                eprintln!("{}", tr_fmt!("aviso: {}", line));
            }
            let settings = JobSettings {
                board_name: board,
                mirror,
                rotate,
                ..JobSettings::default()
            };
            let egv = build_dxf_egv(&job, &settings).map_err(|e| e.to_string())?;
            let file_bytes = if raw {
                egv.clone()
            } else {
                egv_file_text(&egv)
            };
            fs::write(&output, &file_bytes)
                .map_err(|e| tr_fmt!("no se pudo escribir {}: {}", output.display(), e))?;
            println!(
                "{}",
                tr_fmt!(
                    "{}: {} unidades, {} líneas de corte, {} de grabado, {} avisos",
                    input.display(),
                    job.units,
                    job.cut_lines.len(),
                    job.engrave_lines.len(),
                    job.messages.len()
                )
            );
            println!(
                "{}",
                tr_fmt!("Se escribieron {} bytes EGV en {}", egv.len(), output.display())
            );
            if send {
                send_to_laser(&egv, 1, wait, true)?;
                println!("{}", tr("Listo."));
            }
        }
        Commands::Send {
            input,
            passes,
            wait,
            no_preprocess_crc,
        } => {
            let bytes = fs::read(&input)
                .map_err(|e| tr_fmt!("no se pudo leer {}: {}", input.display(), e))?;
            let data = strip_egv_header(&bytes);
            println!(
                "{}",
                tr_fmt!("Enviando {} bytes de EGV a {}", data.len(), input.display())
            );
            send_to_laser(data, passes, wait, !no_preprocess_crc)?;
            println!("{}", tr("Listo."));
        }
        Commands::Usb {
            m3_info,
            serial,
            bus,
            address,
            chip_version,
        } => {
            let filter = UsbFilter {
                bus_id: bus,
                address,
                chip_version,
            };
            let mut device =
                K40Device::open_filtered(&filter).map_err(|e| e.to_string())?;
            if m3_info {
                device.m3_info().map_err(|e| e.to_string())?;
                println!("{}", tr("Petición AT01 enviada a la placa M3."));
            }
            if let Some(serial) = serial {
                let ok = device.confirm_serial(&serial).map_err(|e| e.to_string())?;
                if ok {
                    println!("{}", tr("Número de serie confirmado."));
                } else {
                    return Err(
                        tr("El número de serie no corresponde a la placa.").to_string()
                    );
                }
            }
            match device.hello() {
                Some(code) if code == k40_usb::RESPONSE_OK => println!(
                    "{}",
                    tr_fmt!(
                        "Láser listo (respuesta {}: {}).",
                        code,
                        k40_usb::response_label(code)
                    )
                ),
                Some(code) => println!(
                    "{}",
                    tr_fmt!(
                        "El láser respondió {} ({}); se esperaba {} ({}).",
                        code,
                        k40_usb::response_label(code),
                        k40_usb::RESPONSE_OK,
                        k40_usb::response_label(k40_usb::RESPONSE_OK)
                    )
                ),
                None => return Err(tr("El láser encontrado no responde.").to_string()),
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    k40_i18n::set_language(match cli.lang {
        LangArg::Es => Language::Es,
        LangArg::En => Language::En,
    });
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{}", tr_fmt!("error: {}", message));
            ExitCode::FAILURE
        }
    }
}
