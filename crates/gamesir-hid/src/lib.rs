//! Linux hidraw transport for the GameSir Cyclone 2 configuration interface.

mod discover;
mod error;
mod holders;
mod transport;

pub use discover::{PadInfo, discover, discover_in, has_config_collection};
pub use error::HidError;
pub use holders::other_holders;
pub use transport::{HidrawTransport, Transport};
