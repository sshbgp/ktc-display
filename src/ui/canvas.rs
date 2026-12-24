//! A small software canvas: smooth rounded boxes and text with real transparency.
//!
//! Drawing in software keeps the graphics driver out of the process, which would otherwise use far
//! more memory than the rest of the app. Coordinates are in units of 1/96 inch.

use std::{
    collections::HashMap,
    mem::{size_of, zeroed},
    ptr::null_mut,
};

use windows_sys::Win32::{
    Foundation::SIZE,
    Graphics::Gdi::{
        ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC,
        CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC, DeleteObject,
        GdiFlush, GetTextExtentPoint32W, GetTextFaceW, HBITMAP, HDC, HFONT, HGDIOBJ, SRCCOPY,
        SelectObject, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
    },
    UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx, HICON},
};

use crate::text::{from_wide, wide};

/// Widest and tallest piece of text that can be drawn.
const TEXT_AREA: (f32, f32) = (760.0, 56.0);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn center_y(&self) -> f32 {
        self.y + self.h / 2.0
    }

    pub fn inset(&self, by: f32) -> Self {
        Self::new(self.x + by, self.y + by, self.w - 2.0 * by, self.h - 2.0 * by)
    }

    fn intersect(&self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.w).min(other.x + other.w);
        let bottom = (self.y + self.h).min(other.y + other.h);
        Self::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
    }
}

/// `0xAARRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Regular,
    Semibold,
    Light,
    Symbol,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A 32-bit bitmap that GDI can draw into and we can read and write.
struct Bitmap {
    dc: HDC,
    handle: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u32,
    width: i32,
    height: i32,
}

impl Bitmap {
    fn new(width: i32, height: i32) -> Option<Self> {
        // SAFETY: `info` describes the bitmap fully; results are checked before use.
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..zeroed()
            };
            let dc = CreateCompatibleDC(null_mut());
            let mut bits = null_mut();
            let handle = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if handle.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, handle);
            Some(Self { dc, handle, previous, pixels: bits.cast(), width, height })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the section holds exactly this many pixels and lives as long as `self`.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.pixels, (self.width * self.height) as usize)
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: we own these handles, and the bitmap is deselected before it is deleted.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.handle);
            DeleteDC(self.dc);
        }
    }
}

pub struct Canvas {
    target: Bitmap,
    text: Bitmap,
    fonts: HashMap<(i32, Face), HFONT>,
    scale: f32,
    has_variable_font: bool,
    /// Added to every position, for sliding things in.
    pub offset: (f32, f32),
    /// Multiplies every colour's opacity, for fading things in.
    pub opacity: f32,
    clip: Rect,
}

impl Canvas {
    pub fn new(width: f32, height: f32, scale: f32) -> Option<Self> {
        let pixels = |length: f32| (length * scale).round().max(1.0) as i32;
        let target = Bitmap::new(pixels(width), pixels(height))?;
        let text = Bitmap::new(pixels(TEXT_AREA.0), pixels(TEXT_AREA.1))?;
        // SAFETY: the device context is valid.
        unsafe {
            SetBkMode(text.dc, TRANSPARENT as i32);
            SetTextColor(text.dc, 0x00FF_FFFF);
        }
        let mut canvas = Self {
            target,
            text,
            fonts: HashMap::new(),
            scale,
            has_variable_font: true,
            offset: (0.0, 0.0),
            opacity: 1.0,
            clip: Rect::new(0.0, 0.0, width, height),
        };
        canvas.has_variable_font = canvas.finds_variable_font();
        Some(canvas)
    }

    pub fn pixel_size(&self) -> (i32, i32) {
        (self.target.width, self.target.height)
    }

    /// Whether this canvas can be reused for the given size.
    pub fn fits(&self, width: f32, height: f32, scale: f32) -> bool {
        let size = ((width * scale).round() as i32, (height * scale).round() as i32);
        self.scale == scale && self.pixel_size() == size
    }

    pub fn clear(&mut self) {
        self.target.pixels().fill(0);
    }

    pub fn copy_to(&self, dc: HDC) {
        // SAFETY: both device contexts are valid.
        unsafe {
            let (width, height) = self.pixel_size();
            BitBlt(dc, 0, 0, width, height, self.target.dc, 0, 0, SRCCOPY);
        }
    }

