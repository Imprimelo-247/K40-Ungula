//! Direct access to the libusb-win32 library (`libusb0.dll`).
//!
//! With the `libusb0.sys` driver, libusb 1.0.27 finds the K40 but `open`
//! fails with `LIBUSB_ERROR_ACCESS`. K40 Whisperer and MeerK40t use the
//! `libusb0.dll` library instead, which belongs to that driver. This module
//! loads `libusb0.dll` at run time and calls its C API.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{CStr, c_char, c_int, c_void};
use std::mem::transmute_copy;
use std::ptr;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::device::{K40_PRODUCT_ID, K40_VENDOR_ID};
use crate::protocol::UsbError;

/// Size of the path buffers in the libusb-win32 structures.
const LIBUSB_PATH_MAX: usize = 512;

/// Serializes enumeration and open: the device pointers returned by
/// `libusb0.dll` are only valid until the next enumeration.
static LIBUSB0_LOCK: Mutex<()> = Mutex::new(());

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryA(file_name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, proc_name: *const c_char) -> *mut c_void;
}

/// `libusb_device_descriptor` of `lusb0_usb.h` (packed to 1 byte).
#[repr(C, packed(1))]
#[allow(dead_code)]
struct UsbDeviceDescriptor {
    b_length: u8,
    b_descriptor_type: u8,
    bcd_usb: u16,
    b_device_class: u8,
    b_device_sub_class: u8,
    b_device_protocol: u8,
    b_max_packet_size_0: u8,
    id_vendor: u16,
    id_product: u16,
    bcd_device: u16,
    i_manufacturer: u8,
    i_product: u8,
    i_serial_number: u8,
    b_num_configurations: u8,
}

/// `struct usb_device` of `lusb0_usb.h` (packed to 1 byte).
#[repr(C, packed(1))]
#[allow(dead_code)]
struct UsbDevice {
    next: *mut UsbDevice,
    prev: *mut UsbDevice,
    filename: [u8; LIBUSB_PATH_MAX],
    bus: *mut UsbBus,
    descriptor: UsbDeviceDescriptor,
    config: *mut c_void,
    dev: *mut c_void,
    devnum: u8,
    num_children: u8,
    children: *mut *mut UsbDevice,
}

/// `struct usb_bus` of `lusb0_usb.h` (packed to 1 byte).
#[repr(C, packed(1))]
#[allow(dead_code)]
struct UsbBus {
    next: *mut UsbBus,
    prev: *mut UsbBus,
    dirname: [u8; LIBUSB_PATH_MAX],
    devices: *mut UsbDevice,
    /// `unsigned long` is 32 bits on Windows, also in 64-bit processes.
    location: u32,
    root_dev: *mut UsbDevice,
}

type UsbInit = unsafe extern "C" fn();
type UsbFind = unsafe extern "C" fn() -> c_int;
type UsbGetBusses = unsafe extern "C" fn() -> *mut UsbBus;
type UsbOpen = unsafe extern "C" fn(*mut UsbDevice) -> *mut c_void;
type UsbClose = unsafe extern "C" fn(*mut c_void) -> c_int;
type UsbSetConfiguration = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type UsbClaimInterface = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type UsbReleaseInterface = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type UsbControlMsg = unsafe extern "C" fn(
    *mut c_void,
    c_int,
    c_int,
    c_int,
    c_int,
    *mut u8,
    c_int,
    c_int,
) -> c_int;
type UsbBulkWrite =
    unsafe extern "C" fn(*mut c_void, c_int, *const u8, c_int, c_int) -> c_int;
type UsbBulkRead = unsafe extern "C" fn(*mut c_void, c_int, *mut u8, c_int, c_int) -> c_int;
type UsbReset = unsafe extern "C" fn(*mut c_void) -> c_int;
type UsbStrerror = unsafe extern "C" fn() -> *const c_char;

/// Function table of `libusb0.dll`.
struct Api {
    usb_init: UsbInit,
    usb_find_busses: UsbFind,
    usb_find_devices: UsbFind,
    usb_get_busses: UsbGetBusses,
    usb_open: UsbOpen,
    usb_close: UsbClose,
    usb_set_configuration: UsbSetConfiguration,
    usb_claim_interface: UsbClaimInterface,
    usb_release_interface: UsbReleaseInterface,
    usb_control_msg: UsbControlMsg,
    usb_bulk_write: UsbBulkWrite,
    usb_bulk_read: UsbBulkRead,
    usb_reset: UsbReset,
    usb_strerror: UsbStrerror,
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| unsafe { Api::load() }).as_ref()
}

unsafe fn symbol<T: Copy>(module: *mut c_void, name: &CStr) -> Option<T> {
    let address = unsafe { GetProcAddress(module, name.as_ptr()) };
    if address.is_null() {
        None
    } else {
        Some(unsafe { transmute_copy(&address) })
    }
}

