use std::os::fd::OwnedFd;
use std::path::Path;
use std::time::{Duration, Instant};

use gamesir_proto::consts::REPORT_LEN;
use gamesir_proto::report::OutReport;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{Mode, OFlags, open};
use rustix::io::{self, Errno};

use crate::error::HidError;

/// A channel carrying 64-byte HID reports to and from the pad.
pub trait Transport: Send {
    /// Sends one full output report.
    fn write(&mut self, r: &OutReport) -> Result<(), HidError>;
    /// Waits up to `timeout` for one input report; `None` on timeout.
    fn read(&mut self, buf: &mut [u8; 64], timeout: Duration) -> Result<Option<usize>, HidError>;
}

/// A `/dev/hidrawN` node opened non-blocking.
#[derive(Debug)]
pub struct HidrawTransport {
    fd: OwnedFd,
}

impl HidrawTransport {
    pub fn open(path: &Path) -> Result<HidrawTransport, HidError> {
        let flags = OFlags::RDWR | OFlags::NONBLOCK | OFlags::CLOEXEC;
        match open(path, flags, Mode::empty()) {
            Ok(fd) => Ok(HidrawTransport { fd }),
            Err(Errno::ACCESS | Errno::PERM) => Err(HidError::PermissionDenied(path.to_path_buf())),
            Err(Errno::NOENT | Errno::NODEV | Errno::NXIO) => Err(HidError::Gone),
            Err(e) => Err(HidError::Io(e.into())),
        }
    }
}

fn io_error(e: Errno) -> HidError {
    match e {
        Errno::NODEV | Errno::IO => HidError::Gone,
        e => HidError::Io(e.into()),
    }
}

impl Transport for HidrawTransport {
    fn write(&mut self, r: &OutReport) -> Result<(), HidError> {
        let bytes = r.as_bytes();
        loop {
            match io::write(&self.fd, bytes) {
                Ok(REPORT_LEN) => return Ok(()),
                Ok(n) => {
                    return Err(HidError::Io(std::io::Error::new(
                        std::io::ErrorKind::WriteZero,
                        format!("short hidraw write: {n} of {REPORT_LEN} bytes"),
                    )));
                }
                Err(Errno::INTR) => continue,
                Err(e) => return Err(io_error(e)),
            }
        }
    }

    fn read(&mut self, buf: &mut [u8; 64], timeout: Duration) -> Result<Option<usize>, HidError> {
        let deadline = Instant::now() + timeout;
        loop {
            match io::read(&self.fd, &mut buf[..]) {
                Ok(n) => return Ok(Some(n)),
                Err(Errno::AGAIN) => {}
                Err(Errno::INTR) => continue,
                Err(e) => return Err(io_error(e)),
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            let ts = Timespec::try_from(remaining).unwrap_or(Timespec {
                tv_sec: i64::MAX,
                tv_nsec: 0,
            });
            let mut fds = [PollFd::new(&self.fd, PollFlags::IN)];
            match poll(&mut fds, Some(&ts)) {
                Ok(0) => return Ok(None),
                Ok(_) => {
                    let rev = fds[0].revents();
                    if rev.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
                        && !rev.contains(PollFlags::IN)
                    {
                        return Err(HidError::Gone);
                    }
                }
                Err(Errno::INTR) => {}
                Err(e) => return Err(io_error(e)),
            }
        }
    }
}
