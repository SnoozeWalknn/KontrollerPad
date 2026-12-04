//! Memory banks addressed by read/write commands.
use crate::consts::{LIGHT_LEN, PROFILE_LEN};

/// A user profile slot, 1..=4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot(u8);

impl Slot {
    pub fn new(n: u8) -> Option<Slot> {
        (1..=4).contains(&n).then_some(Slot(n))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bank {
    Profile(Slot),
    Shift,
    Light,
}

impl Bank {
    pub fn id(self) -> u8 {
        match self {
            Bank::Profile(s) => s.0,
            Bank::Shift => 5,
            Bank::Light => 32,
        }
    }

    pub fn from_id(id: u8) -> Option<Bank> {
        match id {
            5 => Some(Bank::Shift),
            32 => Some(Bank::Light),
            n => Slot::new(n).map(Bank::Profile),
        }
    }

    pub fn image_len(self) -> usize {
        match self {
            Bank::Light => LIGHT_LEN,
            _ => PROFILE_LEN,
        }
    }

    /// The bank's name in user-facing text ("Profile 1", "Shift", "Light").
    pub fn label(self) -> String {
        match self {
            Bank::Profile(slot) => format!("Profile {}", slot.get()),
            Bank::Shift => "Shift".to_owned(),
            Bank::Light => "Light".to_owned(),
        }
    }
}

/// What `switch_profile` may activate. The Light bank is not a profile, so it has no variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwitchTarget {
    Profile(Slot),
    Shift,
}

impl SwitchTarget {
    pub fn bank(self) -> Bank {
        match self {
            SwitchTarget::Profile(s) => Bank::Profile(s),
            SwitchTarget::Shift => Bank::Shift,
        }
    }
}
