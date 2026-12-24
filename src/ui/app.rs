//! The window: turns Windows messages into menu actions, and shows the result.

use std::{
    cell::RefCell,
    io,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::Arc,
    time::Instant,
};

use windows_sys::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::{
            Dwm::{
                DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE,
                DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmFlush, DwmSetWindowAttribute,
            },
            Gdi::{
                BeginPaint, EndPaint, GetDC, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST,
                MONITORINFO, MonitorFromPoint, PAINTSTRUCT, ReleaseDC, ScreenToClient,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{MARGINS, WM_MOUSELEAVE},
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture,
                TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_0, VK_9, VK_BACK,
                VK_DOWN, VK_ESCAPE, VK_LEFT, VK_NEXT, VK_NUMPAD0, VK_NUMPAD9, VK_PRIOR, VK_RETURN,
                VK_RIGHT, VK_TAB, VK_UP,
            },
            WindowsAndMessaging::*,
        },
    },
    w,
};

use super::{
    canvas::{Canvas, Rect},
    motion::Glide,
    tray::{self, Command},
    view::{Scene, Target, View, new_settings, track_value},
};
use crate::{
    menu::{
        nav::{self, Key, Nav, Outcome},
        tree::{self, Action, Tile},
    },
    monitor::{Monitor, Notify, Stage, State, Teach},
};

pub const WINDOW_CLASS: windows_sys::core::PCWSTR = w!("KtcDisplayWindow");
/// Asks a running copy to open.
pub const MSG_OPEN: u32 = WM_APP + 1;
const MSG_MONITOR_NEWS: u32 = WM_APP + 2;
const MSG_TRAY: u32 = WM_APP + 3;

const HOTKEY: i32 = 1;
const TIMER_RECONNECT: usize = 1;
const TIMER_OPEN_ANYWAY: usize = 2;
pub const TIMER_SCRIPT: usize = 3;

const SCREEN_MARGIN: f32 = 24.0;
const MAX_NAME_LEN: usize = 120;
const NOT_SAVED: &str = "Could not save next to the app. Is the folder read-only?";

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs something with the app. Does nothing if the app is already in use further up the stack,
/// which happens when one of our own calls to Windows sends the window another message.
pub fn with_app<R>(action: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|app| app.try_borrow_mut().ok()?.as_mut().map(action))
}

/// Steps run by a timer, for tests that need the real window.
pub type Script = Box<dyn FnMut(&mut App) -> bool>;

pub struct App {
    window: HWND,
    icon: HICON,
    notify: Notify,
    pub monitors: Vec<Monitor>,
    current: usize,
    nav: Nav,
    view: View,
    canvas: Option<Canvas>,
    note: Option<String>,
    fields: Vec<(u8, String)>,
    focused_field: Option<u8>,
    is_visible: bool,
    is_dirty: bool,
    /// Waiting for the first settings, to avoid flashing an empty menu.
    is_opening: bool,
    /// A tile chosen before every setting was read.
    pending_tile: Option<usize>,
    opened_at: Option<Instant>,
    placed_at: (i32, i32, i32, i32),
    is_tracking_mouse: bool,
    /// Keeps the window open and out of the tray while a test runs.
    is_scripted: bool,
    script: Option<Script>,
}

