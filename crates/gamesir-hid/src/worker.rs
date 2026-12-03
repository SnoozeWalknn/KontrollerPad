//! Background device worker bridging [`Session`] and [`Transport`] with backup-first saves.
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use gamesir_proto::bank::{Bank, SwitchTarget};
use gamesir_proto::commands::Paddle;
use gamesir_proto::consts::{CHUNK, REPORT_LEN};
use gamesir_proto::image::Image;
use gamesir_proto::report::OutReport;
use gamesir_proto::session::{Request, Session, SessionEvent};

use crate::backup::{BackupDir, bank_from_backup_path, load_backup_image};
use crate::discover::PadInfo;
use crate::error::HidError;
use crate::holders::other_holders;
use crate::transport::Transport;

/// Poll slice for transport reads and idle command waits.
const READ_TIMEOUT: Duration = Duration::from_millis(10);
/// `Session::connect` queues 6 bank reads + firmware + current profile.
const INITIAL_CONNECT_JOBS: usize = 8;

/// Channel endpoints to a running device worker thread.
pub struct DeviceHandle {
    pub tx: Sender<Command>,
    pub rx: Receiver<DeviceEvent>,
}

/// Commands accepted by the device worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Save {
        image: Image,
        base: Image,
    },
    Restore(PathBuf),
    Reread(Bank),
    Switch(SwitchTarget),
    Vibrate {
        left: u8,
        right: u8,
        duration: Duration,
    },
    SetLightStatus {
        on: bool,
        frame: u8,
    },
    SetMacroRecord {
        paddle: Paddle,
        on: bool,
    },
    SetFocused(bool),
    Shutdown,
}

/// Events emitted by the device worker.
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceEvent {
    Session(SessionEvent),
    Holders(Vec<(u32, String)>),
    SaveProgress { bank: Bank, phase: SavePhase },
    Disconnected,
}

/// Progress phases of a [`Command::Save`] or [`Command::Restore`] operation.
#[derive(Clone, Debug, PartialEq)]
pub enum SavePhase {
    BackingUp,
    Writing(f32),
    Checking,
    Saved,
    Failed(String),
}

/// Spawns a background worker thread driving `transport` through a protocol [`Session`].
///
/// On startup, the worker reports other processes holding `info.devnode` and initiates the
/// read-only connect sequence (all 6 banks, firmware version, active profile). Writes are
/// strictly gated behind per-connection fsynced backups in `backups`.
pub fn spawn(info: PadInfo, transport: Box<dyn Transport>, backups: BackupDir) -> DeviceHandle {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (event_tx, event_rx) = mpsc::channel();
    let worker = Worker {
        info,
        transport,
        backups,
        session: Session::new(),
        cmd_rx,
        event_tx,
        images: HashMap::new(),
        backed_up: HashSet::new(),
        connect_pending: INITIAL_CONNECT_JOBS,
        reread_pending: None,
        pending_ops: VecDeque::new(),
        active_save: None,
    };
    thread::Builder::new()
        .name("gamesir-worker".into())
        .spawn(move || worker.run())
        .expect("spawn gamesir-worker thread");
    DeviceHandle {
        tx: cmd_tx,
        rx: event_rx,
    }
}

enum PendingOp {
    Save { image: Image, base: Image },
    Restore(PathBuf),
    Reread(Bank),
}

enum SaveStage {
    LoadingBase {
        target: Image,
    },
    Writing {
        offset: u16,
        expected: Vec<u8>,
        target: Image,
        total_chunks: usize,
        sent_chunks: usize,
        last_frame: Option<(u16, u8)>,
    },
    Checking {
        target: Image,
    },
}

struct ActiveSave {
    bank: Bank,
    stage: SaveStage,
}

struct Worker {
    info: PadInfo,
    transport: Box<dyn Transport>,
    backups: BackupDir,
    session: Session,
    cmd_rx: Receiver<Command>,
    event_tx: Sender<DeviceEvent>,
    images: HashMap<Bank, Image>,
    backed_up: HashSet<Bank>,
    connect_pending: usize,
    reread_pending: Option<Bank>,
    pending_ops: VecDeque<PendingOp>,
    active_save: Option<ActiveSave>,
}