impl Api {
    unsafe fn load() -> Option<Api> {
        let module = unsafe { LoadLibraryA(c"libusb0.dll".as_ptr()) };
        if module.is_null() {
            return None;
        }
        Some(Api {
            usb_init: unsafe { symbol(module, c"usb_init")? },
            usb_find_busses: unsafe { symbol(module, c"usb_find_busses")? },
            usb_find_devices: unsafe { symbol(module, c"usb_find_devices")? },
            usb_get_busses: unsafe { symbol(module, c"usb_get_busses")? },
            usb_open: unsafe { symbol(module, c"usb_open")? },
            usb_close: unsafe { symbol(module, c"usb_close")? },
            usb_set_configuration: unsafe { symbol(module, c"usb_set_configuration")? },
            usb_claim_interface: unsafe { symbol(module, c"usb_claim_interface")? },
            usb_release_interface: unsafe { symbol(module, c"usb_release_interface")? },
            usb_control_msg: unsafe { symbol(module, c"usb_control_msg")? },
            usb_bulk_write: unsafe { symbol(module, c"usb_bulk_write")? },
            usb_bulk_read: unsafe { symbol(module, c"usb_bulk_read")? },
            usb_reset: unsafe { symbol(module, c"usb_reset")? },
            usb_strerror: unsafe { symbol(module, c"usb_strerror")? },
        })
    }
}

fn last_error_text(api: &Api) -> String {
    let text = unsafe {
        let p = (api.usb_strerror)();
        if p.is_null() {
            tr_unknown()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    };
    format!("libusb-win32: {}", text)
}

fn tr_unknown() -> String {
    "error desconocido".to_string()
}

fn error(api: &Api, code: c_int) -> UsbError {
    UsbError::Usb(format!("{} ({})", last_error_text(api), code))
}

fn timeout_ms(timeout: Duration) -> c_int {
    timeout.as_millis().min(c_int::MAX as u128) as c_int
}

/// Reads a null-terminated string from a fixed-size buffer of `libusb0.dll`.
unsafe fn array_string(ptr: *const u8) -> String {
    let bytes = unsafe { std::slice::from_raw_parts(ptr, LIBUSB_PATH_MAX) };
    let len = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..len]).into_owned()
}

fn bus_matches(wanted: Option<&str>, location: u32, dirname: &str) -> bool {
    let Some(wanted) = wanted.map(str::trim) else {
        return true;
    };
    location.to_string() == wanted
        || dirname.trim_start_matches('0') == wanted.trim_start_matches('0')
}

/// An open K40 controller through `libusb0.dll`.
pub(crate) struct Handle {
    api: &'static Api,
    handle: *mut c_void,
}

// The handle is a kernel file handle used with synchronous calls; it can be
// moved to another thread as long as only one thread uses it at a time.
unsafe impl Send for Handle {}

impl Handle {
    pub(crate) fn control_read(
        &self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &mut [u8],
        timeout: Duration,
    ) -> Result<usize, UsbError> {
        let rc = unsafe {
            (self.api.usb_control_msg)(
                self.handle,
                c_int::from(request_type),
                c_int::from(request),
                c_int::from(value),
                c_int::from(index),
                data.as_mut_ptr(),
                data.len() as c_int,
                timeout_ms(timeout),
            )
        };
        if rc < 0 {
            Err(error(self.api, rc))
        } else {
            Ok(rc as usize)
        }
    }

    pub(crate) fn control_write(
        &self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
        timeout: Duration,
    ) -> Result<(), UsbError> {
        let bytes = if data.is_empty() {
            ptr::null_mut()
        } else {
            data.as_ptr().cast_mut()
        };
        let rc = unsafe {
            (self.api.usb_control_msg)(
                self.handle,
                c_int::from(request_type),
                c_int::from(request),
                c_int::from(value),
                c_int::from(index),
                bytes,
                data.len() as c_int,
                timeout_ms(timeout),
            )
        };
        if rc < 0 {
            Err(error(self.api, rc))
        } else {
            Ok(())
        }
    }

    pub(crate) fn bulk_write(
        &self,
        endpoint: u8,
        data: &[u8],
        timeout: Duration,
    ) -> Result<(), UsbError> {
        let rc = unsafe {
            (self.api.usb_bulk_write)(
                self.handle,
                c_int::from(endpoint),
                data.as_ptr(),
                data.len() as c_int,
                timeout_ms(timeout),
            )
        };
        if rc < 0 {
            Err(error(self.api, rc))
        } else if rc as usize != data.len() {
            Err(UsbError::Usb(format!(
                "libusb-win32: escritura incompleta ({}/{} bytes)",
                rc,
                data.len()
            )))
        } else {
            Ok(())
        }
    }

