//! `Session` sends one acked request at a time and only accepts replies that match it.
use std::time::{Duration, Instant};

use gamesir_proto::bank::{Bank, Slot, SwitchTarget};
use gamesir_proto::commands::{self, Paddle};
use gamesir_proto::fake_pad::FakePad;
use gamesir_proto::report::OutReport;
use gamesir_proto::session::{Request, Session, SessionEvent};

fn profile(n: u8) -> Bank {
    Bank::Profile(Slot::new(n).unwrap())
}

const BANKS: [u8; 6] = [1, 2, 3, 4, 5, 32];

fn image(bank: Bank) -> Vec<u8> {
    (0..bank.image_len())
        .map(|i| (i * 31 + bank.id() as usize * 7) as u8)
        .collect()
}

fn pad() -> FakePad {
    FakePad::new(BANKS.map(|id| {
        let bank = Bank::from_id(id).unwrap();
        (bank, image(bank))
    }))
}

struct Clock(Instant);

impl Clock {
    fn at(&self, ms: u64) -> Instant {
        self.0 + Duration::from_millis(ms)
    }
}

fn clock() -> Clock {
    Clock(Instant::now())
}

/// A reply report, zero-padded to 64 bytes.
fn reply(prefix: &[u8]) -> [u8; 64] {
    let mut r = [0; 64];
    r[..prefix.len()].copy_from_slice(prefix);
    r
}

/// `[0x10, op, bank, off_hi, off_lo, len, data...]`.
fn data_reply(op: u8, bank: Bank, offset: u16, data: &[u8]) -> [u8; 64] {
    let [hi, lo] = offset.to_be_bytes();
    let mut r = reply(&[0x10, op, bank.id(), hi, lo, data.len() as u8]);
    r[6..6 + data.len()].copy_from_slice(data);
    r
}

/// Transmits everything due at `now`, answering each report through `pad`.
fn drive(s: &mut Session, pad: &mut FakePad, now: Instant) -> Vec<OutReport> {
    let mut sent = Vec::new();
    while let Some(out) = s.poll_transmit(now) {
        for r in pad.respond(&out) {
            s.handle_input(&r, now);
        }
        sent.push(out);
    }
    sent
}

fn events(s: &mut Session) -> Vec<SessionEvent> {
    std::iter::from_fn(|| s.poll_event()).collect()
}

fn unfocused(now: Instant) -> Session {
    let mut s = Session::new();
    s.request(Request::SetFocused(false), now);
    s
}

fn connected(c: &Clock) -> (Session, FakePad) {
    let (mut s, mut p) = (unfocused(c.at(0)), pad());
    s.connect(c.at(0));
    drive(&mut s, &mut p, c.at(0));
    assert_eq!(events(&mut s).len(), 8);
    (s, p)
}

#[test]
fn connect_loads_all_banks_in_order() {
    let c = clock();
    let (mut s, mut p) = (Session::new(), pad());
    s.connect(c.at(0));
    let sent = drive(&mut s, &mut p, c.at(0));

    let mut expected = vec![commands::heartbeat(0)];
    for id in BANKS {
        expected.extend(commands::read_image(Bank::from_id(id).unwrap()));
    }
    expected.extend([
        commands::read_fw_version(),
        commands::read_current_profile(),
    ]);
    assert_eq!(sent, expected);

    let mut want: Vec<SessionEvent> = BANKS
        .iter()
        .map(|&id| {
            let bank = Bank::from_id(id).unwrap();
            SessionEvent::ImageLoaded {
                bank,
                bytes: image(bank),
            }
        })
        .collect();
    want.push(SessionEvent::Firmware {
        device: "1.0.2.7".into(),
        dongle: "0.3.1.0".into(),
    });
    want.push(SessionEvent::CurrentProfile(profile(1)));
    assert_eq!(events(&mut s), want);
}

