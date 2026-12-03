//! Motion (gyro) packets: `sensor_profile_status` (`activateBehavior`), `sensor_quick_key_value`
//! (`triggerKey`), `active_axis` (`orientation`), then the shared deadzone, curve and output modules
//! (`analog`). Layout from `b`/`U` (prettified 5916-5990); app view and write in `g`/`v` (5493-5507,
//! 5632-5648).
use std::ops::Range;

use super::analog::MAP_LEN;
use super::sticks::{STICK_LEN, STICKS_START};

/// A motion-control mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MotionKind {
    Aim,
    Tilt,
}

const MOTION_START: usize = STICKS_START + 2 * STICK_LEN;
const MOTION_LEN: usize = 33;
const _: () = assert!(MOTION_START + 2 * MOTION_LEN == 680);

impl MotionKind {
    pub const ALL: [MotionKind; 2] = [MotionKind::Aim, MotionKind::Tilt];

    /// The official `hn.Motion` name.
    pub(super) fn js_name(self) -> &'static str {
        match self {
            MotionKind::Aim => "Aim",
            MotionKind::Tilt => "Tilt",
        }
    }

    pub(super) const fn packet(self) -> usize {
        MOTION_START + self as usize * MOTION_LEN
    }
}

const fn byte(m: MotionKind, i: usize) -> Range<usize> {
    m.packet() + i..m.packet() + i + 1
}

pub(super) static ACTIVATION: [Range<usize>; 2] =
    [byte(MotionKind::Aim, 0), byte(MotionKind::Tilt, 0)];
pub(super) static KEY: [Range<usize>; 2] = [byte(MotionKind::Aim, 1), byte(MotionKind::Tilt, 1)];
pub(super) static ORIENTATION: [Range<usize>; 2] =
    [byte(MotionKind::Aim, 2), byte(MotionKind::Tilt, 2)];
pub(super) static OUTPUT: [Range<usize>; 2] = [
    MotionKind::Aim.packet() + 21..MotionKind::Aim.packet() + 21 + MAP_LEN,
    MotionKind::Tilt.packet() + 21..MotionKind::Tilt.packet() + 21 + MAP_LEN,
];

/// `orientation` from `active_axis`: both low bits → 2, bit 0 → 1, bit 1 → 0; neither → the raw byte.
pub(super) fn decode_orientation(axis: u8) -> u8 {
    match axis & 3 {
        3 => 2,
        1 => 1,
        2 => 0,
        _ => axis,
    }
}

/// `active_axis` for `orientation`; the official app stores any other orientation as 0.
pub(super) fn encode_orientation(orientation: u8) -> u8 {
    match orientation {
        0 => 2,
        1 => 1,
        2 => 3,
        _ => 0,
    }
}
