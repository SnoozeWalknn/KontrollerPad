//! Integration tests for `gamesir-hid` worker, backups, and hot-plug watcher.
use std::collections::VecDeque;
use std::fs;
use std::path::{Component, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gamesir_hid::{
    BackupDir, Command, DeviceEvent, DeviceHandle, HidError, PadInfo, SavePhase, Transport,
    WatchEvent, Watcher, bank_from_backup_path, spawn,
};
use gamesir_proto::bank::{Bank, Slot, SwitchTarget};
use gamesir_proto::commands::Paddle;
use gamesir_proto::consts::REPORT_LEN;
use gamesir_proto::fake_pad::FakePad;
use gamesir_proto::image::Image;
use gamesir_proto::report::OutReport;
use gamesir_proto::session::SessionEvent;
use tempfile::TempDir;

const BANKS: [u8; 6] = [1, 2, 3, 4, 5, 32];
const TIMEOUT: Duration = Duration::from_secs(5);

fn profile(n: u8) -> Bank {
    Bank::Profile(Slot::new(n).unwrap())
}

fn pad_info(uniq: &str) -> PadInfo {
    PadInfo {
        devnode: PathBuf::from("/dev/hidraw-nonexistent-test"),
        pid: 0x100B,
        name: "GameSir-Cyclone 2".into(),
        uniq: uniq.into(),
    }
}

fn sample_bytes(bank: Bank) -> Vec<u8> {
    (0..bank.image_len())
        .map(|i| (i * 17 + bank.id() as usize * 5) as u8)
        .collect()
}

fn sample_image(bank: Bank) -> Image {
    Image::new(bank, sample_bytes(bank)).unwrap()
}

fn make_pad() -> FakePad {
    FakePad::new(BANKS.map(|id| {
        let bank = Bank::from_id(id).unwrap();
        (bank, sample_bytes(bank))
    }))
}

type Op3Hook = Box<dyn FnMut(&OutReport) + Send>;

#[derive(Default)]
struct SharedState {
    sent_ops: Vec<u8>,
    sent_frames: Vec<OutReport>,
    op3_count: usize,
    /// If set, called immediately before the first op-3 frame is accepted.
    on_first_op3: Option<Op3Hook>,
    /// If set, return `HidError::Gone` once `op3_count` exceeds this many successful op-3 writes.
    gone_after_op3: Option<usize>,
    /// If true, op-3 writes are acked without mutating `FakePad` (causes verify mismatch).
    drop_writes_silently: bool,
    /// If set, silently ack op-3 writes once `op3_count` reaches this threshold (partial write).
    drop_op3_at_index: Option<usize>,
    /// If true, ignore op-4 reads targeting Bank 4 (lets connect finish without Bank 4 cached).
    drop_bank4_reads: bool,
    /// Pending unsolicited frames to deliver on the next `read()`.
    injected_reads: VecDeque<[u8; REPORT_LEN]>,
    /// If true, hold back op-11 (`CurrentProfile`) reply until op-13 (`SetLightStatus`) arrives,
    /// then reply with invalid profile id 7 (`SessionEvent::Failed("read active profile: ...")`).
    hold_bad_profile_reply_until_light: bool,
    held_bad_profile_reply: bool,
    saw_held_profile_request: bool,
    final_images: Vec<(Bank, Vec<u8>)>,
}

struct FakeTransport {
    pad: FakePad,
    inbox: VecDeque<[u8; REPORT_LEN]>,
    state: Arc<Mutex<SharedState>>,
}

impl FakeTransport {
    fn new(state: Arc<Mutex<SharedState>>) -> Self {
        Self {
            pad: make_pad(),
            inbox: VecDeque::new(),
            state,
        }
    }

    fn snapshot_pad(&self, state: &mut SharedState) {
        state.final_images = BANKS
            .iter()
            .map(|&id| {
                let bank = Bank::from_id(id).unwrap();
                (bank, self.pad.image(bank).to_vec())
            })
            .collect();
    }
}

impl Transport for FakeTransport {
    fn write(&mut self, r: &OutReport) -> Result<(), HidError> {
        let op = r.as_bytes()[1];
        let bank_id = r.as_bytes()[2];
        let mut st = self.state.lock().unwrap();
        let mut drop_silently = false;
        let mut drop_no_reply = false;
        let mut release_bad_profile = false;
        if op == 3 {
            if st.op3_count == 0
                && let Some(cb) = st.on_first_op3.as_mut()
            {
                cb(r);
            }
            if let Some(limit) = st.gone_after_op3
                && st.op3_count >= limit
            {
                self.snapshot_pad(&mut st);
                return Err(HidError::Gone);
            }
            if st.drop_writes_silently || st.drop_op3_at_index == Some(st.op3_count) {
                drop_silently = true;
            }
            st.op3_count += 1;
        } else if op == 4 && bank_id == 4 && st.drop_bank4_reads {
            drop_no_reply = true;
        } else if op == 11 && st.hold_bad_profile_reply_until_light {
            st.held_bad_profile_reply = true;
            st.saw_held_profile_request = true;
            drop_no_reply = true;
        } else if op == 13 && st.held_bad_profile_reply {
            st.held_bad_profile_reply = false;
            st.hold_bad_profile_reply_until_light = false;
            release_bad_profile = true;
        }
        st.sent_ops.push(op);
        st.sent_frames.push(*r);
        drop(st);

        if release_bad_profile {
            let mut bad = [0u8; REPORT_LEN];
            bad[0] = 0x10;
            bad[1] = 12;
            bad[2] = 7; // unknown profile id -> SessionEvent::Failed("read active profile: ...")
            self.inbox.push_back(bad);
        }

        if drop_no_reply {
            // Leave inbox empty so Session times out or waits for held reply.
        } else if drop_silently {
            let mut ack = [0u8; REPORT_LEN];
            ack[0] = 0x10;
            ack[1] = 6;
            self.inbox.push_back(ack);
        } else {
            self.inbox.extend(self.pad.respond(r));
        }

        let mut st = self.state.lock().unwrap();
        self.snapshot_pad(&mut st);
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8; 64], _timeout: Duration) -> Result<Option<usize>, HidError> {
        {
            let mut st = self.state.lock().unwrap();
            while let Some(frame) = st.injected_reads.pop_front() {
                self.inbox.push_back(frame);
            }
        }
        Ok(self.inbox.pop_front().map(|r| {
            *buf = r;
            REPORT_LEN
        }))
    }
}

