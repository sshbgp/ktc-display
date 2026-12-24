//! What is in the menu.

use crate::{
    ddc::codes::{self, ktc},
    monitor::State,
};

/// Same order as the KTC's own menu.
pub const TABS: [&str; 6] =
    ["Display", "Colors", "Gaming setup", "Advanced settings", "Input", "System set"];
/// Where a learned setting goes if its file does not say.
const DEFAULT_TAB: &str = TABS[2];

type Options = &'static [(i32, &'static str)];

const OFF_ON: Options = &[(0, "Off"), (1, "On")];
const KTC_MODES: Options =
    &[(1, "User"), (2, "Movie"), (3, "Photo"), (4, "ECO"), (5, "Reader"), (6, "RTS"), (7, "FPS")];
const STANDARD_MODES: Options = &[
    (0, "Standard"),
    (1, "Productivity"),
    (2, "Mixed"),
    (3, "Movie"),
    (4, "User"),
    (5, "Games"),
    (6, "Sports"),
    (7, "Professional"),
    (8, "Low power"),
];
const OVERDRIVE: Options =
    &[(1, "Off"), (2, "Standard"), (3, "Advanced"), (4, "Ultra fast"), (5, "Dynamic")];
const INPUTS: Options = &[
    (0x01, "VGA"),
    (0x02, "VGA 2"),
    (0x03, "DVI"),
    (0x04, "DVI 2"),
    (0x0F, "DisplayPort"),
    (0x10, "DisplayPort 2"),
    (0x11, "HDMI"),
    (0x12, "HDMI 2"),
    (0x1B, "USB-C"),
];
const COLOR_PRESETS: Options = &[
    (0x01, "sRGB"),
    (0x02, "Native"),
    (0x04, "5000K"),
    (0x05, "6500K"),
    (0x06, "7500K"),
    (0x07, "8200K"),
    (0x08, "9300K"),
    (0x09, "10000K"),
    (0x0A, "11500K"),
    (0x0B, "User"),
    (0x0C, "User 2"),
    (0x0D, "User 3"),
];
const SIX_COLORS: [&str; 6] = ["Red", "Yellow", "Green", "Cyan", "Blue", "Magenta"];

/// A setting with a range of values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slider {
    pub code: u8,
    /// Smallest change the monitor really keeps.
    pub step: i32,
    /// Shown value for each unit the monitor uses.
    pub scale: i32,
    pub min: i32,
}

impl Slider {
    /// The nearest value the monitor will keep.
    pub fn snap(&self, value: i32, max: i32) -> i32 {
        let steps = (f64::from(value) / f64::from(self.step)).round() as i32;
        (steps * self.step).clamp(self.min.min(max), max)
    }
}

/// Something the menu asks the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Set { code: u8, value: i32 },
    Reset(u8),
    RestoreOriginals,
    TeachStart,
    ForgetLearned,
    NextMonitor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Slider(Slider),
    /// Opens in the next column.
    Group(Vec<Node>),
    Do(Vec<Action>),
    /// Text that cannot be chosen.
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub kind: Kind,
    /// The setting this entry shows, if any.
    pub code: Option<u8>,
    /// Whether this is the option in use now.
    pub is_current: bool,
    /// Asks twice, because it blanks the screen or erases settings.
    pub confirm: bool,
}

impl Node {
    fn new(name: impl Into<String>, kind: Kind) -> Self {
        Self { name: name.into(), kind, code: None, is_current: false, confirm: false }
    }

    fn action(name: &str, action: Action) -> Self {
        Self::new(name, Kind::Do(vec![action]))
    }

    fn confirmed(mut self) -> Self {
        self.confirm = true;
        self
    }

    /// Asks twice before switching to any of this entry's options.
    fn confirm_options(mut self) -> Self {
        if let Kind::Group(options) = &mut self.kind {
            for option in options.iter_mut().filter(|o| !o.is_current) {
                option.confirm = true;
            }
        }
        self
    }

    pub fn slider(&self) -> Option<Slider> {
        if let Kind::Slider(slider) = self.kind { Some(slider) } else { None }
    }

    /// The entries this opens, if any of them can be chosen.
    pub fn choices(&self) -> Option<&[Self]> {
        match &self.kind {
            Kind::Group(nodes) if nodes.iter().any(|n| n.kind != Kind::Info) => Some(nodes),
            _ => None,
        }
    }
}

/// The left-hand column, with everything below it.
pub fn build(state: &State) -> Vec<Node> {
    TABS.iter().enumerate().map(|(i, name)| Node::new(*name, Kind::Group(tab(state, i)))).collect()
}

