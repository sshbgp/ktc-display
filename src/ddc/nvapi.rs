//! Direct I2C access through NVIDIA's driver.
//!
//! The Windows monitor API waits a fixed 50 ms or so per message. NVIDIA's public NVAPI lets us
//! choose the wait, which makes reading a monitor several times faster.

use std::{
    ffi::c_void,
    mem::{size_of, transmute},
    ptr::{null, null_mut},
    sync::OnceLock,
};

use windows_sys::{
    Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    w,
};

use super::protocol::DISPLAY_ADDRESS;

const OK: i32 = 0;

// Function identifiers from NVIDIA's public NVAPI SDK.
const ID_INITIALIZE: u32 = 0x0150_E828;
const ID_I2C_READ: u32 = 0x2FDE_12C5;
const ID_I2C_WRITE: u32 = 0xE812_EB07;
const ID_DISPLAY_ID_BY_NAME: u32 = 0xAE45_7190;
const ID_GPU_AND_OUTPUT: u32 = 0x112B_A1A5;

/// `NV_I2C_INFO_V3`.
#[repr(C)]
struct I2cInfo {
    version: u32,
    display_mask: u32,
    is_ddc_port: u8,
    device_address: u8,
    register_address: *const u8,
    register_address_size: u32,
    data: *mut u8,
    size: u32,
    speed_deprecated: u32,
    speed_khz: u32,
    port_id: u8,
    is_port_id_set: u32,
}

type Transfer = unsafe extern "C" fn(*mut c_void, *mut I2cInfo) -> i32;

struct Api {
    read: Transfer,
    write: Transfer,
    display_id_by_name: unsafe extern "C" fn(*const u8, *mut u32) -> i32,
    gpu_and_output: unsafe extern "C" fn(u32, *mut *mut c_void, *mut u32) -> i32,
}

impl Api {
    fn load() -> Option<Self> {
        // SAFETY: the library is only loaded from System32, and each identifier returns either
        // null, which is checked, or a function with the signature given in NVIDIA's SDK.
        unsafe {
            let library =
                LoadLibraryExW(w!("nvapi64.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if library.is_null() {
                return None;
            }
            let query = GetProcAddress(library, c"nvapi_QueryInterface".as_ptr().cast())?;
            let query: unsafe extern "C" fn(u32) -> *const c_void = transmute(query);
            let find = |id| {
                let function = query(id);
                (!function.is_null()).then_some(function)
            };
            let initialize: unsafe extern "C" fn() -> i32 = transmute(find(ID_INITIALIZE)?);
            let api = Self {
                read: transmute::<*const c_void, Transfer>(find(ID_I2C_READ)?),
                write: transmute::<*const c_void, Transfer>(find(ID_I2C_WRITE)?),
                display_id_by_name: transmute::<
                    *const c_void,
                    unsafe extern "C" fn(*const u8, *mut u32) -> i32,
                >(find(ID_DISPLAY_ID_BY_NAME)?),
                gpu_and_output: transmute::<
                    *const c_void,
                    unsafe extern "C" fn(u32, *mut *mut c_void, *mut u32) -> i32,
                >(find(ID_GPU_AND_OUTPUT)?),
            };
            (initialize() == OK).then_some(api)
        }
    }

    fn get() -> Option<&'static Self> {
        static API: OnceLock<Option<Api>> = OnceLock::new();
        API.get_or_init(Self::load).as_ref()
    }
}

/// The I2C wires to one monitor on an NVIDIA card.
pub struct Link {
    api: &'static Api,
    gpu: *mut c_void,
    output: u32,
}

impl Link {
    /// Opens the link to a display such as `\\.\DISPLAY1`. `None` if no NVIDIA card drives it.
    pub fn open(device: &str) -> Option<Self> {
        let api = Api::get()?;
        let name: Vec<u8> = device.bytes().chain([0]).collect();
        let (mut display_id, mut gpu, mut output) = (0, null_mut(), 0);
        // SAFETY: `name` is null-terminated and every output pointer is valid for the call.
        let found = unsafe {
            (api.display_id_by_name)(name.as_ptr(), &mut display_id) == OK
                && (api.gpu_and_output)(display_id, &mut gpu, &mut output) == OK
        };
        found.then_some(Self { api, gpu, output })
    }

    pub fn write(&self, data: &mut [u8]) -> bool {
        self.transfer(self.api.write, data)
    }

    pub fn read(&self, data: &mut [u8]) -> bool {
        self.transfer(self.api.read, data)
    }

    fn transfer(&self, function: Transfer, data: &mut [u8]) -> bool {
        let mut info = I2cInfo {
            version: size_of::<I2cInfo>() as u32 | 3 << 16,
            display_mask: self.output,
            is_ddc_port: 1,
            device_address: DISPLAY_ADDRESS,
            register_address: null(),
            register_address_size: 0,
            data: data.as_mut_ptr(),
            size: data.len() as u32,
            speed_deprecated: 0xFFFF,
            speed_khz: 0, // driver default
            port_id: 0,
            is_port_id_set: 0,
        };
        // SAFETY: `info` describes a live buffer of exactly `size` bytes.
        unsafe { function(self.gpu, &mut info) == OK }
    }
}
