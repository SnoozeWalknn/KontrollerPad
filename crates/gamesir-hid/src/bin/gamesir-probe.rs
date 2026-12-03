//! Probe for the Cyclone 2 configuration interface: prints the pad, firmware, active profile and
//! other holders of the device, optionally dumps the six bank images and raw key-state frames,
//! or runs the Profile 4 / Light 32 hardware write checkpoint (`--scratch-test`).
//!
//! Usage: `gamesir-probe [--dump DIR] [--keys N] | --scratch-test`
//!
//! `--dump DIR` writes `bank-{1,2,3,4,5,32}.bin` to `DIR`. `--keys N` then captures `N`
//! consecutive key-state reports (`0x12`), 64 raw bytes each, to `DIR/keys.bin` (the current
//! directory without `--dump`). Without `--scratch-test`, the probe never writes to the pad:
//! requests go through [`submit`], which accepts only `Request::Reread`, and every outgoing report
//! passes [`assert_read_only`] before it reaches the transport.
//!
//! `--scratch-test` exercises backup-first writes, verify, full-bank re-read, and restore on
//! Profile 4 (bank 4) and Light (bank 32) only; every outgoing report passes [`assert_scratch_safe`].
use std::collections::HashMap;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gamesir_hid::{
    BackupDir, Command, DeviceEvent, HidError, HidrawTransport, PadInfo, SavePhase, Transport,
    discover, other_holders, spawn,
};
use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::consts::{REPORT_LEN, REPORT_REPLY, REPORT_STATE};
use gamesir_proto::image::Image;
use gamesir_proto::light::{LightField, LightProfile, LightValue, SOLID_KIND, Zone};
use gamesir_proto::profile::{
    Analog, Button, Deadzone, Extend, FieldId, KeyCode, MotionKind, Motor, Profile, Stick, Value,
};
use gamesir_proto::report::OutReport;
use gamesir_proto::session::{Request, Session, SessionEvent};

const BANKS: [u8; 6] = [1, 2, 3, 4, 5, 32];
const READ_TIMEOUT: Duration = Duration::from_millis(10);
const LOAD_DEADLINE: Duration = Duration::from_secs(10);
const KEYS_DEADLINE: Duration = Duration::from_secs(60);
const SCRATCH_STEP_TIMEOUT: Duration = Duration::from_secs(15);

/// Ops the read-only probe may send: heartbeat, read image, read firmware, read active profile.
const READ_ONLY_OPS: [u8; 4] = [242, 4, 9, 11];
/// Ops `--scratch-test` may send: read-only ops plus write (op 3, banks 4/32 only) and refresh (op 16).
const SCRATCH_ALLOWED_OPS: [u8; 6] = [242, 4, 9, 11, 16, 3];
/// Forbidden device-id offset on op 3.
const FORBIDDEN_WRITE_OFFSET: u16 = 0x039E;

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
    scratch_test: bool,
}

fn parse_args() -> Result<Args, String> {
    parse_args_from(std::env::args().skip(1))
}

fn parse_args_from<I>(it: I) -> Result<Args, String>
where
    I: IntoIterator<Item = String>,
{
    let mut args = Args {
        dump: None,
        keys: 0,
        scratch_test: false,
    };
    let mut it = it.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dump" => args.dump = Some(it.next().ok_or("--dump needs a directory")?.into()),
            "--keys" => {
                let n = it.next().ok_or("--keys needs a count")?;
                args.keys = n.parse().map_err(|_| format!("bad --keys count: {n}"))?;
            }
            "--scratch-test" => args.scratch_test = true,
            _ => {
                return Err(format!(
                    "usage: gamesir-probe [--dump DIR] [--keys N] | --scratch-test; got {a}"
                ));
            }
        }
    }
    if args.scratch_test && (args.dump.is_some() || args.keys > 0) {
        return Err("--scratch-test cannot be combined with --dump or --keys".into());
    }
    Ok(args)
}

fn scratch_profile_bank() -> Bank {
    Bank::Profile(Slot::new(4).expect("slot 4"))
}

/// Refuses `--scratch-test` if any other process holds the hidraw node.
fn check_no_holders(devnode: &Path, holders: &[(u32, String)]) -> Result<(), String> {
    if holders.is_empty() {
        return Ok(());
    }
    let list = holders
        .iter()
        .map(|(pid, comm)| format!("pid {pid} ({comm})"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "refusing --scratch-test: {} is also open in {list}; stop lumen first (`pkill -x lumen`) and close any other holder before writing",
        devnode.display()
    ))
}

