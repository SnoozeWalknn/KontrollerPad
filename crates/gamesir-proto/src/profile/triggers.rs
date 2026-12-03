//! L2/R2 trigger packets past the key part `keys` owns: `hairTrigger` (`quick_trigger`), and the deadzone and
//! curve (`analog`). Layout from `k`/`M` (prettified 5754-5831); app view and write in `p`/`R`
//! (5459-5477, 5607-5621).
use super::keys::{TRIGGER_LEN, TRIGGERS_START};

/// An analog trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Trigger {
    Left,
    Right,
}

impl Trigger {
    pub const ALL: [Trigger; 2] = [Trigger::Left, Trigger::Right];

    /// The official `hn.Button` name.
    pub(super) fn js_name(self) -> &'static str {
        match self {
            Trigger::Left => "L2",
            Trigger::Right => "R2",
        }
    }

    pub(super) const fn packet(self) -> usize {
        TRIGGERS_START + self as usize * TRIGGER_LEN
    }

    /// `quick_trigger_status`, `quick_trigger_start_value`, `quick_trigger_end_value`.
    const fn quick(self) -> usize {
        self.packet() + 12
    }
}

/// `hairTrigger`: the trigger reports full press past `begin` (`quick_trigger`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HairTrigger {
    pub enabled: bool,
    /// 1 or 2; the official app stores any other mode as neither.
    pub mode: u8,
    pub begin: u8,
    pub end: u8,
}

pub(super) static HAIR: [std::ops::Range<usize>; 2] = [
    Trigger::Left.quick()..Trigger::Left.quick() + 3,
    Trigger::Right.quick()..Trigger::Right.quick() + 3,
];

const ENABLED: u8 = 1 << 7;

/// As the official app shows it: bit 7 enables, bit 0 is mode 1 and bit 1 mode 2.
pub(super) fn decode_hair(b: &[u8]) -> HairTrigger {
    if b[0] & ENABLED == 0 {
        return HairTrigger {
            enabled: false,
            mode: 1,
            begin: 10,
            end: 90,
        };
    }
    HairTrigger {
        enabled: true,
        mode: if b[0] & 1 != 0 || b[0] & 2 == 0 { 1 } else { 2 },
        begin: b[1],
        end: b[2],
    }
}

/// A disabled hair trigger writes only the status, keeping the stored range.
pub(super) fn encode_hair(h: &HairTrigger, out: &mut [u8]) {
    if !h.enabled {
        out[0] = 0;
        return;
    }
    out[0] = ENABLED
        | match h.mode {
            1 => 1,
            2 => 2,
            _ => 0,
        };
    out[1] = h.begin;
    out[2] = h.end;
}