    /// The picture on a white background, as rows of `0x00RRGGBB`.
    pub fn flattened(&mut self) -> Vec<u32> {
        let on_white = |pixel: &u32| {
            let rest = 255 - (pixel >> 24);
            [16, 8, 0]
                .iter()
                .fold(0, |rgb, shift| rgb | (((pixel >> shift) & 0xFF) + rest).min(255) << shift)
        };
        self.target.pixels().iter().map(on_white).collect()
    }

    /// Limits drawing to an area, given without the offset, until the returned one is put back.
    pub fn set_clip(&mut self, area: Rect) -> Rect {
        let narrowed = self.clip.intersect(area);
        std::mem::replace(&mut self.clip, narrowed)
    }

    pub fn restore_clip(&mut self, previous: Rect) {
        self.clip = previous;
    }

    /// The clipped pixel range covering an area, as left, top, right and bottom.
    fn pixel_range(&self, area: Rect) -> (i32, i32, i32, i32) {
        let clip = self.clip;
        let to_pixels = |value: f32| (value * self.scale).round() as i32;
        let left = ((area.x * self.scale).floor() as i32).max(to_pixels(clip.x)).max(0);
        let top = ((area.y * self.scale).floor() as i32).max(to_pixels(clip.y)).max(0);
        let right = (((area.x + area.w) * self.scale).ceil() as i32)
            .min(to_pixels(clip.x + clip.w))
            .min(self.target.width);
        let bottom = (((area.y + area.h) * self.scale).ceil() as i32)
            .min(to_pixels(clip.y + clip.h))
            .min(self.target.height);
        (left, top, right, bottom)
    }

    pub fn fill(&mut self, area: Rect, radius: f32, color: Color) {
        self.shape(area, radius, None, color);
    }

    pub fn outline(&mut self, area: Rect, radius: f32, thickness: f32, color: Color) {
        self.shape(area, radius, Some(thickness), color);
    }

    /// Draws a rounded box using the distance from each pixel to its edge.
    fn shape(&mut self, area: Rect, radius: f32, thickness: Option<f32>, color: Color) {
        let area = Rect { x: area.x + self.offset.0, y: area.y + self.offset.1, ..area };
        let (left, top, right, bottom) = self.pixel_range(area);
        if left >= right || top >= bottom {
            return;
        }
        let (scale, opacity, width) = (self.scale, self.opacity, self.target.width);
        let (half_w, half_h) = (area.w * scale / 2.0, area.h * scale / 2.0);
        let (mid_x, mid_y) = (area.x * scale + half_w, area.y * scale + half_h);
        let radius = (radius * scale).min(half_w).min(half_h);
        // Most pixels are well inside the shape, and fully covered.
        let plain_half = (half_w - radius - 1.0).max(0.0);
        let plain_left = ((mid_x - plain_half).ceil() as i32).clamp(left, right);
        let plain_right = ((mid_x + plain_half).floor() as i32).clamp(plain_left, right);
        let pixels = self.target.pixels();
        for y in top..bottom {
            let from_y = (y as f32 + 0.5 - mid_y).abs() - half_h + radius;
            let inside = radius - from_y; // distance to the top or bottom edge
            let has_plain_middle = thickness.is_none() && inside >= 0.5;
            let row = (y * width) as usize;
            if has_plain_middle {
                let span = row + plain_left as usize..row + plain_right as usize;
                blend_span(&mut pixels[span], color, opacity);
            }
            for x in left..right {
                if has_plain_middle && (plain_left..plain_right).contains(&x) {
                    continue;
                }
                let from_x = (x as f32 + 0.5 - mid_x).abs() - half_w + radius;
                let distance = if from_x > 0.0 && from_y > 0.0 {
                    from_x.hypot(from_y) - radius
                } else {
                    from_x.max(from_y) - radius
                };
                let mut coverage = (0.5 - distance).clamp(0.0, 1.0);
                if let Some(thickness) = thickness {
                    coverage -= (0.5 - distance - thickness * scale).clamp(0.0, 1.0);
                }
                blend(&mut pixels[row + x as usize], color, coverage * opacity);
            }
        }
    }

    pub fn icon(&mut self, icon: HICON, x: f32, y: f32, size: f32) {
        let pixels = |length: f32| (length * self.scale).round() as i32;
        let (x, y) = (pixels(x + self.offset.0), pixels(y + self.offset.1));
        let size = pixels(size);
        // SAFETY: the device context and icon are valid.
        unsafe {
            DrawIconEx(self.target.dc, x, y, icon, size, size, 0, null_mut(), DI_NORMAL);
        }
    }

