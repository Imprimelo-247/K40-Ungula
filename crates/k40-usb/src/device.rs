//! Real USB device access. Port of `initialize_device` in
//! `nano_library.py`.
//!
//! Three USB backends are tried in order:
//! 1. `nusb`: Windows with WinUSB, Linux usbfs, macOS IOKit.
//! 2. `libusb0.dll` (libusb-win32): Windows with the `libusb0.sys` driver,
//!    the same library used by K40 Whisperer and MeerK40t.
//! 3. `rusb` (libusb): Windows with libusbK or WinUSB; Linux; macOS.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

use k40_i18n::tr_fmt;
use nusb::transfer::{Bulk, Buffer, ControlIn, ControlOut, ControlType, In, Out, Recipient};
use nusb::MaybeFuture;

#[cfg(windows)]
use crate::libusb0;
use crate::protocol::{
    DEFAULT_N_TIMEOUTS, DEFAULT_TIMEOUT_MS, ESTOP, HELLO, HOME, READ_ADDR, RESPONSE_OK,
    RESPONSE_TASK_COMPLETE_M3, SendEvent, SendOptions, Sender, Transport, UNLOCK, UsbError,
    WRITE_ADDR, m3_info_packet, pwm_register_packet, serial_challenge_packet,
};

/// USB vendor ID of the CH340 chip of the K40 controller.
pub const K40_VENDOR_ID: u16 = 0x1a86;
/// USB product ID of the CH340 chip of the K40 controller.
pub const K40_PRODUCT_ID: u16 = 0x5512;

fn usb_error(err: nusb::Error) -> UsbError {
    UsbError::Usb(err.to_string())
}

fn transfer_error(err: nusb::transfer::TransferError) -> UsbError {
    UsbError::Usb(err.to_string())
}

fn libusb_error(err: rusb::Error) -> UsbError {
    UsbError::Usb(err.to_string())
}

/// Lists the connected devices with the K40 vendor and product ID.
pub fn find_k40_devices() -> Result<Vec<nusb::DeviceInfo>, UsbError> {
    let devices = nusb::list_devices().wait().map_err(usb_error)?;
    Ok(devices
        .filter(|d| d.vendor_id() == K40_VENDOR_ID && d.product_id() == K40_PRODUCT_ID)
        .collect())
}

/// Optional criteria to select one K40 when several USB devices are connected.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UsbFilter {
    /// USB bus identifier (`bus_id` of the device).
    pub bus_id: Option<String>,
    /// USB device address on the bus.
    pub address: Option<u8>,
    /// CH341 chip version (for example 48).
    pub chip_version: Option<u16>,
}

/// Resets the USB device (port of `reset_usb` in `nano_library.py`).
pub fn reset_usb() -> Result<(), UsbError> {
    if let Some(info) = find_k40_devices()?.into_iter().next() {
        if let Ok(device) = info.open().wait() {
            if device.reset().wait().is_ok() {
                return Ok(());
            }
        }
    }
    // libusb-win32 devices (Windows) through libusb0.dll.
    #[cfg(windows)]
    match libusb0::reset_k40() {
        Ok(()) => return Ok(()),
        Err(UsbError::NotFound) => {}
        Err(e) => return Err(e),
    }
    // Fallback to libusb 1.0 (libusbK / WinUSB on Windows).
    for device in rusb::devices().map_err(libusb_error)?.iter() {
        let Ok(desc) = device.device_descriptor() else {
            continue;
        };
        if desc.vendor_id() != K40_VENDOR_ID || desc.product_id() != K40_PRODUCT_ID {
            continue;
        }
        let handle = device.open().map_err(libusb_error)?;
        return handle.reset().map_err(libusb_error);
    }
    Err(UsbError::NotFound)
}

/// Bulk endpoints of a `nusb` device.
struct NusbEndpoints {
    ep_out: nusb::Endpoint<Bulk, Out>,
    ep_in: nusb::Endpoint<Bulk, In>,
    in_max_packet_size: usize,
}

/// Open USB backend.
enum Backend {
    /// WinUSB on Windows through `nusb`.
    Nusb(NusbEndpoints),
    /// libusb-win32 through `libusb0.dll` (Windows).
    #[cfg(windows)]
    Libusb0(libusb0::Handle),
    /// libusb 1.0 (libusbK, WinUSB) through `rusb`.
    Libusb {
        handle: rusb::DeviceHandle<rusb::GlobalContext>,
        in_max_packet_size: usize,
    },
}

