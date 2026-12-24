//! Moving around the menu. Arrows and Enter work like the joystick on the monitor.

use super::tree::{self, Action, Kind, Node, Slider, Tile};
use crate::monitor::State;

pub const COLUMNS: usize = 4;
const MAX_DIGITS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Enter,
    Escape,
    Back,
    Tab,
    Digit(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ignored,
    Hide,
    Handled(Vec<Action>),
}

#[derive(Clone, Debug)]
pub struct Nav {
    /// The small menu with large buttons, instead of the full one.
    pub is_quick: bool,
    pub tile: usize,
    /// The selected row of each column.
    pub selected: [usize; COLUMNS],
    /// The column in use. One past the last column when a slider is.
    pub depth: usize,
    /// The entry that was chosen once and needs a second press.
    pub armed: Option<String>,
    /// Digits typed so far for the slider in use.
    pub typed: String,
}

impl Default for Nav {
    fn default() -> Self {
        Self {
            is_quick: true,
            tile: 0,
            selected: [0; COLUMNS],
            depth: 0,
            armed: None,
            typed: String::new(),
        }
    }
}

impl Nav {
    /// The visible columns: those up to the one in use, and a preview of what comes next.
    /// Also moves the selection back in range if entries disappeared.
    pub fn columns(&mut self, state: &State) -> Vec<Vec<Node>> {
        let mut columns = vec![tree::build(state)];
        for level in 0..=self.depth.min(COLUMNS - 2) {
            let column = &columns[level];
            self.selected[level] = self.selected[level].min(column.len() - 1);
            match &column[self.selected[level]].kind {
                Kind::Group(nodes) if !nodes.is_empty() => columns.push(nodes.clone()),
                _ => break,
            }
        }
        let last = columns.len() - 1;
        if self.depth > last && self.slider_in_use(&columns).is_none() {
            self.depth = last;
        }
        if self.depth <= last {
            let row = &mut self.selected[self.depth];
            *row = (*row).min(columns[self.depth].len() - 1);
        }
        columns
    }

    /// The slider shown to the right of the last column.
    pub fn shown_slider(&self, columns: &[Vec<Node>]) -> Option<Slider> {
        let last = columns.len() - 1;
        (last <= self.depth && last + 1 < COLUMNS)
            .then(|| columns[last][self.selected[last]].slider())
            .flatten()
    }

    /// The slider the arrow keys adjust now.
    pub fn slider_in_use(&self, columns: &[Vec<Node>]) -> Option<Slider> {
        (self.depth == columns.len()).then(|| self.shown_slider(columns)).flatten()
    }

    /// Chooses the selected entry.
    pub fn enter(&mut self, state: &State) -> Vec<Action> {
        let columns = self.columns(state);
        if self.slider_in_use(&columns).is_some() {
            self.depth -= 1;
            return Vec::new();
        }
        let node = &columns[self.depth][self.selected[self.depth]];
        match &node.kind {
            Kind::Info => {}
            Kind::Slider(_) => {
                self.depth += 1;
                self.armed = None;
            }
            Kind::Group(_) => {
                if let Some(choices) = node.choices() {
                    self.depth += 1;
                    self.selected[self.depth] =
                        choices.iter().position(|n| n.is_current).unwrap_or(0);
                    self.armed = None;
                }
            }
            Kind::Do(_) if node.confirm && self.armed.as_ref() != Some(&node.name) => {
                self.armed = Some(node.name.clone());
            }
            Kind::Do(actions) => {
                self.armed = None;
                return actions.clone();
            }
        }
        Vec::new()
    }

    /// Goes back one column, or to the quick menu.
    pub fn back(&mut self) {
        self.armed = None;
        self.typed.clear();
        if self.depth > 0 {
            self.depth -= 1;
        } else {
            self.is_quick = true;
        }
    }

    pub fn click_row(&mut self, column: usize, row: usize, state: &State) -> Vec<Action> {
        let columns = self.columns(state);
        let Some(node) = columns.get(column).and_then(|c| c.get(row)) else {
            return Vec::new();
        };
        if self.armed.as_ref() != Some(&node.name) {
            self.armed = None;
        }
        self.typed.clear();
        self.depth = column;
        self.selected[column] = row;
        self.enter(state)
    }

    /// Opens a quick menu tile in the full menu.
    pub fn open_tile(&mut self, index: usize, state: &State) {
        let Some(tile) = tree::tiles(state).into_iter().nth(index) else {
            return;
        };
        *self = Self { is_quick: false, tile: index, ..Self::default() };
        let Some(code) = tile.code() else {
            return;
        };
        for (tab, node) in tree::build(state).iter().enumerate() {
            let entries = node.choices().unwrap_or_default();
            if let Some(row) = entries.iter().position(|entry| entry.code == Some(code)) {
                self.selected[0] = tab;
                self.selected[1] = row;
                self.depth = 1;
                self.enter(state);
                return;
            }
        }
    }

