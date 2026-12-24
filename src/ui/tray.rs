//! The icon next to the clock.

use std::{
    mem::{size_of, zeroed},
    ptr::null,
};

use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT},
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, MF_STRING,
                SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
            },
        },
    },
    w,
};

use crate::text::wide;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Open,
    Refresh,
    Exit,
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    // SAFETY: all-zero is a valid value for this plain structure.
    let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    data
}

pub fn add(window: HWND, icon: HICON, message: u32) {
    let mut data = data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.hIcon = icon;
    data.uCallbackMessage = message;
    let tip = wide("KTC Display (Ctrl+Alt+M)");
    data.szTip[..tip.len()].copy_from_slice(&tip);
    // SAFETY: `data` is fully set up.
    unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
}

pub fn remove(window: HWND) {
    // SAFETY: `data` identifies our own icon.
    unsafe { Shell_NotifyIconW(NIM_DELETE, &data(window)) };
}

/// Shows the right-click menu and waits for a choice.
pub fn show_menu(window: HWND) -> Option<Command> {
    // SAFETY: the menu is created and destroyed here, and `window` is ours.
    let choice = unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, 1, w!("Open"));
        AppendMenuW(menu, MF_STRING, 2, w!("Refresh"));
        AppendMenuW(menu, MF_STRING, 3, w!("Exit"));
        let mut mouse = POINT { x: 0, y: 0 };
        GetCursorPos(&mut mouse);
        SetForegroundWindow(window); // so that clicking elsewhere closes the menu
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let choice = TrackPopupMenu(menu, flags, mouse.x, mouse.y, 0, window, null());
        DestroyMenu(menu);
        choice
    };
    match choice {
        1 => Some(Command::Open),
        2 => Some(Command::Refresh),
        3 => Some(Command::Exit),
        _ => None,
    }
}
