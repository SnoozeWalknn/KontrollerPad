use std::fmt;
use std::io;
use std::path::PathBuf;

/// Does not depend on the shell's working directory; the installer prints the exact source path.
const UDEV_FIX: &str = "run install.sh from the KontrollerPad release and follow its sudo command to install /etc/udev/rules.d/70-gamesir.rules, then run sudo udevadm control --reload-rules && sudo udevadm trigger and reconnect the controller";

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