/// Panics unless `out` is allowed in `--scratch-test`: read/heartbeat/verify ops, or op-3 writes
/// strictly targeting Profile 4 (bank 4) or Light (bank 32) within bounds and off `0x039E`.
fn assert_scratch_safe(out: &OutReport) {
    let b = out.as_bytes();
    let op = b[1];
    assert!(
        SCRATCH_ALLOWED_OPS.contains(&op),
        "scratch-test refused to send op {op}"
    );
    if op == 3 {
        let bank_id = b[2];
        let offset = u16::from_be_bytes([b[3], b[4]]);
        let len = b[5] as usize;
        assert!(
            bank_id == 4 || bank_id == 32,
            "scratch-test refused op-3 write to bank {bank_id} (only Profile 4 and Light 32 are allowed)"
        );
        assert_ne!(
            offset, FORBIDDEN_WRITE_OFFSET,
            "scratch-test refused forbidden op-3 offset 0x039E"
        );
        let bank = Bank::from_id(bank_id).expect("scratch bank id");
        assert!(
            offset as usize + len <= bank.image_len(),
            "scratch-test refused out-of-bounds write {offset}..{} on bank {bank_id}",
            offset as usize + len
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Op3Write {
    bank: u8,
    offset: u16,
    len: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AckCapture {
    after_op3: Option<Op3Write>,
    prefix: [u8; 16],
}

#[derive(Clone, Debug, Default)]
struct ScratchRecord {
    op3_writes: Vec<Op3Write>,
    op6_acks: Vec<AckCapture>,
}

/// Transport wrapper for `--scratch-test` that enforces [`assert_scratch_safe`] on every outgoing
/// frame and records all op-3 writes and incoming op-6 ack prefixes (R10).
struct RecordingTransport<T: Transport> {
    inner: T,
    last_op3: Option<Op3Write>,
    record: Arc<Mutex<ScratchRecord>>,
}

impl<T: Transport> RecordingTransport<T> {
    fn new(inner: T, record: Arc<Mutex<ScratchRecord>>) -> Self {
        Self {
            inner,
            last_op3: None,
            record,
        }
    }
}

impl<T: Transport> Transport for RecordingTransport<T> {
    fn write(&mut self, r: &OutReport) -> Result<(), HidError> {
        assert_scratch_safe(r);
        let b = r.as_bytes();
        if b[1] == 3 {
            let entry = Op3Write {
                bank: b[2],
                offset: u16::from_be_bytes([b[3], b[4]]),
                len: b[5],
            };
            self.last_op3 = Some(entry.clone());
            self.record.lock().unwrap().op3_writes.push(entry);
        }
        self.inner.write(r)
    }

    fn read(&mut self, buf: &mut [u8; 64], timeout: Duration) -> Result<Option<usize>, HidError> {
        let Some(n) = self.inner.read(buf, timeout)? else {
            return Ok(None);
        };
        if n >= 2 && buf[0] == REPORT_REPLY && buf[1] == 6 {
            let mut prefix = [0u8; 16];
            let copy_len = n.min(prefix.len());
            prefix[..copy_len].copy_from_slice(&buf[..copy_len]);
            self.record.lock().unwrap().op6_acks.push(AckCapture {
                after_op3: self.last_op3.clone(),
                prefix,
            });
        }
        Ok(Some(n))
    }
}

fn recv_event(rx: &Receiver<DeviceEvent>, deadline: Instant) -> Result<DeviceEvent, String> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err("timed out waiting for device event".into());
    }
    match rx.recv_timeout(remaining) {
        Ok(ev) => Ok(ev),
        Err(RecvTimeoutError::Timeout) => Err("timed out waiting for device event".into()),
        Err(RecvTimeoutError::Disconnected) => Err("device worker disconnected".into()),
    }
}

fn wait_initial_load(rx: &Receiver<DeviceEvent>) -> Result<HashMap<Bank, Image>, String> {
    let deadline = Instant::now() + LOAD_DEADLINE;
    let mut images = HashMap::new();
    let mut got_fw = false;
    let mut got_profile = false;
    while images.len() < BANKS.len() || !got_fw || !got_profile {
        match recv_event(rx, deadline)? {
            DeviceEvent::Session(SessionEvent::ImageLoaded { bank, bytes }) => {
                let img = Image::new(bank, bytes).map_err(|e| e.to_string())?;
                images.insert(bank, img);
            }
            DeviceEvent::Session(SessionEvent::Firmware { .. }) => got_fw = true,
            DeviceEvent::Session(SessionEvent::CurrentProfile(_)) => got_profile = true,
            DeviceEvent::Session(SessionEvent::Failed { what }) => {
                return Err(format!("initial load failed: {what}"));
            }
            DeviceEvent::Disconnected => {
                return Err("device disconnected during initial load".into());
            }
            _ => {}
        }
    }
    Ok(images)
}

fn wait_save_result(
    rx: &Receiver<DeviceEvent>,
    bank: Bank,
    require_verified: bool,
) -> Result<(), String> {
    let deadline = Instant::now() + SCRATCH_STEP_TIMEOUT;
    let mut saw_verified_ok = false;
    loop {
        match recv_event(rx, deadline)? {
            DeviceEvent::Session(SessionEvent::Verified { bank: b, ok }) if b == bank => {
                saw_verified_ok = ok;
            }
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Saved,
            } if b == bank => {
                if require_verified && !saw_verified_ok {
                    return Err(format!(
                        "bank {} reported Saved without Verified ok",
                        bank.id()
                    ));
                }
                return Ok(());
            }
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Failed(msg),
            } if b == bank => return Err(msg),
            DeviceEvent::Disconnected => {
                return Err(format!(
                    "device disconnected while saving bank {}",
                    bank.id()
                ));
            }
            _ => {}
        }
    }
}

