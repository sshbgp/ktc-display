//! Parses the capabilities string in which a monitor lists its settings.

use super::codes;

/// What a monitor says it supports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub inputs: Vec<i32>,
    pub color_presets: Vec<i32>,
    pub picture_modes: Vec<i32>,
    pub power_modes: Vec<i32>,
    /// Every advertised setting.
    pub codes: Vec<u8>,
}

impl Capabilities {
    /// Parses text such as `(prot(monitor)vcp(10 12 14(05 08) 60(11 12)))`.
    pub fn parse(text: &str) -> Self {
        let mut result = Self::default();
        let Some((_, vcp)) = text.split_once("vcp(") else {
            return result;
        };
        let spaced = vcp.replace('(', " ( ").replace(')', " ) ");
        let mut inside = false;
        for token in spaced.split_whitespace() {
            match token {
                "(" => inside = true,
                ")" if inside => inside = false,
                ")" => break,
                _ => {
                    let Ok(number) = u8::from_str_radix(token, 16) else {
                        continue;
                    };
                    if !inside {
                        result.codes.push(number);
                    } else if let Some(options) = result.options_of_last_code() {
                        options.push(number.into());
                    }
                }
            }
        }
        result
    }

    pub fn supports(&self, code: u8) -> bool {
        self.codes.contains(&code)
    }

    fn options_of_last_code(&mut self) -> Option<&mut Vec<i32>> {
        match *self.codes.last()? {
            codes::INPUT => Some(&mut self.inputs),
            codes::COLOR_PRESET => Some(&mut self.color_presets),
            codes::PICTURE_MODE => Some(&mut self.picture_modes),
            codes::POWER => Some(&mut self.power_modes),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_real_monitor() {
        let caps = Capabilities::parse(
            "(prot(monitor)type(lcd)MStarcmds(01 02 03 07 0C E3 F3)vcp(02 04 05 08 10 12 \
             14(05 08 0B 0C) 16 18 1A 52 60( 11 12 0F 10) AC AE B2 B6 C6 C8 C9 D6(01 04 05) \
             DC(00 02 03 05 ) DF FD)mccs_ver(2.1)mswhql(1))",
        );
        assert_eq!(caps.inputs, [0x11, 0x12, 0x0F, 0x10]);
        assert_eq!(caps.color_presets, [5, 8, 0x0B, 0x0C]);
        assert_eq!(caps.picture_modes, [0, 2, 3, 5]);
        assert_eq!(caps.power_modes, [1, 4, 5]);
        assert!(caps.supports(0x04) && caps.supports(0xFD));
        assert!(!caps.supports(0x0B), "options are not settings");
    }

    #[test]
    fn survives_broken_text() {
        assert_eq!(Capabilities::parse(""), Capabilities::default());
        assert_eq!(Capabilities::parse("vcp(60(11").inputs, [0x11]);
        assert_eq!(Capabilities::parse("vcp((11) zz 10)").codes, [0x10]);
    }
}
