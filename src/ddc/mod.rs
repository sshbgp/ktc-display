//! Talking to a monitor over DDC/CI.

pub mod capabilities;
pub mod codes;
mod nvapi;
pub mod protocol;

use std::{env, thread::sleep, time::Duration};

use windows_sys::Win32::{
    Devices::Display::{
        CapabilitiesRequestAndCapabilitiesReply, DestroyPhysicalMonitor,
        GetCapabilitiesStringLength, GetVCPFeatureAndVCPFeatureReply, SetVCPFeature,
    },
    Foundation::{ERROR_GRAPHICS_DDCCI_VCP_NOT_SUPPORTED, GetLastError, HANDLE},
};

use protocol::{Reply, Value};

/// Waits before collecting a reply, tried in turn. The standard asks for 40 ms, but most monitors
/// are ready much sooner, and the checksum shows when one was not.
const REPLY_WAITS_MS: [u64; 4] = [10, 15, 25, 45];
const CAPABILITIES_WAITS_MS: [u64; 4] = [12, 20, 35, 50];
const MAX_CAPABILITIES_LEN: usize = 0x2000;

fn pause(ms: u64) {
    sleep(Duration::from_millis(ms));
}

/// A physical monitor handle, released when dropped.
pub struct PhysicalMonitor(HANDLE);

// SAFETY: the handle is not tied to the thread that opened it, and has a single owner.
unsafe impl Send for PhysicalMonitor {}

impl PhysicalMonitor {
    /// # Safety
    /// `handle` must come from `GetPhysicalMonitorsFromHMONITOR` and have no other owner.
    pub unsafe fn from_raw(handle: HANDLE) -> Self {
        Self(handle)
    }
}

impl Drop for PhysicalMonitor {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        unsafe { DestroyPhysicalMonitor(self.0) };
    }
}

/// The connection to one monitor.
///
/// Uses the direct NVIDIA route when there is one. Damaged replies are asked for again more slowly,
/// and in the end through the Windows API, which other graphics cards always use.
pub struct Bus {
    monitor: PhysicalMonitor,
    direct: Option<nvapi::Link>,
}

impl Bus {
    pub fn open(monitor: PhysicalMonitor, device: &str) -> Self {
        // Lets the slower route be tested on a PC with an NVIDIA card.
        let allowed = env::var_os("KTC_DISPLAY_NO_NVAPI").is_none();
        let direct = allowed.then(|| nvapi::Link::open(device)).flatten();
        Self { monitor, direct }
    }

    pub fn is_direct(&self) -> bool {
        self.direct.is_some()
    }

    /// Reads one setting. `None` if the monitor did not answer.
    pub fn query(&self, code: u8) -> Option<Reply> {
        if let Some(link) = &self.direct {
            for wait in REPLY_WAITS_MS {
                let mut raw = [0; protocol::VCP_REPLY_LEN + protocol::REPLY_OVERHEAD];
                if ask(link, protocol::get_request(code), wait, &mut raw) {
                    let reply = protocol::parse_vcp_reply(&raw, code);
                    if reply.is_some() {
                        return reply;
                    }
                }
                pause(5);
            }
        }
        let attempts = if self.is_direct() { 1 } else { 3 };
        (0..attempts).find_map(|_| self.query_windows(code))
    }

    /// Reads one setting. `None` if the monitor has no such setting or did not answer.
    pub fn read(&self, code: u8) -> Option<Value> {
        match self.query(code)? {
            Reply::Value(value) => Some(value),
            Reply::Unsupported => None,
        }
    }

    /// Changes one setting. Returns whether the message was delivered; the monitor may still
    /// ignore it, so read the setting back to be sure.
    pub fn write(&self, code: u8, value: i32) -> bool {
        let Ok(value) = u16::try_from(value) else {
            return false;
        };
        if codes::NEVER_WRITE.contains(&code) {
            return false;
        }
        if let Some(link) = &self.direct
            && link.write(&mut protocol::set_request(code, value))
        {
            pause(25);
            return true;
        }
        for _ in 0..2 {
            // SAFETY: the handle is valid for as long as `self` is.
            if unsafe { SetVCPFeature(self.monitor.0, code, value.into()) } != 0 {
                pause(50);
                return true;
            }
            pause(80);
        }
        false
    }

    /// Reads the text in which the monitor lists its settings.
    pub fn capabilities(&self) -> Option<String> {
        let bytes = self.capabilities_direct().or_else(|| self.capabilities_windows())?;
        Some(bytes.into_iter().filter(|&b| b != 0).map(char::from).collect())
    }

    fn query_windows(&self, code: u8) -> Option<Reply> {
        let (mut kind, mut current, mut max) = (0, 0, 0);
        // SAFETY: the handle is valid and every output pointer is valid for the call.
        let error = unsafe {
            if GetVCPFeatureAndVCPFeatureReply(
                self.monitor.0,
                code,
                &mut kind,
                &mut current,
                &mut max,
            ) != 0
            {
                return Some(Reply::Value(Value { current: current as i32, max: max as i32 }));
            }
            GetLastError()
        };
        if error == ERROR_GRAPHICS_DDCCI_VCP_NOT_SUPPORTED as u32 {
            return Some(Reply::Unsupported);
        }
        pause(40);
        None
    }

    fn capabilities_direct(&self) -> Option<Vec<u8>> {
        let link = self.direct.as_ref()?;
        let mut text = Vec::new();
        while text.len() < MAX_CAPABILITIES_LEN {
            let offset = text.len() as u16;
            let part = CAPABILITIES_WAITS_MS.iter().find_map(|&wait| {
                let mut raw = [0; protocol::CAPABILITIES_REPLY_LEN + protocol::REPLY_OVERHEAD];
                let part = ask(link, protocol::capabilities_request(offset), wait, &mut raw)
                    .then(|| protocol::parse_capabilities_reply(&raw, offset).map(<[u8]>::to_vec))
                    .flatten();
                if part.is_none() {
                    pause(5);
                }
                part
            })?;
            if part.is_empty() {
                return Some(text);
            }
            text.extend(part);
        }
        None
    }

    fn capabilities_windows(&self) -> Option<Vec<u8>> {
        for _ in 0..3 {
            let mut length = 0;
            // SAFETY: the handle is valid, and the buffer is as long as the length passed with it.
            unsafe {
                if GetCapabilitiesStringLength(self.monitor.0, &mut length) != 0
                    && (1..=MAX_CAPABILITIES_LEN as u32).contains(&length)
                {
                    let mut text = vec![0u8; length as usize];
                    let buffer = text.as_mut_ptr().cast();
                    if CapabilitiesRequestAndCapabilitiesReply(self.monitor.0, buffer, length) != 0
                    {
                        return Some(text);
                    }
                }
            }
            pause(60);
        }
        None
    }
}

fn ask(link: &nvapi::Link, mut request: Vec<u8>, wait_ms: u64, reply: &mut [u8]) -> bool {
    link.write(&mut request) && {
        pause(wait_ms);
        link.read(reply)
    }
}
