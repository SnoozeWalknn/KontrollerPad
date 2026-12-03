//! Editable profile fields, their official app-profile paths and the image bytes each one owns.
use std::ops::Range;
use std::slice;

use super::audio::{self, Audio};
use super::extend::{self, Extend};
use super::keys::{self, Button, KeyCode, Macro};
use super::motor::{self, Motor};
use super::name;
use crate::commands::Paddle;

/// One editable leaf (or list) of the official app profile (`vn.parseRawProfileToAppProfile`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FieldId {
    Name,
    Motor(Motor),
    Audio(Audio),
    Extend(Extend),
    /// Remap targets (`key.mapKeys`).
    KeyMap(Button),
    /// Turbo speed (`key.turbo`).
    KeyTurbo(Button),
    /// Toggle on press (`key.toggleOnPress`).
    KeyToggle(Button),
    Macro(Paddle),
}

/// A field's value, typed per family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// `Name`, trimmed as the official app shows it.
    Name(String),
    /// `Motor`: the stored intensity, exact. An edit is stored in the official app's 25 % steps.
    Motor(u8),
    /// Flags: `Audio::Enable`, the `Extend` flags and `KeyToggle`.
    Bool(bool),
    /// The other `Audio` and `Extend` bytes.
    Byte(u8),
    /// `KeyTurbo`: speed, 0 = off.
    Turbo(u8),
    /// `KeyMap`: at most `MAX_MAP_KEYS` targets; empty = the button's own function.
    KeyMap(Vec<KeyCode>),
    Macro(Macro),
}

impl FieldId {
    /// Every field, in a stable order.
    pub fn all() -> Vec<FieldId> {
        let mut out = vec![FieldId::Name];
        out.extend(Motor::ALL.map(FieldId::Motor));
        out.extend(Audio::ALL.map(FieldId::Audio));
        out.extend(Extend::ALL.map(FieldId::Extend));
        for b in Button::ALL {
            out.extend([
                FieldId::KeyMap(b),
                FieldId::KeyTurbo(b),
                FieldId::KeyToggle(b),
            ]);
        }
        out.extend([FieldId::Macro(Paddle::L4), FieldId::Macro(Paddle::R4)]);
        out
    }

    /// The field's path in the official app profile, dot-separated.
    pub fn js_path(&self) -> String {
        match *self {
            FieldId::Name => "ProfileName".to_owned(),
            FieldId::Motor(m) => format!("BasicInfo.motor.{}", m.js_key()),
            FieldId::Audio(a) => format!("BasicInfo.audio.{}", a.js_key()),
            FieldId::Extend(e) => format!("BasicInfo.extend.{}", e.js_key()),
            FieldId::KeyMap(b) => format!("KeyProfiles.{}.key.mapKeys", b.js_name()),
            FieldId::KeyTurbo(b) => format!("KeyProfiles.{}.key.turbo", b.js_name()),
            FieldId::KeyToggle(b) => format!("KeyProfiles.{}.key.toggleOnPress", b.js_name()),
            FieldId::Macro(p) => format!("KeyProfiles.{}.macro", keys::paddle_button(p).js_name()),
        }
    }

    /// The image bytes the official codec rewrites when only this field changes; `Profile::apply`
    /// writes nothing else.
    pub fn byte_ranges(&self) -> &'static [Range<usize>] {
        match *self {
            FieldId::Name => slice::from_ref(&name::RANGE),
            FieldId::Motor(m) => slice::from_ref(&motor::RANGES[m as usize]),
            FieldId::Audio(a) => slice::from_ref(&audio::RANGES[a as usize]),
            FieldId::Extend(e) => slice::from_ref(&extend::RANGES[e as usize]),
            FieldId::KeyMap(b) => slice::from_ref(&keys::MAP[b as usize]),
            FieldId::KeyTurbo(b) => slice::from_ref(&keys::TURBO[b as usize]),
            FieldId::KeyToggle(b) => slice::from_ref(&keys::TOGGLE[b as usize]),
            FieldId::Macro(p) => slice::from_ref(&keys::MACRO[keys::paddle_index(p)]),
        }
    }
}