    pub(crate) fn bulk_read(
        &self,
        endpoint: u8,
        data: &mut [u8],
        timeout: Duration,
    ) -> Result<usize, UsbError> {
        let rc = unsafe {
            (self.api.usb_bulk_read)(
                self.handle,
                c_int::from(endpoint),
                data.as_mut_ptr(),
                data.len() as c_int,
                timeout_ms(timeout),
            )
        };
        if rc < 0 {
            Err(error(self.api, rc))
        } else {
            Ok(rc as usize)
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.api.usb_release_interface)(self.handle, 0);
            let _ = (self.api.usb_close)(self.handle);
        }
    }
}

/// Opens a device found during an enumeration. The caller must hold
/// [`LIBUSB0_LOCK`] so that `dev` is still valid.
unsafe fn open_device(api: &'static Api, dev: *mut UsbDevice) -> Result<Handle, UsbError> {
    let raw = unsafe { (api.usb_open)(dev) };
    if raw.is_null() {
        return Err(UsbError::Usb(format!(
            "{} (usb_open)",
            last_error_text(api)
        )));
    }
    unsafe {
        // Some devices are already configured when libusb0 opens them.
        let _ = (api.usb_set_configuration)(raw, 1);
        let rc = (api.usb_claim_interface)(raw, 0);
        if rc < 0 {
            (api.usb_close)(raw);
            return Err(error(api, rc));
        }
    }
    Ok(Handle {
        api,
        handle: raw,
    })
}

/// Enumerates the buses and devices again. The caller must hold
/// [`LIBUSB0_LOCK`].
unsafe fn refresh(api: &'static Api) {
    unsafe {
        (api.usb_init)();
        (api.usb_find_busses)();
        (api.usb_find_devices)();
    }
}

/// Opens the first K40 bound to the libusb-win32 driver (`libusb0.sys`).
/// Returns [`UsbError::NotFound`] when `libusb0.dll` is not installed or no
/// K40 device uses that driver.
pub(crate) fn open_filtered(
    bus_id: Option<&str>,
    address: Option<u8>,
) -> Result<Handle, UsbError> {
    let Some(api) = api() else {
        return Err(UsbError::NotFound);
    };
    let _guard = LIBUSB0_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut last_err: Option<UsbError> = None;
    unsafe {
        refresh(api);
        let mut bus = (api.usb_get_busses)();
        while !bus.is_null() {
            let location = ptr::addr_of!((*bus).location).read_unaligned();
            let dirname =
                array_string(ptr::addr_of!((*bus).dirname).cast::<u8>());
            if bus_matches(bus_id, location, &dirname) {
                let mut dev = ptr::addr_of!((*bus).devices).read_unaligned();
                while !dev.is_null() {
                    let next = ptr::addr_of!((*dev).next).read_unaligned();
                    let desc = ptr::addr_of!((*dev).descriptor);
                    let vendor = ptr::addr_of!((*desc).id_vendor).read_unaligned();
                    let product = ptr::addr_of!((*desc).id_product).read_unaligned();
                    let devnum = ptr::addr_of!((*dev).devnum).read_unaligned();
                    if vendor == K40_VENDOR_ID
                        && product == K40_PRODUCT_ID
                        && address.is_none_or(|a| a == devnum)
                    {
                        match open_device(api, dev) {
                            Ok(handle) => return Ok(handle),
                            Err(e) => last_err = Some(e),
                        }
                    }
                    dev = next;
                }
            }
            bus = ptr::addr_of!((*bus).next).read_unaligned();
        }
    }
    Err(last_err.unwrap_or(UsbError::NotFound))
}

/// Resets the first K40 bound to libusb-win32 (`usb_reset`).
pub(crate) fn reset_k40() -> Result<(), UsbError> {
    let Some(api) = api() else {
        return Err(UsbError::NotFound);
    };
    let _guard = LIBUSB0_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        refresh(api);
        let mut bus = (api.usb_get_busses)();
        while !bus.is_null() {
            let mut dev = ptr::addr_of!((*bus).devices).read_unaligned();
            while !dev.is_null() {
                let next = ptr::addr_of!((*dev).next).read_unaligned();
                let desc = ptr::addr_of!((*dev).descriptor);
                let vendor = ptr::addr_of!((*desc).id_vendor).read_unaligned();
                let product = ptr::addr_of!((*desc).id_product).read_unaligned();
                if vendor == K40_VENDOR_ID && product == K40_PRODUCT_ID {
                    let handle = open_device(api, dev)?;
                    let rc = (api.usb_reset)(handle.handle);
                    if rc < 0 {
                        return Err(error(api, rc));
                    }
                    return Ok(());
                }
                dev = next;
            }
            bus = ptr::addr_of!((*bus).next).read_unaligned();
        }
    }
    Err(UsbError::NotFound)
}
