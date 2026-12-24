//! Small text files kept next to the program, so the app stays portable.
//!
//! `original_<monitor>.txt` holds the first value ever seen for each setting (`10=50`), and
//! `learned_<monitor>.txt` holds settings added by the user (`E5=Gaming setup|My setting`).

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::PathBuf,
};

/// Files belonging to one monitor.
#[derive(Clone)]
pub struct Store {
    folder: PathBuf,
    key: String,
}

impl Store {
    pub fn new(device_id: &str, name: &str) -> Self {
        let folder = env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(PathBuf::from))
            .unwrap_or_default();
        Self { folder, key: monitor_key(device_id, name) }
    }

    fn path(&self, kind: &str) -> PathBuf {
        self.folder.join(format!("{kind}_{}.txt", self.key))
    }

    fn load(&self, kind: &str) -> Vec<(u8, String)> {
        parse(&fs::read_to_string(self.path(kind)).unwrap_or_default())
    }

    pub fn originals(&self) -> Vec<(u8, i32)> {
        let lines = self.load("original").into_iter();
        lines.filter_map(|(code, value)| Some((code, value.parse().ok()?))).collect()
    }

    /// Records first-seen values. Settings that already have one keep it.
    pub fn add_originals(&self, values: impl Iterator<Item = (u8, i32)>) -> io::Result<()> {
        let known = self.originals();
        let new: Vec<_> = values.filter(|(code, _)| known.iter().all(|k| k.0 != *code)).collect();
        if new.is_empty() {
            return Ok(());
        }
        let mut file = OpenOptions::new().append(true).create(true).open(self.path("original"))?;
        file.write_all(format(new).as_bytes())
    }

    pub fn learned(&self) -> Vec<(u8, String)> {
        self.load("learned")
    }

    pub fn save_learned(&self, list: &[(u8, String)]) -> io::Result<()> {
        fs::write(self.path("learned"), format(list.iter().map(|(code, spec)| (*code, spec))))
    }
}

/// Turns `\\?\DISPLAY#SKG2505#5&12345678&0&UID100#{...}` into `SKG2505_5_12345678_0_UID100`.
fn monitor_key(device_id: &str, name: &str) -> String {
    let mut parts = device_id.split('#').skip(1);
    match (parts.next(), parts.next()) {
        (Some(model), Some(instance)) => format!("{model}_{}", instance.replace('&', "_")),
        _ => name.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).collect(),
    }
}

fn parse(text: &str) -> Vec<(u8, String)> {
    let lines = text.trim_start_matches('\u{feff}').lines();
    lines
        .filter_map(|line| {
            let (code, value) = line.split_once('=')?;
            Some((u8::from_str_radix(code, 16).ok()?, value.trim().to_owned()))
        })
        .collect()
}

fn format<T: std::fmt::Display>(items: impl IntoIterator<Item = (u8, T)>) -> String {
    items.into_iter().map(|(code, value)| format!("{code:02X}={value}\r\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_files_after_the_monitor() {
        let id = r"\\?\DISPLAY#SKG2505#5&12345678&0&UID100#{e6f07b5f}";
        assert_eq!(monitor_key(id, "H25X7"), "SKG2505_5_12345678_0_UID100");
        assert_eq!(monitor_key("", r"..\My: monitor"), "My monitor");
    }

    #[test]
    fn text_round_trips_and_skips_bad_lines() {
        let list = vec![(0x10, "50".to_owned()), (0xE5, "Display|Glow: Off, On".to_owned())];
        assert_eq!(parse(&format(list.clone())), list);
        assert_eq!(parse("\u{feff}10=50\nnonsense\nZZ=1\n"), [(0x10, "50".to_owned())]);
    }

    #[test]
    fn first_seen_values_are_never_replaced() {
        let folder = env::temp_dir().join(format!("ktc-display-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let store = Store { folder: folder.clone(), key: "test".into() };
        store.add_originals([(0x10, 50)].into_iter()).unwrap();
        store.add_originals([(0x10, 90), (0x12, 60)].into_iter()).unwrap();
        assert_eq!(store.originals(), [(0x10, 50), (0x12, 60)]);
        fs::remove_dir_all(folder).unwrap();
    }
}