    /// Moves the selection onto the slider that is showing.
    pub fn use_slider(&mut self, state: &State) -> Option<Slider> {
        let columns = self.columns(state);
        let slider = self.shown_slider(&columns)?;
        self.depth = columns.len();
        Some(slider)
    }

    /// Moves a slider by a number of shown units, but at least one step.
    pub fn nudge(&mut self, slider: Slider, by: i32, state: &State) -> Vec<Action> {
        self.typed.clear();
        let Some(value) = state.value(slider.code) else {
            return Vec::new();
        };
        let steps = (by.abs() / slider.scale / slider.step).max(1);
        change(slider, value.current + steps * slider.step * by.signum(), state)
    }

    pub fn key(&mut self, key: Key, state: &State) -> Outcome {
        match key {
            Key::Tab => {
                self.depth = 0;
                Outcome::Handled(vec![Action::NextMonitor])
            }
            _ if self.is_quick => self.quick_key(key, state),
            Key::Escape if self.depth == 0 => Outcome::Hide,
            Key::Digit(digit) => self.type_digit(digit, state),
            _ => self.full_key(key, state),
        }
    }

    fn quick_key(&mut self, key: Key, state: &State) -> Outcome {
        let tiles = tree::tiles(state);
        self.tile = self.tile.min(tiles.len() - 1);
        match key {
            Key::Escape => return Outcome::Hide,
            Key::Left => self.tile = (self.tile + tiles.len() - 1) % tiles.len(),
            Key::Right => self.tile = (self.tile + 1) % tiles.len(),
            Key::Enter => self.open_tile(self.tile, state),
            _ => match (&tiles[self.tile], adjustment(key)) {
                (Tile::Slider { slider, .. }, Some(by)) => {
                    return Outcome::Handled(self.nudge(*slider, by, state));
                }
                _ => return Outcome::Ignored,
            },
        }
        Outcome::Handled(Vec::new())
    }

    fn type_digit(&mut self, digit: u8, state: &State) -> Outcome {
        // Typing on a slider's row jumps into it.
        if self.use_slider(state).is_none() {
            return Outcome::Ignored;
        }
        if self.typed.len() < MAX_DIGITS {
            self.typed.push(char::from(b'0' + digit));
        }
        Outcome::Handled(Vec::new())
    }

    fn full_key(&mut self, key: Key, state: &State) -> Outcome {
        let columns = self.columns(state);
        let slider = self.slider_in_use(&columns);
        if !self.typed.is_empty() {
            match (key, slider) {
                (Key::Enter | Key::Right, Some(slider)) => {
                    let typed = std::mem::take(&mut self.typed).parse().unwrap_or(0);
                    let units = f64::from(typed) / f64::from(slider.scale);
                    return Outcome::Handled(change(slider, units.round() as i32, state));
                }
                (Key::Back, _) => {
                    self.typed.pop();
                    return Outcome::Handled(Vec::new());
                }
                (Key::Escape, _) => {
                    self.typed.clear();
                    return Outcome::Handled(Vec::new());
                }
                _ => {}
            }
        }
        let mut actions = Vec::new();
        match (key, slider, adjustment(key)) {
            (_, Some(slider), Some(by)) => actions = self.nudge(slider, by, state),
            (_, None, Some(by)) => {
                let (row, count) = (self.selected[self.depth], columns[self.depth].len());
                self.selected[self.depth] = match by {
                    1 => (row + count - 1) % count,
                    -1 => (row + 1) % count,
                    _ if by > 0 => 0,
                    _ => count - 1,
                };
                self.armed = None;
            }
            (Key::Enter, ..) => actions = self.enter(state),
            (Key::Right, None, _) => {
                if !matches!(columns[self.depth][self.selected[self.depth]].kind, Kind::Do(_)) {
                    self.enter(state);
                }
            }
            (Key::Left | Key::Escape | Key::Back, ..) => self.back(),
            _ => return Outcome::Ignored,
        }
        Outcome::Handled(actions)
    }
}

fn adjustment(key: Key) -> Option<i32> {
    match key {
        Key::Up => Some(1),
        Key::Down => Some(-1),
        Key::PageUp => Some(10),
        Key::PageDown => Some(-10),
        _ => None,
    }
}