fn recv_until<F>(handle: &DeviceHandle, mut pred: F) -> Vec<DeviceEvent>
where
    F: FnMut(&DeviceEvent) -> bool,
{
    let mut events = Vec::new();
    loop {
        let ev = handle
            .rx
            .recv_timeout(TIMEOUT)
            .unwrap_or_else(|e| panic!("timed out waiting for event ({e}); saw: {events:?}"));
        let done = pred(&ev);
        events.push(ev);
        if done {
            return events;
        }
    }
}

fn wait_for_initial_load(handle: &DeviceHandle) -> Vec<DeviceEvent> {
    let mut loaded_banks = 0usize;
    let mut got_fw = false;
    let mut got_profile = false;
    recv_until(handle, |ev| {
        match ev {
            DeviceEvent::Session(SessionEvent::ImageLoaded { .. }) => loaded_banks += 1,
            DeviceEvent::Session(SessionEvent::Firmware { .. }) => got_fw = true,
            DeviceEvent::Session(SessionEvent::CurrentProfile(_)) => got_profile = true,
            _ => {}
        }
        loaded_banks >= BANKS.len() && got_fw && got_profile
    })
}

fn pad_image_from_state(state: &Arc<Mutex<SharedState>>, bank: Bank) -> Vec<u8> {
    let st = state.lock().unwrap();
    st.final_images
        .iter()
        .find(|(b, _)| *b == bank)
        .expect("bank image snapshot")
        .1
        .clone()
}