fn tab(state: &State, index: usize) -> Vec<Node> {
    let entries = match (index, state.is_ktc) {
        (0, _) => display(state),
        (1, _) => colors(state),
        (2, true) => gaming(state),
        (3, true) => advanced(state),
        (4, _) => inputs(state),
        (5, _) => system(state),
        _ => Vec::new(),
    };
    let mut entries: Vec<Node> = entries.into_iter().flatten().collect();
    for (code, spec) in &state.learned {
        let (home, setting) = spec.split_once('|').unwrap_or((DEFAULT_TAB, spec));
        if home == TABS[index] {
            entries.extend(learned(state, *code, setting));
        }
    }
    entries.push(Node::action("+ Add hidden setting", Action::TeachStart));
    if !state.learned.is_empty() {
        entries.push(Node::action("Remove added", Action::ForgetLearned).confirmed());
    }
    entries
}

fn display(state: &State) -> Vec<Option<Node>> {
    let mut list = vec![
        if state.is_ktc {
            pick(state, "Picture mode", codes::PICTURE_MODE, KTC_MODES)
        } else {
            let modes = named(&state.capabilities.picture_modes, STANDARD_MODES);
            pick(state, "Picture mode", codes::PICTURE_MODE, &modes)
        },
        bar(state, "Brightness", codes::BRIGHTNESS),
        bar(state, "Contrast", codes::CONTRAST),
        sharpness(state),
    ];
    if state.is_ktc {
        list.extend([
            slider(state, "Black equalizer", Slider { step: 5, ..plain(ktc::BLACK_EQUALIZER) }),
            pick(state, "Aspect ratio", ktc::ASPECT_RATIO, &[(0, "Full"), (1, "16:9"), (2, "4:3")])
                .map(Node::confirm_options),
            pick(
                state,
                "Colour space",
                ktc::COLOR_SPACE,
                &[(0, "Native"), (1, "sRGB"), (2, "DCI-P3")],
            ),
        ]);
    }
    list.push(group(
        "Black levels",
        [
            bar(state, "Red", codes::BLACK_RED),
            bar(state, "Green", codes::BLACK_GREEN),
            bar(state, "Blue", codes::BLACK_BLUE),
        ],
    ));
    list.push(group(
        "Presets",
        [
            preset(state, "Game", 90, 60),
            preset(state, "Movie", 50, 55),
            preset(state, "Night", 15, 45),
            Some(Node::action("Original", Action::RestoreOriginals)),
        ],
    ));
    list
}

fn colors(state: &State) -> Vec<Option<Node>> {
    let temperature = if state.is_ktc {
        let options = [(1, "Normal"), (2, "Warm"), (3, "Cool"), (4, "User")];
        pick(state, "Colour temperature", codes::COLOR_PRESET, &options)
    } else {
        let presets = named(&state.capabilities.color_presets, COLOR_PRESETS);
        pick(state, "Colour temperature", codes::COLOR_PRESET, &presets)
    };
    let mut list = vec![
        temperature,
        group(
            "User colour",
            [
                bar(state, "Red", codes::GAIN_RED),
                bar(state, "Green", codes::GAIN_GREEN),
                bar(state, "Blue", codes::GAIN_BLUE),
            ],
        ),
    ];
    if state.is_ktc {
        let gamma = [(0, "Off"), (1, "1.8"), (2, "2.0"), (3, "2.2"), (4, "2.4")];
        let blue = [(0, "Off"), (25, "25%"), (50, "50%"), (75, "75%"), (100, "100%")];
        list.push(pick(state, "Gamma", ktc::GAMMA, &gamma));
        list.push(pick(state, "Low blue light", ktc::LOW_BLUE_LIGHT, &blue));
    } else {
        list.push(bar(state, "Hue", codes::HUE));
    }
    list.push(six(state, "Saturation", codes::SATURATION));
    list.push(six(state, "Hue by colour", codes::HUE_BY_COLOR));
    list
}