/// An open K40 controller.
pub struct K40Device {
    backend: Backend,
    /// Timeout of one USB transfer.
    pub timeout: Duration,
    /// Number of retries before a transfer counts as failed.
    pub n_timeouts: u32,
    /// True when the controller may still be running the last EGV job.
    job_unfinished: bool,
    /// True after EGV data was sent on this connection. Before an M3 PWM
    /// command the controller must return to rapid mode (`FNSE`).
    sent_egv: bool,
    /// Criteria used to open the device, reused after a USB timeout.
    filter: UsbFilter,
}

impl K40Device {
    /// Opens the first connected K40 controller.
    pub fn open() -> Result<Self, UsbError> {
        Self::open_filtered(&UsbFilter::default())
    }

    /// Opens the first K40 controller that matches `filter`. Tries `nusb`
    /// (WinUSB) first, then `libusb0.dll` (libusb-win32) and finally `rusb`
    /// (libusbK or WinUSB).
    pub fn open_filtered(filter: &UsbFilter) -> Result<Self, UsbError> {
        let mut nusb_err: Option<UsbError> = None;
        match find_k40_devices() {
            Ok(infos) => {
                for info in infos {
                    if let Some(bus_id) = filter.bus_id.as_deref() {
                        if info.bus_id() != bus_id {
                            continue;
                        }
                    }
                    if let Some(address) = filter.address {
                        if info.device_address() != address {
                            continue;
                        }
                    }
                    match Self::open_info(&info, filter) {
                        Ok(device) => return Ok(device),
                        Err(UsbError::NotFound) => continue,
                        Err(e) => {
                            nusb_err = Some(e);
                            break;
                        }
                    }
                }
            }
            Err(e) => nusb_err = Some(e),
        }
        // libusb-win32 devices (Windows): use libusb0.dll, as K40 Whisperer does.
        #[cfg(windows)]
        match Self::open_libusb0_filtered(filter) {
            Ok(device) => return Ok(device),
            Err(UsbError::NotFound) => {}
            Err(e) => {
                if nusb_err.is_none() {
                    nusb_err = Some(e);
                }
            }
        }
        match Self::open_libusb_filtered(filter) {
            Ok(device) => Ok(device),
            Err(UsbError::NotFound) => Err(nusb_err.unwrap_or(UsbError::NotFound)),
            Err(e) => Err(e),
        }
    }

    /// Opens a K40 with the libusb-win32 driver through `libusb0.dll`.
    #[cfg(windows)]
    fn open_libusb0_filtered(filter: &UsbFilter) -> Result<Self, UsbError> {
        let handle = libusb0::open_filtered(filter.bus_id.as_deref(), filter.address)?;
        if let Some(version) = filter.chip_version {
            // CH341 chip version: vendor control read 0x95, two bytes
            // (little endian), as CH341GetVerIC in MeerK40t.
            let mut data = [0u8; 2];
            let n = handle.control_read(0xC0, 0x95, 0, 0, &mut data, Duration::from_millis(500))?;
            let found = if n < 2 {
                0
            } else {
                u16::from_le_bytes(data)
            };
            if found != version {
                return Err(UsbError::NotFound);
            }
        }
        // Request that K40 Whisperer sends to the CH340 before use
        // (bmRequestType 0x40, bRequest 177, wValue 0x0102, no data).
        handle
            .control_write(0x40, 177, 0x0102, 0, &[], Duration::from_millis(2000))
            .map_err(|e| {
                UsbError::Usb(tr_fmt!(
                    "El K40 no aceptó la petición USB de inicio (177): {}",
                    e
                ))
            })?;
        Ok(Self {
            backend: Backend::Libusb0(handle),
            timeout: Duration::from_millis(DEFAULT_TIMEOUT_MS),
            n_timeouts: DEFAULT_N_TIMEOUTS,
            job_unfinished: false,
            sent_egv: false,
            filter: filter.clone(),
        })
    }

