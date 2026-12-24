//! Draws the menu, and remembers where everything is so that clicks can be matched to it.

use std::time::Instant;

use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

use super::{
    canvas::{Align, Canvas, Color, Face, Rect},
    motion::Glide,
};
use crate::{
    ddc::codes,
    menu::{
        nav::{COLUMNS, Nav},
        tree::{self, Node, Slider, Tile},
    },
    monitor::{Stage, State, Teach},
};

const INK: Color = Color(0xFF17_181B);
const DIM: Color = Color(0xFF56_5B64);
const WHITE: Color = Color(0xFFFF_FFFF);
const ACCENT: Color = Color(0xFFC4_00CC);
const ACCENT_TINT: Color = Color(0x26C4_00CC);
const LINE: Color = Color(0x1F00_0000);
const GROOVE: Color = Color(0x2600_0000);
const HOVER: Color = Color(0x1700_0000);
/// See-through, so the blurred desktop shows behind the menu.
const PANEL: Color = Color(0xB3FF_FFFF);
const STRIP: Color = Color(0x73FF_FFFF);
const FIELD: Color = Color(0xD9FF_FFFF);

const HEADER: f32 = 39.0;
const FOOTER: f32 = 47.0;
const QUICK_BODY: f32 = 118.0;
const FULL_BODY: f32 = 338.0;
const MESSAGE_BODY: f32 = 88.0;
const NOTE_HEIGHT: f32 = 30.0;
const TEACH_ROW: f32 = 36.0;

const TILE: (f32, f32) = (112.0, 88.0);
const TILE_PITCH: f32 = 116.0;
const COLUMN_WIDTHS: [f32; COLUMNS] = [152.0, 176.0, 164.0, 164.0];
const COLUMN_TOP: f32 = HEADER + 10.0;
const COLUMN_HEIGHT: f32 = 318.0;
const ROW_HEIGHT: f32 = 29.3;
const TRACK_TOP: f32 = COLUMN_TOP + 62.0;
const TRACK_HEIGHT: f32 = 238.0;
const THUMB: f32 = 20.0;
const RADIUS: f32 = 7.0;

/// Something that can be clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Tile(usize),
    Row { column: usize, row: usize },
    Back,
    Confirm,
    Close,
    Refresh,
    NextMonitor,
    Less,
    More,
    Number,
    Track,
    TeachCompare,
    TeachStop,
    TeachAgain,
    TeachField(u8),
    TeachAdd(u8),
}

/// Everything there is to draw.
pub struct Scene<'a> {
    pub monitor: Option<(&'a str, u32, &'a State)>,
    pub monitor_count: usize,
    pub nav: &'a Nav,
    pub columns: &'a [Vec<Node>],
    pub note: Option<&'a str>,
    pub icon: HICON,
    /// Names being typed for newly found settings.
    pub fields: &'a [(u8, String)],
    pub focused_field: Option<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Body {
    Message,
    Quick,
    Full,
}

impl Scene<'_> {
    fn body(&self) -> Body {
        match self.monitor {
            Some((_, _, state)) if state.stage != Stage::Reading && state.answers() => {
                if self.nav.is_quick { Body::Quick } else { Body::Full }
            }
            _ => Body::Message,
        }
    }

    fn teach_height(&self) -> f32 {
        let Some((_, _, state)) = self.monitor else {
            return 0.0;
        };
        match state.teach {
            Teach::Off => 0.0,
            Teach::ReadingBefore | Teach::ReadingAfter => 32.0,
            Teach::WaitingForUser => 70.0,
            Teach::Done => 70.0 + new_settings(state).count() as f32 * TEACH_ROW,
        }
    }

    pub fn size(&self) -> (f32, f32) {
        let (width, height) = match (self.body(), self.monitor) {
            (Body::Quick, Some((_, _, state))) => {
                let tiles = tree::tiles(state).len() as f32;
                ((28.0 + tiles * TILE_PITCH).max(480.0), QUICK_BODY)
            }
            (Body::Full, _) => (COLUMN_WIDTHS.iter().sum::<f32>() + 24.0, FULL_BODY),
            _ => (516.0, MESSAGE_BODY),
        };
        let teach = self.teach_height();
        let width = if teach > 0.0 { width.max(656.0) } else { width };
        let note = if self.note.is_some() { NOTE_HEIGHT } else { 0.0 };
        (width, HEADER + height + teach + note + FOOTER)
    }
}

