//! Protocol constants (official `En.Values` and USB identity).

/// GameSir USB vendor id.
pub const VID: u16 = 0x3537;
/// Known Cyclone 2 product ids (wired and 2.4 GHz dongle variants).
pub const PIDS: [u16; 5] = [0x101D, 0x102A, 0x1053, 0x100B, 0x0575];
/// Image length of profile banks 1–4 and Shift.
pub const PROFILE_LEN: usize = 680;
/// Image length of the Light bank.
pub const LIGHT_LEN: usize = 635;
/// Payload bytes per read/write frame.
pub const CHUNK: usize = 58;
/// Every HID report is this long, report id included.
pub const REPORT_LEN: usize = 64;
/// Output (command) report id.
pub const REPORT_OUT: u8 = 0x0F;
/// Reply report id.
pub const REPORT_REPLY: u8 = 0x10;
/// Key/RGB state report id.
pub const REPORT_STATE: u8 = 0x12;
/// Pseudo-bank meaning "the currently active profile".
pub const CURRENT_BANK: u8 = 48;
