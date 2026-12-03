//! Editable profile fields, their official app-profile paths and the image bytes each one owns.
use std::ops::Range;
use std::slice;

use super::analog::{self, Analog, Curve, Deadzone, Output};
use super::audio::{self, Audio};
use super::extend::{self, Extend};
use super::keys::{self, Button, KeyCode, Macro};
use super::motion::{self, MotionKind};
use super::motor::{self, Motor};
use super::name;
use super::sticks::{self, Stick};
use super::triggers::{self, HairTrigger, Trigger};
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
    /// `rawEnabled`.
    StickRaw(Stick),
    /// `deadzone`. An edit also re-encodes the curve points, which are relative to it.
    Deadzone(Analog),
    /// `curve`. Its points are relative to the deadzone stored when the edit is applied.
    Curve(Analog),
    /// `advanceMap`.
    StickOutput(Stick),
    /// `advanceMap`.
    MotionOutput(MotionKind),
    /// `hairTrigger`.
    HairTrigger(Trigger),
    /// `activateBehavior` (`sensor_profile_status`).
    MotionActivation(MotionKind),
    /// `triggerKey` (`sensor_quick_key_value`).
    MotionKey(MotionKind),
    /// `orientation` (`active_axis`).
    MotionOrientation(MotionKind),
}

/// A field's value, typed per family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// `Name`, trimmed as the official app shows it.
    Name(String),
    /// `Motor`: the stored intensity, exact. An edit is stored in the official app's 25 % steps.
    Motor(u8),
    /// Flags: `Audio::Enable`, the `Extend` flags, `KeyToggle` and `StickRaw`.
    Bool(bool),
    /// The other `Audio` and `Extend` bytes, `MotionActivation` and `MotionOrientation` (0, 1 or 2; the
    /// official app stores any other orientation as 0).
    Byte(u8),
    /// `KeyTurbo`: speed, 0 = off.
    Turbo(u8),
    /// `KeyMap`: at most `MAX_MAP_KEYS` targets; empty = the button's own function.
    KeyMap(Vec<KeyCode>),
    Macro(Macro),
    /// `MotionKey`.
    Key(KeyCode),
    Deadzone(Deadzone),
    Curve(Curve),
    /// `StickOutput` and `MotionOutput`.
    Output(Output),
    HairTrigger(HairTrigger),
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
        for a in Analog::ALL {
            out.extend([FieldId::Deadzone(a), FieldId::Curve(a)]);
        }
        for s in Stick::ALL {
            out.extend([FieldId::StickRaw(s), FieldId::StickOutput(s)]);
        }
        out.extend(Trigger::ALL.map(FieldId::HairTrigger));
        for m in MotionKind::ALL {
            out.extend([
                FieldId::MotionActivation(m),
                FieldId::MotionKey(m),
                FieldId::MotionOrientation(m),
                FieldId::MotionOutput(m),
            ]);
        }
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
            FieldId::StickRaw(s) => format!("Sticks.{}.rawEnabled", s.js_name()),
            FieldId::Deadzone(a) => format!("{}.deadzone", a.js_prefix()),
            FieldId::Curve(a) => format!("{}.curve", a.js_prefix()),
            FieldId::StickOutput(s) => format!("Sticks.{}.advanceMap", s.js_name()),
            FieldId::MotionOutput(m) => format!("Motion.{}.advanceMap", m.js_name()),
            FieldId::HairTrigger(t) => format!("KeyProfiles.{}.hairTrigger", t.js_name()),
            FieldId::MotionActivation(m) => format!("Motion.{}.activateBehavior", m.js_name()),
            FieldId::MotionKey(m) => format!("Motion.{}.triggerKey", m.js_name()),
            FieldId::MotionOrientation(m) => format!("Motion.{}.orientation", m.js_name()),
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
            FieldId::StickRaw(s) => slice::from_ref(&sticks::RAW[s as usize]),
            FieldId::Deadzone(a) => analog::deadzone_ranges(a),
            FieldId::Curve(a) => slice::from_ref(analog::curve_range(a)),
            FieldId::StickOutput(s) => slice::from_ref(&sticks::OUTPUT[s as usize]),
            FieldId::MotionOutput(m) => slice::from_ref(&motion::OUTPUT[m as usize]),
            FieldId::HairTrigger(t) => slice::from_ref(&triggers::HAIR[t as usize]),
            FieldId::MotionActivation(m) => slice::from_ref(&motion::ACTIVATION[m as usize]),
            FieldId::MotionKey(m) => slice::from_ref(&motion::KEY[m as usize]),
            FieldId::MotionOrientation(m) => slice::from_ref(&motion::ORIENTATION[m as usize]),
        }
    }
}