/// Changed settings that are not in the menu yet.
pub fn new_settings(state: &State) -> impl Iterator<Item = u8> + '_ {
    let known = codes::to_read(state.is_ktc);
    let is_new = move |code: &u8| {
        !known.contains(code) && state.learned.iter().all(|learned| learned.0 != *code)
    };
    state.changes.iter().map(|change| change.0).filter(is_new)
}

/// The slider value for a height inside the window.
pub fn track_value(y: f32, slider: Slider, max: i32) -> i32 {
    let travel = TRACK_HEIGHT - THUMB;
    let part = (1.0 - (y - TRACK_TOP - THUMB / 2.0) / travel).clamp(0.0, 1.0);
    slider.min + (part * (max - slider.min) as f32).round() as i32
}

/// The box behind a selected entry, which glides when the selection moves.
#[derive(Clone, Copy)]
struct Marker {
    x: Glide,
    y: Glide,
}

/// What a column was showing, to notice when it changes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ColumnId {
    path: [usize; COLUMNS],
    has_slider: bool,
}

struct Hover {
    target: Target,
    strength: Glide,
}

/// Draws scenes and remembers what is needed to animate between them.
pub struct View {
    hits: Vec<(Rect, Target)>,
    pub hovered: Option<Target>,
    hovers: Vec<Hover>,
    markers: [Option<Marker>; COLUMNS + 1],
    columns: [Option<(ColumnId, Instant)>; COLUMNS],
    scroll: [f32; COLUMNS],
    scrolled_to: [Option<usize>; COLUMNS],
    body: Option<(Body, Instant)>,
    slider: Option<(u8, Glide)>,
    /// Off when Windows' "Animation effects" setting is off.
    pub animate: bool,
    pub is_dragging: bool,
    now: Instant,
    moving: bool,
}

impl View {
    pub fn new() -> Self {
        Self {
            hits: Vec::new(),
            hovered: None,
            hovers: Vec::new(),
            markers: [None; COLUMNS + 1],
            columns: [None; COLUMNS],
            scroll: [0.0; COLUMNS],
            scrolled_to: [None; COLUMNS],
            body: None,
            slider: None,
            animate: true,
            is_dragging: false,
            now: Instant::now(),
            moving: false,
        }
    }

    /// Whether another frame is needed.
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Target> {
        self.hits.iter().rev().find(|(area, _)| area.contains(x, y)).map(|hit| hit.1)
    }

    /// The column at a position, for scrolling.
    pub fn column_at(x: f32) -> Option<usize> {
        let mut right = 12.0;
        COLUMN_WIDTHS.iter().position(|width| {
            right += width;
            x < right
        })
    }

    pub fn scroll(&mut self, column: usize, by: f32) {
        self.scroll[column] += by; // limited while drawing
    }

    fn ms(&self, ms: u64) -> u64 {
        if self.animate { ms } else { 0 }
    }

