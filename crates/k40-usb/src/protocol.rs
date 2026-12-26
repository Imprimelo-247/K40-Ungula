//! Wire protocol of the K40 controller: port of `K40_CLASS` in
//! `nano_library.py` (Copyright (C) 2017-2023 Scorch www.scorchworks.com).
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;
use std::time::Duration;

use k40_i18n::{tr, tr_fmt};

/// USB bulk OUT endpoint used to write to the controller.
pub const WRITE_ADDR: u8 = 0x02;
/// USB bulk IN endpoint used to read from the controller.
pub const READ_ADDR: u8 = 0x82;
/// Bytes requested on each read (the Python code requests 168).
pub const READ_LENGTH: usize = 168;
/// Default timeout of one USB transfer, in milliseconds.
pub const DEFAULT_TIMEOUT_MS: u64 = 200;
/// Default number of retries before a transfer counts as failed.
pub const DEFAULT_N_TIMEOUTS: u32 = 10;

/// Response codes of the controller.
pub const RESPONSE_OK: u8 = 206;
pub const RESPONSE_BUFFER_FULL: u8 = 238;
pub const RESPONSE_CRC_ERROR: u8 = 207;
pub const RESPONSE_TASK_COMPLETE: u8 = 236;
/// Low power status of the controller (named `STATUS_POWER` in MeerK40t).
pub const RESPONSE_LOW_POWER: u8 = 239;
/// Old name of [`RESPONSE_LOW_POWER`].
pub const RESPONSE_UNKNOWN_2: u8 = RESPONSE_LOW_POWER;
pub const RESPONSE_TASK_COMPLETE_M3: u8 = 204;

/// Human-readable label of a controller status code.
pub fn response_label(code: u8) -> String {
    match code {
        RESPONSE_OK => tr("Listo").to_string(),
        RESPONSE_BUFFER_FULL => tr("Ocupado").to_string(),
        RESPONSE_CRC_ERROR => tr("Rechazado").to_string(),
        RESPONSE_TASK_COMPLETE => tr("Terminado").to_string(),
        RESPONSE_LOW_POWER => tr("Bajo consumo (low power)").to_string(),
        RESPONSE_TASK_COMPLETE_M3 => tr("M3 terminado (serie confirmada)").to_string(),
        0 => tr("Fallo USB").to_string(),
        other => tr_fmt!("Código {}", other),
    }
}

/// Hello packet: asks the controller for its status.
pub const HELLO: &[u8] = &[160];
/// Release the carriage rail.
pub const UNLOCK: &[u8] = &[
    166, 0, 73, 83, 50, 80, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70,
    70, 70, 70, 70, 70, 70, 70, 70, 70, 166, 15,
];
/// Send the carriage to the home position.
pub const HOME: &[u8] = &[
    166, 0, 73, 80, 80, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70,
    70, 70, 70, 70, 70, 70, 70, 70, 70, 166, 228,
];
/// Emergency stop.
pub const ESTOP: &[u8] = &[
    166, 0, 73, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70, 70,
    70, 70, 70, 70, 70, 70, 70, 70, 70, 166, 130,
];

/// Empty packet used to fill the 30 data bytes of a 34-byte USB packet.
/// Its last byte is the CRC of the empty payload.
pub const BLANK: [u8; 34] = {
    let mut packet = [70u8; 34];
    packet[0] = 166;
    packet[1] = 0;
    packet[32] = 166;
    packet[33] = 80;
    packet
};

/// Number of bytes of a normal USB packet (34) and of its payload (30).
pub const PACKET_LEN: usize = 34;
pub const PACKET_DATA_LEN: usize = 30;

/// Operating-system hint to access the K40 USB device.
pub fn usb_hint() -> &'static str {
    if cfg!(target_os = "linux") {
        tr(" (en Linux, añade una regla udev para 1a86:5512)")
    } else if cfg!(target_os = "windows") {
        tr(" (en Windows, instala WinUSB, libusb-win32 o libusbK para 1a86:5512 con Zadig)")
    } else {
        ""
    }
}

/// Errors of the USB layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsbError {
    /// No device with the K40 vendor and product ID was found.
    NotFound,
    /// The operating system refused or failed a USB operation.
    Usb(String),
    /// The controller did not answer.
    NoResponse(String),
    /// The user stopped the transfer.
    Stopped,
}

impl fmt::Display for UsbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UsbError::NotFound => write!(
                f,
                "{}",
                tr_fmt!(
                    "No se encontró el láser (USB 1a86:5512). Conéctalo y enciéndelo.{}",
                    usb_hint()
                )
            ),
            UsbError::Usb(text) => {
                write!(f, "{}", tr_fmt!("Error USB: {}{}", text, usb_hint()))
            }
            UsbError::NoResponse(text) => f.write_str(text),
            UsbError::Stopped => f.write_str(tr("Envío detenido por el usuario.")),
        }
    }
}

