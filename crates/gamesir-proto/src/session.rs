//! Request session: the official send queue and C2 reply handling, driven by an injected clock.
//!
//! One acked request frame is in flight at a time. A reply is used only if it matches that
//! frame: data replies by op, bank, offset and length; acks only for writes and switches.
//! Everything else is dropped, so another reader on the device cannot splice into an image.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::bank::{Bank, SwitchTarget};
use crate::commands::{self, Paddle};
use crate::consts::{CURRENT_BANK, REPORT_REPLY, REPORT_STATE};
use crate::reply::{ReplyKind, classify, data_frame, fw_versions};
use crate::report::OutReport;

/// The official queue resends an unanswered frame after 200 ms.
const RESEND_AFTER: Duration = Duration::from_millis(200);
/// Sends per frame before the request fails.
const MAX_SENDS: u8 = 10;
/// The official `H()` heartbeat interval.
const HEARTBEAT_EVERY: Duration = Duration::from_secs(1);
/// The official vibration stop delay when none is given (`i || 1e3`).
const DEFAULT_VIBRATION: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Writes `data` at `offset`; panics if the range leaves the bank image.
    Write {
        bank: Bank,
        offset: u16,
        data: Vec<u8>,
    },
    /// Re-reads `offset..offset + expected.len()` (refresh, op 16) and compares it to `expected`;
    /// panics if the range leaves the bank image.
    Verify {
        bank: Bank,
        offset: u16,
        expected: Vec<u8>,
    },
    Switch(SwitchTarget),
    /// Sent without an ack; `vibrate(0, 0)` follows after `duration` (1 s if zero).
    Vibrate {
        left: u8,
        right: u8,
        duration: Duration,
    },
    /// Sent without an ack.
    SetLightStatus {
        on: bool,
        frame: u8,
    },
    /// Sent without an ack.
    SetMacroRecord {
        paddle: Paddle,
        on: bool,
    },
    /// Heartbeats run only while focused (default true).
    SetFocused(bool),
    /// Reads the whole bank image again.
    Reread(Bank),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    ImageLoaded {
        bank: Bank,
        bytes: Vec<u8>,
    },
    /// The pad announced a change (`ProfileChanged`); `bytes` is the refreshed range.
    ImageRefreshed {
        bank: Bank,
        offset: u16,
        bytes: Vec<u8>,
    },
    Firmware {
        device: String,
        dongle: String,
    },
    /// The active profile as reported; never forced back to Profile 1.
    CurrentProfile(Bank),
    WriteAcked {
        bank: Bank,
    },
    Verified {
        bank: Bank,
        ok: bool,
    },
    /// A key-state report (`0x12`), forwarded when it differs from the previous one.
    KeyState(Vec<u8>),
    Failed {
        what: String,
    },
}

/// What a queued request does once all its frames are answered.
enum Goal {
    Load(Bank),
    Refresh { bank: Bank, offset: u16 },
    Verify { bank: Bank, expected: Vec<u8> },
    Write(Bank),
    Switch(SwitchTarget),
    Firmware,
    CurrentProfile,
}

impl Goal {
    fn describe(&self) -> String {
        match self {
            Goal::Load(bank) => format!("read {}", bank_name(*bank)),
            Goal::Refresh { bank, .. } => format!("refresh {}", bank_name(*bank)),
            Goal::Verify { bank, .. } => format!("check {}", bank_name(*bank)),
            Goal::Write(bank) => format!("write {}", bank_name(*bank)),
            Goal::Switch(target) => format!("switch to {}", bank_name(target.bank())),
            Goal::Firmware => "read firmware version".into(),
            Goal::CurrentProfile => "read active profile".into(),
        }
    }
}

fn bank_name(bank: Bank) -> String {
    match bank {
        Bank::Profile(slot) => format!("Profile {}", slot.get()),
        Bank::Shift => "Shift".into(),
        Bank::Light => "Light".into(),
    }
}

struct Job {
    goal: Goal,
    /// Unanswered frames; the front one is in flight once `sent_at` is set.
    frames: VecDeque<OutReport>,
    /// Matched payloads: frame data for reads and refreshes, the whole reply otherwise.
    data: Vec<u8>,
    sends: u8,
    sent_at: Option<Instant>,
}

pub struct Session {
    jobs: VecDeque<Job>,
    /// Unacked reports (the JS `writeImmediately`), sent ahead of the queue.
    /// A nonzero vibration report carries the stop delay to arm when it is transmitted.
    immediate: VecDeque<(OutReport, Option<Duration>)>,
    events: VecDeque<SessionEvent>,
    focused: bool,
    /// Fixed 1 s phase from the first instant the session sees, like `setInterval`.
    next_heartbeat: Option<Instant>,
    stop_vibration: Option<Instant>,
    key_state: Vec<u8>,
}