    /// Draws one line of text centred on `y`, and returns its width.
    pub fn text(
        &mut self,
        text: &str,
        (x, y): (f32, f32),
        (size, face): (f32, Face),
        align: Align,
        color: Color,
    ) -> f32 {
        let units = wide(text);
        let count = units.len() as i32 - 1;
        let extent = self.measure_units(&units, size, face);
        let (width, height) = (extent.cx.min(self.text.width), extent.cy.min(self.text.height));
        let line = self.text.width as usize;
        for row in self.text.pixels().chunks_exact_mut(line).take(height as usize) {
            row[..width as usize].fill(0);
        }
        // SAFETY: the device context is valid and `units` holds `count` characters.
        unsafe { TextOutW(self.text.dc, 0, 0, units.as_ptr(), count) };

        let logical_width = width as f32 / self.scale;
        let x = match align {
            Align::Left => x,
            Align::Center => x - logical_width / 2.0,
            Align::Right => x - logical_width,
        };
        let origin_x = ((x + self.offset.0) * self.scale).round() as i32;
        let origin_y = ((y + self.offset.1) * self.scale - height as f32 / 2.0).round() as i32;
        let area = Rect::new(-1e4, -1e4, 2e4, 2e4);
        let (left, top, right, bottom) = self.pixel_range(area);
        let (opacity, stride) = (self.opacity, self.target.width);
        let source = self.text.pixels();
        let pixels = self.target.pixels();
        for row in (top - origin_y).max(0)..(bottom - origin_y).min(height) {
            for column in (left - origin_x).max(0)..(right - origin_x).min(width) {
                // White text on black: any channel is how much of the pixel is covered.
                let coverage = source[row as usize * line + column as usize] & 0xFF;
                if coverage > 0 {
                    let at = (row + origin_y) * stride + column + origin_x;
                    blend(&mut pixels[at as usize], color, coverage as f32 / 255.0 * opacity);
                }
            }
        }
        logical_width
    }

    /// Shortens text with an ellipsis until it fits.
    pub fn fit(&mut self, text: &str, width: f32, size: f32, face: Face) -> String {
        if self.measure(text, size, face) <= width {
            return text.to_owned();
        }
        let mut short = text.to_owned();
        while short.pop().is_some() {
            let candidate = format!("{}\u{2026}", short.trim_end());
            if self.measure(&candidate, size, face) <= width {
                return candidate;
            }
        }
        String::new()
    }

    pub fn measure(&mut self, text: &str, size: f32, face: Face) -> f32 {
        self.measure_units(&wide(text), size, face).cx as f32 / self.scale
    }

    /// Selects the font and measures null-terminated text.
    fn measure_units(&mut self, units: &[u16], size: f32, face: Face) -> SIZE {
        let height = -(size * self.scale).round() as i32;
        let font = self.font(height, face);
        let mut extent = SIZE { cx: 0, cy: 0 };
        // SAFETY: the device context and font are valid; the count leaves out the terminator.
        unsafe {
            SelectObject(self.text.dc, font);
            GetTextExtentPoint32W(
                self.text.dc,
                units.as_ptr(),
                units.len() as i32 - 1,
                &mut extent,
            );
        }
        extent
    }

    fn font(&mut self, height: i32, face: Face) -> HFONT {
        let (name, weight) = match (face, self.has_variable_font) {
            (Face::Symbol, _) => ("Segoe UI Symbol", 400),
            (Face::Light, _) => ("Segoe UI Light", 300),
            (Face::Semibold, true) => ("Segoe UI Variable Text Semibold", 600),
            (Face::Semibold, false) => ("Segoe UI Semibold", 600),
            (Face::Regular, true) => ("Segoe UI Variable Text", 400),
            (Face::Regular, false) => ("Segoe UI", 400),
        };
        *self.fonts.entry((height, face)).or_insert_with(|| {
            // SAFETY: the name is null-terminated and shorter than 32 characters.
            unsafe {
                CreateFontW(
                    height,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET.into(),
                    0,
                    0,
                    ANTIALIASED_QUALITY.into(),
                    0,
                    wide(name).as_ptr(),
                )
            }
        })
    }