impl Worker {
    fn run(mut self) {
        let holders = if self.info.devnode.exists() {
            other_holders(&self.info.devnode)
        } else {
            Vec::new()
        };
        if !self.emit(DeviceEvent::Holders(holders)) {
            return;
        }
        self.session.connect(Instant::now());

        loop {
            if !self.drain_commands() {
                return;
            }
            let started = self.maybe_start_pending();
            let transmitted = match self.flush_transmits() {
                Ok(n) => n,
                Err(err) => {
                    self.handle_transport_error(err);
                    return;
                }
            };
            let read_start = Instant::now();
            let mut buf = [0u8; REPORT_LEN];
            let got_report = match self.transport.read(&mut buf, READ_TIMEOUT) {
                Ok(Some(n)) => {
                    self.session.handle_input(&buf[..n], Instant::now());
                    true
                }
                Ok(None) => false,
                Err(err) => {
                    self.handle_transport_error(err);
                    return;
                }
            };
            let (keep_going, events_handled) = self.drain_session_events();
            if !keep_going {
                return;
            }
            if !started && transmitted == 0 && !got_report && events_handled == 0 {
                let remaining = READ_TIMEOUT.saturating_sub(read_start.elapsed());
                if !remaining.is_zero() {
                    match self.cmd_rx.recv_timeout(remaining) {
                        Ok(cmd) => {
                            if !self.handle_command(cmd) {
                                return;
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        }
    }

    fn emit(&self, ev: DeviceEvent) -> bool {
        self.event_tx.send(ev).is_ok()
    }

    fn drain_commands(&mut self) -> bool {
        loop {
            match self.cmd_rx.try_recv() {
                Ok(cmd) => {
                    if !self.handle_command(cmd) {
                        return false;
                    }
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    fn handle_command(&mut self, cmd: Command) -> bool {
        let now = Instant::now();
        match cmd {
            Command::Save { image, base } => {
                self.pending_ops.push_back(PendingOp::Save { image, base });
            }
            Command::Restore(path) => {
                self.pending_ops.push_back(PendingOp::Restore(path));
            }
            Command::Reread(bank) => {
                self.pending_ops.push_back(PendingOp::Reread(bank));
            }
            Command::Switch(target) => {
                self.session.request(Request::Switch(target), now);
            }
            Command::Vibrate {
                left,
                right,
                duration,
            } => {
                self.session.request(
                    Request::Vibrate {
                        left,
                        right,
                        duration,
                    },
                    now,
                );
            }
            Command::SetLightStatus { on, frame } => {
                self.session
                    .request(Request::SetLightStatus { on, frame }, now);
            }
            Command::SetMacroRecord { paddle, on } => {
                self.session
                    .request(Request::SetMacroRecord { paddle, on }, now);
            }
            Command::SetFocused(focused) => {
                self.session.request(Request::SetFocused(focused), now);
            }
            Command::Shutdown => return false,
        }
        true
    }

    /// Starts the next queued Save/Restore once initial connect, any active save, and any
    /// post-failure recovery reread have finished.
    fn maybe_start_pending(&mut self) -> bool {
        let mut started = false;
        while self.connect_pending == 0
            && self.active_save.is_none()
            && self.reread_pending.is_none()
        {
            let Some(op) = self.pending_ops.pop_front() else {
                break;
            };
            started = true;
            match op {
                PendingOp::Save { image, base } => self.start_save(image, base),
                PendingOp::Restore(path) => self.start_restore(path),
                PendingOp::Reread(bank) => {
                    self.reread_pending = Some(bank);
                    self.session.request(Request::Reread(bank), Instant::now());
                }
            }
        }
        started
    }

    /// Invalidates the cached image for `bank` and schedules a serialized recovery reread.
    fn begin_recovery_reread(&mut self, bank: Bank) {
        self.images.remove(&bank);
        self.reread_pending = Some(bank);
        self.session.request(Request::Reread(bank), Instant::now());
    }

    fn start_save(&mut self, image: Image, base: Image) {
        let bank = image.bank();
        if bank != base.bank() {
            let _ = self.emit(DeviceEvent::SaveProgress {
                bank,
                phase: SavePhase::Failed(format!(
                    "save bank mismatch: image is {:?}, base is {:?}",
                    bank,
                    base.bank()
                )),
            });
            return;
        }
        let Some(req) = base.write_plan(&image) else {
            self.images.insert(bank, image);
            let _ = self.emit(DeviceEvent::SaveProgress {
                bank,
                phase: SavePhase::Saved,
            });
            return;
        };
        let Request::Write { offset, data, .. } = req else {
            unreachable!("Image::write_plan always yields Request::Write");
        };

        let _ = self.emit(DeviceEvent::SaveProgress {
            bank,
            phase: SavePhase::BackingUp,
        });
        let needs_backup = !self.backed_up.contains(&bank) || !self.backups.file_for(bank).exists();
        if needs_backup {
            if let Err(e) = self.backups.write_if_missing(&base) {
                let _ = self.emit(DeviceEvent::SaveProgress {
                    bank,
                    phase: SavePhase::Failed(format!("backup failed: {e}")),
                });
                return;
            }
            self.backed_up.insert(bank);
        }

        let total_chunks = data.len().div_ceil(CHUNK).max(1);
        let _ = self.emit(DeviceEvent::SaveProgress {
            bank,
            phase: SavePhase::Writing(0.0),
        });
        self.active_save = Some(ActiveSave {
            bank,
            stage: SaveStage::Writing {
                offset,
                expected: data.clone(),
                target: image,
                total_chunks,
                sent_chunks: 0,
                last_frame: None,
            },
        });
        self.session
            .request(Request::Write { bank, offset, data }, Instant::now());
    }

    fn start_restore(&mut self, path: PathBuf) {
        let Some(bank) = bank_from_backup_path(&path) else {
            let _ = self.emit(DeviceEvent::Session(SessionEvent::Failed {
                what: format!(
                    "invalid backup filename {}: expected bank-<id>.bin",
                    path.display()
                ),
            }));
            return;
        };
        let target = match load_backup_image(&path, bank) {
            Ok(img) => img,
            Err(msg) => {
                let _ = self.emit(DeviceEvent::SaveProgress {
                    bank,
                    phase: SavePhase::Failed(msg),
                });
                return;
            }
        };
        if let Some(base) = self.images.get(&bank).cloned() {
            self.start_save(target, base);
        } else {
            self.active_save = Some(ActiveSave {
                bank,
                stage: SaveStage::LoadingBase { target },
            });
            self.session.request(Request::Reread(bank), Instant::now());
        }
    }

    fn flush_transmits(&mut self) -> Result<usize, HidError> {
        let mut sent = 0;
        while let Some(out) = self.session.poll_transmit(Instant::now()) {
            self.transport.write(&out)?;
            sent += 1;
            self.observe_sent_frame(&out);
        }
        Ok(sent)
    }

    fn observe_sent_frame(&mut self, out: &OutReport) {
        let b = out.as_bytes();
        if b[1] != 3 {
            return;
        }
        let progress_ev = if let Some(active) = self.active_save.as_mut()
            && b[2] == active.bank.id()
            && let SaveStage::Writing {
                total_chunks,
                sent_chunks,
                last_frame,
                ..
            } = &mut active.stage
        {
            let frame_key = (u16::from_be_bytes([b[3], b[4]]), b[5]);
            if *last_frame != Some(frame_key) {
                *last_frame = Some(frame_key);
                *sent_chunks += 1;
                let progress = (*sent_chunks as f32 / *total_chunks as f32).min(1.0);
                Some((active.bank, progress))
            } else {
                None
            }
        } else {
            None
        };
        if let Some((bank, progress)) = progress_ev {
            let _ = self.emit(DeviceEvent::SaveProgress {
                bank,
                phase: SavePhase::Writing(progress),
            });
        }
    }

    fn drain_session_events(&mut self) -> (bool, usize) {
        let mut count = 0;
        while let Some(ev) = self.session.poll_event() {
            count += 1;
            if !self.handle_session_event(ev) {
                return (false, count);
            }
        }
        (true, count)
    }

    fn handle_session_event(&mut self, ev: SessionEvent) -> bool {
        if self.connect_pending > 0
            && matches!(
                ev,
                SessionEvent::ImageLoaded { .. }
                    | SessionEvent::Firmware { .. }
                    | SessionEvent::CurrentProfile(_)
                    | SessionEvent::Failed { .. }
            )
        {
            self.connect_pending -= 1;
        }

        match &ev {
            SessionEvent::ImageLoaded { bank, bytes } => {
                if let Ok(img) = Image::new(*bank, bytes.clone()) {
                    self.images.insert(*bank, img);
                }
            }
            SessionEvent::ImageRefreshed {
                bank,
                offset,
                bytes,
            } => {
                if let Some(existing) = self.images.get(bank) {
                    let start = *offset as usize;
                    let end = start.saturating_add(bytes.len());
                    if end <= existing.bytes().len() {
                        let mut patched = existing.bytes().to_vec();
                        patched[start..end].copy_from_slice(bytes);
                        if let Ok(updated) = Image::new(*bank, patched) {
                            self.images.insert(*bank, updated);
                        }
                    }
                }
            }
            _ => {}
        }

        if !self.emit(DeviceEvent::Session(ev.clone())) {
            return false;
        }

        match ev {
            SessionEvent::ImageLoaded { bank, .. } => {
                if self.reread_pending == Some(bank) {
                    self.reread_pending = None;
                }
                let waiting = matches!(
                    &self.active_save,
                    Some(ActiveSave {
                        bank: b,
                        stage: SaveStage::LoadingBase { .. }
                    }) if *b == bank
                );
                if waiting
                    && let Some(ActiveSave {
                        stage: SaveStage::LoadingBase { target },
                        ..
                    }) = self.active_save.take()
                {
                    if let Some(base) = self.images.get(&bank).cloned() {
                        self.start_save(target, base);
                    } else {
                        let _ = self.emit(DeviceEvent::SaveProgress {
                            bank,
                            phase: SavePhase::Failed(format!(
                                "cannot restore bank {}: device returned invalid image",
                                bank.id()
                            )),
                        });
                    }
                }
            }
            SessionEvent::WriteAcked { bank } => {
                let writing = matches!(
                    &self.active_save,
                    Some(ActiveSave {
                        bank: b,
                        stage: SaveStage::Writing { .. }
                    }) if *b == bank
                );
                if writing
                    && let Some(ActiveSave {
                        stage:
                            SaveStage::Writing {
                                offset,
                                expected,
                                target,
                                ..
                            },
                        ..
                    }) = self.active_save.take()
                {
                    self.active_save = Some(ActiveSave {
                        bank,
                        stage: SaveStage::Checking { target },
                    });
                    if !self.emit(DeviceEvent::SaveProgress {
                        bank,
                        phase: SavePhase::Checking,
                    }) {
                        return false;
                    }
                    self.session.request(
                        Request::Verify {
                            bank,
                            offset,
                            expected,
                        },
                        Instant::now(),
                    );
                }
            }
            SessionEvent::Verified { bank, ok } => {
                let checking = matches!(
                    &self.active_save,
                    Some(ActiveSave {
                        bank: b,
                        stage: SaveStage::Checking { .. }
                    }) if *b == bank
                );
                if checking
                    && let Some(ActiveSave {
                        stage: SaveStage::Checking { target },
                        ..
                    }) = self.active_save.take()
                {
                    if ok {
                        self.images.insert(bank, target);
                        if !self.emit(DeviceEvent::SaveProgress {
                            bank,
                            phase: SavePhase::Saved,
                        }) {
                            return false;
                        }
                    } else {
                        if !self.emit(DeviceEvent::SaveProgress {
                            bank,
                            phase: SavePhase::Failed(format!(
                                "verification failed for bank {}: pad bytes differed",
                                bank.id()
                            )),
                        }) {
                            return false;
                        }
                        self.begin_recovery_reread(bank);
                    }
                }
            }
            SessionEvent::Failed { what } => {
                if let Some(bank) = self.reread_pending
                    && what.starts_with(&failed_prefix("read", bank))
                {
                    self.reread_pending = None;
                }
                let active_match = self.active_save.as_ref().map(|a| match a.stage {
                    SaveStage::LoadingBase { .. } => {
                        (what.starts_with(&failed_prefix("read", a.bank)), false)
                    }
                    SaveStage::Writing { .. } => {
                        (what.starts_with(&failed_prefix("write", a.bank)), true)
                    }
                    SaveStage::Checking { .. } => {
                        (what.starts_with(&failed_prefix("check", a.bank)), true)
                    }
                });
                if let Some((true, should_reread)) = active_match
                    && let Some(active) = self.active_save.take()
                {
                    if !self.emit(DeviceEvent::SaveProgress {
                        bank: active.bank,
                        phase: SavePhase::Failed(what),
                    }) {
                        return false;
                    }
                    if should_reread {
                        self.begin_recovery_reread(active.bank);
                    }
                }
            }
            _ => {}
        }

        true
    }

    fn handle_transport_error(&mut self, err: HidError) {
        let msg = err.to_string();
        if let Some(active) = self.active_save.take() {
            let _ = self.emit(DeviceEvent::SaveProgress {
                bank: active.bank,
                phase: SavePhase::Failed(msg.clone()),
            });
        }
        while let Some(op) = self.pending_ops.pop_front() {
            match op {
                PendingOp::Save { image, .. } => {
                    let _ = self.emit(DeviceEvent::SaveProgress {
                        bank: image.bank(),
                        phase: SavePhase::Failed(msg.clone()),
                    });
                }
                PendingOp::Restore(path) => {
                    if let Some(bank) = bank_from_backup_path(&path) {
                        let _ = self.emit(DeviceEvent::SaveProgress {
                            bank,
                            phase: SavePhase::Failed(msg.clone()),
                        });
                    }
                }
                PendingOp::Reread(_) => {}
            }
        }
        let _ = self.emit(DeviceEvent::Disconnected);
    }
}

/// Matches `Goal::describe` in `gamesir_proto::session` (`"<verb> <bank>:"`).
fn failed_prefix(verb: &str, bank: Bank) -> String {
    match bank {
        Bank::Profile(slot) => format!("{verb} Profile {}:", slot.get()),
        Bank::Shift => format!("{verb} Shift:"),
        Bank::Light => format!("{verb} Light:"),
    }
}
