//! DDC/CI message encoding and decoding.
//!
//! Everything here is pure, so it can be tested without a monitor.

/// 8-bit I2C address every DDC/CI display listens on.
pub const DISPLAY_ADDRESS: u8 = 0x6E;
const HOST_ADDRESS: u8 = 0x51;
/// Replies are checksummed as if they were sent to this virtual host address.
const REPLY_CHECKSUM_SEED: u8 = 0x50;

const GET_VCP: u8 = 0x01;
const GET_VCP_REPLY: u8 = 0x02;
const SET_VCP: u8 = 0x03;
const GET_CAPABILITIES: u8 = 0xF3;
const CAPABILITIES_REPLY: u8 = 0xE3;

/// Body length of a VCP reply.
pub const VCP_REPLY_LEN: usize = 8;
/// Largest body of a capabilities reply: opcode, two offset bytes and 32 characters.
pub const CAPABILITIES_REPLY_LEN: usize = 35;
/// Source address, length byte and checksum around each reply body.
pub const REPLY_OVERHEAD: usize = 3;

/// The value of one monitor setting (a "VCP feature").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value {
    pub current: i32,
    pub max: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Value(Value),
    /// The monitor answered, and said it has no such setting.
    Unsupported,
}

fn checksum(seed: u8, bytes: &[u8]) -> u8 {
    bytes.iter().fold(seed, |sum, byte| sum ^ byte)
}

fn request(body: &[u8]) -> Vec<u8> {
    let mut frame = vec![HOST_ADDRESS, 0x80 | body.len() as u8];
    frame.extend_from_slice(body);
    frame.push(checksum(DISPLAY_ADDRESS, &frame));
    frame
}

pub fn get_request(code: u8) -> Vec<u8> {
    request(&[GET_VCP, code])
}

pub fn set_request(code: u8, value: u16) -> Vec<u8> {
    let [high, low] = value.to_be_bytes();
    request(&[SET_VCP, code, high, low])
}

pub fn capabilities_request(offset: u16) -> Vec<u8> {
    let [high, low] = offset.to_be_bytes();
    request(&[GET_CAPABILITIES, high, low])
}

/// Returns the body of a raw reply, or `None` if it is damaged.
fn reply_body(raw: &[u8]) -> Option<&[u8]> {
    let length = *raw.get(1)?;
    if length & 0x80 == 0 {
        return None;
    }
    let end = 2 + usize::from(length & 0x7F);
    let expected = *raw.get(end)?;
    (checksum(REPLY_CHECKSUM_SEED, &raw[..end]) == expected).then(|| &raw[2..end])
}

/// Decodes the reply to [`get_request`], or `None` if it is damaged or about another setting.
pub fn parse_vcp_reply(raw: &[u8], code: u8) -> Option<Reply> {
    match *reply_body(raw)? {
        [GET_VCP_REPLY, 0, c, _kind, max_h, max_l, cur_h, cur_l] if c == code => {
            Some(Reply::Value(Value {
                current: u16::from_be_bytes([cur_h, cur_l]).into(),
                max: u16::from_be_bytes([max_h, max_l]).into(),
            }))
        }
        [GET_VCP_REPLY, _, c, ..] if c == code => Some(Reply::Unsupported),
        _ => None,
    }
}

/// Decodes one part of the capabilities string. An empty part marks the end.
pub fn parse_capabilities_reply(raw: &[u8], offset: u16) -> Option<&[u8]> {
    match reply_body(raw)? {
        [CAPABILITIES_REPLY, high, low, text @ ..]
            if u16::from_be_bytes([*high, *low]) == offset =>
        {
            Some(text)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(body: &[u8]) -> Vec<u8> {
        let mut raw = vec![DISPLAY_ADDRESS, 0x80 | body.len() as u8];
        raw.extend_from_slice(body);
        raw.push(checksum(REPLY_CHECKSUM_SEED, &raw));
        raw
    }

    #[test]
    fn requests_match_the_ddc_ci_standard() {
        assert_eq!(get_request(0x10), [0x51, 0x82, 0x01, 0x10, 0xAC]);
        assert_eq!(set_request(0x10, 50), [0x51, 0x84, 0x03, 0x10, 0x00, 0x32, 0x9A]);
        assert_eq!(capabilities_request(0), [0x51, 0x83, 0xF3, 0x00, 0x00, 0x4F]);
    }

    #[test]
    fn reads_a_value() {
        let raw = reply(&[0x02, 0, 0x10, 0, 0, 100, 0, 50]);
        let value = Value { current: 50, max: 100 };
        assert_eq!(parse_vcp_reply(&raw, 0x10), Some(Reply::Value(value)));
    }

    #[test]
    fn reports_unsupported_settings() {
        let raw = reply(&[0x02, 1, 0xE2, 0, 0, 0, 0, 0]);
        assert_eq!(parse_vcp_reply(&raw, 0xE2), Some(Reply::Unsupported));
    }

    #[test]
    fn rejects_damaged_or_mismatched_replies() {
        let good = reply(&[0x02, 0, 0x10, 0, 0, 100, 0, 50]);
        assert_eq!(parse_vcp_reply(&good, 0x12), None, "reply about another setting");
        for at in 1..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x04;
            assert_eq!(parse_vcp_reply(&bad, 0x10), None, "flipped bit in byte {at}");
        }
        for length in 0..good.len() {
            assert_eq!(parse_vcp_reply(&good[..length], 0x10), None, "cut to {length}");
        }
    }

    #[test]
    fn reads_capability_parts() {
        let raw = reply(b"\xE3\x00\x20vcp(");
        assert_eq!(parse_capabilities_reply(&raw, 0x20), Some(&b"vcp("[..]));
        assert_eq!(parse_capabilities_reply(&raw, 0x40), None);
        assert_eq!(parse_capabilities_reply(&reply(b"\xE3\x00\x40"), 0x40), Some(&b""[..]));
    }
}
