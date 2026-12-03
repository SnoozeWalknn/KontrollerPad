//! `Fun_Data.extend_module`: six bytes after the audio settings (prettified 10716-10723).
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Extend {
    /// A flag.
    ShiftEnable,
    ShiftValue,
    /// A flag.
    DpadDiagonalLock,
    /// A flag: swap A/B and X/Y in XInput mode.
    XinputAbxySwap,
    /// A flag: swap A/B and X/Y in Switch mode.
    SwitchAbxySwap,
    ReportRate,
}

impl Extend {
    pub const ALL: [Extend; 6] = [
        Extend::ShiftEnable,
        Extend::ShiftValue,
        Extend::DpadDiagonalLock,
        Extend::XinputAbxySwap,
        Extend::SwitchAbxySwap,
        Extend::ReportRate,
    ];

    pub(super) fn js_key(self) -> &'static str {
        match self {
            Extend::ShiftEnable => "shiftEnable",
            Extend::ShiftValue => "shiftValue",
            Extend::DpadDiagonalLock => "dpadDiagonalLockEnable",
            Extend::XinputAbxySwap => "xinputAbxyChange",
            Extend::SwitchAbxySwap => "switchAbxyChange",
            Extend::ReportRate => "reportRate",
        }
    }

    pub(super) fn is_flag(self) -> bool {
        !matches!(self, Extend::ShiftValue | Extend::ReportRate)
    }
}

pub(super) static RANGES: [Range<usize>; 6] = [41..42, 42..43, 43..44, 44..45, 45..46, 46..47];
