//! Demo backend (`kontrollerpad --demo`) driving the real `gamesir-hid` worker over a [`FakePad`]
//! seeded with the committed Task 5 controller dumps.
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gamesir_hid::{BackupDir, DeviceHandle, HidError, PadInfo, Transport};
use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::consts::{REPORT_LEN, REPORT_REPLY, REPORT_STATE};
use gamesir_proto::fake_pad::FakePad;
use gamesir_proto::image::Image;
use gamesir_proto::light::{LightField, LightProfile, LightValue, Zone};
use gamesir_proto::report::OutReport;

const BANK_1: &[u8] = include_bytes!("../../gamesir-proto/tests/fixtures/pad/bank-1.bin");
const BANK_2: &[u8] = include_bytes!("../../gamesir-proto/tests/fixtures/pad/bank-2.bin");
const BANK_3: &[u8] = include_bytes!("../../gamesir-proto/tests/fixtures/pad/bank-3.bin");
const BANK_4: &[u8] = include_bytes!("../../gamesir-proto/tests/fixtures/pad/bank-4.bin");
const BANK_5: &[u8] = include_bytes!("../../gamesir-proto/tests/fixtures/pad/bank-5.bin");
const BANK_32: &[u8] = include_bytes!("../../gamesir-proto/tests/fixtures/pad/bank-32.bin");
/// Warm gold grip light matching the approved mockup (`#ffd21a`) when the raw dump's active
/// slot was captured in a dark room.
const DEMO_GRIP_RGB: [u8; 3] = [0xFF, 0xD2, 0x1A];

/// Realistic 2.4 GHz dongle metadata for `--demo` mode (PID `0x100B` per R4).
pub fn demo_pad_info() -> PadInfo {
    PadInfo {
        devnode: PathBuf::from("/dev/hidraw-kontrollerpad-demo"),
        pid: 0x100B,
        name: "GameSir-Cyclone 2".to_owned(),
        uniq: "demo-c2".to_owned(),
    }
}

/// A fresh per-run backup directory for `--demo`: `<tmp>/kontrollerpad-demo-backups-<pid>-<seq>/<unix-ts>`,
/// so the Settings page lists it like a real `<device>/<unix-ts>` directory. Dropping it removes
/// the whole `kontrollerpad-demo-backups-*` directory.
#[derive(Debug)]
pub struct DemoBackups {
    root: PathBuf,
    dir: BackupDir,
}

impl DemoBackups {
    pub fn new() -> DemoBackups {
        static DEMO_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = DEMO_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kontrollerpad-demo-backups-{}-{seq}",
            std::process::id()
        ));
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let dir = BackupDir::at(root.join(stamp.to_string()));
        DemoBackups { root, dir }
    }

    pub fn dir(&self) -> &BackupDir {
        &self.dir
    }
}

impl Default for DemoBackups {
    fn default() -> DemoBackups {
        DemoBackups::new()
    }
}

impl Drop for DemoBackups {
    fn drop(&mut self) {
        // Absent when nothing was saved; any other failure only leaves a temp dir behind.
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Spawns the real `gamesir-hid` worker thread backed by a [`FakePad`] seeded with the Task 5
/// controller dumps, writing backups to `backups`.
pub fn spawn(backups: BackupDir) -> DeviceHandle {
    spawn_shared(backups).0
}

/// [`spawn`], also returning the pad so callers can inspect what was written to it.
pub fn spawn_shared(backups: BackupDir) -> (DeviceHandle, Arc<Mutex<FakePad>>) {
    let transport = DemoTransport::new();
    let pad = transport.pad.clone();
    (
        gamesir_hid::spawn(demo_pad_info(), Box::new(transport), backups),
        pad,
    )
}

struct DemoTransport {
    pad: Arc<Mutex<FakePad>>,
    inbox: VecDeque<[u8; REPORT_LEN]>,
}

impl DemoTransport {
    fn new() -> Self {
        let slot = |n: u8| Bank::Profile(Slot::new(n).expect("valid slot 1..=4"));
        let light_bytes = seeded_demo_light_bytes();
        let pad = FakePad::new([
            (slot(1), BANK_1.to_vec()),
            (slot(2), BANK_2.to_vec()),
            (slot(3), BANK_3.to_vec()),
            (slot(4), BANK_4.to_vec()),
            (Bank::Shift, BANK_5.to_vec()),
            (Bank::Light, light_bytes),
        ]);

        let mut inbox = VecDeque::new();
        inbox.push_back(initial_key_state_report());

        Self {
            pad: Arc::new(Mutex::new(pad)),
            inbox,
        }
    }
}

/// Seeds the Light bank from the committed Task 5 `bank-32.bin` dump. Because the hardware capture
/// happened while `lumen` was displaying a near-black color (`[0, 2, 4]`) on the active slot, we
/// apply `#ffd21a` to the active slot's frame-0 grip zones so `--demo` shows the signature ambient
/// glow while preserving every other byte of the dump.
fn seeded_demo_light_bytes() -> Vec<u8> {
    let base = Image::new(Bank::Light, BANK_32.to_vec()).expect("valid bank-32 fixture");
    let decoded = LightProfile::decode(&base);
    let active_slot = match decoded.get(LightField::ActiveSlot) {
        LightValue::Byte(s) => s,
        _ => 0,
    };
    let updated = LightProfile::apply(
        &base,
        &[
            (
                LightField::Frame {
                    slot: active_slot,
                    frame: 0,
                    zone: Zone::LeftGrip,
                },
                LightValue::Rgb(DEMO_GRIP_RGB),
            ),
            (
                LightField::Frame {
                    slot: active_slot,
                    frame: 0,
                    zone: Zone::RightGrip,
                },
                LightValue::Rgb(DEMO_GRIP_RGB),
            ),
        ],
    );
    updated.bytes().to_vec()
}

impl Transport for DemoTransport {
    fn write(&mut self, r: &OutReport) -> Result<(), HidError> {
        let op = r.as_bytes()[1];
        if op == 9 {
            // Report the real Task 5 Cyclone 2 firmware versions: device "3.5.2", dongle "1.2.1".
            let mut reply = [0u8; REPORT_LEN];
            reply[0] = REPORT_REPLY;
            reply[1] = 10;
            reply[4..7].copy_from_slice(b"352");
            reply[12..15].copy_from_slice(b"121");
            self.inbox.push_back(reply);
            return Ok(());
        }
        self.inbox
            .extend(self.pad.lock().expect("demo pad lock").respond(r));
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8; 64], _timeout: Duration) -> Result<Option<usize>, HidError> {
        Ok(self.inbox.pop_front().map(|report| {
            *buf = report;
            REPORT_LEN
        }))
    }
}

fn initial_key_state_report() -> [u8; REPORT_LEN] {
    let mut r = [0u8; REPORT_LEN];
    r[0] = REPORT_STATE;
    // Centered sticks
    r[1] = 128;
    r[2] = 128;
    r[3] = 128;
    r[4] = 128;
    // Neutral hat (no D-pad direction pressed)
    r[5] = 0x08;
    // Not charging, 80% battery
    r[35] = 0;
    r[36] = 80;
    r
}
