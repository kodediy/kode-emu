//! What a page and the board say to each other, over whatever carries the
//! page's frames: kode-emu's WebSocket, or a browser tab's worker. The
//! frames themselves are [`crate::proto`]'s; this is what they mean.

use kodedot_chips::{Battery, Event, Motion, Move};

use crate::dot::Out;
use crate::panel::Shown;
use crate::proto;

/// What a page may send the firmware, and how long each may be: anything
/// else is dropped.
pub fn from_page_len(t: u8) -> Option<(usize, usize)> {
    match t {
        proto::TOUCH => Some((5, 9)),
        proto::BUTTONS => Some((1, 1)),
        proto::BATTERY => Some((2, 3)),
        proto::MOTION => Some((40, 40)),
        proto::MOVE => Some((3, 3)),
        proto::PCM_IN => Some((2, 8192 - 7)),
        proto::PICTURE => Some((3, proto::MAX_LEN)),
        _ => None,
    }
}

/// The board's own inputs from a page's frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Buttons(u8),
    Touch {
        pressed: bool,
        x: u16,
        y: u16,
        second: Option<(u16, u16)>,
    },
    Battery(Battery),
    /// What the computer's microphone heard: mono i16 LE at the receiver's rate.
    Mic(Vec<u8>),
    /// What the IMU and the magnetometer measure.
    Motion(Motion),
    /// Something done with the board: a knock, some steps.
    Move(Move),
}

/// A page's frame as one of the board's inputs; None for one that is not
/// (a PICTURE is for a part), or of a length it may not have.
pub fn input_of(t: u8, p: &[u8]) -> Option<Input> {
    let (lo, hi) = from_page_len(t)?;
    if p.len() < lo || p.len() > hi {
        return None;
    }
    match t {
        proto::BUTTONS => Some(Input::Buttons(p[0])),
        proto::TOUCH => {
            let v = |i: usize| Some(u16::from_le_bytes([*p.get(i)?, *p.get(i + 1)?]));
            Some(Input::Touch { pressed: p[0] != 0, x: v(1)?, y: v(3)?, second: v(5).zip(v(7)) })
        }
        proto::BATTERY => Some(Input::Battery(Battery {
            percent: p[0].min(100),
            usb: p[1] != 0,
            temp_c: p.get(2).map_or(Battery::default().temp_c, |c| *c as i8),
        })),
        proto::PCM_IN => Some(Input::Mic(p.to_vec())),
        proto::MOTION => Some(Input::Motion(motion_of(p))),
        proto::MOVE => Move::of(p).map(Input::Move),
        _ => None,
    }
}

/// MOTION's ten i32s.
pub fn motion_of(p: &[u8]) -> Motion {
    let v = |i: usize| i32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]);
    Motion { accel_mg: [v(0), v(1), v(2)], gyro_mdps: [v(3), v(4), v(5)], mag_mg: [v(6), v(7), v(8)], temp_dc: v(9) }
}

/// A PICTURE frame: the camera part it is for, and the picture.
pub fn picture_of(p: &[u8]) -> Option<(&str, &[u8])> {
    let n = usize::from(*p.first()?);
    let name = std::str::from_utf8(p.get(1..1 + n)?).ok()?;
    let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let picture = &p[1 + n..];
    (ok && !picture.is_empty()).then_some((name, picture))
}

/// Bytes as a person types them in hex: spaces, colons and dashes between
/// them allowed.
pub fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    let digits: String = text.chars().filter(|c| !matches!(c, ' ' | ':' | '-')).collect();
    if digits.is_empty() || !digits.len().is_multiple_of(2) {
        return None;
    }
    (0..digits.len() / 2).map(|i| u8::from_str_radix(digits.get(2 * i..2 * i + 2)?, 16).ok()).collect()
}

/// An EM4100 ID as a person types it: 10 hex digits.
pub fn em4100_id(text: &str) -> Option<[u8; 5]> {
    hex_bytes(text)?.try_into().ok()
}

/// The frame the page is sent for what the board did, when it is one: the
/// LED, a buzz, the board off, the speaker and the panel. The rest (the
/// microphone's rate, a reset, the USB port, a part's pins) is the carrier's.
pub fn to_page(o: &Out) -> Option<(u8, Vec<u8>)> {
    Some(match o {
        Out::Chip(Event::Led { ua, .. }) => (proto::LED, ua.iter().flat_map(|v| v.to_le_bytes()).collect()),
        // Told again well before that time is over, while it lasts.
        Out::Chip(Event::Haptic { mg, .. }) => {
            let strength = (mg / 10).min(255) as u8;
            (proto::HAPTIC, vec![strength.max((*mg > 0) as u8), if *mg > 0 { 60 } else { 0 }, 0])
        }
        Out::Chip(Event::PowerOff) => (proto::POWER_OFF, vec![]),
        Out::Sound(p) => (proto::PCM_OUT, p.clone()),
        Out::Screen(Shown::Rect(p)) => (proto::FB_RECT, p.clone()),
        Out::Screen(Shown::Panel(p)) => (proto::PANEL, p.to_vec()),
        _ => return None,
    })
}

/// MIC_START's payload: the receiver's rate, one channel.
pub fn mic_start(rate: u32) -> Vec<u8> {
    let mut p = rate.to_le_bytes().to_vec();
    p.push(1);
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_of_the_wrong_length_is_no_input() {
        assert_eq!(input_of(proto::BUTTONS, &[1]), Some(Input::Buttons(1)));
        assert_eq!(input_of(proto::BUTTONS, &[1, 2]), None);
        let one = Input::Touch { pressed: true, x: 10, y: 20, second: None };
        assert_eq!(input_of(proto::TOUCH, &[1, 10, 0, 20, 0]), Some(one));
        let two = Input::Touch { pressed: true, x: 10, y: 20, second: Some((300, 40)) };
        assert_eq!(input_of(proto::TOUCH, &[1, 10, 0, 20, 0, 44, 1, 40, 0]), Some(two));
        assert_eq!(input_of(proto::PICTURE, &[1, b'c', 0xff]), None);
    }

    #[test]
    fn ids_are_read_as_people_type_them() {
        assert_eq!(em4100_id("01:02:03:04:05"), Some([1, 2, 3, 4, 5]));
        assert_eq!(em4100_id("0102"), None);
        assert_eq!(hex_bytes("04 A1-B2"), Some(vec![0x04, 0xa1, 0xb2]));
    }

    #[test]
    fn a_picture_names_its_camera() {
        assert_eq!(picture_of(&[3, b'c', b'a', b'm', 0xff, 0xd8]), Some(("cam", &[0xff, 0xd8][..])));
        assert_eq!(picture_of(&[3, b'c', b'-', b'm', 0xff]), None);
    }
}
