//! `Fun_Data.motor_module`: rumble intensity of the four motors (prettified 10703-10708).
use std::ops::Range;

/// A rumble motor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Motor {
    Left,
    Right,
    LeftTrigger,
    RightTrigger,
}

impl Motor {
    pub const ALL: [Motor; 4] = [
        Motor::Left,
        Motor::Right,
        Motor::LeftTrigger,
        Motor::RightTrigger,
    ];

    pub(super) fn js_key(self) -> &'static str {
        match self {
            Motor::Left => "leftMotor",
            Motor::Right => "rightMotor",
            Motor::LeftTrigger => "ltMotor",
            Motor::RightTrigger => "rtMotor",
        }
    }
}

pub(super) static RANGES: [Range<usize>; 4] = [32..33, 33..34, 34..35, 35..36];

/// What the official app stores for intensity `raw`: its level `L(raw)` (0..=4) written back as
/// `D(level)` (prettified 5649-5654), i.e. the 25 % step at or below `raw`, at most 100.
pub(super) fn snap(raw: u8) -> u8 {
    raw.min(100) / 25 * 25
}