/// Creates the window and runs until the app is closed.
pub fn run(script: Option<Script>) -> io::Result<()> {
    let window = create_window()?;
    let address = window as usize;
    let notify: Notify = Arc::new(move || {
        // SAFETY: posting to a window is allowed from any thread, even if it no longer exists.
        unsafe { PostMessageW(address as HWND, MSG_MONITOR_NEWS, 0, 0) };
    });
    let mut app = App {
        window,
        icon: load_icon(screen_under_mouse(window, false).1),
        monitors: Monitor::connect_all(&notify),
        notify,
        current: 0,
        nav: Nav::default(),
        view: View::new(),
        canvas: None,
        note: None,
        fields: Vec::new(),
        focused_field: None,
        is_visible: false,
        is_dirty: false,
        is_opening: false,
        pending_tile: None,
        opened_at: None,
        placed_at: (0, 0, 0, 0),
        is_tracking_mouse: false,
        is_scripted: script.is_some(),
        script,
    };
    // SAFETY: the window belongs to this thread.
    unsafe {
        if app.is_scripted {
            SetTimer(window, TIMER_SCRIPT, 20, None);
        } else {
            let keys = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
            if RegisterHotKey(window, HOTKEY, keys, u32::from(b'M')) == 0 {
                let text = "Ctrl+Alt+M is used by another app. Open this menu from the tray icon.";
                app.note = Some(text.into());
            }
            tray::add(window, app.icon, MSG_TRAY);
        }
    }
    app.open();
    APP.set(Some(app));
    message_loop();
    // Taken out first, so that nothing reaches the app while it shuts down.
    drop(APP.take());
    Ok(())
}