    /// Opens a K40 with libusb 1.0 through `rusb`. This works with the
    /// libusbK and WinUSB drivers on Windows.
    fn open_libusb_filtered(filter: &UsbFilter) -> Result<Self, UsbError> {
        let devices = rusb::devices().map_err(libusb_error)?;
        for device in devices.iter() {
            let Ok(desc) = device.device_descriptor() else {
                continue;
            };
            if desc.vendor_id() != K40_VENDOR_ID || desc.product_id() != K40_PRODUCT_ID {
                continue;
            }
            if let Some(bus_id) = filter.bus_id.as_deref() {
                if device.bus_number().to_string() != bus_id {
                    continue;
                }
            }
            if let Some(address) = filter.address {
                if device.address() != address {
                    continue;
                }
            }
            match Self::open_libusb_device(&device, filter) {
                Ok(device) => return Ok(device),
                Err(UsbError::NotFound) => continue,
                Err(e) => return Err(e),
            }
        }
        Err(UsbError::NotFound)
    }

    fn in_endpoint_max_packet_size(config: &rusb::ConfigDescriptor) -> usize {
        for interface in config.interfaces() {
            for setting in interface.descriptors() {
                for endpoint in setting.endpoint_descriptors() {
                    if endpoint.address() == READ_ADDR {
                        return (endpoint.max_packet_size() as usize).max(1);
                    }
                }
            }
        }
        64
    }

    fn open_libusb_device(
        device: &rusb::Device<rusb::GlobalContext>,
        filter: &UsbFilter,
    ) -> Result<Self, UsbError> {
        let handle = device.open().map_err(libusb_error)?;
        if handle.active_configuration().is_err() {
            let _ = handle.set_active_configuration(1);
        }
        handle.claim_interface(0).map_err(libusb_error)?;
        let in_max_packet_size = device
            .config_descriptor(0)
            .map(|config| Self::in_endpoint_max_packet_size(&config))
            .unwrap_or(64);
        if let Some(version) = filter.chip_version {
            let mut data = [0u8; 2];
            let n = handle
                .read_control(
                    rusb::request_type(
                        rusb::Direction::In,
                        rusb::RequestType::Vendor,
                        rusb::Recipient::Device,
                    ),
                    0x95,
                    0,
                    0,
                    &mut data,
                    Duration::from_millis(500),
                )
                .map_err(libusb_error)?;
            let found = if n < 2 {
                0
            } else {
                u16::from_le_bytes(data)
            };
            if found != version {
                let _ = handle.release_interface(0);
                return Err(UsbError::NotFound);
            }
        }
        handle
            .write_control(
                rusb::request_type(
                    rusb::Direction::Out,
                    rusb::RequestType::Vendor,
                    rusb::Recipient::Device,
                ),
                177,
                0x0102,
                0,
                &[],
                Duration::from_millis(2000),
            )
            .map_err(|e| {
                UsbError::Usb(tr_fmt!(
                    "El K40 no aceptó la petición USB de inicio (177): {}",
                    e
                ))
            })?;
        Ok(Self {
            backend: Backend::Libusb {
                handle,
                in_max_packet_size,
            },
            timeout: Duration::from_millis(DEFAULT_TIMEOUT_MS),
            n_timeouts: DEFAULT_N_TIMEOUTS,
            job_unfinished: false,
            sent_egv: false,
            filter: filter.clone(),
        })
    }

    fn open_info(info: &nusb::DeviceInfo, filter: &UsbFilter) -> Result<Self, UsbError> {
        let device = info.open().wait().map_err(usb_error)?;
        if device.active_configuration().is_err() {
            let _ = device.set_configuration(1).wait();
        }
        let interface = device
            .detach_and_claim_interface(0)
            .wait()
            .map_err(usb_error)?;
        if let Some(version) = filter.chip_version {
            // CH341 chip version: vendor control read 0x95, two bytes
            // (little endian), as CH341GetVerIC in MeerK40t.
            let data = interface
                .control_in(
                    ControlIn {
                        control_type: ControlType::Vendor,
                        recipient: Recipient::Device,
                        request: 0x95,
                        value: 0,
                        index: 0,
                        length: 2,
                    },
                    Duration::from_millis(500),
                )
                .wait()
                .map_err(transfer_error)?;
            let found = if data.len() < 2 {
                0
            } else {
                u16::from_le_bytes([data[0], data[1]])
            };
            if found != version {
                return Err(UsbError::NotFound);
            }
        }
        // Request that K40 Whisperer sends to the CH340 before use
        // (bmRequestType 0x40, bRequest 177, wValue 0x0102, no data).
        // Like BurnCraft, fail with a clear error if the laser rejects it.
        interface
            .control_out(
                ControlOut {
                    control_type: ControlType::Vendor,
                    recipient: Recipient::Device,
                    request: 177,
                    value: 0x0102,
                    index: 0,
                    data: &[],
                },
                Duration::from_millis(2000),
            )
            .wait()
            .map_err(|e| {
                UsbError::Usb(tr_fmt!(
                    "El K40 no aceptó la petición USB de inicio (177): {}",
                    e
                ))
            })?;
        let ep_out = interface.endpoint::<Bulk, Out>(WRITE_ADDR).map_err(usb_error)?;
        let ep_in = interface.endpoint::<Bulk, In>(READ_ADDR).map_err(usb_error)?;
        let in_max_packet_size = ep_in.max_packet_size().max(1);
        Ok(Self {
            backend: Backend::Nusb(NusbEndpoints {
                ep_out,
                ep_in,
                in_max_packet_size,
            }),
            timeout: Duration::from_millis(DEFAULT_TIMEOUT_MS),
            n_timeouts: DEFAULT_N_TIMEOUTS,
            job_unfinished: false,
            sent_egv: false,
            filter: filter.clone(),
        })
    }