#[test]
fn first_save_writes_backup_before_any_write() {
    let tmp = TempDir::new().unwrap();
    let backups = BackupDir::at(tmp.path().to_path_buf());
    let bank = profile(4);
    let base = sample_image(bank);
    let mut edited_bytes = base.bytes().to_vec();
    edited_bytes[10] ^= 0x55;
    edited_bytes[20] ^= 0xAA;
    let edited = Image::new(bank, edited_bytes).unwrap();

    let backup_path = backups.file_for(bank);
    let expected_backup_bytes = base.bytes().to_vec();
    let saw_backup_before_write = Arc::new(Mutex::new(false));
    let saw_flag = Arc::clone(&saw_backup_before_write);

    let state = Arc::new(Mutex::new(SharedState {
        on_first_op3: Some(Box::new(move |_| {
            assert!(
                backup_path.exists(),
                "backup file must exist before first op-3 write"
            );
            let on_disk = fs::read(&backup_path).expect("read backup before op-3");
            assert_eq!(on_disk, expected_backup_bytes);
            *saw_flag.lock().unwrap() = true;
        })),
        ..Default::default()
    }));

    let handle = spawn(
        pad_info("AA:BB:CC:DD"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups.clone(),
    );
    wait_for_initial_load(&handle);

    handle
        .tx
        .send(Command::Save {
            image: edited.clone(),
            base: base.clone(),
        })
        .unwrap();

    recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Saved
            } if *b == bank
        )
    });

    assert!(
        *saw_backup_before_write.lock().unwrap(),
        "first op-3 hook must have fired"
    );

    // Second save on the same connection must NOT overwrite the original pre-connection backup.
    let mut second_bytes = edited.bytes().to_vec();
    second_bytes[30] ^= 0xFF;
    let second = Image::new(bank, second_bytes).unwrap();
    handle
        .tx
        .send(Command::Save {
            image: second.clone(),
            base: edited,
        })
        .unwrap();

    recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Saved
            } if *b == bank
        )
    });

    assert_eq!(
        fs::read(backups.file_for(bank)).unwrap(),
        base.bytes(),
        "second save must preserve initial pre-connection backup"
    );
    assert_eq!(pad_image_from_state(&state, bank), second.bytes());

    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn save_verifies_by_reading_back() {
    let tmp = TempDir::new().unwrap();
    let backups = BackupDir::at(tmp.path().to_path_buf());
    let bank = profile(2);
    let base = sample_image(bank);
    let mut edited_bytes = base.bytes().to_vec();
    // Modify a span > 2 chunks (150 bytes) to exercise multi-chunk Writing progress.
    for b in &mut edited_bytes[40..190] {
        *b ^= 0x3C;
    }
    let edited = Image::new(bank, edited_bytes).unwrap();

    let state = Arc::new(Mutex::new(SharedState::default()));
    let handle = spawn(
        pad_info("11:22:33"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    wait_for_initial_load(&handle);

    handle
        .tx
        .send(Command::Save {
            image: edited.clone(),
            base,
        })
        .unwrap();

    let events = recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Saved
            } if *b == bank
        )
    });

    let phases: Vec<SavePhase> = events
        .into_iter()
        .filter_map(|ev| match ev {
            DeviceEvent::SaveProgress { bank: b, phase } if b == bank => Some(phase),
            _ => None,
        })
        .collect();

    assert_eq!(phases.first(), Some(&SavePhase::BackingUp), "{phases:?}");
    let writing: Vec<f32> = phases
        .iter()
        .filter_map(|p| match p {
            SavePhase::Writing(v) => Some(*v),
            _ => None,
        })
        .collect();
    assert!(
        writing.len() >= 3,
        "expected multiple Writing progress events, got {phases:?}"
    );
    assert!(writing.windows(2).all(|w| w[0] <= w[1]), "{writing:?}");
    assert!((writing[0] - 0.0).abs() < f32::EPSILON, "{writing:?}");
    assert!(
        (*writing.last().unwrap() - 1.0).abs() < f32::EPSILON,
        "{writing:?}"
    );

    let check_idx = phases
        .iter()
        .position(|p| matches!(p, SavePhase::Checking))
        .expect("Checking phase");
    let saved_idx = phases
        .iter()
        .position(|p| matches!(p, SavePhase::Saved))
        .expect("Saved phase");
    assert!(check_idx < saved_idx, "{phases:?}");

    // Confirm op-16 (Verify/refresh) was actually sent to the pad.
    let st = state.lock().unwrap();
    assert!(
        st.sent_ops.contains(&16),
        "expected op-16 verify frames in {:?}",
        st.sent_ops
    );
    drop(st);
    assert_eq!(pad_image_from_state(&state, bank), edited.bytes());

    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn write_interrupted_reports_failure_and_rereads() {
    let tmp = TempDir::new().unwrap();
    let backups = BackupDir::at(tmp.path().to_path_buf());
    let bank = profile(3);
    let base = sample_image(bank);
    let mut edited_bytes = base.bytes().to_vec();
    // Span > 2 chunks (200 bytes -> 4 op-3 frames) so returning Gone after 2 writes interrupts mid-save.
    for b in &mut edited_bytes[0..200] {
        *b ^= 0x77;
    }
    let edited = Image::new(bank, edited_bytes).unwrap();

    let state = Arc::new(Mutex::new(SharedState {
        gone_after_op3: Some(2),
        ..Default::default()
    }));

    let handle = spawn(
        pad_info("interrupt"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    wait_for_initial_load(&handle);

    handle
        .tx
        .send(Command::Save {
            image: edited,
            base,
        })
        .unwrap();

    let events = recv_until(&handle, |ev| matches!(ev, DeviceEvent::Disconnected));

    let failed_pos = events.iter().position(|ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Failed(_)
            } if *b == bank
        )
    });
    let disc_pos = events
        .iter()
        .position(|ev| matches!(ev, DeviceEvent::Disconnected));
    assert!(
        failed_pos.is_some(),
        "expected SavePhase::Failed, saw {events:?}"
    );
    assert!(disc_pos.is_some(), "expected Disconnected, saw {events:?}");
    assert!(
        failed_pos.unwrap() < disc_pos.unwrap(),
        "Failed must precede Disconnected: {events:?}"
    );
    assert!(
        !events.iter().any(|ev| matches!(
            ev,
            DeviceEvent::SaveProgress {
                phase: SavePhase::Saved,
                ..
            }
        )),
        "must not emit Saved on interrupted write: {events:?}"
    );

    // Worker should exit cleanly after Disconnected.
    assert!(handle.rx.recv_timeout(TIMEOUT).is_err());
}