impl std::error::Error for UsbError {}

/// Bytes transport to the controller. The real one is [`crate::K40Device`];
/// tests use a simulated board.
pub trait Transport {
    /// Writes one packet (or command) to the OUT endpoint.
    fn write_packet(&mut self, packet: &[u8]) -> Result<(), UsbError>;
    /// Reads a response into `buf` and returns the number of bytes read.
    fn read_response(&mut self, buf: &mut [u8]) -> Result<usize, UsbError>;
    /// Re-opens the device after many timeouts. The default does nothing.
    fn reopen(&mut self) -> Result<(), UsbError> {
        Ok(())
    }
}

/// Options of [`Sender::send_data`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendOptions {
    /// Number of passes over the data.
    pub passes: u32,
    /// Wait until the controller reports that the task is complete.
    pub wait_for_laser: bool,
    /// Build all packets before sending (the default of K40 Whisperer).
    /// With `false`, each packet is sent as soon as it is built.
    pub preprocess_crc: bool,
}

impl Default for SendOptions {
    fn default() -> Self {
        Self {
            passes: 1,
            wait_for_laser: false,
            preprocess_crc: true,
        }
    }
}

/// Progress events of a transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendEvent {
    /// The packets are built and the transfer starts.
    Ready,
    /// Percentage (0..=100) of packets already sent.
    Sending(u32),
    /// All packets are sent; waiting for the laser to finish.
    Waiting,
    /// Informative or error message for the user.
    Message(String),
}

/// The OneWire CRC used by the K40 controller (from the OneWire.cpp
/// library by Paul Stoffregen, as used in `nano_library.py`).
pub fn one_wire_crc(line: &[u8]) -> u8 {
    let mut crc: u8 = 0;
    for &byte in line {
        let mut inbyte = byte;
        for _ in 0..8 {
            let mix = (crc ^ inbyte) & 0x01;
            crc >>= 1;
            if mix != 0 {
                crc ^= 0x8C;
            }
            inbyte >>= 1;
        }
    }
    crc
}

/// Builds an M3 command packet (`AT0` pulse or `AT1` PWM) with the CRC in the
/// last byte, as `send_packet` does in `nano_library.py` 0.71.
fn m3_packet(command: &[u8; 3], m: u8, n: u8, value: u8) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[0] = 166;
    packet[1] = 0;
    packet[2..5].copy_from_slice(command);
    packet[5] = m;
    packet[6] = n;
    packet[7] = value;
    packet[PACKET_LEN - 2] = 166;
    packet[PACKET_LEN - 1] = one_wire_crc(&packet[1..PACKET_LEN - 2]);
    packet
}

/// Splits a power percent (0..100) into the `m` and `n` bytes of the M3
/// protocol: `int(pct_power * 10)` in base 254.
fn m3_power_bytes(pct_power: f64) -> (u8, u8) {
    let power = (pct_power * 10.0).trunc().max(0.0) as i64;
    ((power / 254) as u8, (power % 254) as u8)
}

/// Packet that sets the PWM register of a LASER-M3 board (`AT1 m n 0`).
/// `pct_power` is 0..100 (`power_fraction * max_power`).
pub fn pwm_register_packet(pct_power: f64) -> [u8; PACKET_LEN] {
    let (m, n) = m3_power_bytes(pct_power);
    m3_packet(b"AT1", m, n, 0)
}

/// Packet that requests M3Nano+ board information (`AT01`), as MeerK40t
/// sends with `get_m3_hardware_info`.
pub fn m3_info_packet() -> [u8; PACKET_LEN] {
    m3_packet(b"AT0", b'1', 0, 0)
}

