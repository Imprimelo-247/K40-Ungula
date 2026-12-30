//! USB communication with K40 laser cutters.
//!
//! Port of `nano_library.py` from K40 Whisperer
//! (<https://github.com/stephenhouser/k40-whisperer>), GPL-3.0-or-later.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

pub mod device;
#[cfg(windows)]
mod libusb0;
pub mod protocol;

pub use device::{K40Device, K40_PRODUCT_ID, K40_VENDOR_ID, UsbFilter, find_k40_devices, reset_usb};
pub use protocol::{
    BLANK, DEFAULT_N_TIMEOUTS, DEFAULT_TIMEOUT_MS, ESTOP, HELLO, HOME, READ_ADDR, READ_LENGTH,
    RESPONSE_BUFFER_FULL, RESPONSE_CRC_ERROR, RESPONSE_LOW_POWER, RESPONSE_OK,
    RESPONSE_TASK_COMPLETE, RESPONSE_TASK_COMPLETE_M3, RESPONSE_UNKNOWN_2, SendEvent,
    SendOptions, Sender, Transport, UNLOCK, UsbError, WRITE_ADDR, build_packets, m3_info_packet,
    one_wire_crc, pulse_packets, pwm_register_packet, response_label, serial_challenge_packet,
};
