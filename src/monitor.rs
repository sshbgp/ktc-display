//! Finding monitors, and one background worker per monitor.
//!
//! The menu never waits for a monitor. It changes the shared [`State`], and the worker sends only
//! the newest value of each setting, reads it back, and sends it again if the monitor missed it.

use std::{
    collections::VecDeque,
    io,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use windows_sys::{
    Win32::{
        Devices::Display::{
            GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
            PHYSICAL_MONITOR,
        },
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{
            DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW,
            EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR,
            MONITORINFOEXW,
        },
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW},
        UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME,
    },
    core::BOOL,
    w,
};

use crate::{
    ddc::{Bus, PhysicalMonitor, capabilities::Capabilities, codes, protocol::Value},
    storage::Store,
    text::{from_wide, wide},
};

const MAX_RESENDS: u32 = 3;
/// How long a setting may take to report its new value. The H25X7's crosshair needs 0.4 s.
const SLOWEST_REPORT: Duration = Duration::from_millis(700);
/// Time a monitor needs before its settings can be trusted after a mode change.
const SETTLE: Duration = Duration::from_millis(800);
/// Time a monitor needs to reconnect after a sync or HDR change.
const RECONNECT: Duration = Duration::from_millis(700);

/// The value of every setting that has been read, indexed by code.
pub type Values = [Option<Value>; 256];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Reading,
    /// The settings in the quick menu have been read.
    Quick,
    Full,
}

/// Progress of "Add hidden setting", which finds a setting by comparing before and after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Teach {
    Off,
    ReadingBefore,
    WaitingForUser,
    ReadingAfter,
    Done,
}

#[derive(Clone, Copy, Debug)]
enum Job {
    Probe,
    Reread,
    RestoreRest,
    TeachBefore,
    TeachAfter,
}

/// A change that was sent and must still be confirmed by reading it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Unconfirmed {
    code: u8,
    value: i32,
    resends: u32,
    sent: Instant,
}

/// Everything known about a monitor. The menu draws from a copy of this.
#[derive(Clone, Debug)]
pub struct State {
    pub is_ktc: bool,
    pub stage: Stage,
    pub values: Values,
    pub capabilities: Capabilities,
    /// Settings the user added: code, and `Tab|Name: option, option`.
    pub learned: Vec<(u8, String)>,
    pub teach: Teach,
    /// Values before and after the user changed something, for settings that differ.
    pub changes: Vec<(u8, Value, Value)>,
    /// A message for the user.
    pub note: Option<String>,
    before: Option<Box<Values>>,
    outgoing: Vec<(u8, i32)>,
    unconfirmed: Vec<Unconfirmed>,
    jobs: VecDeque<Job>,
    to_refresh: VecDeque<u8>,
    busy: bool,
    stopped: bool,
}

impl State {
    pub fn new(is_ktc: bool) -> Self {
        Self {
            is_ktc,
            stage: Stage::Reading,
            values: [None; 256],
            capabilities: Capabilities::default(),
            learned: Vec::new(),
            teach: Teach::Off,
            changes: Vec::new(),
            note: None,
            before: None,
            outgoing: Vec::new(),
            unconfirmed: Vec::new(),
            jobs: VecDeque::from([Job::Probe]),
            to_refresh: VecDeque::new(),
            busy: true,
            stopped: false,
        }
    }

    pub fn value(&self, code: u8) -> Option<Value> {
        self.values[usize::from(code)]
    }

    pub fn answers(&self) -> bool {
        self.values.iter().any(Option::is_some)
    }

    fn known_codes(&self) -> Vec<u8> {
        (0..=255).filter(|&code| self.value(code).is_some()).collect()
    }

    fn is_changing(&self, code: u8) -> bool {
        self.outgoing.iter().any(|o| o.0 == code) || self.unconfirmed.iter().any(|u| u.code == code)
    }

    /// Queues a change. A newer value replaces one that has not been sent yet.
    fn change(&mut self, code: u8, value: i32) {
        self.unconfirmed.retain(|u| u.code != code);
        match self.outgoing.iter_mut().find(|o| o.0 == code) {
            Some(waiting) => waiting.1 = value,
            None => self.outgoing.push((code, value)),
        }
        if let Some(known) = &mut self.values[usize::from(code)] {
            known.current = value;
        }
    }