/// MD5 digest (RFC 1321). Used for the M3 serial challenge. Kept here to
/// avoid a new dependency.
fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14,
        20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11,
        16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            *word = u32::from_le_bytes(
                chunk[i * 4..i * 4 + 4]
                    .try_into()
                    .expect("MD5 block has 64 bytes"),
            );
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let sum = a
                .wrapping_add(f)
                .wrapping_add(K[i])
                .wrapping_add(m[g]);
            let temp = d;
            d = c;
            c = b;
            b = b.wrapping_add(sum.rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

/// Serial challenge packet of MeerK40t: `A` plus `MD5(SERIAL)` padded with
/// `F`. The board answers `204` when the serial number matches.
pub fn serial_challenge_packet(serial: &str) -> [u8; PACKET_LEN] {
    let digest = md5(serial.to_ascii_uppercase().as_bytes());
    let mut packet = [b'F'; PACKET_LEN];
    packet[0] = 166;
    packet[1] = 0;
    packet[2] = b'A';
    packet[3..19].copy_from_slice(&digest);
    packet[32] = 166;
    packet[33] = one_wire_crc(&packet[1..32]);
    packet
}

/// Packets of a LASER-M3 test pulse (`AT0 m n ms`), the same loop as
/// `pulse_laser` in `nano_library.py` 0.71. `pct_power` is 0..100.
pub fn pulse_packets(pct_power: f64, ms: u32) -> Vec<[u8; PACKET_LEN]> {
    let (m, n) = m3_power_bytes(pct_power);
    let mut packets = Vec::new();
    let full = m3_packet(b"AT0", m, n, 254);
    let full_count = ms / 254;
    let mut cnt = 1u32;
    while cnt < full_count {
        packets.push(full);
        cnt += 1;
    }
    packets.push(m3_packet(b"AT0", m, n, (ms % 254) as u8));
    packets
}

/// Builds each 34-byte USB packet in order and calls `emit` with it and the
/// index of the data byte that closed it. Same order and contents as the
/// `send_data` loop of `nano_library.py`.
///
/// Each packet is `[166, 0, <30 data bytes>, 166, <CRC of bytes 1..31>]`.
fn for_each_packet<E>(
    data: &[u8],
    passes: u32,
    mut emit: impl FnMut([u8; PACKET_LEN], usize) -> Result<(), E>,
) -> Result<(), E> {
    let passes = passes.max(1);
    let mut data = data.to_vec();
    let mut packet = BLANK;
    let mut cnt = 2usize;
    for j in 0..passes {
        // The first packet of the next pass repeats the last byte of the
        // previous one, so the stream continues without a jump.
        let istart = if j == 0 { 0 } else { 1 };
        if passes > 1 && data.len() >= 4 {
            let index = data.len() - 4;
            data[index] = if j == passes - 1 { b'F' } else { b'@' };
        }
        for i in istart..data.len() {
            if cnt > 31 {
                packet[PACKET_LEN - 1] = one_wire_crc(&packet[1..PACKET_LEN - 2]);
                emit(packet, i)?;
                packet = BLANK;
                cnt = 2;
            }
            packet[cnt] = data[i];
            cnt += 1;
        }
    }
    packet[PACKET_LEN - 1] = one_wire_crc(&packet[1..PACKET_LEN - 2]);
    emit(packet, data.len())?;
    if cnt > 31 {
        emit(BLANK, data.len())?;
    }
    Ok(())
}

/// Splits the EGV data into 34-byte USB packets, the same way the
/// `preprocess_crc` path of `send_data` in `nano_library.py` does.
pub fn build_packets(data: &[u8], passes: u32) -> Vec<[u8; PACKET_LEN]> {
    let mut packets = Vec::new();
    let _ = for_each_packet::<()>(data, passes, |packet, _i| {
        packets.push(packet);
        Ok(())
    });
    packets
}

/// Sender of EGV data: port of the `say_hello`,
/// `send_packet_w_error_checking`, `wait_for_laser_to_finish` and
/// `send_data` methods of `nano_library.py`.
pub struct Sender<'a> {
    pub transport: &'a mut dyn Transport,
    pub n_timeouts: u32,
    pub stop: &'a dyn Fn() -> bool,
    pub on_event: &'a mut dyn FnMut(SendEvent),
}