    /// The current value of a movement, noting whether it needs more frames.
    fn step(&mut self, glide: Glide) -> f32 {
        self.moving |= glide.is_moving(self.now);
        glide.at(self.now)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, scene: &Scene, now: Instant) {
        self.now = now;
        self.moving = false;
        self.hits.clear();
        let (width, height) = scene.size();
        canvas.fill(Rect::new(0.0, 0.0, width, height), 0.0, PANEL);
        self.header(canvas, scene, width);

        let body = scene.body();
        if self.body.is_none_or(|(shown, _)| shown != body) {
            self.body = Some((body, now));
            self.columns = [None; COLUMNS];
            self.markers = [None; COLUMNS + 1];
            self.scrolled_to = [None; COLUMNS];
        }
        let since = self.body.map_or(now, |(_, since)| since);
        let fade = Glide::new(0.0, 1.0, since, self.ms(200));
        let rise = Glide::new(10.0, 0.0, since, self.ms(240));
        let outer = canvas.opacity;
        canvas.opacity *= self.step(fade);
        canvas.offset.1 = self.step(rise);
        let mut y = HEADER;
        match (body, scene.monitor) {
            (Body::Quick, Some((_, _, state))) => {
                self.quick(canvas, scene, state);
                y += QUICK_BODY;
            }
            (Body::Full, Some((_, _, state))) => {
                self.full(canvas, scene, state);
                y += FULL_BODY;
            }
            _ => {
                let is_reading = scene.monitor.is_some_and(|m| m.2.stage == Stage::Reading);
                let lines = match (scene.monitor, is_reading) {
                    (None, _) => ["No monitor found.", ""],
                    (_, true) => ["Reading settings...", ""],
                    _ => [
                        "This monitor isn't answering.",
                        "Turn on DDC/CI in its own menu, then choose Refresh.",
                    ],
                };
                label(canvas, lines[0], 18.0, y + 34.0, INK);
                label(canvas, lines[1], 18.0, y + 54.0, INK);
                y += MESSAGE_BODY;
            }
        }
        canvas.offset.1 = 0.0;
        canvas.opacity = outer;

        if let Some((_, _, state)) = scene.monitor {
            self.teach(canvas, scene, state, y);
            y += scene.teach_height();
        }
        if let Some(note) = scene.note {
            let note = canvas.fit(note, width - 36.0, 12.0, Face::Regular);
            canvas.text(&note, (18.0, y + 12.0), (12.0, Face::Regular), Align::Left, DIM);
        }
        self.footer(canvas, scene, body, height - FOOTER, width);
        let (now, hovered) = (self.now, self.hovered);
        self.hovers.retain(|h| Some(h.target) == hovered || h.strength.at(now) > 0.0);
    }

    fn header(&mut self, canvas: &mut Canvas, scene: &Scene, width: f32) {
        let middle = (HEADER - 1.0) / 2.0;
        canvas.fill(Rect::new(0.0, 0.0, width, HEADER - 1.0), 0.0, STRIP);
        canvas.fill(Rect::new(0.0, HEADER - 1.0, width, 1.0), 0.0, LINE);
        canvas.icon(scene.icon, 18.0, middle - 10.0, 20.0);
        let title = (14.0, Face::Semibold);
        let mut x = 49.0;
        x += canvas.text("KTC Display", (x, middle), title, Align::Left, INK) + 14.0;
        let Some((name, refresh_rate, state)) = scene.monitor else {
            return;
        };
        let mode = tree::mode_name(state);
        let subtitle = mode.map_or(name.to_owned(), |mode| format!("Mode : {mode}"));
        label(canvas, &subtitle, x, middle, DIM);

        let mut right = width - 18.0;
        let style = (13.0, Face::Regular);
        if refresh_rate > 0 {
            let text = format!("{refresh_rate} Hz");
            right -= canvas.text(&text, (right, middle), style, Align::Right, INK) + 14.0;
        }
        if scene.monitor_count > 1 {
            let text = format!("{name}  (Tab)");
            let text_width = canvas.measure(&text, 12.0, Face::Regular);
            let area = Rect::new(right - text_width - 8.0, 6.0, text_width + 16.0, 26.0);
            self.button(canvas, area, Target::NextMonitor);
            canvas.text(&text, (right, middle), (12.0, Face::Regular), Align::Right, DIM);
        }
    }