    /// Asks the controller for its status (`None` when it does not answer).
    /// `RESPONSE_OK` (206) means the controller is ready.
    pub fn hello(&mut self) -> Option<u8> {
        let n_timeouts = self.n_timeouts;
        let stop = || false;
        let mut on_event = |_event: SendEvent| {};
        let mut sender = Sender {
            transport: self,
            n_timeouts,
            stop: &stop,
            on_event: &mut on_event,
        };
        sender.say_hello()
    }

    /// Returns true when the controller answers `RESPONSE_OK`.
    pub fn is_ready(&mut self) -> bool {
        self.hello() == Some(RESPONSE_OK)
    }

    /// Sends the EGV `data` to the laser cutter.
    pub fn send_egv(
        &mut self,
        data: &[u8],
        options: &SendOptions,
        stop: &dyn Fn() -> bool,
        on_event: &mut dyn FnMut(SendEvent),
    ) -> Result<(), UsbError> {
        let n_timeouts = self.n_timeouts;
        let result = {
            let mut sender = Sender {
                transport: self,
                n_timeouts,
                stop,
                on_event,
            };
            sender.send_data(data, options)
        };
        if result.is_ok() {
            self.sent_egv = true;
            self.job_unfinished = !options.wait_for_laser;
        }
        result
    }

    /// Sends the hello packet only.
    pub fn say_hello_raw(&mut self) -> Result<(), UsbError> {
        self.write_packet(HELLO)
    }

    /// Emergency stop.
    pub fn e_stop(&mut self) -> Result<(), UsbError> {
        self.write_packet(ESTOP)
    }

    /// Sends the carriage home.
    pub fn home(&mut self) -> Result<(), UsbError> {
        self.write_packet(HOME)
    }

    /// Releases the carriage rail.
    pub fn unlock_rail(&mut self) -> Result<(), UsbError> {
        self.write_packet(UNLOCK)
    }

    /// Sends a short command (plain bytes) as EGV packets, like
    /// `K40_CLASS.send_data([..])` does for pause and unfreeze.
    fn send_command(&mut self, command: &[u8]) -> Result<(), UsbError> {
        let options = SendOptions {
            passes: 1,
            wait_for_laser: false,
            preprocess_crc: true,
        };
        let stop = || false;
        let mut on_event = |_event: SendEvent| {};
        let n_timeouts = self.n_timeouts;
        let mut sender = Sender {
            transport: self,
            n_timeouts,
            stop: &stop,
            on_event: &mut on_event,
        };
        sender.send_data(command, &options)
    }

    /// Waits for the last EGV job (when it was not already awaited) and
    /// returns the controller to rapid mode with `FNSE`. MeerK40t does this
    /// with `wait_finish()` and `rapid_mode()` before every M3 `AT1`.
    fn prepare_pwm_command(&mut self) -> Result<(), UsbError> {
        if self.job_unfinished {
            let n_timeouts = self.n_timeouts;
            let stop = || false;
            let mut on_event = |_event: SendEvent| {};
            let mut sender = Sender {
                transport: self,
                n_timeouts,
                stop: &stop,
                on_event: &mut on_event,
            };
            sender.wait_for_laser_to_finish()?;
            self.job_unfinished = false;
        }
        if self.sent_egv {
            self.send_command(b"FNSE")?;
            self.sent_egv = false;
        }
        Ok(())
    }