/// Sets a slider to the nearest value the monitor keeps.
pub fn change(slider: Slider, wanted: i32, state: &State) -> Vec<Action> {
    let Some(now) = state.value(slider.code) else {
        return Vec::new();
    };
    let value = slider.snap(wanted, now.max);
    if value == now.current { Vec::new() } else { vec![Action::Set { code: slider.code, value }] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ddc::protocol::Value, monitor::Stage};

    /// An H25X7 with its usual settings.
    fn h25x7() -> State {
        let mut state = State::new(true);
        state.stage = Stage::Full;
        for (code, current, max) in [
            (0x10, 50, 100),
            (0x12, 50, 100),
            (0x14, 4, 4),
            (0x2E, 50, 100),
            (0x87, 5, 10),
            (0xCF, 0, 1),
            (0xDC, 1, 7),
            (0xE0, 3, 6),
        ] {
            state.values[code] = Some(Value { current, max });
        }
        state
    }

    /// Presses keys as the app would, applying every change to the pretend monitor.
    fn press(nav: &mut Nav, state: &mut State, keys: &[Key]) -> Vec<(u8, i32)> {
        let mut sent = Vec::new();
        for &key in keys {
            let Outcome::Handled(actions) = nav.key(key, state) else {
                continue;
            };
            for action in actions {
                if let Action::Set { code, value } = action {
                    state.values[usize::from(code)].as_mut().unwrap().current = value;
                    sent.push((code, value));
                }
            }
        }
        sent
    }

    #[test]
    fn overdrive_opens_on_the_current_option() {
        let (mut nav, mut state) = (Nav::default(), h25x7());
        press(&mut nav, &mut state, &[Key::Right, Key::Right, Key::Enter]);
        assert_eq!((nav.selected[0], nav.depth), (2, 2));
        let columns = nav.columns(&state);
        assert_eq!(columns[2][nav.selected[2]].name, "Advanced");
        let sent = press(&mut nav, &mut state, &[Key::Down, Key::Enter]);
        assert_eq!(sent, [(0xE0, 4)]);
    }

    #[test]
    fn typing_sets_an_exact_value() {
        let (mut nav, mut state) = (Nav::default(), h25x7());
        let keys = [Key::Enter, Key::Right, Key::Down, Key::Digit(7), Key::Digit(3), Key::Enter];
        assert_eq!(press(&mut nav, &mut state, &keys), [(0x10, 73)]);
        let keys = [Key::Digit(9), Key::Digit(9), Key::Digit(9), Key::Digit(9), Key::Enter];
        assert_eq!(press(&mut nav, &mut state, &keys), [(0x10, 100)], "limited to the maximum");
    }

    #[test]
    fn coarse_settings_move_by_what_the_monitor_keeps() {
        let (mut nav, state) = (Nav::default(), h25x7());
        let equalizer = Slider { code: 0x2E, step: 5, scale: 1, min: 0 };
        let set = |code, value| vec![Action::Set { code, value }];
        assert_eq!(nav.nudge(equalizer, 1, &state), set(0x2E, 55));
        assert_eq!(nav.nudge(equalizer, -10, &state), set(0x2E, 40));
        assert_eq!(change(equalizer, 58, &state), set(0x2E, 60));
        let sharpness = Slider { code: 0x87, step: 1, scale: 10, min: 0 };
        assert_eq!(nav.nudge(sharpness, 1, &state), set(0x87, 6));
    }

    #[test]
    fn risky_changes_need_a_second_press() {
        let (mut nav, mut state) = (Nav { is_quick: false, ..Nav::default() }, h25x7());
        let open = [Key::Down, Key::Down, Key::Enter, Key::Enter, Key::Down, Key::Enter];
        assert_eq!(press(&mut nav, &mut state, &open), []);
        assert_eq!(nav.armed.as_deref(), Some("On"));
        assert_eq!(press(&mut nav, &mut state, &[Key::Enter]), [(0xCF, 1)]);
    }

    #[test]
    fn information_cannot_be_entered() {
        let (mut nav, mut state) = (Nav { is_quick: false, ..Nav::default() }, h25x7());
        nav.selected[0] = 3;
        let names: Vec<_> = nav.columns(&state)[1].iter().map(|node| node.name.clone()).collect();
        nav.selected[1] = names.iter().position(|name| name == "Overclock").unwrap();
        nav.depth = 1;
        press(&mut nav, &mut state, &[Key::Enter, Key::Right]);
        assert_eq!(nav.depth, 1);
    }

    #[test]
    fn any_keys_are_safe_on_any_monitor() {
        let keys = [
            Key::Up,
            Key::Down,
            Key::Left,
            Key::Right,
            Key::PageUp,
            Key::PageDown,
            Key::Enter,
            Key::Escape,
            Key::Back,
            Key::Tab,
            Key::Digit(0),
            Key::Digit(9),
        ];
        let mut generic = State::new(false);
        generic.values[0x10] = Some(Value { current: 0, max: 0 });
        for mut state in [h25x7(), generic] {
            let (mut nav, mut seed) = (Nav::default(), 1u32);
            for _ in 0..20_000 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let key = keys[(seed >> 16) as usize % keys.len()];
                for (code, value) in press(&mut nav, &mut state, &[key]) {
                    let max = state.values[usize::from(code)].unwrap().max;
                    assert!((0..=max).contains(&value), "{code:02X} = {value}");
                }
                let columns = nav.columns(&state);
                assert!(nav.depth <= columns.len());
            }
        }
    }
}