#[test]
fn foreign_replies_are_ignored() {
    let c = clock();
    let (mut s, mut p) = (unfocused(c.at(0)), pad());
    s.connect(c.at(0));
    let junk = [0xEE; 58];
    while let Some(out) = s.poll_transmit(c.at(0)) {
        let b = out.as_bytes();
        if b[1] == 4 && b[2] == 1 {
            let offset = u16::from_be_bytes([b[3], b[4]]);
            // Bank 2 at the same offset, bank 1 at the wrong offset or length, and acks.
            p.push_unsolicited(data_reply(5, profile(2), offset, &junk));
            p.push_unsolicited(data_reply(
                5,
                profile(1),
                offset + 58,
                &junk[..b[5] as usize],
            ));
            p.push_unsolicited(data_reply(
                5,
                profile(1),
                offset,
                &junk[..b[5] as usize - 1],
            ));
            p.push_unsolicited(data_reply(17, profile(1), offset, &junk[..b[5] as usize]));
            p.push_unsolicited(reply(&[0x10, 6, 0]));
            p.push_unsolicited(reply(&[0x10, 12, 3]));
        }
        for r in p.respond(&out) {
            s.handle_input(&r, c.at(0));
        }
    }
    let ev = events(&mut s);
    assert_eq!(ev.len(), 8, "{ev:?}");
    for (id, e) in BANKS.iter().zip(&ev) {
        let bank = Bank::from_id(*id).unwrap();
        assert_eq!(
            *e,
            SessionEvent::ImageLoaded {
                bank,
                bytes: image(bank)
            }
        );
    }
    assert_eq!(ev[7], SessionEvent::CurrentProfile(profile(1)));
}

#[test]
fn resend_after_200ms_and_fail_after_10_sends() {
    let c = clock();
    let mut s = unfocused(c.at(0));
    let write = Request::Write {
        bank: profile(4),
        offset: 0,
        data: vec![1, 2, 3],
    };
    s.request(write, c.at(0));
    let frame = commands::write_range(profile(4), 0, &[1, 2, 3])[0];

    let mut sends = Vec::new();
    let mut failed_at = None;
    for ms in (0..=4000).step_by(10) {
        while let Some(out) = s.poll_transmit(c.at(ms)) {
            assert_eq!(out, frame);
            sends.push(ms);
        }
        for e in events(&mut s) {
            assert!(matches!(e, SessionEvent::Failed { .. }), "{e:?}");
            assert!(failed_at.replace(ms).is_none(), "failed twice");
        }
    }
    assert_eq!(sends, (0..10).map(|i| i * 200).collect::<Vec<u64>>());
    assert_eq!(failed_at, Some(2000));
}

#[test]
fn failure_moves_on_to_the_next_request() {
    let c = clock();
    let mut s = unfocused(c.at(0));
    let data = vec![7; 100];
    s.request(
        Request::Write {
            bank: profile(4),
            offset: 0,
            data: data.clone(),
        },
        c.at(0),
    );
    s.request(Request::Switch(SwitchTarget::Shift), c.at(0));
    for ms in (0..=1800).step_by(200) {
        assert!(s.poll_transmit(c.at(ms)).is_some());
    }
    // The rest of the failed write is dropped; the switch goes out next.
    assert_eq!(
        s.poll_transmit(c.at(2000)),
        Some(commands::switch_profile(SwitchTarget::Shift))
    );
    assert!(matches!(events(&mut s)[..], [SessionEvent::Failed { .. }]));
}

#[test]
fn busy_ack_resends() {
    let c = clock();
    let mut s = unfocused(c.at(0));
    s.request(
        Request::Write {
            bank: profile(3),
            offset: 600,
            data: vec![5; 80],
        },
        c.at(0),
    );
    let frames = commands::write_range(profile(3), 600, &[5; 80]);
    assert_eq!(s.poll_transmit(c.at(0)), Some(frames[0]));
    s.handle_input(&reply(&[0x10, 6, 1]), c.at(10));
    assert_eq!(s.poll_transmit(c.at(199)), None);
    assert_eq!(events(&mut s), []);
    assert_eq!(s.poll_transmit(c.at(200)), Some(frames[0]));
    s.handle_input(&reply(&[0x10, 6, 0]), c.at(210));
    assert_eq!(s.poll_transmit(c.at(210)), Some(frames[1]));
    assert_eq!(events(&mut s), []);
    s.handle_input(&reply(&[0x10, 6, 0]), c.at(220));
    assert_eq!(s.poll_transmit(c.at(220)), None);
    assert_eq!(
        events(&mut s),
        [SessionEvent::WriteAcked { bank: profile(3) }]
    );
}

#[test]
fn write_and_switch_reach_the_pad() {
    let c = clock();
    let (mut s, mut p) = connected(&c);
    s.request(
        Request::Write {
            bank: Bank::Light,
            offset: 500,
            data: vec![0xAB; 135],
        },
        c.at(0),
    );
    s.request(
        Request::Switch(SwitchTarget::Profile(Slot::new(2).unwrap())),
        c.at(0),
    );
    let sent = drive(&mut s, &mut p, c.at(0));
    assert_eq!(
        sent.last(),
        Some(&commands::switch_profile(SwitchTarget::Profile(
            Slot::new(2).unwrap()
        )))
    );
    assert_eq!(
        events(&mut s),
        [SessionEvent::WriteAcked { bank: Bank::Light }]
    );
    let mut want = image(Bank::Light);
    want[500..].fill(0xAB);
    assert_eq!(p.image(Bank::Light), want);
}