    fn footer(&mut self, canvas: &mut Canvas, scene: &Scene, body: Body, y: f32, width: f32) {
        canvas.fill(Rect::new(0.0, y, width, 1.0), 0.0, LINE);
        canvas.fill(Rect::new(0.0, y + 1.0, width, FOOTER - 1.0), 0.0, STRIP);
        let is_adjusting = scene.nav.depth >= scene.columns.len();
        let hints = match body {
            Body::Message => {
                vec![("Esc", "Close", Some(Target::Close)), ("", "Refresh", Some(Target::Refresh))]
            }
            Body::Quick => vec![
                ("Esc", "Close", Some(Target::Close)),
                ("\u{2194}", "Move", None),
                ("\u{21B5}", "Confirm", Some(Target::Confirm)),
            ],
            Body::Full => vec![
                (
                    "\u{2190}",
                    if scene.nav.depth == 0 { "Quick menu" } else { "Back" },
                    Some(Target::Back),
                ),
                ("\u{2195}", if is_adjusting { "Adjust" } else { "Move" }, None),
                ("\u{2192}", "Confirm", Some(Target::Confirm)),
            ],
        };
        let middle = y + 1.0 + (FOOTER - 1.0) / 2.0;
        let mut x = 18.0;
        for (key, text, target) in hints {
            let face = if key == "Esc" { Face::Regular } else { Face::Symbol };
            let key_width =
                if key.is_empty() { 0.0 } else { canvas.measure(key, 12.0, face) + 10.0 };
            let text_width = canvas.measure(text, 12.0, Face::Regular);
            let area = Rect::new(x, middle - 14.0, key_width + text_width + 20.0, 28.0);
            if let Some(target) = target {
                self.button(canvas, area, target);
            }
            canvas.text(key, (x + 10.0, middle), (12.0, face), Align::Left, INK);
            let position = (x + 10.0 + key_width, middle);
            canvas.text(text, position, (12.0, Face::Regular), Align::Left, INK);
            x += area.w + 26.0;
        }
    }

    fn quick(&mut self, canvas: &mut Canvas, scene: &Scene, state: &State) {
        let tiles = tree::tiles(state);
        let selected = scene.nav.tile.min(tiles.len() - 1);
        let place = |index: usize| {
            Rect::new(16.0 + index as f32 * TILE_PITCH, HEADER + 15.0, TILE.0, TILE.1)
        };
        self.marker(canvas, COLUMNS, place(selected), (0.0, 0.0), ACCENT);
        for (index, tile) in tiles.iter().enumerate() {
            let area = place(index);
            self.button(canvas, area, Target::Tile(index));
            let (ink, dim) = if index == selected { (WHITE, WHITE) } else { (INK, DIM) };
            let (name, value, style) = match tile {
                Tile::Menu => ("Menu", String::new(), (14.0, Face::Regular)),
                Tile::Choice { name, label, .. } => (*name, label.clone(), (14.0, Face::Regular)),
                Tile::Slider { name, value, slider } => {
                    (*name, format!("{:02}", value * slider.scale), (30.0, Face::Light))
                }
            };
            let middle = area.x + area.w / 2.0;
            let name_style = (12.0, Face::Regular);
            canvas.text(name, (middle, area.y + 18.0), name_style, Align::Center, dim);
            if *tile == Tile::Menu {
                for line in [-8.0, 0.0, 8.0] {
                    let y = area.y + 52.0 + line;
                    canvas.fill(Rect::new(middle - 10.0, y - 1.0, 20.0, 2.0), 1.0, ink);
                }
            }
            canvas.text(&value, (middle, area.y + 52.0), style, Align::Center, ink);
        }
    }

    fn full(&mut self, canvas: &mut Canvas, scene: &Scene, state: &State) {
        let slider = scene.nav.shown_slider(scene.columns);
        let mut x = 12.0;
        for (column, width) in COLUMN_WIDTHS.into_iter().enumerate() {
            if column > 0 {
                canvas.fill(Rect::new(x, COLUMN_TOP, 1.0, COLUMN_HEIGHT), 0.0, LINE);
            }
            let slider_here = slider.filter(|_| column == scene.columns.len());
            let area = Rect::new(x + 6.0, COLUMN_TOP, width - 12.0, COLUMN_HEIGHT);
            x += width;
            if column >= scene.columns.len() && slider_here.is_none() {
                self.columns[column] = None;
                self.markers[column] = None;
                continue;
            }

            // New contents slide in from the right.
            let mut path = [usize::MAX; COLUMNS];
            path[..column].copy_from_slice(&scene.nav.selected[..column]);
            let id = ColumnId { path, has_slider: slider_here.is_some() };
            if self.columns[column].is_none_or(|(shown, _)| shown != id) {
                self.columns[column] = Some((id, self.now));
                self.markers[column] = None;
                self.scroll[column] = 0.0;
                self.scrolled_to[column] = None;
                self.slider = None;
            }
            let (outer_opacity, outer_offset) = (canvas.opacity, canvas.offset);
            if let (1.., Some((_, since))) = (column, self.columns[column]) {
                let fade = Glide::new(0.0, 1.0, since, self.ms(200));
                let slide = Glide::new(16.0, 0.0, since, self.ms(240));
                canvas.opacity *= self.step(fade);
                canvas.offset.0 += self.step(slide);
            }
            match slider_here {
                Some(slider) => self.slider_column(canvas, scene, state, slider, area),
                None => self.list_column(canvas, scene, column, area),
            }
            (canvas.opacity, canvas.offset) = (outer_opacity, outer_offset);
        }
    }