fn message_loop() {
    // SAFETY: all-zero is valid for this plain structure.
    let mut message: MSG = unsafe { zeroed() };
    loop {
        // SAFETY: `message` is valid, and all messages belong to this thread.
        unsafe {
            if !with_app(|app| app.needs_frame()).unwrap_or(false)
                && GetMessageW(&mut message, null_mut(), 0, 0) > 0
            {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            while message.message != WM_QUIT
                && PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0
            {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if message.message == WM_QUIT {
            return;
        }
        if with_app(App::frame).unwrap_or(false) {
            // SAFETY: no arguments. Waits for the screen's next refresh.
            unsafe { DwmFlush() };
        }
    }
}

fn instance() -> HINSTANCE {
    // SAFETY: a null name means this program.
    unsafe { GetModuleHandleW(null()) }
}

/// The header shows this at 20 units, so load the size that fits this screen exactly.
fn load_icon(scale: f32) -> HICON {
    let size = (20.0 * scale).round() as i32;
    // SAFETY: the program contains icon number 1.
    unsafe {
        let name = 1 as windows_sys::core::PCWSTR;
        LoadImageW(instance(), name, IMAGE_ICON, size, size, LR_DEFAULTCOLOR)
    }
}

fn create_window() -> io::Result<HWND> {
    // SAFETY: the class and every structure passed here are fully set up.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: WINDOW_CLASS,
            ..zeroed()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            WINDOW_CLASS,
            w!("KTC Display"),
            WS_POPUP | WS_CAPTION,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            class.hInstance,
            null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        // Windows 11 draws rounded corners and a blurred backdrop. Windows 10 ignores this.
        let everywhere =
            MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        DwmExtendFrameIntoClientArea(window, &everywhere);
        for (attribute, value) in [
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND),
            (DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW),
        ] {
            let size = size_of_val(&value) as u32;
            DwmSetWindowAttribute(window, attribute as u32, (&raw const value).cast(), size);
        }
        Ok(window)
    }
}

impl App {
    fn monitor(&self) -> Option<&Monitor> {
        self.monitors.get(self.current)
    }

    pub fn state(&self) -> Option<State> {
        self.monitor().map(Monitor::state)
    }

    pub fn is_visible(&self) -> bool {
        self.is_visible
    }

    pub fn nav_mut(&mut self) -> &mut Nav {
        self.is_dirty = true;
        &mut self.nav
    }

    /// The picture last drawn: its size in pixels, and its rows as `0x00RRGGBB`.
    pub fn picture(&mut self) -> Option<((i32, i32), Vec<u32>)> {
        let canvas = self.canvas.as_mut()?;
        Some((canvas.pixel_size(), canvas.flattened()))
    }

    fn is_teaching(&self) -> bool {
        self.state().is_some_and(|state| state.teach != Teach::Off)
    }

    // ---- Opening and closing ----

    pub fn open(&mut self) {
        for monitor in &mut self.monitors {
            monitor.refresh();
        }
        if self.is_visible {
            // SAFETY: the window is ours.
            unsafe { SetForegroundWindow(self.window) };
            return;
        }
        if !self.is_teaching() {
            self.nav = Nav::default();
        }
        if self.state().is_some_and(|state| state.stage == Stage::Reading) {
            self.is_opening = true;
            // SAFETY: the window is ours.
            unsafe { SetTimer(self.window, TIMER_OPEN_ANYWAY, 250, None) };
        } else {
            self.show();
        }
    }

    fn show(&mut self) {
        self.is_opening = false;
        self.is_visible = true;
        self.view = View::new();
        self.view.animate = animations_enabled();
        self.opened_at = Some(Instant::now());
        self.placed_at = (0, 0, 0, 0);
        self.is_tracking_mouse = false;
        self.frame();
        // SAFETY: the window is ours.
        unsafe {
            KillTimer(self.window, TIMER_OPEN_ANYWAY);
            ShowWindow(self.window, SW_SHOW);
            SetForegroundWindow(self.window);
        }
        self.present();
    }

    pub fn hide(&mut self) {
        self.is_visible = false;
        self.is_opening = false;
        self.pending_tile = None;
        self.note = None;
        self.canvas = None; // gives the memory back
        // SAFETY: the window is ours.
        unsafe { ShowWindow(self.window, SW_HIDE) };
    }

    fn reconnect(&mut self) {
        self.monitors.clear(); // stops the old workers first
        self.monitors = Monitor::connect_all(&self.notify);
        self.current = self.current.min(self.monitors.len().saturating_sub(1));
        self.is_dirty = true;
    }

    fn on_monitor_news(&mut self) {
        self.is_dirty = true;
        if let Some(note) = self.monitors.iter().find_map(Monitor::take_note) {
            self.note = Some(note);
        }
        let stage = self.state().map(|state| state.stage);
        if self.is_opening && stage != Some(Stage::Reading) {
            self.show();
        }
        if stage == Some(Stage::Full)
            && let (Some(tile), Some(state)) = (self.pending_tile.take(), self.state())
        {
            self.nav.open_tile(tile, &state);
        }
    }

    // ---- Drawing ----

    fn needs_frame(&self) -> bool {
        self.is_visible && (self.is_dirty || self.view.is_moving() || self.opened_at.is_some())
    }

    /// Draws if there is anything new. Returns whether something is still moving.
    fn frame(&mut self) -> bool {
        if !self.needs_frame() {
            return false;
        }
        self.is_dirty = false;
        let now = Instant::now();
        let state = self.state();
        let columns = match &state {
            Some(state) if state.stage != Stage::Reading && !self.nav.is_quick => {
                self.nav.columns(state)
            }
            _ => Vec::new(),
        };
        let monitor = self.monitors.get(self.current);
        let scene = Scene {
            monitor: monitor.zip(state.as_ref()).map(|(m, s)| (m.name.as_str(), m.refresh_rate, s)),
            monitor_count: self.monitors.len(),
            nav: &self.nav,
            columns: &columns,
            note: self.note.as_deref(),
            icon: self.icon,
            fields: &self.fields,
            focused_field: self.focused_field,
        };
        let (width, height) = scene.size();
        let (work_area, scale) = screen_under_mouse(self.window, self.placed_at.2 > 0);
        if !self.canvas.as_ref().is_some_and(|canvas| canvas.fits(width, height, scale)) {
            self.canvas = Canvas::new(width, height, scale);
        }
        let Some(canvas) = &mut self.canvas else {
            return false;
        };

        // The menu rises and fades in when it opens.
        let mut rise = 0.0;
        canvas.opacity = 1.0;
        if let Some(opened) = self.opened_at {
            let ms = |ms| if self.view.animate { ms } else { 0 };
            let motion = Glide::new(28.0, 0.0, opened, ms(260));
            rise = motion.at(now);
            canvas.opacity = Glide::new(0.0, 1.0, opened, ms(220)).at(now);
            if !motion.is_moving(now) {
                self.opened_at = None;
            }
        }
        canvas.clear();
        self.view.draw(canvas, &scene, now);

        let (pixel_width, pixel_height) = canvas.pixel_size();
        let margin = (SCREEN_MARGIN * scale) as i32;
        let x = work_area.x as i32 + work_area.w as i32 - pixel_width - margin;
        let y = work_area.y as i32 + work_area.h as i32 - pixel_height - margin;
        let place = (x, y + (rise * scale) as i32, pixel_width, pixel_height);
        if place != self.placed_at {
            self.placed_at = place;
            let flags = SWP_NOACTIVATE | SWP_NOZORDER;
            // SAFETY: the window is ours.
            unsafe {
                SetWindowPos(self.window, null_mut(), place.0, place.1, place.2, place.3, flags);
            }
        }
        self.present();
        self.view.is_moving() || self.opened_at.is_some()
    }

    fn present(&self) {
        if let Some(canvas) = &self.canvas {
            // SAFETY: the device context is released again right away.
            unsafe {
                let dc = GetDC(self.window);
                canvas.copy_to(dc);
                ReleaseDC(self.window, dc);
            }
        }
    }

    fn scale(&self) -> f32 {
        screen_under_mouse(self.window, true).1
    }

    // ---- Input ----

    fn perform(&mut self, actions: Vec<Action>) {
        for action in actions {
            if action == Action::NextMonitor {
                self.current = (self.current + 1) % self.monitors.len().max(1);
                self.nav.depth = 0;
                continue;
            }
            let Some(monitor) = self.monitor() else {
                return;
            };
            let saved = match action {
                Action::Set { code, value } => {
                    monitor.set(code, value);
                    Ok(())
                }
                Action::Reset(code) => {
                    monitor.reset(code);
                    Ok(())
                }
                Action::RestoreOriginals => {
                    monitor.restore_originals();
                    Ok(())
                }
                Action::TeachStart => {
                    monitor.teach_start();
                    self.fields.clear();
                    self.focused_field = None;
                    Ok(())
                }
                Action::ForgetLearned => monitor.forget_learned(),
                Action::NextMonitor => Ok(()),
            };
            if saved.is_err() {
                self.note = Some(NOT_SAVED.into());
            }
        }
    }

    pub fn key(&mut self, key: Key) {
        if self.focused_field.is_some() && self.type_in_field(key) {
            self.is_dirty = true;
            return;
        }
        let state = self.state().filter(|s| s.stage != Stage::Reading && s.answers());
        let Some(state) = state else {
            match key {
                Key::Escape => self.hide(),
                Key::Tab => self.perform(vec![Action::NextMonitor]),
                _ => {}
            }
            self.is_dirty = true;
            return;
        };
        if self.nav.is_quick && key == Key::Enter {
            self.open_tile(self.nav.tile, &state);
            return;
        }
        match self.nav.key(key, &state) {
            Outcome::Ignored => {}
            Outcome::Hide => self.hide(),
            Outcome::Handled(actions) => {
                if key == Key::Enter {
                    self.note = None;
                }
                self.perform(actions);
                self.is_dirty = true;
            }
        }
    }

    fn open_tile(&mut self, tile: usize, state: &State) {
        self.nav.tile = tile;
        if state.stage == Stage::Full {
            self.nav.open_tile(tile, state);
        } else {
            self.pending_tile = Some(tile); // opens once everything has been read
        }
        self.is_dirty = true;
    }

    /// Returns whether the key was meant for the text field.
    fn type_in_field(&mut self, key: Key) -> bool {
        let Some(code) = self.focused_field else {
            return false;
        };
        match key {
            Key::Enter => self.add_learned(code),
            Key::Back => {
                if let Some(field) = self.fields.iter_mut().find(|field| field.0 == code) {
                    field.1.pop();
                }
            }
            Key::Escape => self.focused_field = None,
            _ => {}
        }
        true
    }

    fn character(&mut self, unit: u32) {
        let (Some(code), Some(typed)) = (self.focused_field, char::from_u32(unit)) else {
            return;
        };
        if typed.is_control() {
            return;
        }
        if !self.fields.iter().any(|field| field.0 == code) {
            self.fields.push((code, String::new()));
        }
        if let Some(field) = self.fields.iter_mut().find(|field| field.0 == code)
            && field.1.len() < MAX_NAME_LEN
        {
            field.1.push(typed);
            self.is_dirty = true;
        }
    }

    fn add_learned(&mut self, code: u8) {
        let typed = self.fields.iter().find(|field| field.0 == code);
        let name = typed.map(|field| field.1.trim().to_owned()).unwrap_or_default();
        if name.is_empty() {
            self.focused_field = Some(code);
            return;
        }
        self.focused_field = None;
        let spec = format!("{}|{name}", tree::TABS[self.nav.selected[0]]);
        let Some(monitor) = self.monitors.get(self.current) else {
            return;
        };
        if monitor.learn(code, spec).is_err() {
            self.note = Some(NOT_SAVED.into());
        }
        if new_settings(&monitor.state()).next().is_none() {
            monitor.teach_stop(); // nothing left to name
        }
    }

    fn mouse_move(&mut self, x: f32, y: f32) {
        if self.view.is_dragging {
            self.drag(y);
            return;
        }
        if !self.is_tracking_mouse {
            self.is_tracking_mouse = true;
            let mut request = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.window,
                dwHoverTime: 0,
            };
            // SAFETY: the request is fully set up.
            unsafe { TrackMouseEvent(&mut request) };
        }
        self.hover(self.view.hit(x, y));
    }

    fn hover(&mut self, target: Option<Target>) {
        if self.view.hovered != target {
            self.view.hovered = target;
            self.is_dirty = true;
        }
    }

    fn drag(&mut self, y: f32) {
        let Some(state) = self.state() else {
            return;
        };
        let columns = self.nav.columns(&state);
        let Some(slider) = self.nav.slider_in_use(&columns) else {
            return;
        };
        if let Some(value) = state.value(slider.code) {
            let wanted = track_value(y, slider, value.max);
            self.perform(nav::change(slider, wanted, &state));
            self.is_dirty = true;
        }
    }

    pub fn click(&mut self, target: Target, y: f32) {
        self.is_dirty = true;
        match target {
            Target::Close => return self.hide(),
            Target::Refresh => return self.reconnect(),
            Target::NextMonitor => return self.perform(vec![Action::NextMonitor]),
            Target::Back => return self.nav.back(),
            Target::Confirm => return self.key(Key::Enter),
            _ => {}
        }
        let Some(state) = self.state() else {
            return;
        };
        if !matches!(target, Target::TeachField(_)) {
            self.focused_field = None;
        }
        match target {
            Target::Tile(index) => self.open_tile(index, &state),
            Target::Row { column, row } => {
                let actions = self.nav.click_row(column, row, &state);
                self.perform(actions);
            }
            Target::Less | Target::More => {
                if let Some(slider) = self.nav.use_slider(&state) {
                    let by = if target == Target::More { 1 } else { -1 };
                    let actions = self.nav.nudge(slider, by, &state);
                    self.perform(actions);
                }
            }
            Target::Number => {
                self.nav.use_slider(&state);
            }
            Target::Track => {
                if self.nav.use_slider(&state).is_some() {
                    self.nav.typed.clear();
                    self.view.is_dragging = true;
                    // SAFETY: the window is ours.
                    unsafe { SetCapture(self.window) };
                    self.drag(y);
                }
            }
            Target::TeachCompare => {
                if let Some(monitor) = self.monitor() {
                    monitor.teach_compare();
                }
            }
            Target::TeachStop => {
                if let Some(monitor) = self.monitor() {
                    monitor.teach_stop();
                }
            }
            Target::TeachAgain => self.perform(vec![Action::TeachStart]),
            Target::TeachField(code) => self.focused_field = Some(code),
            Target::TeachAdd(code) if new_settings(&state).any(|new| new == code) => {
                self.add_learned(code);
            }
            _ => {}
        }
    }

    fn release(&mut self) {
        if self.view.is_dragging {
            self.view.is_dragging = false;
            // SAFETY: no arguments; we hold the capture.
            unsafe { ReleaseCapture() };
        }
    }

    fn wheel(&mut self, x: f32, y: f32, up: bool) {
        let Some(state) = self.state() else {
            return;
        };
        let by = if up { 1 } else { -1 };
        self.is_dirty = true;
        match self.view.hit(x, y) {
            Some(Target::Tile(index)) => {
                if let Some(Tile::Slider { slider, .. }) = tree::tiles(&state).get(index) {
                    self.nav.tile = index;
                    let actions = self.nav.nudge(*slider, by, &state);
                    self.perform(actions);
                }
            }
            Some(Target::Track | Target::Less | Target::More | Target::Number) => {
                if let Some(slider) = self.nav.use_slider(&state) {
                    let actions = self.nav.nudge(slider, by, &state);
                    self.perform(actions);
                }
            }
            Some(Target::Row { .. }) => {
                if let Some(column) = View::column_at(x) {
                    self.view.scroll(column, -60.0 * by as f32);
                }
            }
            _ => {}
        }
    }

    fn timer(&mut self, id: usize) {
        match id {
            TIMER_RECONNECT => {
                // SAFETY: the window is ours.
                unsafe { KillTimer(self.window, TIMER_RECONNECT) };
                self.reconnect();
            }
            TIMER_OPEN_ANYWAY if self.is_opening => self.show(),
            TIMER_SCRIPT => {
                if let Some(mut script) = self.script.take() {
                    if script(self) {
                        // SAFETY: no arguments that can be invalid.
                        unsafe { PostQuitMessage(0) };
                    } else {
                        self.script = Some(script);
                    }
                }
            }
            _ => {}
        }
    }
}

