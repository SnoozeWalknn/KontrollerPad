//! Linux hidraw transport for the GameSir Cyclone 2 configuration interface.

mod backup;
mod discover;
mod error;
mod holders;
mod transport;
mod watch;
mod worker;

pub use backup::{BackupDir, bank_from_backup_path};
pub use discover::{PadInfo, discover, discover_in, has_config_collection};
pub use error::HidError;
pub use holders::other_holders;
pub use transport::{HidrawTransport, Transport};
pub use watch::{WatchEvent, Watcher};
pub use worker::{Command, DeviceEvent, DeviceHandle, SAVE_REJECTED_STALE, SavePhase, spawn};
