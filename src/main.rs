//! KTC Display: a fast on-screen menu for KTC and other DDC/CI monitors.
#![windows_subsystem = "windows"]

mod ddc;
mod diagnostics;
mod menu;
mod monitor;
mod storage;
mod text;
mod ui;

use std::{env, process::ExitCode, ptr::null};

use windows_sys::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, FindWindowW, PostMessageW},
    },
    w,
};

use ui::app;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let script = match args[..] {
        [] => None,
        ["--self-test", log] => {
            return match diagnostics::self_test(log.into()) {
                Ok(true) => ExitCode::SUCCESS,
                _ => ExitCode::FAILURE,
            };
        }
        ["--screenshot", file] => Some(diagnostics::screenshot(file.into(), "quick".into())),
        ["--screenshot", file, place] => Some(diagnostics::screenshot(file.into(), place.into())),
        ["--timing", log] => Some(diagnostics::timing(log.into())),
        ["--key-test", log, keys] => Some(diagnostics::key_test(log.into(), keys.into())),
        _ => return ExitCode::from(2),
    };
    if script.is_none() && hand_over_to_running_copy() {
        return ExitCode::SUCCESS;
    }
    match app::run(script) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// If the app is already running, opens its menu instead of starting a second copy.
fn hand_over_to_running_copy() -> bool {
    // SAFETY: the names are null-terminated. The mutex is held until this process ends.
    unsafe {
        CreateMutexW(null(), 0, w!("Local\\KtcDisplay.Running"));
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        let window = FindWindowW(app::WINDOW_CLASS, null());
        if !window.is_null() {
            AllowSetForegroundWindow(ASFW_ANY);
            PostMessageW(window, app::MSG_OPEN, 0, 0);
        }
        true
    }
}