fn animations_enabled() -> bool {
    let mut enabled = 1i32;
    // SAFETY: this query writes one BOOL.
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0);
    }
    enabled != 0
}

/// The usable area and scale of the screen the menu is on, or is about to open on.
fn screen_under_mouse(window: HWND, is_placed: bool) -> (Rect, f32) {
    // SAFETY: every output pointer is valid, and the structure is given its own size.
    unsafe {
        let mut point = POINT { x: 0, y: 0 };
        if is_placed {
            let mut area = zeroed();
            GetWindowRect(window, &mut area);
            point = POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 };
        } else {
            GetCursorPos(&mut point);
        }
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut dpi_y) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let area = info.rcWork;
        let size = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
        (Rect::new(area.left as f32, area.top as f32, size.0, size.1), dpi as f32 / 96.0)
    }
}

pub fn to_key(code: VIRTUAL_KEY) -> Option<Key> {
    Some(match code {
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_BACK => Key::Back,
        VK_TAB => Key::Tab,
        // The top row, with or without Shift: some keyboard layouts need it for digits.
        VK_0..=VK_9 => Key::Digit((code - VK_0) as u8),
        VK_NUMPAD0..=VK_NUMPAD9 => Key::Digit((code - VK_NUMPAD0) as u8),
        _ => return None,
    })
}