#[test]
fn verify_compares_refreshed_bytes() {
    let c = clock();
    let (mut s, mut p) = connected(&c);
    let bank = profile(2);
    let good = image(bank)[10..130].to_vec();
    let mut bad = good.clone();
    bad[119] ^= 1;
    s.request(
        Request::Verify {
            bank,
            offset: 10,
            expected: good,
        },
        c.at(0),
    );
    s.request(
        Request::Verify {
            bank,
            offset: 10,
            expected: bad,
        },
        c.at(0),
    );
    let sent = drive(&mut s, &mut p, c.at(0));
    let refresh = commands::refresh_range(bank, 10, 120);
    assert_eq!(sent, [refresh.clone(), refresh].concat());
    assert_eq!(
        events(&mut s),
        [
            SessionEvent::Verified { bank, ok: true },
            SessionEvent::Verified { bank, ok: false }
        ]
    );
}

#[test]
fn profile_changed_triggers_refresh() {
    let c = clock();
    let (mut s, mut p) = connected(&c);
    let bank = profile(3);
    s.request(
        Request::Write {
            bank,
            offset: 100,
            data: vec![9; 70],
        },
        c.at(0),
    );
    drive(&mut s, &mut p, c.at(0));
    assert_eq!(events(&mut s), [SessionEvent::WriteAcked { bank }]);

    s.handle_input(&reply(&[0x10, 15, 3, 0, 100, 0, 70]), c.at(0));
    let sent = drive(&mut s, &mut p, c.at(0));
    assert_eq!(sent, commands::refresh_range(bank, 100, 70));
    assert_eq!(
        events(&mut s),
        [SessionEvent::ImageRefreshed {
            bank,
            offset: 100,
            bytes: vec![9; 70]
        }]
    );

    // Bank 48 is the active-profile index.
    s.handle_input(&reply(&[0x10, 15, 48, 0, 0, 0, 1]), c.at(0));
    assert_eq!(
        drive(&mut s, &mut p, c.at(0)),
        [commands::read_current_profile()]
    );
    assert_eq!(events(&mut s), [SessionEvent::CurrentProfile(profile(1))]);

    // Unknown banks, empty and out-of-image ranges are ignored.
    for r in [
        [0x10, 15, 6, 0, 0, 0, 1],
        [0x10, 15, 1, 0, 0, 0, 0],
        [0x10, 15, 1, 2, 0x80, 0, 41],
        [0x10, 15, 32, 0, 0, 2, 124],
    ] {
        s.handle_input(&reply(&r), c.at(0));
    }
    assert_eq!(drive(&mut s, &mut p, c.at(0)), []);
    assert_eq!(events(&mut s), []);
}

#[test]
fn current_profile_shift_is_not_forced() {
    let c = clock();
    let mut s = unfocused(c.at(0));
    let changed = reply(&[0x10, 15, 48, 0, 0, 0, 1]);
    let cases: [(&[u8], Option<Bank>); 5] = [
        (&[0x10, 12, 5], Some(Bank::Shift)),
        (&[0x10, 12, 0], Some(profile(1))),
        (&[0x10, 12, 4], Some(profile(4))),
        (&[0x10, 12, 7], None),
        // A short report reads missing bytes as 0.
        (&[0x10, 12], Some(profile(1))),
    ];
    for (r, want) in cases {
        s.handle_input(&changed, c.at(0));
        assert_eq!(
            s.poll_transmit(c.at(0)),
            Some(commands::read_current_profile())
        );
        s.handle_input(r, c.at(0));
        let ev = events(&mut s);
        match want {
            Some(bank) => assert_eq!(ev, [SessionEvent::CurrentProfile(bank)]),
            None => assert!(matches!(ev[..], [SessionEvent::Failed { .. }]), "{ev:?}"),
        }
    }
    for ms in (0..=3000).step_by(100) {
        assert_eq!(s.poll_transmit(c.at(ms)), None, "no forced switch");
    }
}