impl Default for Session {
    fn default() -> Session {
        Session::new()
    }
}

impl Session {
    pub fn new() -> Session {
        Session {
            jobs: VecDeque::new(),
            immediate: VecDeque::new(),
            events: VecDeque::new(),
            focused: true,
            next_heartbeat: None,
            stop_vibration: None,
            key_state: Vec::new(),
        }
    }

    /// Queues the official C2 connect sequence (`addDevice` + `loadProfile`): a heartbeat,
    /// reads of banks 1–4, Shift and Light, the firmware version, then the active profile.
    pub fn connect(&mut self, now: Instant) {
        self.tick(now);
        self.immediate.push_back((commands::heartbeat(0), None));
        for id in [1, 2, 3, 4, 5, 32] {
            let bank = Bank::from_id(id).expect("connect bank id");
            self.push(Goal::Load(bank), commands::read_image(bank));
        }
        self.push(Goal::Firmware, vec![commands::read_fw_version()]);
        self.push(Goal::CurrentProfile, vec![commands::read_current_profile()]);
    }

    pub fn request(&mut self, req: Request, now: Instant) {
        self.tick(now);
        match req {
            Request::Write { bank, offset, data } => {
                self.push(
                    Goal::Write(bank),
                    commands::write_range(bank, offset, &data),
                );
            }
            Request::Verify {
                bank,
                offset,
                expected,
            } => {
                let len = u16::try_from(expected.len()).unwrap_or(u16::MAX);
                let frames = commands::refresh_range(bank, offset, len);
                self.push(Goal::Verify { bank, expected }, frames);
            }
            Request::Switch(target) => {
                self.push(Goal::Switch(target), vec![commands::switch_profile(target)]);
            }
            Request::Vibrate {
                left,
                right,
                duration,
            } => {
                if left == 0 && right == 0 {
                    self.stop_vibration = None;
                    self.immediate.push_back((commands::vibrate(0, 0), None));
                } else {
                    let after = if duration.is_zero() {
                        DEFAULT_VIBRATION
                    } else {
                        duration
                    };
                    self.immediate
                        .push_back((commands::vibrate(left, right), Some(after)));
                }
            }
            Request::SetLightStatus { on, frame } => {
                self.immediate
                    .push_back((commands::set_light_status(on, frame), None));
            }
            Request::SetMacroRecord { paddle, on } => {
                self.immediate
                    .push_back((commands::set_macro_record(paddle, on as u8), None));
            }
            Request::SetFocused(focused) => self.focused = focused,
            Request::Reread(bank) => self.push(Goal::Load(bank), commands::read_image(bank)),
        }
    }

    /// The next report to write, if one is due at `now`.
    pub fn poll_transmit(&mut self, now: Instant) -> Option<OutReport> {
        self.tick(now);
        if let Some((report, stop_after)) = self.immediate.pop_front() {
            if let Some(after) = stop_after {
                self.stop_vibration = Some(now + after);
            }
            return Some(report);
        }
        if self.heartbeat_due(now) {
            return Some(commands::heartbeat(0));
        }
        while let Some(job) = self.jobs.front_mut() {
            let Some(&frame) = job.frames.front() else {
                self.finish_head();
                continue;
            };
            match job.sent_at {
                Some(at) if now.saturating_duration_since(at) < RESEND_AFTER => return None,
                Some(_) if job.sends >= MAX_SENDS => {
                    let job = self.jobs.pop_front().expect("head job");
                    self.events.push_back(SessionEvent::Failed {
                        what: format!("{}: no reply after {MAX_SENDS} sends", job.goal.describe()),
                    });
                }
                _ => {
                    job.sends += 1;
                    job.sent_at = Some(now);
                    return Some(frame);
                }
            }
        }
        None
    }

    pub fn handle_input(&mut self, report: &[u8], now: Instant) {
        self.tick(now);
        match report.first() {
            Some(&REPORT_STATE) => {
                if self.key_state != report {
                    self.key_state = report.to_vec();
                    self.events
                        .push_back(SessionEvent::KeyState(self.key_state.clone()));
                }
            }
            Some(&REPORT_REPLY) => self.handle_reply(report),
            _ => {}
        }
    }

    pub fn poll_event(&mut self) -> Option<SessionEvent> {
        self.events.pop_front()
    }

