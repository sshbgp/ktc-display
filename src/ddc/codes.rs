//! Monitor setting ("VCP") codes.

pub const RESET_ALL: u8 = 0x04;
pub const RESET_COLOR: u8 = 0x08;
pub const BRIGHTNESS: u8 = 0x10;
pub const CONTRAST: u8 = 0x12;
pub const COLOR_PRESET: u8 = 0x14;
pub const GAIN_RED: u8 = 0x16;
pub const GAIN_GREEN: u8 = 0x18;
pub const GAIN_BLUE: u8 = 0x1A;
/// First of six: red, yellow, green, cyan, blue, magenta.
pub const SATURATION: u8 = 0x59;
pub const INPUT: u8 = 0x60;
pub const VOLUME: u8 = 0x62;
pub const BLACK_RED: u8 = 0x6C;
pub const BLACK_GREEN: u8 = 0x6E;
pub const BLACK_BLUE: u8 = 0x70;
pub const SHARPNESS: u8 = 0x87;
pub const MUTE: u8 = 0x8D;
/// Standard monitors: hue. KTC monitors: horizontal position of the built-in menu.
pub const HUE: u8 = 0x90;
/// First of six, in the same order as [`SATURATION`].
pub const HUE_BY_COLOR: u8 = 0x9B;
pub const POWER: u8 = 0xD6;
pub const PICTURE_MODE: u8 = 0xDC;

/// KTC's own codes, checked on an H25X7 by changing each one and reading it back.
pub mod ktc {
    /// Moves in steps of 5.
    pub const BLACK_EQUALIZER: u8 = 0x2E;
    pub const MENU_TIMEOUT: u8 = 0x3F;
    pub const VOLUME: u8 = 0x63;
    pub const GAMMA: u8 = 0x72;
    pub const MENU_TRANSPARENCY: u8 = 0xA7;
    pub const MENU_VERTICAL: u8 = 0xAD;
    pub const GAME_TIMER: u8 = 0xAF;
    pub const MENU_STYLE: u8 = 0xBE;
    pub const FREESYNC: u8 = 0xCF;
    pub const CROSSHAIR: u8 = 0xD8;
    pub const ASPECT_RATIO: u8 = 0xDB;
    /// Counts from 1: 1 is off.
    pub const OVERDRIVE: u8 = 0xE0;
    /// Can be read but not changed from a PC.
    pub const MPRT: u8 = 0xE1;
    pub const FPS_COUNTER: u8 = 0xE4;
    pub const HDR: u8 = 0xE9;
    pub const POWER_LIGHT: u8 = 0xEA;
    pub const COLOR_SPACE: u8 = 0xF1;
    pub const DCR: u8 = 0xF3;
    pub const LOW_BLUE_LIGHT: u8 = 0xFB;
}

/// Firmware-update, factory and calibration codes. These are never sent.
pub const NEVER_WRITE: [u8; 6] = [0x7B, 0x82, 0xCC, 0xDD, 0xDE, 0xE7];

/// Status, identity, reset and power codes, which are never offered as adjustable settings.
pub const NOT_ADJUSTABLE: [u8; 29] = [
    0x00, 0x01, 0x02, 0x04, 0x05, 0x06, 0x08, 0x0A, 0x0B, 0x0C, 0x22, 0x32, 0x52, 0x60, 0xAC, 0xAE,
    0xB2, 0xB4, 0xB6, 0xBD, 0xC0, 0xC6, 0xC8, 0xC9, 0xCA, 0xD6, 0xDF, 0xFA, 0xFF,
];

/// Changing one of these changes other settings too.
pub const AFFECTS_OTHERS: [u8; 6] =
    [COLOR_PRESET, PICTURE_MODE, ktc::COLOR_SPACE, ktc::DCR, ktc::HDR, ktc::FREESYNC];

/// Changing one of these can cut the connection, so it is not read back.
pub const UNCHECKED: [u8; 5] = [RESET_ALL, 0x05, RESET_COLOR, INPUT, POWER];

/// Settings to read, most visible first. The first [`quick_count`] fill the quick menu.
pub fn to_read(is_ktc: bool) -> Vec<u8> {
    let mut list = if is_ktc {
        vec![BRIGHTNESS, PICTURE_MODE, ktc::OVERDRIVE, ktc::BLACK_EQUALIZER, CONTRAST]
    } else {
        vec![BRIGHTNESS, PICTURE_MODE, CONTRAST, VOLUME]
    };
    list.extend([
        COLOR_PRESET,
        INPUT,
        MUTE,
        SHARPNESS,
        HUE,
        GAIN_RED,
        GAIN_GREEN,
        GAIN_BLUE,
        BLACK_RED,
        BLACK_GREEN,
        BLACK_BLUE,
    ]);
    list.extend(SATURATION..SATURATION + 6);
    list.extend(HUE_BY_COLOR..HUE_BY_COLOR + 6);
    if is_ktc {
        list.extend([
            ktc::MENU_TIMEOUT,
            ktc::VOLUME,
            ktc::GAMMA,
            ktc::MENU_TRANSPARENCY,
            ktc::MENU_VERTICAL,
            ktc::GAME_TIMER,
            ktc::MENU_STYLE,
            ktc::FREESYNC,
            ktc::CROSSHAIR,
            ktc::ASPECT_RATIO,
            ktc::MPRT,
            ktc::FPS_COUNTER,
            ktc::HDR,
            ktc::POWER_LIGHT,
            ktc::COLOR_SPACE,
            ktc::DCR,
            ktc::LOW_BLUE_LIGHT,
        ]);
    }
    list
}

/// How many of the codes from [`to_read`] the quick menu needs.
pub fn quick_count(is_ktc: bool) -> usize {
    if is_ktc { 4 } else { 3 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dangerous_codes_are_never_used() {
        for is_ktc in [false, true] {
            assert!(to_read(is_ktc).iter().all(|code| !NEVER_WRITE.contains(code)));
        }
    }

    #[test]
    fn nothing_is_read_twice() {
        for is_ktc in [false, true] {
            let mut list = to_read(is_ktc);
            let count = list.len();
            list.sort_unstable();
            list.dedup();
            assert_eq!(list.len(), count);
        }
    }
}