#[test]
fn verify_mismatch_reports_failure_and_rereads() {
    let tmp = TempDir::new().unwrap();
    let backups = BackupDir::at(tmp.path().to_path_buf());
    let bank = profile(3);
    let base = sample_image(bank);
    let mut edited_bytes = base.bytes().to_vec();
    edited_bytes[12] ^= 0xFF;
    let edited = Image::new(bank, edited_bytes).unwrap();

    let state = Arc::new(Mutex::new(SharedState {
        drop_writes_silently: true,
        ..Default::default()
    }));

    let handle = spawn(
        pad_info("mismatch"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    wait_for_initial_load(&handle);

    handle
        .tx
        .send(Command::Save {
            image: edited,
            base: base.clone(),
        })
        .unwrap();

    // Expect SavePhase::Failed followed by an automatic Reread delivering true pad bytes.
    let events = recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::Session(SessionEvent::ImageLoaded { bank: b, .. }) if *b == bank
        )
    });

    assert!(
        events.iter().any(|ev| matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Failed(_)
            } if *b == bank
        )),
        "expected Failed phase, saw {events:?}"
    );
    assert!(
        !events.iter().any(|ev| matches!(
            ev,
            DeviceEvent::SaveProgress {
                phase: SavePhase::Saved,
                ..
            } | DeviceEvent::Disconnected
        )),
        "must not emit Saved or Disconnected on verify mismatch: {events:?}"
    );
    let reread = events.iter().find_map(|ev| match ev {
        DeviceEvent::Session(SessionEvent::ImageLoaded { bank: b, bytes }) if *b == bank => {
            Some(bytes.as_slice())
        }
        _ => None,
    });
    assert_eq!(reread, Some(base.bytes()));

    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn restore_writes_backup_image() {
    let backup_root = TempDir::new().unwrap();
    let source_dir = TempDir::new().unwrap();
    let backups = BackupDir::at(backup_root.path().to_path_buf());

    let bank = profile(4);
    let initial = sample_image(bank);
    let mut restored_bytes = initial.bytes().to_vec();
    restored_bytes[0] ^= 0x0F;
    restored_bytes[679] ^= 0xF0;
    let restore_file = source_dir.path().join("bank-4.bin");
    fs::write(&restore_file, &restored_bytes).unwrap();

    let conn_backup_path = backups.file_for(bank);
    let expected_pre_restore = initial.bytes().to_vec();
    let backed_up_before_restore = Arc::new(Mutex::new(false));
    let flag = Arc::clone(&backed_up_before_restore);

    let state = Arc::new(Mutex::new(SharedState {
        on_first_op3: Some(Box::new(move |_| {
            assert!(
                conn_backup_path.exists(),
                "restore must back up current bank before first op-3"
            );
            assert_eq!(fs::read(&conn_backup_path).unwrap(), expected_pre_restore);
            *flag.lock().unwrap() = true;
        })),
        ..Default::default()
    }));

    let handle = spawn(
        pad_info("restore-test"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    wait_for_initial_load(&handle);

    handle.tx.send(Command::Restore(restore_file)).unwrap();

    recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Saved
            } if *b == bank
        )
    });

    assert!(*backed_up_before_restore.lock().unwrap());
    assert_eq!(pad_image_from_state(&state, bank), restored_bytes);

    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn backup_failure_aborts_before_any_write() {
    let tmp = TempDir::new().unwrap();
    // Point BackupDir at a regular file so directory creation fails.
    let blocker = tmp.path().join("not-a-dir");
    fs::write(&blocker, b"block").unwrap();
    let backups = BackupDir::at(blocker);

    let bank = profile(1);
    let base = sample_image(bank);
    let mut edited_bytes = base.bytes().to_vec();
    edited_bytes[5] ^= 0x01;
    let edited = Image::new(bank, edited_bytes).unwrap();

    let state = Arc::new(Mutex::new(SharedState::default()));
    let handle = spawn(
        pad_info("fail-backup"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    wait_for_initial_load(&handle);

    handle
        .tx
        .send(Command::Save {
            image: edited,
            base,
        })
        .unwrap();

    let events = recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Failed(_)
            } if *b == bank
        )
    });

    assert!(events.iter().any(|ev| matches!(
        ev,
        DeviceEvent::SaveProgress {
            bank: b,
            phase: SavePhase::BackingUp
        } if *b == bank
    )));
    assert_eq!(
        state.lock().unwrap().op3_count,
        0,
        "no op-3 write may occur if backup fails"
    );

    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn save_edge_cases_mismatch_and_noop() {
    let tmp = TempDir::new().unwrap();
    let backups = BackupDir::at(tmp.path().to_path_buf());
    let state = Arc::new(Mutex::new(SharedState::default()));
    let handle = spawn(
        pad_info("edge"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    wait_for_initial_load(&handle);

    // 1. Bank mismatch emits Failed without panicking.
    handle
        .tx
        .send(Command::Save {
            image: sample_image(profile(1)),
            base: sample_image(profile(2)),
        })
        .unwrap();
    recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                phase: SavePhase::Failed(_),
                ..
            }
        )
    });

    // 2. Identical image/base emits Saved with zero writes.
    let light = sample_image(Bank::Light);
    handle
        .tx
        .send(Command::Save {
            image: light.clone(),
            base: light,
        })
        .unwrap();
    recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: Bank::Light,
                phase: SavePhase::Saved
            }
        )
    });
    assert_eq!(state.lock().unwrap().op3_count, 0);

    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn commands_forward_to_session_and_never_auto_switch() {
    let tmp = TempDir::new().unwrap();
    let backups = BackupDir::at(tmp.path().to_path_buf());
    let state = Arc::new(Mutex::new(SharedState::default()));
    let handle = spawn(
        pad_info("cmds"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    let startup = wait_for_initial_load(&handle);
    assert!(
        startup
            .iter()
            .any(|ev| matches!(ev, DeviceEvent::Holders(_))),
        "expected startup Holders event in {startup:?}"
    );
    assert!(
        !state.lock().unwrap().sent_ops.contains(&7),
        "must never auto-switch on connect"
    );

    handle.tx.send(Command::SetFocused(false)).unwrap();
    handle
        .tx
        .send(Command::Vibrate {
            left: 80,
            right: 40,
            duration: Duration::from_millis(50),
        })
        .unwrap();
    handle
        .tx
        .send(Command::SetLightStatus { on: true, frame: 2 })
        .unwrap();
    handle
        .tx
        .send(Command::SetMacroRecord {
            paddle: Paddle::L4,
            on: true,
        })
        .unwrap();
    handle
        .tx
        .send(Command::Switch(SwitchTarget::Shift))
        .unwrap();

    // Send a no-op save as a synchronization barrier after the queued commands.
    let img = sample_image(profile(1));
    handle
        .tx
        .send(Command::Save {
            image: img.clone(),
            base: img,
        })
        .unwrap();
    recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                phase: SavePhase::Saved,
                ..
            }
        )
    });

    // Wait briefly for the switch frame (queued in Session) to be written.
    let deadline = std::time::Instant::now() + TIMEOUT;
    while !state.lock().unwrap().sent_ops.contains(&7) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }

    let ops = state.lock().unwrap().sent_ops.clone();
    assert!(ops.contains(&7), "expected op 7 Switch in {ops:?}");
    assert!(ops.contains(&32), "expected op 32 Vibrate in {ops:?}");
    assert!(
        ops.contains(&13),
        "expected op 13 SetLightStatus in {ops:?}"
    );
    assert!(
        ops.contains(&22),
        "expected op 22 SetMacroRecord in {ops:?}"
    );

    // Explicit shutdown closes the worker's event channel; dropping the handle then joins it.
    handle.tx.send(Command::Shutdown).unwrap();
    loop {
        match handle.rx.recv_timeout(TIMEOUT) {
            Ok(_) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                panic!("worker did not exit after shutdown")
            }
        }
    }
}