    /// Stores a value read from the monitor, unless the user has changed it meanwhile.
    fn store(&mut self, code: u8, value: Value) -> bool {
        let slot = usize::from(code);
        let is_new = !self.is_changing(code) && self.values[slot] != Some(value);
        if is_new {
            self.values[slot] = Some(value);
        }
        is_new
    }
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Called from a worker thread whenever there is something new to show.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// A connected monitor. Its worker stops when this is dropped.
pub struct Monitor {
    pub name: String,
    pub refresh_rate: u32,
    device: String,
    store: Store,
    shared: Arc<Shared>,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.update(|state| state.stopped = true);
    }
}

impl Monitor {
    /// Finds every connected monitor and starts reading its settings.
    pub fn connect_all(notify: &Notify) -> Vec<Self> {
        find().into_iter().filter_map(|found| Self::start(found, notify.clone()).ok()).collect()
    }

    fn start(found: Found, notify: Notify) -> io::Result<Self> {
        let is_ktc = found.is_ktc();
        let shared =
            Arc::new(Shared { state: Mutex::new(State::new(is_ktc)), wake: Condvar::new() });
        let store = Store::new(&found.device_id, &found.name);
        let monitor = Self {
            name: found.name.clone(),
            refresh_rate: refresh_rate(&found.device),
            device: found.device.clone(),
            store: store.clone(),
            shared: shared.clone(),
        };
        thread::Builder::new().name("monitor".into()).stack_size(256 * 1024).spawn(move || {
            let bus = Bus::open(found.handle, &found.device);
            Worker { bus, shared, store, notify, name: found.name, is_ktc }.run();
        })?;
        Ok(monitor)
    }

    /// A copy of the current state.
    pub fn state(&self) -> State {
        self.shared.lock().clone()
    }

    fn update<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let result = change(&mut self.shared.lock());
        self.shared.wake.notify_one();
        result
    }

    /// Changes a setting, and rereads the others if they may have changed with it.
    pub fn set(&self, code: u8, value: i32) {
        self.update(|state| {
            state.change(code, value);
            if codes::AFFECTS_OTHERS.contains(&code) {
                state.jobs.push_back(Job::Reread);
            }
            // The monitor unmutes itself when its volume changes.
            if [codes::VOLUME, codes::ktc::VOLUME].contains(&code)
                && state.value(codes::MUTE).is_some()
                && state.to_refresh.is_empty()
            {
                state.to_refresh.push_back(codes::MUTE);
            }
        });
    }

    /// Sends a reset command, then rereads everything.
    pub fn reset(&self, code: u8) {
        self.update(|state| {
            state.change(code, 1);
            state.jobs.push_back(Job::Reread);
        });
    }

    /// Quietly reads everything again, to pick up changes made with the monitor's own buttons.
    pub fn refresh(&mut self) {
        self.refresh_rate = refresh_rate(&self.device);
        self.update(|state| {
            if state.stage != Stage::Full || state.teach != Teach::Off {
                return;
            }
            if !state.answers() {
                state.stage = Stage::Reading;
                state.jobs.push_back(Job::Probe);
            } else if state.to_refresh.is_empty() {
                let learned: Vec<u8> = state.learned.iter().map(|l| l.0).collect();
                let all = codes::to_read(state.is_ktc).into_iter().chain(learned);
                state.to_refresh = all.filter(|&code| state.value(code).is_some()).collect();
            }
        });
    }

    /// Puts every setting back to the first value this app ever saw.
    pub fn restore_originals(&self) {
        let originals = self.store.originals();
        self.update(|state| {
            let mut mode_changed = false;
            for code in [codes::ktc::FREESYNC, codes::PICTURE_MODE, codes::COLOR_PRESET] {
                let original = originals.iter().find(|o| o.0 == code);
                if let (Some(&(_, value)), Some(now)) = (original, state.value(code))
                    && now.current != value
                {
                    state.change(code, value);
                    mode_changed = true;
                }
            }
            if mode_changed {
                state.jobs.push_back(Job::Reread);
            }
            state.jobs.push_back(Job::RestoreRest);
        });
    }

    pub fn take_note(&self) -> Option<String> {
        self.shared.lock().note.take()
    }

    /// Whether everything asked of the worker is done.
    pub fn is_idle(&self) -> bool {
        let state = self.shared.lock();
        !state.busy
            && state.outgoing.is_empty()
            && state.unconfirmed.is_empty()
            && state.jobs.is_empty()
            && state.to_refresh.is_empty()
    }

    pub fn teach_start(&self) {
        self.update(|state| {
            state.teach = Teach::ReadingBefore;
            state.changes.clear();
            state.jobs.push_back(Job::TeachBefore);
        });
    }

    pub fn teach_compare(&self) {
        self.update(|state| {
            state.teach = Teach::ReadingAfter;
            state.jobs.push_back(Job::TeachAfter);
        });
    }

    pub fn teach_stop(&self) {
        self.update(|state| state.teach = Teach::Off);
    }

    /// Adds a setting found by "Add hidden setting" to the menu.
    pub fn learn(&self, code: u8, spec: String) -> io::Result<()> {
        let (learned, first) = self.update(|state| {
            let change = state.changes.iter().find(|c| c.0 == code).copied();
            if let Some((_, _, after)) = change {
                state.values[usize::from(code)] = Some(after);
            }
            state.learned.retain(|l| l.0 != code);
            state.learned.push((code, spec));
            (state.learned.clone(), change.map(|(_, before, _)| (code, before.current)))
        });
        self.store.add_originals(first.into_iter())?;
        self.store.save_learned(&learned)
    }

    /// Removes every setting the user added.
    pub fn forget_learned(&self) -> io::Result<()> {
        self.update(|state| state.learned.clear());
        self.store.save_learned(&[])
    }
}