/// Two signed 16-bit coordinates packed into one message value.
fn unpack(value: LPARAM) -> POINT {
    POINT { x: i32::from(value as i16), y: i32::from((value >> 16) as i16) }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let position = |app: &App, point: POINT| {
        let scale = app.scale();
        (point.x as f32 / scale, point.y as f32 / scale)
    };
    let handled = match message {
        WM_NCCALCSIZE if wparam != 0 => Some(()), // no title bar: the menu fills the window
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            // SAFETY: a matching pair, as Windows requires.
            unsafe {
                let mut paint: PAINTSTRUCT = zeroed();
                BeginPaint(window, &mut paint);
                EndPaint(window, &paint);
            }
            with_app(|app| app.present())
        }
        MSG_MONITOR_NEWS => with_app(App::on_monitor_news),
        MSG_OPEN => with_app(App::open),
        WM_HOTKEY => with_app(|app| if app.is_visible { app.hide() } else { app.open() }),
        WM_TIMER => with_app(|app| app.timer(wparam)),
        WM_DISPLAYCHANGE => {
            // Several of these arrive together, so wait until they stop.
            // SAFETY: the window is ours.
            unsafe { SetTimer(window, TIMER_RECONNECT, 400, None) };
            Some(())
        }
        WM_ACTIVATE if wparam & 0xFFFF == 0 => with_app(|app| {
            if app.is_visible && !app.is_scripted && !app.is_teaching() {
                app.hide();
            }
        }),
        WM_CLOSE => with_app(App::hide),
        WM_KEYDOWN => match to_key(wparam as VIRTUAL_KEY) {
            Some(key) => with_app(|app| app.key(key)),
            None => None,
        },
        WM_CHAR => with_app(|app| app.character(wparam as u32)),
        WM_MOUSEMOVE => with_app(|app| {
            let (x, y) = position(app, unpack(lparam));
            app.mouse_move(x, y);
        }),
        WM_MOUSELEAVE => with_app(|app| {
            app.is_tracking_mouse = false;
            app.hover(None);
        }),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => with_app(|app| {
            let (x, y) = position(app, unpack(lparam));
            if let Some(target) = app.view.hit(x, y) {
                app.click(target, y);
            }
        }),
        WM_LBUTTONUP => with_app(App::release),
        WM_CAPTURECHANGED => with_app(|app| app.view.is_dragging = false),
        WM_MOUSEWHEEL => with_app(|app| {
            let mut point = unpack(lparam);
            // SAFETY: the window is ours and the pointer is valid.
            unsafe { ScreenToClient(window, &mut point) };
            let (x, y) = position(app, point);
            app.wheel(x, y, (wparam >> 16) as i16 > 0);
        }),
        WM_SETCURSOR => {
            let is_over_target = with_app(|app| app.view.hovered.is_some()).unwrap_or(false);
            // SAFETY: these cursors are part of Windows.
            unsafe {
                let shape = if is_over_target { IDC_HAND } else { IDC_ARROW };
                SetCursor(LoadCursorW(null_mut(), shape));
            }
            return 1;
        }
        MSG_TRAY => match lparam as u32 {
            WM_LBUTTONUP => with_app(App::open),
            WM_RBUTTONUP => {
                // Outside `with_app`, because the menu handles messages until it is closed.
                match tray::show_menu(window) {
                    Some(Command::Open) => with_app(App::open),
                    Some(Command::Refresh) => with_app(App::reconnect),
                    Some(Command::Exit) => {
                        // SAFETY: the window is ours; this ends the message loop.
                        unsafe { DestroyWindow(window) };
                        Some(())
                    }
                    None => Some(()),
                }
            }
            _ => Some(()),
        },
        WM_DESTROY => {
            tray::remove(window);
            // SAFETY: no arguments that can be invalid.
            unsafe { PostQuitMessage(0) };
            Some(())
        }
        _ if message == taskbar_created() => {
            // Explorer restarted, so the icon has to be added again.
            with_app(|app| {
                if !app.is_scripted {
                    tray::add(window, app.icon, MSG_TRAY);
                }
            })
        }
        _ => None,
    };
    match handled {
        Some(()) => 0,
        // SAFETY: passes on exactly what Windows sent.
        None => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn taskbar_created() -> u32 {
    use std::sync::OnceLock;
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: the name is null-terminated.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}