#[test]
fn backup_dir_path_rules_and_filename_parsing() {
    let info = pad_info("01:23:45:67");
    let dir = BackupDir::default_for(&info);
    let path = dir.path();
    assert!(
        path.components().all(|c| c != Component::ParentDir),
        "path must not contain ..: {}",
        path.display()
    );
    assert!(
        path.to_string_lossy()
            .contains("kontrollerpad/backups/01:23:45:67/"),
        "unexpected backup path: {}",
        path.display()
    );

    // Path traversal or empty uniq must never escape backups dir.
    for bad_uniq in ["", "   ", "..", "../..", "../../etc/passwd", "a/b/c"] {
        let dir = BackupDir::default_for(&pad_info(bad_uniq));
        assert!(
            dir.path().components().all(|c| c != Component::ParentDir),
            "bad uniq {bad_uniq:?} produced traversal: {}",
            dir.path().display()
        );
        // Must have .../kontrollerpad/backups/<single-dir>/<unix-ts>
        let parent_name = dir
            .path()
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str());
        assert_eq!(
            parent_name,
            Some("backups"),
            "bad uniq {bad_uniq:?} escaped backups/: {}",
            dir.path().display()
        );
    }

    // Empty uniq falls back to 4-digit hex pid.
    let empty_dir = BackupDir::default_for(&pad_info(""));
    let device_dir = empty_dir
        .path()
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str());
    assert_eq!(device_dir, Some("100b"));

    // Filename parsing.
    assert_eq!(
        bank_from_backup_path(PathBuf::from("/tmp/bank-1.bin").as_path()),
        Some(profile(1))
    );
    assert_eq!(
        bank_from_backup_path(PathBuf::from("/tmp/bank-5.bin").as_path()),
        Some(Bank::Shift)
    );
    assert_eq!(
        bank_from_backup_path(PathBuf::from("/tmp/bank-32.bin").as_path()),
        Some(Bank::Light)
    );
    assert_eq!(
        bank_from_backup_path(PathBuf::from("/tmp/bank-99.bin").as_path()),
        None
    );
    assert_eq!(
        bank_from_backup_path(PathBuf::from("/tmp/other.bin").as_path()),
        None
    );
}