/// The next thing for a worker to do, in order of urgency.
enum Task {
    Send(u8, i32),
    Confirm,
    Job(Job),
    Refresh(u8),
}

struct Worker {
    bus: Bus,
    shared: Arc<Shared>,
    store: Store,
    notify: Notify,
    name: String,
    is_ktc: bool,
}

impl Worker {
    fn run(self) {
        let mut has_news = false;
        while let Some(task) = self.next_task(&mut has_news) {
            match task {
                Task::Send(code, value) => self.send(code, value),
                Task::Confirm => self.confirm(),
                Task::Job(job) => {
                    self.run_job(job);
                    (self.notify)();
                }
                Task::Refresh(code) => {
                    if let Some(value) = self.bus.read(code) {
                        has_news |= self.shared.lock().store(code, value);
                    }
                }
            }
        }
    }

    /// Waits for the next task. `None` once the monitor is dropped.
    fn next_task(&self, has_news: &mut bool) -> Option<Task> {
        let mut state = self.shared.lock();
        loop {
            if state.stopped {
                return None;
            }
            state.busy = true;
            if !state.outgoing.is_empty() {
                let (code, value) = state.outgoing.remove(0);
                state.unconfirmed.retain(|u| u.code != code);
                if !codes::UNCHECKED.contains(&code) {
                    state.unconfirmed.push(Unconfirmed {
                        code,
                        value,
                        resends: 0,
                        sent: Instant::now(),
                    });
                }
                return Some(Task::Send(code, value));
            }
            if !state.unconfirmed.is_empty() {
                return Some(Task::Confirm);
            }
            if let Some(job) = state.jobs.pop_front() {
                return Some(Task::Job(job));
            }
            if let Some(code) = state.to_refresh.pop_front() {
                return Some(Task::Refresh(code));
            }
            state.busy = false;
            if std::mem::take(has_news) {
                (self.notify)();
            }
            state = self.shared.wake.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn send(&self, code: u8, value: i32) {
        if !self.bus.write(code, value) {
            let mut state = self.shared.lock();
            state.unconfirmed.retain(|u| u.code != code);
            state.note = Some(format!("{} did not accept that change.", self.name));
            drop(state);
            (self.notify)();
        }
    }

    /// Monitors can acknowledge a change and still miss it when busy, so read each one back.
    /// Some settings take a while to show their new value, so only resend after a good wait.
    fn confirm(&self) {
        thread::sleep(Duration::from_millis(60));
        let unconfirmed = self.shared.lock().unconfirmed.clone();
        for change in unconfirmed {
            {
                let state = self.shared.lock();
                if state.stopped || !state.outgoing.is_empty() {
                    return; // newer changes first
                }
            }
            let actual = self.bus.read(change.code);
            if actual.is_none() {
                thread::sleep(RECONNECT);
            }
            let mut state = self.shared.lock();
            let Some(at) = state.unconfirmed.iter().position(|u| *u == change) else {
                continue; // replaced by a newer change
            };
            if actual.is_some_and(|value| value.current == change.value) {
                state.unconfirmed.remove(at);
            } else if change.sent.elapsed() < SLOWEST_REPORT {
                // Not there yet. The next round looks again.
            } else if change.resends < MAX_RESENDS {
                let resends = change.resends + 1;
                state.unconfirmed[at] = Unconfirmed { resends, sent: Instant::now(), ..change };
                drop(state);
                self.bus.write(change.code, change.value);
            } else {
                state.unconfirmed.remove(at);
                if actual.is_some() {
                    state.values[usize::from(change.code)] = actual;
                }
                state.note = Some(format!("{} did not keep one of the changes.", self.name));
                drop(state);
                (self.notify)();
            }
        }
    }

    fn run_job(&self, job: Job) {
        match job {
            Job::Probe => self.probe(),
            Job::Reread => {
                thread::sleep(SETTLE);
                let known = self.shared.lock().known_codes();
                for code in known {
                    if let Some(value) = self.bus.read(code) {
                        self.shared.lock().store(code, value);
                    }
                }
            }
            Job::RestoreRest => {
                let mut originals = self.store.originals();
                // Mute goes last, because changing the volume unmutes.
                originals.sort_by_key(|o| o.0 == codes::MUTE);
                let mut state = self.shared.lock();
                for (code, value) in originals {
                    let now = state.value(code).map(|v| v.current);
                    if now.is_some_and(|now| now != value || code == codes::MUTE) {
                        state.change(code, value);
                    }
                }
            }
            Job::TeachBefore => {
                let only = self.shared.lock().before.clone();
                let before = self.scan(only.as_deref());
                let mut state = self.shared.lock();
                state.before = Some(Box::new(before));
                if state.teach == Teach::ReadingBefore {
                    state.teach = Teach::WaitingForUser;
                }
            }
            Job::TeachAfter => {
                let before = self.shared.lock().before.clone().unwrap_or(Box::new([None; 256]));
                let after = self.scan(Some(&before));
                let mut state = self.shared.lock();
                state.changes = differences(&before, &after);
                for (known, new) in state.values.iter_mut().zip(after) {
                    if known.is_some() && new.is_some() {
                        *known = new;
                    }
                }
                state.teach = Teach::Done;
            }
        }
    }

    /// Reads every adjustable code, or only those that answered in an earlier scan.
    fn scan(&self, only: Option<&Values>) -> Values {
        let mut values = [None; 256];
        for code in 0..=255u8 {
            let slot = usize::from(code);
            let skip = codes::NOT_ADJUSTABLE.contains(&code) || codes::NEVER_WRITE.contains(&code);
            if skip || only.is_some_and(|only| only[slot].is_none()) {
                continue;
            }
            if self.shared.lock().stopped {
                break;
            }
            values[slot] = self.bus.read(code);
        }
        values
    }

    /// Reads a newly found monitor: first what the quick menu shows, then everything else.
    fn probe(&self) {
        let learned = self.store.learned();
        let mut list = codes::to_read(self.is_ktc);
        list.extend(learned.iter().map(|l| l.0));
        self.shared.lock().learned = learned;

        for (index, &code) in list.iter().enumerate() {
            let value = self.bus.read(code);
            let mut state = self.shared.lock();
            if state.stopped {
                return;
            }
            if let Some(value) = value {
                state.store(code, value);
            } else if index == 0 {
                // Every DDC/CI monitor has brightness, so this one is not answering at all.
                state.stage = Stage::Full;
                return;
            }
            if index + 1 == codes::quick_count(self.is_ktc) {
                state.stage = Stage::Quick;
                drop(state);
                (self.notify)();
            }
        }

        let text = self.bus.capabilities().unwrap_or_default();
        let mut state = self.shared.lock();
        state.capabilities = Capabilities::parse(&text);
        state.stage = Stage::Full;
        let seen: Vec<_> = list
            .into_iter()
            .filter(|&code| code != codes::INPUT)
            .filter_map(|code| Some((code, state.value(code)?.current)))
            .collect();
        drop(state);
        if self.store.add_originals(seen.into_iter()).is_err() {
            self.shared.lock().note =
                Some("Could not save the original settings next to the app.".into());
        }
    }
}

fn differences(before: &Values, after: &Values) -> Vec<(u8, Value, Value)> {
    (0..=255u8)
        .filter_map(|code| {
            let slot = usize::from(code);
            let (before, after) = (before[slot]?, after[slot]?);
            (before.current != after.current).then_some((code, before, after))
        })
        .collect()
}

/// A monitor as Windows reports it.
pub struct Found {
    pub handle: PhysicalMonitor,
    pub name: String,
    /// Such as `\\.\DISPLAY1`.
    pub device: String,
    pub device_id: String,
}

impl Found {
    pub fn is_ktc(&self) -> bool {
        self.device_id.contains("#SKG") // KTC's registered manufacturer code
    }
}

pub fn find() -> Vec<Found> {
    let mut found = Vec::new();
    // SAFETY: `add_monitor` receives the pointer to `found`, which outlives this call.
    unsafe {
        EnumDisplayMonitors(null_mut(), null(), Some(add_monitor), &raw mut found as LPARAM);
    }
    found
}

unsafe extern "system" fn add_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    list: LPARAM,
) -> BOOL {
    // SAFETY: `list` is the vector passed by `find`, and every structure is given its own size.
    unsafe {
        let list = &mut *(list as *mut Vec<Found>);
        let mut info: MONITORINFOEXW = zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(monitor, (&raw mut info).cast());
        let mut adapter: DISPLAY_DEVICEW = zeroed();
        adapter.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        EnumDisplayDevicesW(info.szDevice.as_ptr(), 0, &mut adapter, EDD_GET_DEVICE_INTERFACE_NAME);
        let device_id = from_wide(&adapter.DeviceID);

        let mut count = 0;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count) != 0 && count > 0 {
            let mut handles: Vec<PHYSICAL_MONITOR> = vec![zeroed(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(monitor, count, handles.as_mut_ptr()) != 0 {
                for physical in handles {
                    let description = physical.szPhysicalMonitorDescription;
                    list.push(Found {
                        handle: PhysicalMonitor::from_raw(physical.hPhysicalMonitor),
                        name: edid_name(&device_id).unwrap_or_else(|| from_wide(&description)),
                        device: from_wide(&info.szDevice),
                        device_id: device_id.clone(),
                    });
                }
            }
        }
    }
    1 // keep going
}

fn refresh_rate(device: &str) -> u32 {
    // SAFETY: the structure is given its own size and the name is null-terminated.
    unsafe {
        let mut mode: DEVMODEW = zeroed();
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        let name = wide(device);
        if EnumDisplaySettingsW(name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) == 0 {
            return 0;
        }
        mode.dmDisplayFrequency
    }
}

/// Reads the model name from the identification data Windows saved for this monitor.
fn edid_name(device_id: &str) -> Option<String> {
    let mut parts = device_id.split('#').skip(1);
    let key = wide(&format!(
        r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{}\{}\Device Parameters",
        parts.next()?,
        parts.next()?
    ));
    let mut edid = [0u8; 1024];
    let mut size = edid.len() as u32;
    // SAFETY: the buffer is `size` bytes long and both names are null-terminated.
    let error = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            w!("EDID"),
            RRF_RT_REG_BINARY,
            null_mut(),
            edid.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (error == 0).then(|| parse_edid_name(&edid[..size as usize])).flatten()
}

fn parse_edid_name(edid: &[u8]) -> Option<String> {
    let (descriptors, _) = edid.get(54..126)?.as_chunks::<18>();
    let name = descriptors.iter().find(|d| d[..4] == [0, 0, 0, 0xFC])?;
    let text: String =
        name[5..].iter().take_while(|&&b| b != b'\n').map(|&b| char::from(b)).collect();
    Some(text.trim().to_owned()).filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Value = Value { current: 50, max: 100 };

    fn state() -> State {
        let mut state = State::new(true);
        state.values[0x10] = Some(HALF);
        state
    }

    #[test]
    fn only_the_newest_change_is_sent() {
        let mut state = state();
        state.change(0x10, 60);
        state.change(0x12, 1);
        state.change(0x10, 70);
        assert_eq!(state.outgoing, [(0x10, 70), (0x12, 1)]);
        assert_eq!(state.value(0x10).unwrap().current, 70);
    }

    #[test]
    fn a_slow_read_does_not_undo_a_newer_change() {
        let mut state = state();
        state.change(0x10, 60);
        assert!(!state.store(0x10, HALF));
        assert_eq!(state.value(0x10).unwrap().current, 60);
    }

    #[test]
    fn finds_what_the_user_changed() {
        let (mut before, mut after) = ([None; 256], [None; 256]);
        let moved = Value { current: 1, max: 5 };
        before[0x87] = Some(Value { current: 0, max: 5 });
        after[0x87] = Some(moved);
        before[0x10] = Some(HALF);
        after[0x10] = Some(HALF);
        before[0x12] = Some(HALF); // stopped answering
        assert_eq!(differences(&before, &after), [(0x87, Value { current: 0, max: 5 }, moved)]);
    }

    #[test]
    fn reads_the_model_name() {
        let mut edid = [0u8; 128];
        edid[72..90].copy_from_slice(b"\0\0\0\xFC\0H25X7\n       ");
        assert_eq!(parse_edid_name(&edid).as_deref(), Some("H25X7"));
        assert_eq!(parse_edid_name(&edid[..60]), None);
        assert_eq!(parse_edid_name(&[0; 128]), None);
    }
}