fn wait_reread(rx: &Receiver<DeviceEvent>, bank: Bank) -> Result<Image, String> {
    let deadline = Instant::now() + SCRATCH_STEP_TIMEOUT;
    loop {
        match recv_event(rx, deadline)? {
            DeviceEvent::Session(SessionEvent::ImageLoaded { bank: b, bytes }) if b == bank => {
                return Image::new(bank, bytes).map_err(|e| e.to_string());
            }
            DeviceEvent::Session(SessionEvent::Failed { what }) => {
                return Err(format!("re-read bank {} failed: {what}", bank.id()));
            }
            DeviceEvent::Disconnected => {
                return Err(format!(
                    "device disconnected while re-reading bank {}",
                    bank.id()
                ));
            }
            _ => {}
        }
    }
}

fn verify_only_ranges_changed(
    family: &str,
    before: &Image,
    expected: &Image,
    actual: &Image,
    allowed_ranges: &[Range<usize>],
) -> Result<(), String> {
    if before.bank() != expected.bank() || expected.bank() != actual.bank() {
        return Err(format!("{family}: bank mismatch during verification"));
    }
    let mut any_changed = false;
    for (i, ((&a, &b), &e)) in actual
        .bytes()
        .iter()
        .zip(before.bytes())
        .zip(expected.bytes())
        .enumerate()
    {
        let in_allowed = allowed_ranges.iter().any(|r| r.contains(&i));
        if in_allowed {
            if a != e {
                return Err(format!(
                    "{family}: bank {} byte {i} (inside edited range) expected 0x{e:02x}, got 0x{a:02x}",
                    actual.bank().id()
                ));
            }
            if a != b {
                any_changed = true;
            }
        } else if a != b {
            return Err(format!(
                "{family}: bank {} byte {i} (outside edited ranges {allowed_ranges:?}) changed from 0x{b:02x} to 0x{a:02x}",
                actual.bank().id()
            ));
        }
    }
    if !any_changed {
        return Err(format!(
            "{family}: edit produced no byte changes on bank {}",
            actual.bank().id()
        ));
    }
    Ok(())
}

/// Builds a guaranteed-different valid edit for each of the 6 Profile 4 field families.
fn next_profile_edit(family: &str, current: &Image) -> (FieldId, Value) {
    let profile = Profile::decode(current);
    match family {
        "name" => {
            let field = FieldId::Name;
            let Value::Name(cur) = profile.get(field) else {
                unreachable!()
            };
            let next = if cur != "kontrollerpad-test" {
                "kontrollerpad-test"
            } else {
                "kontrollerpad-alt"
            };
            (field, Value::Name(next.to_owned()))
        }
        "keymap" => {
            let field = FieldId::KeyMap(Button::L4);
            let Value::KeyMap(cur) = profile.get(field) else {
                unreachable!()
            };
            let a = KeyCode::from_name("CRO").expect("CRO keycode");
            let b = KeyCode::from_name("CIR").expect("CIR keycode");
            let next = if cur != vec![a] { vec![a] } else { vec![b] };
            (field, Value::KeyMap(next))
        }
        "motor" => {
            let field = FieldId::Motor(Motor::Left);
            let Value::Motor(cur) = profile.get(field) else {
                unreachable!()
            };
            let next = if cur != 50 { 50 } else { 75 };
            (field, Value::Motor(next))
        }
        "stick_deadzone" => {
            let field = FieldId::Deadzone(Analog::Stick(Stick::Left));
            let Value::Deadzone(cur) = profile.get(field) else {
                unreachable!()
            };
            let next = if cur.begin != 10 || cur.end != 95 {
                Deadzone {
                    begin: 10,
                    end: 95,
                    ..cur
                }
            } else {
                Deadzone {
                    begin: 15,
                    end: 90,
                    ..cur
                }
            };
            (field, Value::Deadzone(next))
        }
        "motion" => {
            let field = FieldId::MotionOrientation(MotionKind::Aim);
            let Value::Byte(cur) = profile.get(field) else {
                unreachable!()
            };
            let next = if cur != 1 { 1 } else { 2 };
            (field, Value::Byte(next))
        }
        "extend" => {
            let field = FieldId::Extend(Extend::DpadDiagonalLock);
            let Value::Bool(cur) = profile.get(field) else {
                unreachable!()
            };
            (field, Value::Bool(!cur))
        }
        _ => unreachable!("unknown profile family {family}"),
    }
}