    fn list_column(&mut self, canvas: &mut Canvas, scene: &Scene, column: usize, area: Rect) {
        let (nodes, nav) = (&scene.columns[column], scene.nav);
        let selected = (column <= nav.depth).then_some(nav.selected[column]);
        let in_use = column == nav.depth;

        // Keep the selected entry in sight when it changes; otherwise leave scrolling to the mouse.
        if let Some(row) = selected
            && self.scrolled_to[column] != selected
        {
            self.scrolled_to[column] = selected;
            let top = row as f32 * ROW_HEIGHT;
            let lowest = top + ROW_HEIGHT - area.h;
            self.scroll[column] = self.scroll[column].clamp(lowest.min(top), top);
        }
        let overflow = (nodes.len() as f32 * ROW_HEIGHT - area.h).max(0.0);
        self.scroll[column] = self.scroll[column].clamp(0.0, overflow);
        let scroll = self.scroll[column];

        let previous = canvas.set_clip(Rect { x: 0.0, w: 1e4, ..area });
        let place = |row: usize| {
            let y = area.y + row as f32 * ROW_HEIGHT + 1.0;
            Rect::new(area.x, y, area.w, ROW_HEIGHT - 2.0)
        };
        match selected {
            Some(row) => {
                let color = if in_use { ACCENT } else { ACCENT_TINT };
                self.marker(canvas, column, place(row), (0.0, -scroll), color);
            }
            None => self.markers[column] = None,
        }
        for (row, node) in nodes.iter().enumerate() {
            let area_here = Rect { y: place(row).y - scroll, ..place(row) };
            let middle = area_here.center_y();
            if middle < area.y || middle > area.y + area.h {
                continue;
            }
            self.button(canvas, area_here, Target::Row { column, row });
            let is_here = in_use && selected == Some(row);
            let is_armed = is_here && nav.armed.as_ref() == Some(&node.name);
            let ink = match (is_here, &node.kind) {
                (true, _) => WHITE,
                (_, tree::Kind::Info) => DIM,
                _ => INK,
            };
            let room = area.w - 20.0 - if node.is_current { 20.0 } else { 0.0 };
            let text = if is_armed { "Press again" } else { &node.name };
            let text = canvas.fit(text, room, 13.0, Face::Regular);
            label(canvas, &text, area.x + 10.0, middle, ink);
            if node.is_current {
                let position = (area.x + area.w - 10.0, middle);
                let ink = if is_here { WHITE } else { ACCENT };
                canvas.text("\u{2713}", position, (13.0, Face::Symbol), Align::Right, ink);
            }
        }
        canvas.restore_clip(previous);
    }

