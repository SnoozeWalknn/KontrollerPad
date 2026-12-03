//! Stick packets: `stick_en`, `stick_square` (`rawEnabled`), then the shared deadzone, curve and output
//! modules (`analog`). Layout from `C`/`F` (prettified 5832-5915); app view and write in `f`/`I`
//! (5481-5492, 5623-5631).
use std::ops::Range;

use super::analog::MAP_LEN;
use super::keys::{TRIGGER_LEN, TRIGGERS_START};

/// A thumbstick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stick {
    Left,
    Right,
}

pub(super) const STICKS_START: usize = TRIGGERS_START + 2 * TRIGGER_LEN;
pub(super) const STICK_LEN: usize = 32;

impl Stick {
    pub const ALL: [Stick; 2] = [Stick::Left, Stick::Right];

    /// The official `hn.Stick` name.
    pub(super) fn js_name(self) -> &'static str {
        match self {
            Stick::Left => "Left",
            Stick::Right => "Right",
        }
    }

    pub(super) const fn packet(self) -> usize {
        STICKS_START + self as usize * STICK_LEN
    }

    /// The `outputType` shown while `map_en` is clear (`In`, prettified 10564).
    pub(super) fn default_output(self) -> u8 {
        match self {
            Stick::Left => 1,
            Stick::Right => 2,
        }
    }
}

/// `stick_en`, `stick_square`.
pub(super) static RAW: [Range<usize>; 2] = [
    Stick::Left.packet()..Stick::Left.packet() + 2,
    Stick::Right.packet()..Stick::Right.packet() + 2,
];

/// `map_module`.
pub(super) static OUTPUT: [Range<usize>; 2] = [
    Stick::Left.packet() + 20..Stick::Left.packet() + 20 + MAP_LEN,
    Stick::Right.packet() + 20..Stick::Right.packet() + 20 + MAP_LEN,
];

/// `rawEnabled`: shown as on while `stick_en` is clear.
pub(super) fn decode_raw(b: &[u8]) -> bool {
    b[0] == 0 || b[1] != 0
}

pub(super) fn encode_raw(on: bool, out: &mut [u8]) {
    super::analog::enable(&mut out[0]);
    out[1] = u8::from(on);
}
