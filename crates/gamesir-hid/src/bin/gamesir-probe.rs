//! Read-only probe: prints the pad, firmware, active profile and other holders of the device,
//! and optionally dumps the six bank images and raw key-state frames.
//!
//! Usage: `gamesir-probe [--dump DIR] [--keys N]`
//!
//! `--dump DIR` writes `bank-{1,2,3,4,5,32}.bin` to `DIR`. `--keys N` then captures `N`
//! consecutive key-state reports (`0x12`), 64 raw bytes each, to `DIR/keys.bin` (the current
//! directory without `--dump`).
//!
//! The probe never writes to the pad: requests go through [`submit`], which accepts only
//! `Request::Reread`, and every outgoing report passes [`assert_read_only`] before it reaches
//! the transport.
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use gamesir_hid::HidrawTransport;
use gamesir_hid::{HidError, Transport, discover, other_holders};
use gamesir_proto::bank::Bank;
use gamesir_proto::consts::{REPORT_LEN, REPORT_STATE};
use gamesir_proto::report::OutReport;
use gamesir_proto::session::{Request, Session, SessionEvent};

const BANKS: [u8; 6] = [1, 2, 3, 4, 5, 32];
const READ_TIMEOUT: Duration = Duration::from_millis(10);
const LOAD_DEADLINE: Duration = Duration::from_secs(10);
const KEYS_DEADLINE: Duration = Duration::from_secs(60);

/// Ops the probe may send: heartbeat, read image, read firmware, read active profile.
const READ_ONLY_OPS: [u8; 4] = [242, 4, 9, 11];

/// Queues `req`; only re-reads are allowed, anything else panics before it is queued.
fn submit(session: &mut Session, req: Request, now: Instant) {
    match req {
        Request::Reread(_) => session.request(req, now),
        Request::Write { .. }
        | Request::Verify { .. }
        | Request::Switch(_)
        | Request::Vibrate { .. }
        | Request::SetLightStatus { .. }
        | Request::SetMacroRecord { .. }
        | Request::SetFocused(_) => panic!("read-only probe refused {req:?}"),
    }
}

/// Panics unless `out` is a heartbeat or a read command.
fn assert_read_only(out: &OutReport) {
    let op = out.as_bytes()[1];
    assert!(
        READ_ONLY_OPS.contains(&op),
        "read-only probe refused to send op {op}"
    );
}

#[derive(Debug, Default)]
struct Probe {
    images: Vec<(Bank, Vec<u8>)>,
    firmware: Option<(String, String)>,
    current: Option<Bank>,
    /// Banks whose second read differed from the first.
    unstable: Vec<Bank>,
    keys: Vec<[u8; REPORT_LEN]>,
}

/// Sends what is due and feeds one read (if any) to the session; returns the raw report.
fn step<T: Transport>(
    t: &mut T,
    session: &mut Session,
) -> Result<Option<[u8; REPORT_LEN]>, HidError> {
    while let Some(out) = session.poll_transmit(Instant::now()) {
        assert_read_only(&out);
        t.write(&out)?;
    }
    let mut buf = [0u8; REPORT_LEN];
    let Some(n) = t.read(&mut buf, READ_TIMEOUT)? else {
        return Ok(None);
    };
    session.handle_input(&buf[..n], Instant::now());
    Ok(Some(buf))
}