fn gaming(state: &State) -> Vec<Option<Node>> {
    let crosshairs = [(0, "Off"), (1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5"), (6, "6")];
    let times =
        [(0, "Off"), (1, "15 min"), (2, "30 min"), (3, "45 min"), (4, "60 min"), (5, "90 min")];
    vec![
        pick(state, "FreeSync / G-Sync", ktc::FREESYNC, OFF_ON).map(Node::confirm_options),
        pick(state, "Overdrive", ktc::OVERDRIVE, OVERDRIVE),
        group(
            "Game assist",
            [
                pick(state, "Crosshair", ktc::CROSSHAIR, &crosshairs),
                pick(state, "FPS counter", ktc::FPS_COUNTER, OFF_ON),
                pick(state, "Game timer", ktc::GAME_TIMER, &times),
            ],
        ),
        info("Low input lag", "Use monitor button"),
        pick(state, "DCR", ktc::DCR, OFF_ON),
        info("MPRT", "Use monitor button"),
    ]
}

fn advanced(state: &State) -> Vec<Option<Node>> {
    let styles = [(0, "Orange"), (1, "Blue"), (2, "Red"), (3, "Green")];
    vec![
        pick(state, "HDR", ktc::HDR, OFF_ON).map(Node::confirm_options),
        info("DDC/CI", "On (needed here)"),
        pick(state, "OSD style", ktc::MENU_STYLE, &styles),
        info("Overclock", "Use monitor button"),
    ]
}

fn inputs(state: &State) -> Vec<Option<Node>> {
    let options = named(&state.capabilities.inputs, INPUTS);
    match pick(state, "Input", codes::INPUT, &options).map(|n| n.confirm_options().kind) {
        Some(Kind::Group(inputs)) => inputs.into_iter().map(Some).collect(),
        _ => Vec::new(),
    }
}

fn system(state: &State) -> Vec<Option<Node>> {
    let mut list = Vec::new();
    if state.is_ktc {
        let transparency = [(0, "0%"), (1, "20%"), (2, "40%"), (3, "60%"), (4, "80%"), (5, "100%")];
        list.extend([
            bar(state, "Volume", ktc::VOLUME),
            pick(state, "Sound", codes::MUTE, &[(0, "On"), (1, "Muted")]),
            pick(state, "Power light", ktc::POWER_LIGHT, &[(0, "Setting 0"), (1, "Setting 1")]),
            group(
                "Monitor's menu",
                [
                    slider(
                        state,
                        "Closes after (s)",
                        Slider { min: 5, ..plain(ktc::MENU_TIMEOUT) },
                    ),
                    pick(state, "Transparency", ktc::MENU_TRANSPARENCY, &transparency),
                    bar(state, "Left / right", codes::HUE),
                    bar(state, "Up / down", ktc::MENU_VERTICAL),
                ],
            ),
        ]);
    } else {
        list.push(bar(state, "Volume", codes::VOLUME));
        if state.value(codes::MUTE).is_some_and(|v| v.max == 2) {
            list.push(pick(state, "Sound", codes::MUTE, &[(2, "On"), (1, "Muted")]));
        }
    }
    if state.capabilities.power_modes.contains(&4) {
        let off = Action::Set { code: codes::POWER, value: 4 };
        list.push(Some(Node::action("Turn screen off", off).confirmed()));
    }
    let reset = |name, code| {
        let node = Node::action(name, Action::Reset(code)).confirmed();
        state.capabilities.supports(code).then_some(node)
    };
    list.push(group(
        "Reset",
        [reset("Reset colour", codes::RESET_COLOR), reset("Reset everything", codes::RESET_ALL)],
    ));
    list
}

fn plain(code: u8) -> Slider {
    Slider { code, step: 1, scale: 1, min: 0 }
}

fn slider(state: &State, name: &str, slider: Slider) -> Option<Node> {
    state.value(slider.code).filter(|value| value.max > 0)?;
    let mut node = Node::new(name, Kind::Slider(slider));
    node.code = Some(slider.code);
    Some(node)
}

fn bar(state: &State, name: &str, code: u8) -> Option<Node> {
    slider(state, name, plain(code))
}

/// KTC's own menu shows its 11 sharpness levels as 0 to 100.
fn sharpness(state: &State) -> Option<Node> {
    let max = state.value(codes::SHARPNESS)?.max;
    let scale = if state.is_ktc && max == 10 { 10 } else { 1 };
    slider(state, "Sharpness", Slider { scale, ..plain(codes::SHARPNESS) })
}

fn six(state: &State, name: &str, first: u8) -> Option<Node> {
    group(name, SIX_COLORS.iter().zip(first..).map(|(color, code)| bar(state, color, code)))
}

fn pick(state: &State, name: &str, code: u8, options: &[(i32, impl AsRef<str>)]) -> Option<Node> {
    // Some monitors put unrelated data in the high byte.
    let current = state.value(code)?.current & 0xFF;
    if options.len() < 2 {
        return None;
    }
    let options = options.iter().map(|(value, label)| {
        let is_current = *value == current;
        let change = (!is_current).then_some(Action::Set { code, value: *value });
        let mut node = Node::new(label.as_ref(), Kind::Do(change.into_iter().collect()));
        node.is_current = is_current;
        node
    });
    let mut node = Node::new(name, Kind::Group(options.collect()));
    node.code = Some(code);
    Some(node)
}

fn group(name: &str, entries: impl IntoIterator<Item = Option<Node>>) -> Option<Node> {
    let entries: Vec<Node> = entries.into_iter().flatten().collect();
    (!entries.is_empty()).then(|| Node::new(name, Kind::Group(entries)))
}

fn info(name: &str, text: &str) -> Option<Node> {
    Some(Node::new(name, Kind::Group(vec![Node::new(text, Kind::Info)])))
}

fn preset(state: &State, name: &str, brightness: i32, contrast: i32) -> Option<Node> {
    let percentages = [(codes::BRIGHTNESS, brightness), (codes::CONTRAST, contrast)];
    let changes = percentages.into_iter().filter_map(|(code, percent)| {
        let max = state.value(code)?.max;
        (max > 0).then_some(Action::Set { code, value: max * percent / 100 })
    });
    Some(Node::new(name, Kind::Do(changes.collect())))
}

fn named(values: &[i32], names: Options) -> Vec<(i32, String)> {
    let name = |value| label(names, value).map_or(format!("Option {value:02X}"), str::to_owned);
    values.iter().map(|&value| (value, name(value))).collect()
}

fn label(names: Options, value: i32) -> Option<&'static str> {
    names.iter().find(|name| name.0 == value).map(|name| name.1)
}

/// A setting the user added, written as `Name` or `Name: first option, second option`.
fn learned(state: &State, code: u8, spec: &str) -> Option<Node> {
    let max = state.value(code)?.max;
    let (name, labels) = match spec.split_once(':') {
        Some((name, labels)) => (name.trim(), labels.split(',').map(str::trim).collect()),
        None => (spec, Vec::new()),
    };
    if labels.is_empty() && max > 10 {
        return bar(state, name, code);
    }
    let last = if labels.is_empty() { max } else { max.min(labels.len() as i32 - 1) };
    let options: Vec<(i32, String)> = (0..=last)
        .map(|v| (v, labels.get(v as usize).map_or(v.to_string(), |l| (*l).to_owned())))
        .collect();
    pick(state, name, code, &options)
}

/// One large button in the quick menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tile {
    Menu,
    Choice { name: &'static str, code: u8, label: String },
    Slider { name: &'static str, slider: Slider, value: i32 },
}

impl Tile {
    pub fn code(&self) -> Option<u8> {
        match self {
            Self::Menu => None,
            Self::Choice { code, .. } => Some(*code),
            Self::Slider { slider, .. } => Some(slider.code),
        }
    }
}

pub fn tiles(state: &State) -> Vec<Tile> {
    let choice = |name, code, names| {
        let value = state.value(code)?.current & 0xFF;
        let label = label(names, value).map_or(value.to_string(), str::to_owned);
        Some(Tile::Choice { name, code, label })
    };
    let slider = |name, slider: Slider| {
        let value = state.value(slider.code)?.current;
        Some(Tile::Slider { name, slider, value })
    };
    let last = if state.is_ktc {
        slider("Black eQ", Slider { step: 5, ..plain(ktc::BLACK_EQUALIZER) })
    } else {
        slider("Contrast", plain(codes::CONTRAST))
    };
    let modes = if state.is_ktc { KTC_MODES } else { STANDARD_MODES };
    [
        Some(Tile::Menu),
        choice("Mode", codes::PICTURE_MODE, modes),
        choice("Overdrive", ktc::OVERDRIVE, OVERDRIVE),
        slider("Brightness", plain(codes::BRIGHTNESS)),
        last,
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn mode_name(state: &State) -> Option<String> {
    let value = state.value(codes::PICTURE_MODE)?.current & 0xFF;
    let names = if state.is_ktc { KTC_MODES } else { STANDARD_MODES };
    Some(label(names, value).map_or(value.to_string(), str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ddc::protocol::Value;

    fn with_learned(spec: &str, current: i32, max: i32) -> State {
        let mut state = State::new(true);
        state.values[0xE5] = Some(Value { current, max });
        state.learned = vec![(0xE5, spec.to_owned())];
        state
    }

    fn find(state: &State, tab_index: usize, name: &str) -> Option<Node> {
        tab(state, tab_index).into_iter().find(|node| node.name == name)
    }

    #[test]
    fn learned_settings_go_where_the_user_put_them() {
        let state = with_learned("Display|Glow: Off, Low, High", 1, 5);
        assert!(find(&state, 1, "Glow").is_none());
        let glow = find(&state, 0, "Glow").unwrap();
        let options = glow.choices().unwrap();
        let names: Vec<_> = options.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, ["Off", "Low", "High"]);
        assert!(options[1].is_current);
    }

    #[test]
    fn learned_settings_without_options_still_work() {
        assert!(find(&with_learned("Strength", 1, 100), 2, "Strength").unwrap().slider().is_some());
        let few = find(&with_learned("Level", 1, 3), 2, "Level").unwrap();
        assert_eq!(few.choices().unwrap().len(), 4);
    }

    #[test]
    fn ktc_overdrive_counts_from_one() {
        let mut state = State::new(true);
        state.values[0xE0] = Some(Value { current: 3, max: 6 });
        let tile = tiles(&state).into_iter().find(|tile| tile.code() == Some(0xE0));
        assert!(matches!(tile, Some(Tile::Choice { label, .. }) if label == "Advanced"));
    }
}
