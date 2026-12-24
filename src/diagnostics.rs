//! Command-line checks for development. See CONTRIBUTING.md.

use std::{
    fmt::Write as _,
    fs, io,
    path::PathBuf,
    thread::sleep,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        SystemInformation::GetSystemTimePreciseAsFileTime,
        Threading::{GetCurrentProcess, GetProcessTimes},
    },
};

use crate::{
    ddc::{
        Bus,
        codes::{self, ktc},
    },
    menu::nav::Key,
    monitor::{self, Monitor, Stage},
    ui::app::Script,
};

/// Settings the self-test leaves alone: they blank the screen, change others, or cannot be set.
const NOT_TESTED: [u8; 11] = [
    codes::INPUT,
    codes::PICTURE_MODE,
    codes::COLOR_PRESET,
    codes::MUTE,
    ktc::FREESYNC,
    ktc::ASPECT_RATIO,
    ktc::MPRT,
    ktc::HDR,
    ktc::COLOR_SPACE,
    ktc::DCR,
    ktc::MENU_TIMEOUT,
];

/// Moves each harmless setting a little, checks that the monitor reports it, and puts it back.
/// Returns whether everything worked.
pub fn self_test(log: PathBuf) -> io::Result<bool> {
    let (mut report, mut all_good) = (String::new(), true);
    for found in monitor::find() {
        let is_ktc = found.is_ktc();
        let bus = Bus::open(found.handle, &found.device);
        let start = Instant::now();
        let values: Vec<_> = codes::to_read(is_ktc)
            .into_iter()
            .filter_map(|code| Some((code, bus.read(code)?)))
            .collect();
        let _ = writeln!(
            report,
            "{}: {} settings in {} ms, direct route: {}",
            found.name,
            values.len(),
            start.elapsed().as_millis(),
            bus.is_direct()
        );
        let start = Instant::now();
        let text = bus.capabilities().unwrap_or_default();
        let _ = writeln!(report, "capabilities in {} ms: {text}", start.elapsed().as_millis());

        let mute = values.iter().find(|(code, _)| *code == codes::MUTE).map(|(_, value)| *value);
        for (code, value) in values {
            if NOT_TESTED.contains(&code) || value.max == 0 {
                continue;
            }
            let step = match code {
                ktc::BLACK_EQUALIZER => 5,
                ktc::LOW_BLUE_LIGHT => 25,
                _ => 1,
            };
            let lowest = i32::from(code == ktc::OVERDRIVE);
            let was = value.current;
            let other = if was - step >= lowest { was - step } else { was + step };
            let changed = set_and_check(&bus, code, other);
            let restored = set_and_check(&bus, code, was);
            all_good &= changed && restored;
            let verdict = if changed && restored { "PASS" } else { "FAIL" };
            let _ = writeln!(
                report,
                "  {code:02X}: {was} -> {other} {changed}, back {restored}  {verdict}"
            );
        }
        if let Some(mute) = mute {
            // Changing the volume unmuted the monitor.
            all_good &= set_and_check(&bus, codes::MUTE, mute.current);
        }
    }
    fs::write(log, report)?;
    Ok(all_good)
}

fn set_and_check(bus: &Bus, code: u8, value: i32) -> bool {
    (0..3).any(|_| {
        bus.write(code, value);
        (0..12).any(|_| {
            sleep(Duration::from_millis(60));
            bus.read(code).is_some_and(|now| now.current == value)
        })
    })
}

/// Saves a picture of the menu. `place` is `quick`, or a path of rows such as `2.1`.
pub fn screenshot(file: PathBuf, place: String) -> Script {
    let mut settled: Option<Instant> = None;
    Box::new(move |app| {
        let is_ready = app.is_visible() && app.monitors.iter().all(Monitor::is_idle);
        if !is_ready {
            return false;
        }
        let Some(since) = settled else {
            let rows: Vec<usize> = place.split('.').filter_map(|row| row.parse().ok()).collect();
            if !rows.is_empty() {
                let nav = app.nav_mut();
                nav.is_quick = false;
                nav.depth = rows.len() - 1;
                nav.selected.iter_mut().zip(rows).for_each(|(slot, row)| *slot = row);
            }
            settled = Some(Instant::now());
            return false;
        };
        if since.elapsed() < Duration::from_millis(500) {
            return false;
        }
        if let Some(((width, height), pixels)) = app.picture() {
            let _ = fs::write(&file, bitmap_file(width, height, &pixels));
        }
        true
    })
}