    /// Windows 11 has a clearer version of Segoe UI. Windows 10 does not.
    fn finds_variable_font(&mut self) -> bool {
        self.measure("x", 13.0, Face::Regular);
        let mut name = [0u16; 64];
        // SAFETY: the buffer length is passed along.
        unsafe { GetTextFaceW(self.text.dc, name.len() as i32, name.as_mut_ptr()) };
        let found = from_wide(&name).starts_with("Segoe UI Variable");
        if !found {
            self.delete_fonts();
        }
        found
    }

    fn delete_fonts(&mut self) {
        for (_, font) in self.fonts.drain() {
            // SAFETY: we created the font. Windows keeps a selected font alive until replaced.
            unsafe { DeleteObject(font) };
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        self.delete_fonts();
    }
}

/// Puts one colour over a run of pixels. Neighbours are usually equal, so results are reused.
fn blend_span(pixels: &mut [u32], color: Color, coverage: f32) {
    let (mut below, mut above) = (0, 0);
    blend(&mut above, color, coverage);
    for pixel in pixels {
        if *pixel != below {
            below = *pixel;
            above = below;
            blend(&mut above, color, coverage);
        }
        *pixel = above;
    }
}

/// Puts a colour over a premultiplied pixel.
fn blend(pixel: &mut u32, color: Color, coverage: f32) {
    let alpha = ((color.0 >> 24) as f32 * coverage).round() as u32;
    if alpha == 0 {
        return;
    }
    let mix = |shift: u32, value: u32| {
        let below = (*pixel >> shift) & 0xFF;
        ((value * alpha + below * (255 - alpha) + 127) / 255) << shift
    };
    let [_, red, green, blue] = color.0.to_be_bytes().map(u32::from);
    *pixel = mix(24, 255) | mix(16, red) | mix(8, green) | mix(0, blue);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blending_keeps_transparency_right() {
        let mut pixel = 0;
        blend(&mut pixel, Color(0x80FF_FFFF), 1.0);
        assert_eq!(pixel, 0x8080_8080, "premultiplied");
        blend(&mut pixel, Color(0xFF12_3456), 1.0);
        assert_eq!(pixel, 0xFF12_3456, "opaque colours replace");
        blend(&mut pixel, Color(0xFFFF_FFFF), 0.0);
        assert_eq!(pixel, 0xFF12_3456, "nothing covered, nothing changed");
    }

    #[test]
    fn drawing_outside_the_canvas_is_safe() {
        for scale in [1.0, 1.25, 1.5, 3.0] {
            let mut canvas = Canvas::new(60.0, 30.0, scale).unwrap();
            canvas.fill(Rect::new(-50.0, -50.0, 500.0, 500.0), 7.0, Color(0xFFFF_FFFF));
            canvas.fill(Rect::new(90.0, 90.0, 10.0, 10.0), 7.0, Color(0xFF00_0000));
            for position in [(-40.0, -5.0), (55.0, 28.0), (500.0, 500.0)] {
                let style = (30.0, Face::Regular);
                canvas.text("Brightness", position, style, Align::Left, Color(0xFFFF_FFFF));
            }
            assert!(canvas.target.pixels().iter().all(|&pixel| pixel == 0xFFFF_FFFF));
        }
    }

    #[test]
    fn boxes_are_solid_inside_and_smooth_at_the_edge() {
        let mut canvas = Canvas::new(40.0, 40.0, 1.0).unwrap();
        canvas.fill(Rect::new(5.0, 5.0, 30.0, 20.0), 7.0, Color(0xFFFF_FFFF));
        let pixels = canvas.target.pixels();
        let alpha = |x: usize, y: usize| pixels[y * 40 + x] >> 24;
        assert_eq!((alpha(4, 15), alpha(5, 15), alpha(34, 15), alpha(35, 15)), (0, 255, 255, 0));
        assert_eq!((alpha(20, 4), alpha(20, 5), alpha(20, 24), alpha(20, 25)), (0, 255, 255, 0));
        assert_eq!(alpha(5, 5), 0, "rounded corner");
        assert!((1..255).contains(&alpha(6, 8)) || (1..255).contains(&alpha(7, 7)));
    }

    #[test]
    fn long_text_is_shortened() {
        let mut canvas = Canvas::new(10.0, 10.0, 1.0).unwrap();
        let short = canvas.fit("A very long setting name", 60.0, 13.0, Face::Regular);
        assert!(short.ends_with('\u{2026}') && short.starts_with('A'));
        assert_eq!(canvas.fit("Short", 60.0, 13.0, Face::Regular), "Short");
    }
}