#[test]
fn watcher_emits_added_and_removed() {
    let pad_a = PadInfo {
        devnode: PathBuf::from("/dev/hidraw0"),
        pid: 0x100B,
        name: "GameSir-Cyclone 2".into(),
        uniq: "aa".into(),
    };
    let pad_b = PadInfo {
        devnode: PathBuf::from("/dev/hidraw1"),
        pid: 0x101D,
        name: "GameSir-Cyclone 2".into(),
        uniq: "bb".into(),
    };
    let pad_a_replugged = PadInfo {
        devnode: PathBuf::from("/dev/hidraw0"),
        pid: 0x1053,
        name: "GameSir-Cyclone 2".into(),
        uniq: "cc".into(),
    };

    let snapshots: Arc<Mutex<VecDeque<Vec<PadInfo>>>> = Arc::new(Mutex::new(VecDeque::from([
        vec![],
        vec![pad_a.clone()],
        vec![pad_a.clone()],
        vec![pad_a.clone(), pad_b.clone()],
        vec![pad_a_replugged.clone()],
        vec![],
    ])));
    let feed = Arc::clone(&snapshots);
    let mut watcher = Watcher::with_discover(move || feed.lock().unwrap().pop_front().unwrap());

    assert_eq!(watcher.poll(), vec![]);
    assert_eq!(watcher.poll(), vec![WatchEvent::Added(pad_a.clone())]);
    assert_eq!(watcher.poll(), vec![]);
    assert_eq!(watcher.poll(), vec![WatchEvent::Added(pad_b.clone())]);
    // hidraw1 removed, hidraw0 replaced with a different PadInfo.
    assert_eq!(
        watcher.poll(),
        vec![
            WatchEvent::Removed(pad_a.devnode.clone()),
            WatchEvent::Removed(pad_b.devnode.clone()),
            WatchEvent::Added(pad_a_replugged.clone()),
        ]
    );
    assert_eq!(
        watcher.poll(),
        vec![WatchEvent::Removed(pad_a_replugged.devnode)]
    );
}