fn format_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn write_ack_summary(record: &ScratchRecord, out: &mut dyn Write) -> Result<(), String> {
    let mut unique: Vec<([u8; 16], usize, Option<Op3Write>)> = Vec::new();
    for ack in &record.op6_acks {
        if let Some(entry) = unique.iter_mut().find(|(p, _, _)| *p == ack.prefix) {
            entry.1 += 1;
        } else {
            unique.push((ack.prefix, 1, ack.after_op3.clone()));
        }
    }
    writeln!(
        out,
        "op-6 acks captured: {} ({} unique 16-byte prefix{})",
        record.op6_acks.len(),
        unique.len(),
        if unique.len() == 1 { "" } else { "es" }
    )
    .map_err(|e| e.to_string())?;
    for (prefix, count, sample) in unique.iter().take(32) {
        let hex = format_hex(prefix);
        match sample {
            Some(w) => writeln!(
                out,
                "  ack[0..16] = {hex} (x{count}; e.g. after op-3 bank={} off={} len={})",
                w.bank, w.offset, w.len
            ),
            None => writeln!(out, "  ack[0..16] = {hex} (x{count}; unsolicited)"),
        }
        .map_err(|e| e.to_string())?;
    }
    if unique.len() > 32 {
        writeln!(
            out,
            "  ... ({} more unique prefixes omitted)",
            unique.len() - 32
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Runs the Profile 4 and Light 32 write/verify/re-read/restore checkpoint through the worker.
fn run_scratch_test<T: Transport + 'static>(
    info: PadInfo,
    holders: &[(u32, String)],
    transport: T,
    backups: BackupDir,
    out: &mut dyn Write,
) -> Result<ScratchRecord, String> {
    check_no_holders(&info.devnode, holders)?;

    let record = Arc::new(Mutex::new(ScratchRecord::default()));
    let recording = RecordingTransport::new(transport, Arc::clone(&record));
    let handle = spawn(info, Box::new(recording), backups.clone());

    let p4 = scratch_profile_bank();
    let mut p4_dirty = false;
    let mut light_dirty = false;

    let result: Result<(), String> = (|| {
        let initial = wait_initial_load(&handle.rx)?;
        let orig_p4 = initial
            .get(&p4)
            .cloned()
            .ok_or("initial load did not return Profile 4")?;
        let orig_light = initial
            .get(&Bank::Light)
            .cloned()
            .ok_or("initial load did not return Light bank")?;

        let mut current_p4 = orig_p4.clone();
        let profile_families = [
            "name",
            "keymap",
            "motor",
            "stick_deadzone",
            "motion",
            "extend",
        ];
        for family in profile_families {
            let (field, val) = next_profile_edit(family, &current_p4);
            let next = Profile::apply(&current_p4, &[(field, val)]);
            if next == current_p4 {
                return Err(format!("{family}: Profile::apply produced identical image"));
            }
            p4_dirty = true;
            handle
                .tx
                .send(Command::Save {
                    image: next.clone(),
                    base: current_p4.clone(),
                })
                .map_err(|e| format!("{family}: send Save: {e}"))?;
            wait_save_result(&handle.rx, p4, true)
                .map_err(|e| format!("{family}: save/verify failed: {e}"))?;

            handle
                .tx
                .send(Command::Reread(p4))
                .map_err(|e| format!("{family}: send Reread: {e}"))?;
            let reread = wait_reread(&handle.rx, p4)?;
            verify_only_ranges_changed(family, &current_p4, &next, &reread, field.byte_ranges())?;

            current_p4 = reread;
            writeln!(out, "{family}: ok").map_err(|e| e.to_string())?;
            let _ = out.flush();
        }

        // Light bank: solid colour on slot 0 (Kind(0) = SOLID_KIND + Frame slot 0 frame 0 LeftGrip).
        let current_light = orig_light.clone();
        let kind_field = LightField::Kind(0);
        let rgb_field = LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::LeftGrip,
        };
        let LightValue::Rgb(cur_rgb) = LightProfile::decode(&current_light).get(rgb_field) else {
            unreachable!()
        };
        let new_rgb = if cur_rgb != [0x12, 0x34, 0x56] {
            [0x12, 0x34, 0x56]
        } else {
            [0x65, 0x43, 0x21]
        };
        let next_light = LightProfile::apply(
            &current_light,
            &[
                (kind_field, LightValue::Byte(SOLID_KIND)),
                (rgb_field, LightValue::Rgb(new_rgb)),
            ],
        );
        if next_light == current_light {
            return Err("light: LightProfile::apply produced identical image".into());
        }
        light_dirty = true;
        handle
            .tx
            .send(Command::Save {
                image: next_light.clone(),
                base: current_light.clone(),
            })
            .map_err(|e| format!("light: send Save: {e}"))?;
        wait_save_result(&handle.rx, Bank::Light, true)
            .map_err(|e| format!("light: save/verify failed: {e}"))?;

        handle
            .tx
            .send(Command::Reread(Bank::Light))
            .map_err(|e| format!("light: send Reread: {e}"))?;
        let reread_light = wait_reread(&handle.rx, Bank::Light)?;
        let light_ranges = [kind_field.byte_range(), rgb_field.byte_range()];
        verify_only_ranges_changed(
            "light",
            &current_light,
            &next_light,
            &reread_light,
            &light_ranges,
        )?;
        writeln!(out, "light: ok").map_err(|e| e.to_string())?;
        let _ = out.flush();

        // Restore both banks from their pre-write backups and verify full-bank equality.
        for (bank, orig) in [(p4, &orig_p4), (Bank::Light, &orig_light)] {
            let backup_path = backups.file_for(bank);
            if !backup_path.exists() {
                return Err(format!(
                    "restore: expected pre-write backup at {}",
                    backup_path.display()
                ));
            }
            handle
                .tx
                .send(Command::Restore(backup_path))
                .map_err(|e| format!("restore bank {}: send Restore: {e}", bank.id()))?;
            wait_save_result(&handle.rx, bank, true)
                .map_err(|e| format!("restore bank {}: {e}", bank.id()))?;

            handle
                .tx
                .send(Command::Reread(bank))
                .map_err(|e| format!("restore bank {}: send Reread: {e}", bank.id()))?;
            let restored = wait_reread(&handle.rx, bank)?;
            if restored.bytes() != orig.bytes() {
                let first_diff = restored
                    .bytes()
                    .iter()
                    .zip(orig.bytes())
                    .position(|(a, b)| a != b)
                    .unwrap_or(0);
                return Err(format!(
                    "restore bank {}: image differed from original starting at byte {first_diff} (got 0x{:02x}, expected 0x{:02x})",
                    bank.id(),
                    restored.bytes()[first_diff],
                    orig.bytes()[first_diff]
                ));
            }
            if bank == p4 {
                p4_dirty = false;
            } else {
                light_dirty = false;
            }
        }
        writeln!(out, "restored").map_err(|e| e.to_string())?;
        let _ = out.flush();
        Ok(())
    })();

    if result.is_err() {
        for (bank, dirty) in [(p4, p4_dirty), (Bank::Light, light_dirty)] {
            if !dirty {
                continue;
            }
            let backup_path = backups.file_for(bank);
            if !backup_path.exists() {
                continue;
            }
            if handle.tx.send(Command::Restore(backup_path)).is_ok() {
                match wait_save_result(&handle.rx, bank, false) {
                    Ok(()) => {
                        let _ = writeln!(out, "emergency restore bank {}: ok", bank.id());
                    }
                    Err(e) => {
                        let _ = writeln!(out, "emergency restore bank {}: failed ({e})", bank.id());
                    }
                }
            }
        }
    }

    let _ = handle.tx.send(Command::Shutdown);
    drop(handle.tx);
    let shutdown_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < shutdown_deadline {
        let rem = shutdown_deadline.saturating_duration_since(Instant::now());
        match handle.rx.recv_timeout(rem) {
            Ok(_) => continue,
            Err(RecvTimeoutError::Disconnected) | Err(RecvTimeoutError::Timeout) => break,
        }
    }

    let captured = record.lock().unwrap().clone();
    if result.is_ok() || !captured.op6_acks.is_empty() {
        let _ = write_ack_summary(&captured, out);
    }

    result.map(|()| captured)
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
    if args.scratch_test {
        check_no_holders(&pad.devnode, &holders)?;
        let t = HidrawTransport::open(&pad.devnode).map_err(|e| e.to_string())?;
        let backups = BackupDir::default_for(pad);
        println!("backups: {}", backups.path().display());
        let mut stdout = std::io::stdout().lock();
        run_scratch_test(pad.clone(), &holders, t, backups, &mut stdout)?;
        return Ok(());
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

    fn load_fixture(bank: Bank) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../gamesir-proto/tests/fixtures/pad")
            .join(format!("bank-{}.bin", bank.id()));
        std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
    }

    fn fixture_pad() -> FakePad {
        FakePad::new(BANKS.map(|id| {
            let bank = Bank::from_id(id).unwrap();
            (bank, load_fixture(bank))
        }))
    }

    fn test_pad_info() -> gamesir_hid::PadInfo {
        gamesir_hid::PadInfo {
            devnode: PathBuf::from("/dev/hidraw-scratch-test"),
            pid: 0x100B,
            name: "GameSir-Cyclone 2".into(),
            uniq: "scratch-test".into(),
        }
    }

    #[derive(Default)]
    struct SharedPadState {
        sent_ops: Vec<u8>,
        sent_frames: Vec<OutReport>,
        final_images: Vec<(Bank, Vec<u8>)>,
        /// If set, on the Nth op-3 write (0-based), also flip `corrupt_offset` on that bank.
        corrupt_on_op3: Option<(usize, usize)>,
        op3_seen: usize,
    }

    struct SharedPadTransport {
        pad: FakePad,
        inbox: VecDeque<[u8; REPORT_LEN]>,
        state: std::sync::Arc<std::sync::Mutex<SharedPadState>>,
    }

    impl SharedPadTransport {
        fn new(pad: FakePad, state: std::sync::Arc<std::sync::Mutex<SharedPadState>>) -> Self {
            let t = Self {
                pad,
                inbox: VecDeque::new(),
                state,
            };
            t.snapshot();
            t
        }

        fn snapshot(&self) {
            let mut st = self.state.lock().unwrap();
            st.final_images = BANKS
                .iter()
                .map(|&id| {
                    let bank = Bank::from_id(id).unwrap();
                    (bank, self.pad.image(bank).to_vec())
                })
                .collect();
        }
    }

    impl Transport for SharedPadTransport {
        fn write(&mut self, r: &OutReport) -> Result<(), HidError> {
            let op = r.as_bytes()[1];
            let corrupt = {
                let mut st = self.state.lock().unwrap();
                st.sent_ops.push(op);
                st.sent_frames.push(*r);
                if op == 3 {
                    let idx = st.op3_seen;
                    st.op3_seen += 1;
                    st.corrupt_on_op3
                        .filter(|&(target, _)| target == idx)
                        .map(|(_, off)| off)
                } else {
                    None
                }
            };
            self.inbox.extend(self.pad.respond(r));
            if let Some(off) = corrupt {
                // Corrupt an unrelated byte outside the written span by applying a sneaky write
                // directly to FakePad so op-16 Verify of the edited range passes, while full-bank
                // Reread catches the stray mutation.
                let bank = Bank::from_id(r.as_bytes()[2]).unwrap();
                let cur = self.pad.image(bank)[off];
                let sneak = commands::write_range(bank, off as u16, &[cur ^ 0xFF]);
                let _ = self.pad.respond(&sneak[0]);
            }
            self.snapshot();
            Ok(())
        }

        fn read(
            &mut self,
            buf: &mut [u8; 64],
            _timeout: Duration,
        ) -> Result<Option<usize>, HidError> {
            Ok(self.inbox.pop_front().map(|r| {
                *buf = r;
                REPORT_LEN
            }))
        }
    }

    #[test]
    fn scratch_test_runs_all_seven_families_and_restores_originals() {
        let tmp = tempfile::TempDir::new().unwrap();
        let backups = gamesir_hid::BackupDir::at(tmp.path().to_path_buf());
        let state = std::sync::Arc::new(std::sync::Mutex::new(SharedPadState::default()));
        let transport = SharedPadTransport::new(fixture_pad(), std::sync::Arc::clone(&state));
        let mut out = Vec::new();

        let record = run_scratch_test(test_pad_info(), &[], transport, backups.clone(), &mut out)
            .expect("scratch test should succeed");

        let text = String::from_utf8(out).unwrap();
        for family in [
            "name",
            "keymap",
            "motor",
            "stick_deadzone",
            "motion",
            "extend",
            "light",
        ] {
            assert!(
                text.lines().any(|l| l == format!("{family}: ok")),
                "missing `{family}: ok` in output:\n{text}"
            );
        }
        assert!(
            text.lines().any(|l| l == "restored"),
            "missing `restored` in output:\n{text}"
        );
        assert!(
            text.contains("op-6 acks captured:"),
            "missing op-6 ack summary in output:\n{text}"
        );

        assert!(!record.op3_writes.is_empty(), "expected op-3 writes");
        assert!(
            record
                .op3_writes
                .iter()
                .all(|w| w.bank == 4 || w.bank == 32),
            "op-3 touched non-scratch bank: {:?}",
            record.op3_writes
        );
        assert!(
            record.op3_writes.iter().any(|w| w.bank == 4)
                && record.op3_writes.iter().any(|w| w.bank == 32),
            "expected writes to both Profile 4 and Light 32: {:?}",
            record.op3_writes
        );
        assert_eq!(
            record.op6_acks.len(),
            record.op3_writes.len(),
            "every op-3 write should capture an op-6 ack"
        );

        let st = state.lock().unwrap();
        for &forbidden in &[7u8, 23, 252, 253] {
            assert!(
                !st.sent_ops.contains(&forbidden),
                "sent forbidden/switch op {forbidden}: {:?}",
                st.sent_ops
            );
        }
        // Full-bank re-reads: initial connect (1) + 6 families + post-restore (1) = 8 for bank 4,
        // and initial connect (1) + 1 family + post-restore (1) = 3 for bank 32.
        let bank4_reads = st
            .sent_frames
            .iter()
            .filter(|f| f.as_bytes()[1] == 4 && f.as_bytes()[2] == 4)
            .count();
        let light_reads = st
            .sent_frames
            .iter()
            .filter(|f| f.as_bytes()[1] == 4 && f.as_bytes()[2] == 32)
            .count();
        assert_eq!(bank4_reads, 8 * 12);
        assert_eq!(light_reads, 3 * 11);

        // Every bank on the pad must match the original committed fixture byte-for-byte.
        for &id in &BANKS {
            let bank = Bank::from_id(id).unwrap();
            let actual = &st.final_images.iter().find(|(b, _)| *b == bank).unwrap().1;
            assert_eq!(
                actual,
                &load_fixture(bank),
                "bank {id} differed from original fixture after restore"
            );
        }
        // Backups for Profile 4 and Light 32 must exist and equal the original fixtures.
        assert_eq!(
            std::fs::read(backups.file_for(Bank::from_id(4).unwrap())).unwrap(),
            load_fixture(Bank::from_id(4).unwrap())
        );
        assert_eq!(
            std::fs::read(backups.file_for(Bank::Light)).unwrap(),
            load_fixture(Bank::Light)
        );
    }

    #[test]
    fn scratch_test_refuses_when_other_holder_present() {
        let tmp = tempfile::TempDir::new().unwrap();
        let backups = gamesir_hid::BackupDir::at(tmp.path().to_path_buf());
        let state = std::sync::Arc::new(std::sync::Mutex::new(SharedPadState::default()));
        let transport = SharedPadTransport::new(fixture_pad(), std::sync::Arc::clone(&state));
        let mut out = Vec::new();
        let holders = vec![(4242, "lumen".to_owned())];

        let err = run_scratch_test(test_pad_info(), &holders, transport, backups, &mut out)
            .expect_err("must refuse when another holder is present");
        assert!(err.contains("lumen"), "error should name holder: {err}");
        assert!(
            err.contains("pkill -x lumen"),
            "error should instruct stopping lumen: {err}"
        );
        assert!(
            state.lock().unwrap().sent_ops.is_empty(),
            "must not send any frames when refused"
        );
    }

    #[test]
    fn scratch_test_detects_stray_byte_change_and_emergency_restores() {
        let tmp = tempfile::TempDir::new().unwrap();
        let backups = gamesir_hid::BackupDir::at(tmp.path().to_path_buf());
        // On the very first op-3 write (name, range 0..32), sneakily corrupt byte 600 (far outside 0..32).
        let state = std::sync::Arc::new(std::sync::Mutex::new(SharedPadState {
            corrupt_on_op3: Some((0, 600)),
            ..Default::default()
        }));
        let transport = SharedPadTransport::new(fixture_pad(), std::sync::Arc::clone(&state));
        let mut out = Vec::new();

        let err = run_scratch_test(test_pad_info(), &[], transport, backups, &mut out)
            .expect_err("must fail when an unrelated byte changes");
        assert!(
            err.contains("name") && err.contains("600"),
            "error should identify family and stray byte offset: {err}"
        );

        // Emergency restore must have repaired Profile 4 back to the original dump.
        let st = state.lock().unwrap();
        let bank4 = Bank::from_id(4).unwrap();
        let actual = &st.final_images.iter().find(|(b, _)| *b == bank4).unwrap().1;
        assert_eq!(
            actual,
            &load_fixture(bank4),
            "emergency restore must repair Profile 4 back to original fixture"
        );
    }

    #[test]
    #[should_panic(expected = "refused op-3 write to bank 1")]
    fn scratch_guard_refuses_profile_1_write() {
        let frames = commands::write_range(Bank::from_id(1).unwrap(), 0, &[1]);
        assert_scratch_safe(&frames[0]);
    }

    #[test]
    #[should_panic(expected = "refused op-3 write to bank 5")]
    fn scratch_guard_refuses_shift_write() {
        let frames = commands::write_range(Bank::Shift, 0, &[1]);
        assert_scratch_safe(&frames[0]);
    }

    #[test]
    #[should_panic(expected = "refused to send op 7")]
    fn scratch_guard_refuses_switch() {
        assert_scratch_safe(&commands::switch_profile(SwitchTarget::Shift));
    }

    #[test]
    fn parse_args_accepts_scratch_test_and_rejects_mixed_flags() {
        let parsed = parse_args_from(["--scratch-test"].into_iter().map(str::to_owned)).unwrap();
        assert!(parsed.scratch_test);
        assert!(parsed.dump.is_none());
        assert_eq!(parsed.keys, 0);

        assert!(
            parse_args_from(
                ["--scratch-test", "--dump", "/tmp"]
                    .into_iter()
                    .map(str::to_owned)
            )
            .is_err()
        );
        assert!(
            parse_args_from(
                ["--scratch-test", "--keys", "5"]
                    .into_iter()
                    .map(str::to_owned)
            )
            .is_err()
        );
    }

    #[test]
    fn scratch_test_uses_alternate_values_when_primary_values_already_set() {
        let p4 = scratch_profile_bank();
        let mut p4_img = Image::new(p4, load_fixture(p4)).unwrap();
        let cur_dz =
            match Profile::decode(&p4_img).get(FieldId::Deadzone(Analog::Stick(Stick::Left))) {
                Value::Deadzone(dz) => dz,
                _ => unreachable!(),
            };
        p4_img = Profile::apply(
            &p4_img,
            &[
                (FieldId::Name, Value::Name("kontrollerpad-test".into())),
                (
                    FieldId::KeyMap(Button::L4),
                    Value::KeyMap(vec![KeyCode::from_name("CRO").unwrap()]),
                ),
                (FieldId::Motor(Motor::Left), Value::Motor(50)),
                (
                    FieldId::Deadzone(Analog::Stick(Stick::Left)),
                    Value::Deadzone(Deadzone {
                        begin: 10,
                        end: 95,
                        ..cur_dz
                    }),
                ),
                (FieldId::MotionOrientation(MotionKind::Aim), Value::Byte(1)),
                (FieldId::Extend(Extend::DpadDiagonalLock), Value::Bool(true)),
            ],
        );
        let mut light_img = Image::new(Bank::Light, load_fixture(Bank::Light)).unwrap();
        light_img = LightProfile::apply(
            &light_img,
            &[
                (LightField::Kind(0), LightValue::Byte(SOLID_KIND)),
                (
                    LightField::Frame {
                        slot: 0,
                        frame: 0,
                        zone: Zone::LeftGrip,
                    },
                    LightValue::Rgb([0x12, 0x34, 0x56]),
                ),
            ],
        );

        let pad = FakePad::new(BANKS.map(|id| {
            let bank = Bank::from_id(id).unwrap();
            let bytes = if bank == p4 {
                p4_img.bytes().to_vec()
            } else if bank == Bank::Light {
                light_img.bytes().to_vec()
            } else {
                load_fixture(bank)
            };
            (bank, bytes)
        }));
        let tmp = tempfile::TempDir::new().unwrap();
        let backups = BackupDir::at(tmp.path().to_path_buf());
        let state = Arc::new(Mutex::new(SharedPadState::default()));
        let transport = SharedPadTransport::new(pad, Arc::clone(&state));
        let mut out = Vec::new();

        run_scratch_test(test_pad_info(), &[], transport, backups, &mut out)
            .expect("alternate-value scratch test should succeed");

        let st = state.lock().unwrap();
        assert_eq!(
            st.final_images.iter().find(|(b, _)| *b == p4).unwrap().1,
            p4_img.bytes()
        );
        assert_eq!(
            st.final_images
                .iter()
                .find(|(b, _)| *b == Bank::Light)
                .unwrap()
                .1,
            light_img.bytes()
        );
    }
}