    fn slider_column(
        &mut self,
        canvas: &mut Canvas,
        scene: &Scene,
        state: &State,
        slider: Slider,
        area: Rect,
    ) {
        let Some(value) = state.value(slider.code) else {
            return;
        };
        let in_use = scene.nav.depth == scene.columns.len();
        let middle = area.x + area.w / 2.0;
        let row = Rect::new(middle - 26.0, area.y + 1.0, 52.0, 27.0);

        let typed = &scene.nav.typed;
        let number = if in_use && !typed.is_empty() {
            format!("{typed}_")
        } else {
            (value.current * slider.scale).to_string()
        };
        canvas.fill(row, RADIUS, FIELD);
        canvas.outline(row, RADIUS, 1.0, if in_use { ACCENT } else { LINE });
        self.hits.push((row, Target::Number));
        let style = (14.0, Face::Regular);
        canvas.text(&number, (middle, row.center_y()), style, Align::Center, INK);
        for (text, target, x) in
            [("\u{2212}", Target::Less, row.x - 34.0), ("+", Target::More, row.x + row.w + 4.0)]
        {
            let button = Rect::new(x, row.y, 30.0, row.h);
            self.button(canvas, button, target);
            let position = (x + 15.0, row.center_y());
            canvas.text(text, position, (15.0, Face::Regular), Align::Center, INK);
        }

        let step = slider.step * slider.scale;
        let hint = match (in_use && !typed.is_empty(), step) {
            (true, _) => "Enter to set".to_owned(),
            (_, 1) => "Type a number".to_owned(),
            _ => format!("Steps of {step}"),
        };
        canvas.text(&hint, (middle, area.y + 41.0), (11.0, Face::Regular), Align::Center, DIM);

        let current = value.current as f32;
        let ms = if self.is_dragging { 0 } else { self.ms(180) };
        let mut glide = match self.slider {
            Some((code, glide)) if code == slider.code => glide,
            _ => Glide::resting(current, self.now),
        };
        glide.retarget(current, self.now, ms);
        self.slider = Some((slider.code, glide));
        let range = (value.max - slider.min).max(1) as f32;
        let part = ((self.step(glide) - slider.min as f32) / range).clamp(0.0, 1.0);
        let thumb_y = TRACK_TOP + (1.0 - part) * (TRACK_HEIGHT - THUMB) + THUMB / 2.0;
        let bottom = TRACK_TOP + TRACK_HEIGHT;
        canvas.fill(Rect::new(middle - 4.0, TRACK_TOP, 8.0, TRACK_HEIGHT), 4.0, GROOVE);
        canvas.fill(Rect::new(middle - 4.0, thumb_y, 8.0, bottom - thumb_y), 4.0, ACCENT);
        let thumb = Rect::new(middle - THUMB / 2.0, thumb_y - THUMB / 2.0, THUMB, THUMB);
        canvas.fill(thumb, THUMB / 2.0, ACCENT);
        canvas.fill(thumb.inset(2.0), THUMB / 2.0 - 2.0, WHITE);
        let grab = Rect::new(middle - 26.0, TRACK_TOP - 4.0, 52.0, TRACK_HEIGHT + 8.0);
        self.hits.push((grab, Target::Track));
    }

    fn teach(&mut self, canvas: &mut Canvas, scene: &Scene, state: &State, top: f32) {
        let mut buttons = Vec::new();
        let text = match state.teach {
            Teach::Off => return,
            Teach::ReadingBefore => "Reading every setting. This takes a few seconds...",
            Teach::WaitingForUser => {
                buttons = vec![("Done", Target::TeachCompare), ("Cancel", Target::TeachStop)];
                "Now change ONE setting with the monitor's own button and close its menu. \
                 Then choose Done."
            }
            Teach::ReadingAfter => "Looking for what changed...",
            Teach::Done => {
                buttons = vec![("Try another", Target::TeachAgain), ("Finish", Target::TeachStop)];
                if state.changes.is_empty() {
                    "Nothing changed that a PC can see. The monitor doesn't expose that setting."
                } else if new_settings(state).next().is_none() {
                    "That setting is already in this menu."
                } else {
                    "Found it. Name it, or list its options in order, like  \
                     Overdrive: Off, Normal, Fast"
                }
            }
        };
        label(canvas, text, 18.0, top + 14.0, INK);
        let mut y = top + 30.0;
        if state.teach == Teach::Done {
            for code in new_settings(state) {
                self.teach_row(canvas, scene, state, code, y);
                y += TEACH_ROW;
            }
        }
        let mut x = 18.0;
        for (text, target) in buttons {
            let width = canvas.measure(text, 13.0, Face::Regular) + 24.0;
            self.framed_button(canvas, Rect::new(x, y, width, 28.0), text, target);
            x += width + 8.0;
        }
    }