#[test]
fn restore_rejects_invalid_backup_files() {
    let backup_root = TempDir::new().unwrap();
    let source_dir = TempDir::new().unwrap();
    let backups = BackupDir::at(backup_root.path().to_path_buf());
    let state = Arc::new(Mutex::new(SharedState::default()));
    let handle = spawn(
        pad_info("bad-restore"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    wait_for_initial_load(&handle);

    // 1. Unrecognized filename emits SessionEvent::Failed and does not write.
    let bad_name = source_dir.path().join("not-a-bank.bin");
    fs::write(&bad_name, vec![0u8; 680]).unwrap();
    handle.tx.send(Command::Restore(bad_name)).unwrap();
    recv_until(&handle, |ev| {
        matches!(ev, DeviceEvent::Session(SessionEvent::Failed { .. }))
    });

    // 2. Wrong byte length for bank-32.bin (Light is 635 bytes) emits SavePhase::Failed.
    let bad_len = source_dir.path().join("bank-32.bin");
    fs::write(&bad_len, vec![0u8; 100]).unwrap();
    handle.tx.send(Command::Restore(bad_len)).unwrap();
    recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: Bank::Light,
                phase: SavePhase::Failed(_)
            }
        )
    });

    assert_eq!(state.lock().unwrap().op3_count, 0);
    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn restore_after_failed_verify_waits_for_reread_and_repairs_pad() {
    let backup_root = TempDir::new().unwrap();
    let source_dir = TempDir::new().unwrap();
    let backups = BackupDir::at(backup_root.path().to_path_buf());

    let bank = profile(4);
    let original = sample_image(bank);
    let restore_file = source_dir.path().join("bank-4.bin");
    fs::write(&restore_file, original.bytes()).unwrap();

    // Two-chunk edit (100 bytes): chunk 0 writes to the pad, chunk 1 is silently dropped,
    // leaving partially written bytes on the pad when Verify fails.
    let mut edited_bytes = original.bytes().to_vec();
    for b in &mut edited_bytes[0..100] {
        *b ^= 0x5A;
    }
    let edited = Image::new(bank, edited_bytes).unwrap();

    let state = Arc::new(Mutex::new(SharedState {
        drop_op3_at_index: Some(1),
        ..Default::default()
    }));

    let handle = spawn(
        pad_info("recover-restore"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    wait_for_initial_load(&handle);

    // Queue the failing save and immediately queue Restore(original) behind it.
    handle
        .tx
        .send(Command::Save {
            image: edited,
            base: original.clone(),
        })
        .unwrap();
    handle.tx.send(Command::Restore(restore_file)).unwrap();

    let events = recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Saved
            } if *b == bank
        )
    });

    let failed_pos = events
        .iter()
        .position(|ev| {
            matches!(
                ev,
                DeviceEvent::SaveProgress {
                    bank: b,
                    phase: SavePhase::Failed(_)
                } if *b == bank
            )
        })
        .expect("expected initial SavePhase::Failed");
    let reread_pos = events
        .iter()
        .position(|ev| {
            matches!(
                ev,
                DeviceEvent::Session(SessionEvent::ImageLoaded { bank: b, .. }) if *b == bank
            )
        })
        .expect("expected recovery Reread ImageLoaded");
    let saved_pos = events
        .iter()
        .position(|ev| {
            matches!(
                ev,
                DeviceEvent::SaveProgress {
                    bank: b,
                    phase: SavePhase::Saved
                } if *b == bank
            )
        })
        .expect("expected Restore SavePhase::Saved");

    assert!(
        failed_pos < reread_pos && reread_pos < saved_pos,
        "recovery reread must complete between Failed and Restore Saved: {events:?}"
    );
    assert_eq!(
        pad_image_from_state(&state, bank),
        original.bytes(),
        "pad must be repaired back to the original backup bytes"
    );

    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn unrelated_profile_read_failure_does_not_abort_loading_base() {
    let backup_root = TempDir::new().unwrap();
    let source_dir = TempDir::new().unwrap();
    let backups = BackupDir::at(backup_root.path().to_path_buf());

    let bank = profile(4);
    let original = sample_image(bank);
    let mut restored_bytes = original.bytes().to_vec();
    restored_bytes[10] ^= 0xCC;
    let restore_file = source_dir.path().join("bank-4.bin");
    fs::write(&restore_file, &restored_bytes).unwrap();

    // Drop Bank 4 reads during initial connect so self.images lacks Bank 4 when connect finishes.
    let state = Arc::new(Mutex::new(SharedState {
        drop_bank4_reads: true,
        ..Default::default()
    }));

    let handle = spawn(
        pad_info("narrow-fail"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );

    // Wait for initial connect to finish (CurrentProfile is the 8th and last connect job).
    recv_until(&handle, |ev| {
        matches!(ev, DeviceEvent::Session(SessionEvent::CurrentProfile(_)))
    });

    // Re-enable Bank 4 reads, arm a held invalid CurrentProfile reply, and trigger
    // unsolicited ProfileChanged(48) so Session puts Goal::CurrentProfile in flight.
    {
        let mut st = state.lock().unwrap();
        st.drop_bank4_reads = false;
        st.hold_bad_profile_reply_until_light = true;
        let mut changed = [0u8; REPORT_LEN];
        changed[0] = 0x10;
        changed[1] = 15;
        changed[2] = 48; // CURRENT_BANK
        changed[6] = 1;
        st.injected_reads.push_back(changed);
    }

    let deadline = std::time::Instant::now() + TIMEOUT;
    while !state.lock().unwrap().saw_held_profile_request && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        state.lock().unwrap().saw_held_profile_request,
        "expected Session to issue op-11 CurrentProfile request"
    );

    // Queue Restore (enters LoadingBase behind in-flight CurrentProfile), then send an immediate
    // SetLightStatus command to release the bad CurrentProfile reply while LoadingBase is active.
    handle.tx.send(Command::Restore(restore_file)).unwrap();
    handle
        .tx
        .send(Command::SetLightStatus {
            on: false,
            frame: 0,
        })
        .unwrap();

    let events = recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Saved
            } if *b == bank
        )
    });

    assert!(
        events.iter().any(|ev| matches!(
            ev,
            DeviceEvent::Session(SessionEvent::Failed { what })
                if what.starts_with("read active profile:")
        )),
        "expected unrelated CurrentProfile failure event in {events:?}"
    );
    assert!(
        !events.iter().any(|ev| matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Failed(_)
            } if *b == bank
        )),
        "unrelated CurrentProfile failure must not fail LoadingBase: {events:?}"
    );
    assert_eq!(pad_image_from_state(&state, bank), restored_bytes);

    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn reread_command_reads_fresh_bank_image_from_device() {
    let tmp = TempDir::new().unwrap();
    let backups = BackupDir::at(tmp.path().to_path_buf());
    let bank = profile(4);
    let base = sample_image(bank);
    let mut edited_bytes = base.bytes().to_vec();
    edited_bytes[42] ^= 0x5A;
    let edited = Image::new(bank, edited_bytes).unwrap();

    let state = Arc::new(Mutex::new(SharedState::default()));
    let handle = spawn(
        pad_info("reread-test"),
        Box::new(FakeTransport::new(Arc::clone(&state))),
        backups,
    );
    wait_for_initial_load(&handle);

    handle
        .tx
        .send(Command::Save {
            image: edited.clone(),
            base,
        })
        .unwrap();
    recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::SaveProgress {
                bank: b,
                phase: SavePhase::Saved
            } if *b == bank
        )
    });

    let reads_before = state
        .lock()
        .unwrap()
        .sent_frames
        .iter()
        .filter(|f| f.as_bytes()[1] == 4 && f.as_bytes()[2] == bank.id())
        .count();

    handle.tx.send(Command::Reread(bank)).unwrap();
    let events = recv_until(&handle, |ev| {
        matches!(
            ev,
            DeviceEvent::Session(SessionEvent::ImageLoaded { bank: b, .. }) if *b == bank
        )
    });

    let loaded = events.iter().find_map(|ev| match ev {
        DeviceEvent::Session(SessionEvent::ImageLoaded { bank: b, bytes }) if *b == bank => {
            Some(bytes.as_slice())
        }
        _ => None,
    });
    assert_eq!(loaded, Some(edited.bytes()));

    let reads_after = state
        .lock()
        .unwrap()
        .sent_frames
        .iter()
        .filter(|f| f.as_bytes()[1] == 4 && f.as_bytes()[2] == bank.id())
        .count();
    assert_eq!(reads_after, reads_before + 12);

    handle.tx.send(Command::Shutdown).unwrap();
}

