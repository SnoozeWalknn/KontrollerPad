use std::fmt;
use std::io;
use std::path::PathBuf;

/// Shell command that installs the udev rule granting the seat user access.
const UDEV_FIX: &str = "sudo cp 70-gamesir.rules /etc/udev/rules.d/ && sudo udevadm control --reload-rules && sudo udevadm trigger";

#[derive(Debug)]
pub enum HidError {
    /// The device node exists but this user may not open it.
    PermissionDenied(PathBuf),
    /// The device disappeared (unplugged, dongle lost, node removed).
    Gone,
    Io(io::Error),
}

impl fmt::Display for HidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HidError::PermissionDenied(path) => write!(
                f,
                "permission denied opening {}; install the udev rule: {UDEV_FIX}",
                path.display()
            ),
            HidError::Gone => f.write_str("the controller is no longer connected"),
            HidError::Io(e) => write!(f, "controller I/O error: {e}"),
        }
    }
}

impl std::error::Error for HidError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            HidError::Io(e) => Some(e),
            _ => None,
        }
    }
}