    /// Sets the PWM register of a LASER-M3 board. `pct_power` is 0..100.
    /// Port of `set_PWM_register` in `nano_library.py` 0.71, with the
    /// wait/rapid sequence of MeerK40t before the `AT1` packet.
    pub fn set_pwm_register(&mut self, pct_power: f64) -> Result<(), UsbError> {
        self.prepare_pwm_command()?;
        let packet = pwm_register_packet(pct_power);
        self.write_packet(&packet)
    }

    /// Requests M3Nano+ board information (`AT01`).
    pub fn m3_info(&mut self) -> Result<(), UsbError> {
        let packet = m3_info_packet();
        self.write_packet(&packet)
    }

    /// Confirms that the connected board has `serial`, with the MD5
    /// challenge of MeerK40t (`A` + MD5(serial in uppercase)).
    pub fn confirm_serial(&mut self, serial: &str) -> Result<bool, UsbError> {
        let packet = serial_challenge_packet(serial);
        self.write_packet(&packet)?;
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if self.hello() == Some(RESPONSE_TASK_COMPLETE_M3) {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(false)
    }

    /// Fires a test pulse on a LASER-M3 board. `pct_power` is 0..100 and
    /// `ms` is the burst time. Port of `pulse_laser` in `nano_library.py` 0.71.
    pub fn pulse_laser(&mut self, pct_power: f64, ms: u32) -> Result<(), UsbError> {
        let n_timeouts = self.n_timeouts;
        let stop = || false;
        let mut on_event = |_event: SendEvent| {};
        let mut sender = Sender {
            transport: self,
            n_timeouts,
            stop: &stop,
            on_event: &mut on_event,
        };
        sender.send_pulse(pct_power, ms)
    }

    /// Pauses or resumes a running job (`P`,`N`).
    pub fn pause_unpause(&mut self) -> Result<(), UsbError> {
        self.send_command(&[b'P', b'N'])
    }

    /// Sends the unfreeze command (`F`,`N`,`S`,`E`).
    pub fn unfreeze(&mut self) -> Result<(), UsbError> {
        self.send_command(&[b'F', b'N', b'S', b'E'])
    }
}

impl Transport for K40Device {
    fn write_packet(&mut self, packet: &[u8]) -> Result<(), UsbError> {
        match &mut self.backend {
            Backend::Nusb(eps) => {
                let completion = eps
                    .ep_out
                    .transfer_blocking(packet.to_vec().into(), self.timeout);
                completion.status.map_err(transfer_error)
            }
            #[cfg(windows)]
            Backend::Libusb0(handle) => handle.bulk_write(WRITE_ADDR, packet, self.timeout),
            Backend::Libusb { handle, .. } => handle
                .write_bulk(WRITE_ADDR, packet, self.timeout)
                .map(|_| ())
                .map_err(libusb_error),
        }
    }

    fn read_response(&mut self, buf: &mut [u8]) -> Result<usize, UsbError> {
        match &mut self.backend {
            Backend::Nusb(eps) => {
                let max = eps.in_max_packet_size.max(1);
                let request = buf.len().div_ceil(max) * max;
                let completion = eps
                    .ep_in
                    .transfer_blocking(Buffer::new(request), self.timeout);
                completion.status.map_err(transfer_error)?;
                let data = &completion.buffer[..];
                let n = data.len().min(buf.len());
                buf[..n].copy_from_slice(&data[..n]);
                Ok(n)
            }
            #[cfg(windows)]
            Backend::Libusb0(handle) => {
                // Request whole 64-byte packets, as the other backends do.
                let request = buf.len().div_ceil(64) * 64;
                let mut data = vec![0u8; request];
                let n = handle.bulk_read(READ_ADDR, &mut data, self.timeout)?;
                let n = n.min(buf.len());
                buf[..n].copy_from_slice(&data[..n]);
                Ok(n)
            }
            Backend::Libusb {
                handle,
                in_max_packet_size,
            } => {
                let max = (*in_max_packet_size).max(1);
                let request = buf.len().div_ceil(max) * max;
                let mut data = vec![0u8; request];
                let n = handle
                    .read_bulk(READ_ADDR, &mut data, self.timeout)
                    .map_err(libusb_error)?;
                let n = n.min(buf.len());
                buf[..n].copy_from_slice(&data[..n]);
                Ok(n)
            }
        }
    }

    fn reopen(&mut self) -> Result<(), UsbError> {
        let fresh = Self::open_filtered(&self.filter)?;
        self.backend = fresh.backend;
        Ok(())
    }
}