#[test]
fn stale_save_sends_no_writes_then_a_fresh_save_succeeds() {
    let tmp = TempDir::new().unwrap();
    let backups = BackupDir::at(tmp.path().to_path_buf());
    let state = Arc::new(Mutex::new(SharedState::default()));
    let mut handle = spawn(
        pad_info("stale-base"),
        Box::new(FakeTransport::new(state.clone())),
        backups.clone(),
    );
    wait_for_initial_load(&handle);
    let bank = profile(4);
    let fresh = sample_image(bank);
    let mut stale = fresh.bytes().to_vec();
    stale[10] ^= 0xAA;
    let stale = Image::new(bank, stale).unwrap();
    let mut target = stale.bytes().to_vec();
    target[20] ^= 0x55;
    handle
        .tx
        .send(Command::Save {
            image: Image::new(bank, target).unwrap(),
            base: stale,
        })
        .unwrap();
    let events = recv_until(&handle, |event| {
        matches!(
            event,
            DeviceEvent::SaveProgress {
                phase: SavePhase::Failed(_),
                ..
            }
        )
    });
    assert!(events.iter().any(|event| matches!(event, DeviceEvent::SaveProgress { phase: SavePhase::Failed(message), .. } if message == "The controller changed; review and save again")));
    assert_eq!(state.lock().unwrap().op3_count, 0);
    assert!(!backups.file_for(bank).exists());
    let mut target = fresh.bytes().to_vec();
    target[20] ^= 0x55;
    handle
        .tx
        .send(Command::Save {
            image: Image::new(bank, target).unwrap(),
            base: fresh.clone(),
        })
        .unwrap();
    recv_until(
        &handle,
        |event| matches!(event, DeviceEvent::SaveProgress { bank: b, phase: SavePhase::Saved } if *b == bank),
    );
    assert!(state.lock().unwrap().op3_count > 0);
    assert_eq!(fs::read(backups.file_for(bank)).unwrap(), fresh.bytes());
    handle.shutdown_and_join();
}

#[test]
fn worker_stops_motors_on_shutdown_only_if_vibration_was_used() {
    let tmp = TempDir::new().unwrap();
    let backups = BackupDir::at(tmp.path().to_path_buf());

    // Case 1: vibration never used -> no op 32 on shutdown.
    let idle_state = Arc::new(Mutex::new(SharedState::default()));
    let mut idle_handle = spawn(
        pad_info("vib-idle"),
        Box::new(FakeTransport::new(idle_state.clone())),
        backups.clone(),
    );
    wait_for_initial_load(&idle_handle);
    idle_handle.shutdown_and_join();
    let idle_vibs: Vec<_> = idle_state
        .lock()
        .unwrap()
        .sent_frames
        .iter()
        .filter(|f| f.as_bytes()[1] == 32)
        .copied()
        .collect();
    assert!(
        idle_vibs.is_empty(),
        "unexpected vibrate frames when never used: {idle_vibs:?}"
    );

    // Case 2: nonzero vibration sent -> shutdown must emit explicit vibrate(0, 0).
    let active_state = Arc::new(Mutex::new(SharedState::default()));
    let mut active_handle = spawn(
        pad_info("vib-active"),
        Box::new(FakeTransport::new(active_state.clone())),
        backups,
    );
    wait_for_initial_load(&active_handle);
    active_handle
        .tx
        .send(Command::Vibrate {
            left: 255,
            right: 128,
            duration: Duration::from_secs(5),
        })
        .unwrap();
    let deadline = std::time::Instant::now() + TIMEOUT;
    while !active_state.lock().unwrap().sent_ops.contains(&32)
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    active_handle.shutdown_and_join();
    let vib_frames: Vec<_> = active_state
        .lock()
        .unwrap()
        .sent_frames
        .iter()
        .filter(|f| f.as_bytes()[1] == 32)
        .copied()
        .collect();
    assert!(
        vib_frames.len() >= 2,
        "expected start + shutdown stop frames, got {vib_frames:?}"
    );
    assert_eq!(
        vib_frames.last(),
        Some(&gamesir_proto::commands::vibrate(0, 0)),
        "last vibration frame on worker drop must stop both motors"
    );
}