/// Connects, loads every bank, the firmware and the active profile, then captures `keys`
/// key-state frames. Fails after the load or key deadline.
fn run<T: Transport>(t: &mut T, keys: usize) -> Result<Probe, String> {
    let mut session = Session::new();
    session.connect(Instant::now());
    let mut p = Probe::default();
    let start = Instant::now();
    while p.images.len() < BANKS.len() || p.firmware.is_none() || p.current.is_none() {
        if start.elapsed() > LOAD_DEADLINE {
            return Err(format!(
                "no complete reply within {LOAD_DEADLINE:?}: {} of {} banks, firmware {}, profile {}",
                p.images.len(),
                BANKS.len(),
                if p.firmware.is_some() {
                    "read"
                } else {
                    "missing"
                },
                if p.current.is_some() {
                    "read"
                } else {
                    "missing"
                },
            ));
        }
        step(t, &mut session).map_err(|e| e.to_string())?;
        while let Some(ev) = session.poll_event() {
            match ev {
                SessionEvent::ImageLoaded { bank, bytes } => p.images.push((bank, bytes)),
                SessionEvent::Firmware { device, dongle } => p.firmware = Some((device, dongle)),
                SessionEvent::CurrentProfile(bank) => p.current = Some(bank),
                SessionEvent::Failed { what } => return Err(what),
                _ => {}
            }
        }
    }
    // Read every bank a second time; a difference means another reader spliced into a reply.
    let now = Instant::now();
    for &(bank, _) in &p.images {
        submit(&mut session, Request::Reread(bank), now);
    }
    let mut reread = 0;
    while reread < p.images.len() {
        if now.elapsed() > LOAD_DEADLINE {
            return Err(format!(
                "re-read {reread} of {} banks within {LOAD_DEADLINE:?}",
                p.images.len()
            ));
        }
        step(t, &mut session).map_err(|e| e.to_string())?;
        while let Some(ev) = session.poll_event() {
            match ev {
                SessionEvent::ImageLoaded { bank, bytes } => {
                    reread += 1;
                    if p.images
                        .iter()
                        .any(|(b, first)| *b == bank && *first != bytes)
                    {
                        p.unstable.push(bank);
                    }
                }
                SessionEvent::Failed { what } => return Err(what),
                _ => {}
            }
        }
    }
    let start = Instant::now();
    while p.keys.len() < keys {
        if start.elapsed() > KEYS_DEADLINE {
            return Err(format!(
                "captured {} of {keys} key-state frames within {KEYS_DEADLINE:?}",
                p.keys.len()
            ));
        }
        if let Some(r) = step(t, &mut session).map_err(|e| e.to_string())?
            && r[0] == REPORT_STATE
        {
            p.keys.push(r);
        }
        while session.poll_event().is_some() {}
    }
    Ok(p)
}

