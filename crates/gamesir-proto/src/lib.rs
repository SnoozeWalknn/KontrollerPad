//! GameSir Cyclone 2 configuration protocol: profile images and command framing.

pub mod bank;
pub mod commands;
pub mod consts;
#[cfg(feature = "fake-pad")]
pub mod fake_pad;
pub mod image;
pub mod key_state;
pub mod light;
pub mod profile;
pub mod reply;
pub mod report;
pub mod session;

pub use key_state::{ButtonSet, KeyState};
pub use light::{LightField, LightProfile, LightValue, Zone};
