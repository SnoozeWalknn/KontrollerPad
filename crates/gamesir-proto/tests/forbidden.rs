//! No builder can put a forbidden operation on the wire.
use gamesir_proto::bank::{Bank, Slot, SwitchTarget};
use gamesir_proto::commands::{self, Paddle};
use gamesir_proto::report::OutReport;

fn all_banks() -> Vec<Bank> {
    let mut v: Vec<Bank> = (1..=4)
        .map(|n| Bank::Profile(Slot::new(n).unwrap()))
        .collect();
    v.extend([Bank::Shift, Bank::Light]);
    v
}

#[test]
fn no_builder_emits_forbidden_ops() {
    let mut reports: Vec<OutReport> = Vec::new();
    for b in [0, 1, 254, 255] {
        reports.push(commands::heartbeat(b));
        reports.push(commands::set_light_status(false, b));
        reports.push(commands::set_light_status(true, b));
        reports.push(commands::vibrate(b, b));
        reports.push(commands::set_macro_record(Paddle::L4, b));
        reports.push(commands::set_macro_record(Paddle::R4, b));
    }
    reports.push(commands::read_fw_version());
    reports.push(commands::read_current_profile());
    reports.push(commands::switch_profile(SwitchTarget::Shift));
    for bank in all_banks() {
        if let Bank::Profile(slot) = bank {
            reports.push(commands::switch_profile(SwitchTarget::Profile(slot)));
        }
        let len = bank.image_len() as u16;
        reports.extend(commands::read_image(bank));
        let image = vec![0xFFu8; len as usize];
        for off in [0, 1, 57, 58, 0x039E - 58, len - 1] {
            if off >= len {
                continue;
            }
            let rest = len - off;
            for n in [1, 58, 59, rest] {
                let n = n.min(rest);
                reports.extend(commands::write_range(bank, off, &image[..n as usize]));
                reports.extend(commands::refresh_range(bank, off, n));
            }
        }
    }
    assert!(reports.len() > 300);
    for r in &reports {
        let b = r.as_bytes();
        assert!(![23, 252, 253].contains(&b[1]), "forbidden op in {b:?}");
        let offset = u16::from_be_bytes([b[3], b[4]]);
        assert!(
            !(b[1] == 3 && offset == 0x039E),
            "set-device-id write in {b:?}"
        );
    }
}

#[test]
#[should_panic]
fn write_past_image_end_panics() {
    commands::write_range(Bank::Light, 600, &[0; 36]);
}

#[test]
#[should_panic]
fn set_device_id_offset_panics() {
    commands::write_range(Bank::Profile(Slot::new(4).unwrap()), 0x039E, &[1]);
}