struct Args {
    dump: Option<PathBuf>,
    keys: usize,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        dump: None,
        keys: 0,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dump" => args.dump = Some(it.next().ok_or("--dump needs a directory")?.into()),
            "--keys" => {
                let n = it.next().ok_or("--keys needs a count")?;
                args.keys = n.parse().map_err(|_| format!("bad --keys count: {n}"))?;
            }
            _ => {
                return Err(format!(
                    "usage: gamesir-probe [--dump DIR] [--keys N]; got {a}"
                ));
            }
        }
    }
    Ok(args)
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("writing {}: {e}", path.display()))?;
    println!("wrote {} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn main_inner() -> Result<(), String> {
    let args = parse_args()?;
    let pads = discover();
    let Some(pad) = pads.first() else {
        return Err("no Cyclone 2 configuration interface (usage page 0xFFF0) found".into());
    };
    for p in &pads {
        println!(
            "pad: {} 3537:{:04x} {:?} uniq={:?} (descriptor has usage page 0xFFF0, output report 0x0F)",
            p.devnode.display(),
            p.pid,
            p.name,
            p.uniq
        );
    }
    let holders = other_holders(&pad.devnode);
    if holders.is_empty() {
        println!("holders: none");
    }
    for (pid, comm) in &holders {
        println!(
            "holders: warning: {} is also open in pid {pid} ({comm})",
            pad.devnode.display()
        );
    }
    let mut t = HidrawTransport::open(&pad.devnode).map_err(|e| e.to_string())?;
    if args.keys > 0 {
        println!(
            "press buttons now: capturing {} key-state frames",
            args.keys
        );
    }
    let p = run(&mut t, args.keys)?;
    let (device, dongle) = p.firmware.as_ref().expect("firmware loaded");
    println!("firmware: device {device:?}, dongle {dongle:?}");
    println!(
        "current profile: {:?} (bank {})",
        p.current.expect("profile"),
        p.current.expect("profile").id()
    );
    for (bank, bytes) in &p.images {
        println!("bank {}: {} bytes", bank.id(), bytes.len());
    }
    if p.unstable.is_empty() {
        println!("re-read: all banks identical");
    } else {
        return Err(format!(
            "re-read differed for {:?}; not dumping",
            p.unstable
        ));
    }
    if let Some(dir) = &args.dump {
        std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        for (bank, bytes) in &p.images {
            write_file(&dir.join(format!("bank-{}.bin", bank.id())), bytes)?;
        }
    }
    if args.keys > 0 {
        let path = args
            .dump
            .as_deref()
            .unwrap_or(Path::new("."))
            .join("keys.bin");
        write_file(&path, &p.keys.concat())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match main_inner() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gamesir-probe: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use gamesir_proto::bank::SwitchTarget;
    use gamesir_proto::commands;
    use gamesir_proto::fake_pad::FakePad;

    use super::*;

    struct FakeTransport {
        pad: FakePad,
        inbox: VecDeque<[u8; REPORT_LEN]>,
        /// Delivered once the inbox is empty after the second Light read (the last load reply).
        late: VecDeque<[u8; REPORT_LEN]>,
        sent: Vec<u8>,
        sent_frames: Vec<OutReport>,
    }

    impl Transport for FakeTransport {
        fn write(&mut self, r: &OutReport) -> Result<(), HidError> {
            self.sent.push(r.as_bytes()[1]);
            self.sent_frames.push(*r);
            self.inbox.extend(self.pad.respond(r));
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8; 64], _: Duration) -> Result<Option<usize>, HidError> {
            let reads_light = |o: &OutReport| o.as_bytes()[1] == 4 && o.as_bytes()[2] == 32;
            let light_reads = self.sent_frames.iter().filter(|o| reads_light(o)).count();
            if self.inbox.is_empty() && light_reads >= 2 * 11 {
                self.inbox.extend(self.late.pop_front());
            }
            Ok(self.inbox.pop_front().map(|r| {
                *buf = r;
                REPORT_LEN
            }))
        }
    }

    fn image(bank: Bank) -> Vec<u8> {
        (0..bank.image_len())
            .map(|i| (i * 13 + bank.id() as usize) as u8)
            .collect()
    }

    fn transport() -> FakeTransport {
        let pad = FakePad::new(BANKS.map(|id| {
            let bank = Bank::from_id(id).unwrap();
            (bank, image(bank))
        }));
        FakeTransport {
            pad,
            inbox: VecDeque::new(),
            late: VecDeque::new(),
            sent: Vec::new(),
            sent_frames: Vec::new(),
        }
    }

    fn key(n: u8) -> [u8; REPORT_LEN] {
        let mut r = [0; REPORT_LEN];
        r[0] = REPORT_STATE;
        r[1] = n;
        r
    }

    #[test]
    fn loads_every_bank_with_reads_only() {
        let mut t = transport();
        let p = run(&mut t, 0).unwrap();
        for (bank, bytes) in &p.images {
            assert_eq!(bytes, &image(*bank));
        }
        assert_eq!(p.images.len(), 6);
        assert_eq!(p.firmware.unwrap(), ("1.0.2.7".into(), "0.3.1.0".into()));
        assert_eq!(p.current, Bank::from_id(1));
        assert!(
            t.sent.iter().all(|op| READ_ONLY_OPS.contains(op)),
            "{:?}",
            t.sent
        );
    }

    #[test]
    fn captures_consecutive_key_frames_including_repeats() {
        let mut t = transport();
        // Repeats are kept: the capture is raw, unlike deduplicated `KeyState` events.
        t.late.extend([3, 3, 4].map(key));
        let p = run(&mut t, 3).unwrap();
        let firsts: Vec<u8> = p.keys.iter().map(|k| k[1]).collect();
        assert_eq!(firsts, [3, 3, 4]);
        assert!(p.keys.iter().all(|k| k[0] == REPORT_STATE));
    }

    #[test]
    fn loads_stable_images_twice() {
        let mut t = transport();
        let p = run(&mut t, 0).unwrap();
        assert!(p.unstable.is_empty());
        assert_eq!(
            t.sent.iter().filter(|&&op| op == 4).count(),
            2 * (4 * 12 + 12 + 11)
        );
    }

    #[test]
    #[should_panic(expected = "read-only probe refused")]
    fn submit_refuses_writes() {
        let mut s = Session::new();
        let bank = Bank::from_id(4).unwrap();
        submit(
            &mut s,
            Request::Write {
                bank,
                offset: 0,
                data: vec![0],
            },
            Instant::now(),
        );
    }

    #[test]
    fn submit_accepts_reread() {
        let mut s = Session::new();
        submit(&mut s, Request::Reread(Bank::Light), Instant::now());
        let out = s.poll_transmit(Instant::now()).unwrap();
        assert_read_only(&out);
    }

    #[test]
    #[should_panic(expected = "refused to send op 7")]
    fn transmit_guard_refuses_switch() {
        assert_read_only(&commands::switch_profile(SwitchTarget::Shift));
    }
}