#[test]
fn vibrate_stops_after_duration() {
    let c = clock();
    let mut s = unfocused(c.at(0));
    let vibrate = |left, right, ms| Request::Vibrate {
        left,
        right,
        duration: Duration::from_millis(ms),
    };
    s.request(vibrate(100, 50, 300), c.at(0));
    assert_eq!(s.poll_transmit(c.at(0)), Some(commands::vibrate(100, 50)));
    assert_eq!(s.poll_transmit(c.at(299)), None);
    assert_eq!(s.poll_transmit(c.at(300)), Some(commands::vibrate(0, 0)));

    // A new vibration replaces the pending stop; zero duration means 1 s.
    s.request(vibrate(1, 2, 300), c.at(400));
    assert_eq!(s.poll_transmit(c.at(400)), Some(commands::vibrate(1, 2)));
    s.request(vibrate(3, 4, 0), c.at(500));
    assert_eq!(s.poll_transmit(c.at(500)), Some(commands::vibrate(3, 4)));
    assert_eq!(s.poll_transmit(c.at(1499)), None);
    assert_eq!(s.poll_transmit(c.at(1500)), Some(commands::vibrate(0, 0)));
    for ms in (1500..=4000).step_by(100) {
        assert_eq!(s.poll_transmit(c.at(ms)), None);
    }
    assert_eq!(events(&mut s), []);
}

#[test]
fn vibrate_zero_cancels_pending_stop_and_duration_starts_at_transmit() {
    let c = clock();
    let mut s = unfocused(c.at(0));
    let vibrate = |left, right, ms| Request::Vibrate {
        left,
        right,
        duration: Duration::from_millis(ms),
    };
    // Requested at t=0, transmitted at t=50: stop must happen at t=50+150=200, not t=150.
    s.request(vibrate(200, 100, 150), c.at(0));
    assert_eq!(s.poll_transmit(c.at(50)), Some(commands::vibrate(200, 100)));
    assert_eq!(s.poll_transmit(c.at(199)), None);
    assert_eq!(s.poll_transmit(c.at(200)), Some(commands::vibrate(0, 0)));

    // Explicit zero stop cancels any pending timer and schedules no redundant stop later.
    s.request(vibrate(255, 255, 500), c.at(300));
    assert_eq!(
        s.poll_transmit(c.at(300)),
        Some(commands::vibrate(255, 255))
    );
    s.request(vibrate(0, 0, 0), c.at(400));
    assert_eq!(s.poll_transmit(c.at(400)), Some(commands::vibrate(0, 0)));
    for ms in (410..=2000).step_by(50) {
        assert_eq!(s.poll_transmit(c.at(ms)), None);
    }
}

#[test]
fn light_and_macro_record_need_no_ack() {
    let c = clock();
    let mut s = unfocused(c.at(0));
    s.request(Request::SetLightStatus { on: true, frame: 3 }, c.at(0));
    s.request(
        Request::SetMacroRecord {
            paddle: Paddle::R4,
            on: true,
        },
        c.at(0),
    );
    assert_eq!(
        s.poll_transmit(c.at(0)),
        Some(commands::set_light_status(true, 3))
    );
    assert_eq!(
        s.poll_transmit(c.at(0)),
        Some(commands::set_macro_record(Paddle::R4, 1))
    );
    for ms in (0..=3000).step_by(100) {
        assert_eq!(s.poll_transmit(c.at(ms)), None);
    }
    assert_eq!(events(&mut s), []);
}

#[test]
fn heartbeat_every_second_while_focused() {
    let c = clock();
    let mut s = Session::new();
    let mut beats = Vec::new();
    let mut run = |s: &mut Session, range: std::ops::RangeInclusive<u64>| {
        for ms in range.step_by(10) {
            while let Some(out) = s.poll_transmit(c.at(ms)) {
                assert_eq!(out, commands::heartbeat(0));
                beats.push(ms);
            }
        }
    };
    run(&mut s, 0..=3500);
    s.request(Request::SetFocused(false), c.at(3500));
    run(&mut s, 3500..=7500);
    s.request(Request::SetFocused(true), c.at(7500));
    run(&mut s, 7500..=8000);
    assert_eq!(beats, [1000, 2000, 3000, 8000]);
    assert_eq!(events(&mut s), []);
}

#[test]
fn key_state_reports_are_forwarded() {
    let c = clock();
    let mut s = unfocused(c.at(0));
    let mut r = reply(&[0x12, 1, 2, 3]);
    s.handle_input(&r, c.at(0));
    s.handle_input(&r, c.at(0));
    r[53] = 0x10;
    s.handle_input(&r, c.at(0));
    assert_eq!(
        events(&mut s),
        [
            SessionEvent::KeyState(reply(&[0x12, 1, 2, 3]).to_vec()),
            SessionEvent::KeyState(r.to_vec())
        ]
    );
}