impl Sender<'_> {
    /// Asks the controller for its status and returns the response code
    /// (`None` when the controller does not answer).
    pub fn say_hello(&mut self) -> Option<u8> {
        let n = self.n_timeouts.max(1);
        let mut cnt = 0u32;
        while cnt < n {
            cnt += 1;
            if self.transport.write_packet(HELLO).is_ok() {
                break;
            }
        }
        if cnt >= n {
            return None;
        }
        let mut buf = [0u8; READ_LENGTH];
        let mut response: Option<u8> = None;
        let mut read_cnt = 0u32;
        while response.is_none() && read_cnt < n {
            match self.transport.read_response(&mut buf) {
                Ok(len) if len >= 2 => response = Some(buf[1]),
                _ => read_cnt += 1,
            }
        }
        // Raw response code. Unknown values are ignored by the callers, as
        // the 9999 returned by the Python code.
        response
    }

    fn stop_sending_data(&mut self) -> UsbError {
        let _ = self.transport.write_packet(ESTOP);
        UsbError::Stopped
    }

    /// Sends one packet and retries until the controller accepts it. Stops and
    /// sends the stop command (`I`) after too many timeouts or CRC errors.
    fn send_packet_w_error_checking(&mut self, line: &[u8]) -> Result<(), UsbError> {
        let n = self.n_timeouts.max(1);
        // Like K40 Whisperer's retry settings used by BurnCraft: give up after
        // 20 USB timeouts (2 × retries) or 10 CRC errors (retries).
        let max_timeouts = n * 2;
        let max_crc = n;
        let mut timeout_cnt: u32 = 1;
        let mut crc_cnt: u32 = 1;
        loop {
            if (self.stop)() {
                return Err(self.stop_sending_data());
            }
            let mut response = self.say_hello();
            while response == Some(RESPONSE_BUFFER_FULL) {
                response = self.say_hello();
                (self.on_event)(SendEvent::Message(
                    tr("El búfer del láser está lleno; esperando…").to_string(),
                ));
                if (self.stop)() {
                    return Err(self.stop_sending_data());
                }
            }
            if self.transport.write_packet(line).is_err() {
                timeout_cnt += 1;
                if timeout_cnt > max_timeouts {
                    let _ = self.transport.write_packet(ESTOP);
                    return Err(UsbError::NoResponse(tr_fmt!(
                        "El láser no responde tras {} tiempos de espera USB. Revisa el cable USB y la alimentación.",
                        max_timeouts
                    )));
                }
                (self.on_event)(SendEvent::Message(tr_fmt!(
                    "Tiempo de espera USB #{}",
                    timeout_cnt
                )));
                if (self.stop)() {
                    return Err(self.stop_sending_data());
                }
                continue;
            }
            let response = self.say_hello();
            if response == Some(RESPONSE_CRC_ERROR) {
                crc_cnt += 1;
                if crc_cnt > max_crc {
                    let _ = self.transport.write_packet(ESTOP);
                    return Err(UsbError::NoResponse(tr_fmt!(
                        "Demasiados errores de transmisión ({} errores CRC). Revisa el cable USB.",
                        max_crc
                    )));
                }
                (self.on_event)(SendEvent::Message(tr_fmt!(
                    "Error de transmisión (CRC) #{}",
                    crc_cnt
                )));
                if (self.stop)() {
                    return Err(self.stop_sending_data());
                }
                continue;
            }
            // OK, no response (assumed OK) or any other code: next packet.
            return Ok(());
        }
    }

    /// Polls the controller until it reports `TASK_COMPLETE`.
    pub(crate) fn wait_for_laser_to_finish(&mut self) -> Result<(), UsbError> {
        loop {
            let response = self.say_hello();
            if response == Some(RESPONSE_TASK_COMPLETE)
                || response == Some(RESPONSE_TASK_COMPLETE_M3)
            {
                break;
            } else if response.is_none() {
                (self.on_event)(SendEvent::Message(
                    tr("El láser dejó de responder al terminar la operación.").to_string(),
                ));
                break;
            } else {
                (self.on_event)(SendEvent::Waiting);
                // Like BurnCraft: don't flood the USB port while waiting.
                std::thread::sleep(Duration::from_millis(250));
            }
            if (self.stop)() {
                return Err(self.stop_sending_data());
            }
        }
        Ok(())
    }

    /// Sends the packets of an M3 test pulse with the normal error checking.
    pub fn send_pulse(&mut self, pct_power: f64, ms: u32) -> Result<(), UsbError> {
        for packet in pulse_packets(pct_power, ms) {
            self.send_packet_w_error_checking(&packet)?;
        }
        Ok(())
    }

    /// Sends the EGV `data` to the controller.
    pub fn send_data(&mut self, data: &[u8], options: &SendOptions) -> Result<(), UsbError> {
        if options.preprocess_crc {
            let packets = build_packets(data, options.passes);
            (self.on_event)(SendEvent::Ready);
            let total = packets.len();
            for (index, line) in packets.iter().enumerate() {
                self.send_packet_w_error_checking(line)?;
                let percent = ((index + 1) as f64 * 100.0 / total as f64) as u32;
                (self.on_event)(SendEvent::Sending(percent));
            }
        } else {
            // No preprocessing: each packet is sent as soon as it is built.
            let len_data = data.len().max(1);
            let mut last_percent = u32::MAX;
            for_each_packet::<UsbError>(data, options.passes, |packet, i| {
                self.send_packet_w_error_checking(&packet)?;
                let percent = (((i as f64) * 100.0) / len_data as f64) as u32;
                let percent = percent.min(100);
                if percent != last_percent {
                    last_percent = percent;
                    (self.on_event)(SendEvent::Sending(percent));
                }
                Ok(())
            })?;
            (self.on_event)(SendEvent::Sending(100));
        }
        if options.wait_for_laser {
            self.wait_for_laser_to_finish()?;
        }
        Ok(())
    }
}