fn bitmap_file(width: i32, height: i32, pixels: &[u32]) -> Vec<u8> {
    let size = 54 + pixels.len() as u32 * 4;
    let mut file = b"BM".to_vec();
    for field in [size, 0, 54, 40, width as u32, -height as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        file.extend(field.to_le_bytes());
    }
    file.extend(pixels.iter().flat_map(|pixel| pixel.to_le_bytes()));
    file
}

/// Records how long after the program started the menu was visible and complete.
pub fn timing(log: PathBuf) -> Script {
    let mut report = String::new();
    let (mut was_visible, mut was_full) = (false, false);
    Box::new(move |app| {
        let is_full = app.state().is_some_and(|state| state.stage == Stage::Full);
        for (name, is_done, was_done) in [
            ("menu visible", app.is_visible(), &mut was_visible),
            ("everything read", is_full, &mut was_full),
        ] {
            if is_done && !*was_done {
                *was_done = true;
                let _ = writeln!(report, "{name}: {:.0} ms", ms_since_start());
            }
        }
        let is_done = was_visible && was_full;
        if is_done {
            let _ = fs::write(&log, &report);
        }
        is_done
    })
}

fn ms_since_start() -> f64 {
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut started, mut now, mut unused) = (zero, zero, [zero; 3]);
    let [exit, kernel, user] = &mut unused;
    // SAFETY: every output pointer is valid.
    unsafe {
        GetProcessTimes(GetCurrentProcess(), &mut started, exit, kernel, user);
        GetSystemTimePreciseAsFileTime(&mut now);
    }
    let ticks =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    ticks(now).saturating_sub(ticks(started)) as f64 / 10_000.0
}

/// Presses keys in the menu. `?10` writes down what the monitor reports for code 10.
pub fn key_test(log: PathBuf, keys: String) -> Script {
    let mut steps: std::collections::VecDeque<String> =
        keys.split_whitespace().map(str::to_owned).collect();
    let (mut report, mut last) = (String::new(), Instant::now());
    let mut was_visible = false;
    Box::new(move |app| {
        if was_visible && !app.is_visible() {
            let _ = writeln!(report, "the menu closed with {} steps left", steps.len());
            let _ = fs::write(&log, &report);
            return true;
        }
        was_visible = app.is_visible();
        let is_full = app.state().is_some_and(|state| state.stage == Stage::Full);
        if !app.is_visible() || !is_full || last.elapsed() < Duration::from_millis(60) {
            return false;
        }
        last = Instant::now();
        let is_question = steps.front().is_some_and(|step| step.starts_with('?'));
        if (is_question || steps.is_empty()) && !app.monitors.iter().all(Monitor::is_idle) {
            return false;
        }
        let Some(step) = steps.pop_front() else {
            let _ = fs::write(&log, &report);
            return true;
        };
        if let Some(code) = step.strip_prefix('?') {
            let value = u8::from_str_radix(code, 16).ok().and_then(read_first_monitor);
            let _ = writeln!(report, "{code} = {value:?}");
        } else if let Some(key) = parse_key(&step) {
            app.key(key);
        } else {
            let _ = writeln!(report, "unknown key {step}");
        }
        false
    })
}

/// Asks the monitor directly, so the answer does not depend on what the menu believes.
fn read_first_monitor(code: u8) -> Option<i32> {
    let found = monitor::find().into_iter().next()?;
    Bus::open(found.handle, &found.device).read(code).map(|value| value.current)
}

fn parse_key(name: &str) -> Option<Key> {
    Some(match name {
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Left" => Key::Left,
        "Right" => Key::Right,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "Enter" => Key::Enter,
        "Escape" => Key::Escape,
        "Back" => Key::Back,
        "Tab" => Key::Tab,
        _ => Key::Digit(name.parse().ok().filter(|digit| *digit < 10)?),
    })
}
