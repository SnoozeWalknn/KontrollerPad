//! Command builders, ported from the official `ia` table. Forbidden operations
//! (quick update, upgrade, calibration, set device id) have no builder.
use crate::bank::{Bank, SwitchTarget};
use crate::consts::{CHUNK, REPORT_OUT};
use crate::report::OutReport;

/// Macro-record paddle; the official `FL1`/`FR1` keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Paddle {
    L4,
    R4,
}

fn cmd(bytes: &[u8]) -> OutReport {
    let mut b = [0u8; 8];
    b[0] = REPORT_OUT;
    b[1..=bytes.len()].copy_from_slice(bytes);
    OutReport::from_prefix(&b[..=bytes.len()])
}

/// `[0x0F, op, bank, off_hi, off_lo, len]` followed by `data`.
fn frame(op: u8, bank: Bank, offset: usize, len: usize, data: &[u8]) -> OutReport {
    let mut b = [0u8; 6 + CHUNK];
    let [hi, lo] = (offset as u16).to_be_bytes();
    b[..6].copy_from_slice(&[REPORT_OUT, op, bank.id(), hi, lo, len as u8]);
    b[6..6 + data.len()].copy_from_slice(data);
    OutReport::from_prefix(&b)
}

/// Splits `offset..offset + len` into frames; panics if it leaves the bank image.
fn frames(op: u8, bank: Bank, offset: u16, len: usize, data: Option<&[u8]>) -> Vec<OutReport> {
    let start = offset as usize;
    assert!(
        start + len <= bank.image_len(),
        "range {start}+{len} exceeds {bank:?} image of {} bytes",
        bank.image_len()
    );
    (0..len.div_ceil(CHUNK))
        .map(|i| {
            let at = i * CHUNK;
            let n = (len - at).min(CHUNK);
            let payload = data.map_or(&[][..], |d| &d[at..at + n]);
            frame(op, bank, start + at, n, payload)
        })
        .collect()
}

pub fn heartbeat(seq: u8) -> OutReport {
    cmd(&[242, seq])
}

/// Reads the whole bank image (op 4).
pub fn read_image(bank: Bank) -> Vec<OutReport> {
    frames(4, bank, 0, bank.image_len(), None)
}

/// Writes `data` at `offset` (op 3).
pub fn write_range(bank: Bank, offset: u16, data: &[u8]) -> Vec<OutReport> {
    frames(3, bank, offset, data.len(), Some(data))
}

/// Asks the pad to apply `len` bytes at `offset` (op 16).
pub fn refresh_range(bank: Bank, offset: u16, len: u16) -> Vec<OutReport> {
    frames(16, bank, offset, len as usize, None)
}

pub fn switch_profile(target: SwitchTarget) -> OutReport {
    cmd(&[7, target.bank().id()])
}

pub fn read_fw_version() -> OutReport {
    cmd(&[9])
}

pub fn read_current_profile() -> OutReport {
    cmd(&[11])
}

pub fn set_light_status(on: bool, mode: u8) -> OutReport {
    cmd(&[13, on as u8, mode])
}

pub fn vibrate(left: u8, right: u8) -> OutReport {
    cmd(&[32, 102, 85, left, right])
}

pub fn set_macro_record(paddle: Paddle, state: u8) -> OutReport {
    let p = match paddle {
        Paddle::L4 => 1,
        Paddle::R4 => 2,
    };
    cmd(&[22, p, state])
}
