//! Live `0x12` gamepad key/RGB state report parser.
//!
//! Ported from the official `ie` + `Ba.push` (prettified 6163-6219, 11783-11796) and
//! `Ha.parseGamepadState` (prettified 12200-12235).
use std::fmt;

use crate::commands::Paddle;
use crate::consts::{REPORT_LEN, REPORT_STATE};
use crate::profile::Button;

const _: () = {
    assert!(Button::ALL.len() <= 32);
};

/// Bitmask of currently pressed configurable [`Button`]s.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ButtonSet(u32);

impl ButtonSet {
    pub const EMPTY: ButtonSet = ButtonSet(0);

    const fn mask(button: Button) -> u32 {
        1u32 << (button as u8)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    pub const fn contains(self, button: Button) -> bool {
        self.0 & Self::mask(button) != 0
    }

    pub fn insert(&mut self, button: Button) {
        self.0 |= Self::mask(button);
    }

    pub fn remove(&mut self, button: Button) {
        self.0 &= !Self::mask(button);
    }

    pub fn iter(self) -> impl Iterator<Item = Button> {
        Button::ALL.into_iter().filter(move |&b| self.contains(b))
    }
}

impl FromIterator<Button> for ButtonSet {
    fn from_iter<T: IntoIterator<Item = Button>>(iter: T) -> Self {
        let mut set = ButtonSet::EMPTY;
        for b in iter {
            set.insert(b);
        }
        set
    }
}

impl fmt::Debug for ButtonSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ButtonSet(")?;
        f.debug_list().entries(self.iter()).finish()?;
        f.write_str(")")
    }
}

/// Parsed live `0x12` input report from the Cyclone 2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyState {
    /// Pressed configurable buttons (D-pad, face, shoulders, triggers-digital, stick clicks,
    /// Select/Start/Capture, and back paddles L4/R4).
    pub pressed: ButtonSet,
    /// Home (`PS`) button (byte 7 bit 0); excluded from `profile::Button`.
    pub home: bool,
    /// M button (byte 60 bit 5); excluded from `profile::Button`.
    pub m_button: bool,
    /// Left stick signed offset from center (`byte - 128`, in `-128..=127`).
    pub left_stick: (i16, i16),
    /// Right stick signed offset from center (`byte - 128`, in `-128..=127`).
    pub right_stick: (i16, i16),
    /// Left analog trigger (`0..=255`, byte 8).
    pub lt: u8,
    /// Right analog trigger (`0..=255`, byte 9).
    pub rt: u8,
    /// Charge state (byte 35).
    pub charge_state: u8,
    /// Battery level (byte 36).
    pub battery: u8,
    /// Macro recording active flag (byte 53 bits 0 or 1).
    pub macro_recording: bool,
    /// Paddle currently recording a macro (byte 53 bit 4 = L4, else bit 5 = R4).
    pub recording_paddle: Option<Paddle>,
    /// Active lighting slot reported by the pad (byte 37).
    pub config_index: u8,
    /// Live RGB colors in official `Ja` order:
    /// `[Home, LowerLeft, LowerRight, UpperLeft, UpperRight]` (bytes 38..53).
    pub rgb: [[u8; 3]; 5],
}

fn bit(byte: u8, shift: u8) -> bool {
    byte & (1 << shift) != 0
}

impl KeyState {
    /// Parses a 64-byte `0x12` key/RGB state report; returns `None` for any other report id or a
    /// report shorter than `REPORT_LEN` (64 bytes).
    pub fn parse(report: &[u8]) -> Option<KeyState> {
        if report.len() < REPORT_LEN || report[0] != REPORT_STATE {
            return None;
        }

        let mut pressed = ButtonSet::EMPTY;
        let hat = report[5] & 0x0F;
        if matches!(hat, 0 | 1 | 7) {
            pressed.insert(Button::Up);
        }
        if matches!(hat, 1..=3) {
            pressed.insert(Button::Right);
        }
        if matches!(hat, 3..=5) {
            pressed.insert(Button::Down);
        }
        if matches!(hat, 5..=7) {
            pressed.insert(Button::Left);
        }

        const BYTE_BITS: &[(usize, u8, Button)] = &[
            (5, 4, Button::X),
            (5, 5, Button::A),
            (5, 6, Button::B),
            (5, 7, Button::Y),
            (6, 0, Button::L1),
            (6, 1, Button::R1),
            (6, 2, Button::L2),
            (6, 3, Button::R2),
            (6, 4, Button::Select),
            (6, 5, Button::Start),
            (6, 6, Button::L3),
            (6, 7, Button::R3),
            (7, 1, Button::Capture),
            // `Ba.push` reads FL1/FR1/M from `report.slice(53, 63)[7]`, i.e. byte 60.
            (60, 3, Button::L4),
            (60, 4, Button::R4),
        ];
        for &(idx, shift, button) in BYTE_BITS {
            if bit(report[idx], shift) {
                pressed.insert(button);
            }
        }

        let b53 = report[53];
        let recording_paddle = if bit(b53, 4) {
            Some(Paddle::L4)
        } else if bit(b53, 5) {
            Some(Paddle::R4)
        } else {
            None
        };

        let rgb = std::array::from_fn(|i| {
            let off = 38 + i * 3;
            [report[off], report[off + 1], report[off + 2]]
        });

        Some(KeyState {
            pressed,
            home: bit(report[7], 0),
            m_button: bit(report[60], 5),
            left_stick: (i16::from(report[1]) - 128, i16::from(report[2]) - 128),
            right_stick: (i16::from(report[3]) - 128, i16::from(report[4]) - 128),
            lt: report[8],
            rt: report[9],
            charge_state: report[35],
            battery: report[36],
            macro_recording: bit(b53, 0) || bit(b53, 1),
            recording_paddle,
            config_index: report[37],
            rgb,
        })
    }

    /// Normalizes a centered stick axis (`-128..=127`) to `-1.0..=1.0`, matching the official `ie`
    /// helper (`Math.round(1e4 * t / 127) / 1e4` for `t > 0`, `/ 128` for `t < 0`).
    pub fn normalize_axis(axis: i16) -> f64 {
        if axis == 0 {
            return 0.0;
        }
        let denom = if axis > 0 { 127.0 } else { 128.0 };
        let scaled = (10_000.0 * f64::from(axis)) / denom;
        // JS `Math.round` rounds half toward +infinity: `floor(x + 0.5)`.
        (scaled + 0.5).floor() / 10_000.0
    }
}