    fn teach_row(&mut self, canvas: &mut Canvas, scene: &Scene, state: &State, code: u8, y: f32) {
        let Some((_, before, after)) = state.changes.iter().find(|change| change.0 == code) else {
            return;
        };
        let summary = format!("{} to {} (max {})", before.current, after.current, after.max);
        label(canvas, &summary, 18.0, y + 14.0, DIM);
        let field = Rect::new(150.0, y, 420.0, 28.0);
        let is_focused = scene.focused_field == Some(code);
        canvas.fill(field, RADIUS, FIELD);
        canvas.outline(field, RADIUS, 1.0, if is_focused { ACCENT } else { LINE });
        self.hits.push((field, Target::TeachField(code)));
        let typed = scene.fields.iter().find(|f| f.0 == code).map_or("", |f| f.1.as_str());
        let previous = canvas.set_clip(field.inset(4.0));
        let typed_width = canvas.measure(typed, 13.0, Face::Regular);
        let x = field.x + 10.0 - (typed_width - field.w + 24.0).max(0.0);
        label(canvas, typed, x, field.center_y(), INK);
        if is_focused {
            canvas.fill(Rect::new(x + typed_width + 1.0, y + 6.0, 1.0, 16.0), 0.0, INK);
        }
        canvas.restore_clip(previous);
        self.framed_button(canvas, Rect::new(578.0, y, 60.0, 28.0), "Add", Target::TeachAdd(code));
    }

    fn framed_button(&mut self, canvas: &mut Canvas, area: Rect, text: &str, target: Target) {
        canvas.fill(area, RADIUS, FIELD);
        canvas.outline(area, RADIUS, 1.0, ACCENT);
        self.button(canvas, area, target);
        let position = (area.x + area.w / 2.0, area.center_y());
        canvas.text(text, position, (13.0, Face::Regular), Align::Center, INK);
    }

    /// Makes an area clickable, and shades it while the mouse is over it.
    fn button(&mut self, canvas: &mut Canvas, area: Rect, target: Target) {
        self.hits.push((area, target));
        let is_hovered = self.hovered == Some(target);
        let known = self.hovers.iter().position(|hover| hover.target == target);
        let index = match known {
            Some(index) => index,
            None if is_hovered => {
                self.hovers.push(Hover { target, strength: Glide::resting(0.0, self.now) });
                self.hovers.len() - 1
            }
            None => return,
        };
        let (goal, ms) = if is_hovered { (1.0, 120) } else { (0.0, 200) };
        let ms = self.ms(ms);
        self.hovers[index].strength.retarget(goal, self.now, ms);
        let strength = self.step(self.hovers[index].strength);
        let alpha = ((HOVER.0 >> 24) as f32 * strength) as u32;
        canvas.fill(area, RADIUS, Color(alpha << 24));
    }

    /// Draws the box behind a selected entry, gliding there from where it was last.
    fn marker(
        &mut self,
        canvas: &mut Canvas,
        slot: usize,
        area: Rect,
        shift: (f32, f32),
        color: Color,
    ) {
        let (now, ms) = (self.now, self.ms(180));
        let mut marker = self.markers[slot]
            .unwrap_or(Marker { x: Glide::resting(area.x, now), y: Glide::resting(area.y, now) });
        marker.x.retarget(area.x, now, ms);
        marker.y.retarget(area.y, now, ms);
        self.markers[slot] = Some(marker);
        let (x, y) = (self.step(marker.x) + shift.0, self.step(marker.y) + shift.1);
        canvas.fill(Rect { x, y, ..area }, RADIUS, color);
    }
}

fn label(canvas: &mut Canvas, text: &str, x: f32, y: f32, color: Color) {
    canvas.text(text, (x, y), (13.0, Face::Regular), Align::Left, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_range_can_be_reached_by_dragging() {
        let slider = Slider { code: 0x3F, step: 1, scale: 1, min: 5 };
        assert_eq!(track_value(TRACK_TOP - 50.0, slider, 60), 60);
        assert_eq!(track_value(TRACK_TOP + TRACK_HEIGHT + 50.0, slider, 60), 5);
        let middle = track_value(TRACK_TOP + TRACK_HEIGHT / 2.0, slider, 60);
        assert!((32..=33).contains(&middle));
    }

    #[test]
    fn columns_are_found_by_position() {
        assert_eq!(View::column_at(13.0), Some(0));
        assert_eq!(View::column_at(200.0), Some(1));
        assert_eq!(View::column_at(900.0), None);
    }
}