    fn push(&mut self, goal: Goal, frames: Vec<OutReport>) {
        self.jobs.push_back(Job {
            goal,
            frames: frames.into(),
            data: Vec::new(),
            sends: 0,
            sent_at: None,
        });
    }

    fn tick(&mut self, now: Instant) {
        self.next_heartbeat.get_or_insert(now + HEARTBEAT_EVERY);
        if self.stop_vibration.is_some_and(|at| now >= at) {
            self.stop_vibration = None;
            self.immediate.push_back((commands::vibrate(0, 0), None));
        }
    }

    /// Advances the fixed heartbeat phase; a due tick sends only while focused.
    fn heartbeat_due(&mut self, now: Instant) -> bool {
        let next = self.next_heartbeat.get_or_insert(now + HEARTBEAT_EVERY);
        if now < *next {
            return false;
        }
        while *next <= now {
            *next += HEARTBEAT_EVERY;
        }
        self.focused
    }

    fn handle_reply(&mut self, report: &[u8]) {
        let kind = classify(report);
        if kind == ReplyKind::ProfileChanged {
            return self.profile_changed(report);
        }
        let Some(job) = self.jobs.front_mut() else {
            return;
        };
        let (Some(frame), Some(_)) = (job.frames.front(), job.sent_at) else {
            return;
        };
        let out = frame.as_bytes();
        let payload = match (kind, out[1]) {
            (
                ReplyKind::ReadProfileAck
                | ReplyKind::ReadProfileComplete
                | ReplyKind::ReadAudioAck,
                4,
            )
            | (ReplyKind::RefreshProfileAck, 16) => {
                let Some(f) = data_frame(report) else {
                    return;
                };
                let asked = (
                    out[2],
                    u16::from_be_bytes([out[3], out[4]]),
                    out[5] as usize,
                );
                if (f.bank, f.offset, f.data.len()) != asked {
                    return;
                }
                f.data
            }
            (ReplyKind::Ack, 3 | 7) => &[],
            (ReplyKind::ReadFirmwareVersionAck, 9) | (ReplyKind::ReadCurrentProfileAck, 11) => {
                report
            }
            _ => return,
        };
        job.data.extend_from_slice(payload);
        job.frames.pop_front();
        job.sends = 0;
        job.sent_at = None;
        if job.frames.is_empty() {
            self.finish_head();
        }
    }

    /// The official C2 `ProfileChanged` handler: bank 48 re-reads the active profile,
    /// any other bank refreshes the announced range.
    fn profile_changed(&mut self, report: &[u8]) {
        let Some(&[_, _, id, off_hi, off_lo, len_hi, len_lo]) = report.get(..7) else {
            return;
        };
        if id == CURRENT_BANK {
            return self.push(Goal::CurrentProfile, vec![commands::read_current_profile()]);
        }
        let Some(bank) = Bank::from_id(id) else {
            return;
        };
        let offset = u16::from_be_bytes([off_hi, off_lo]);
        let len = u16::from_be_bytes([len_hi, len_lo]);
        if len == 0 || offset as usize + len as usize > bank.image_len() {
            return;
        }
        self.push(
            Goal::Refresh { bank, offset },
            commands::refresh_range(bank, offset, len),
        );
    }

    fn finish_head(&mut self) {
        let job = self.jobs.pop_front().expect("head job");
        let event = match job.goal {
            Goal::Load(bank) => SessionEvent::ImageLoaded {
                bank,
                bytes: job.data,
            },
            Goal::Refresh { bank, offset } => SessionEvent::ImageRefreshed {
                bank,
                offset,
                bytes: job.data,
            },
            Goal::Verify { bank, expected } => SessionEvent::Verified {
                bank,
                ok: job.data == expected,
            },
            Goal::Write(bank) => SessionEvent::WriteAcked { bank },
            Goal::Switch(_) => return,
            Goal::Firmware => {
                let (device, dongle) = fw_versions(&job.data);
                SessionEvent::Firmware { device, dongle }
            }
            Goal::CurrentProfile => current_profile(job.data.get(2).copied().unwrap_or(0)),
        };
        self.events.push_back(event);
    }
}

/// `ReadCurrentProfileAck`: 0 means Profile 1. Unlike the official app, Shift and other
/// ids are reported as-is, never answered with a forced switch.
fn current_profile(id: u8) -> SessionEvent {
    match Bank::from_id(id.max(1)) {
        Some(bank) => SessionEvent::CurrentProfile(bank),
        None => SessionEvent::Failed {
            what: format!("read active profile: unknown profile id {id}"),
        },
    }
}
