//! The profile codec: typed fields read from, and written into, a raw profile image.
//!
//! A port of the official `Tn.fromBytes`/`Tn.fromModel` and `vn` (prettified 10565-10859), applied
//! field by field: an edit rewrites only its field's bytes, encoded as the official app encodes
//! them, and every other byte stays as read (spec "Fidelity rule").
mod analog;
mod audio;
mod extend;
mod field;
mod keys;
mod motion;
mod motor;
mod name;
mod sticks;
mod triggers;

use std::ops::Range;

pub use analog::{Analog, Curve, CurvePoint, Deadzone, Output, Wheel};
pub use audio::Audio;
pub use extend::Extend;
pub use field::{FieldId, Value};
pub use keys::{Button, KeyCode, MAX_MAP_KEYS, MAX_STEPS, Macro, MacroStep};
pub use motion::MotionKind;
pub use motor::Motor;
pub use sticks::Stick;
pub use triggers::{HairTrigger, Trigger};

use crate::bank::Bank;
use crate::image::Image;

/// Bit 0 of a flag byte (`on.isBitSet(x, 0)`).
fn flag(b: u8) -> bool {
    b & 1 != 0
}

/// A profile bank image, read field by field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    image: Image,
}

impl Profile {
    /// Panics if `image` is the Light bank.
    pub fn decode(image: &Image) -> Profile {
        assert_ne!(image.bank(), Bank::Light, "the Light bank is not a profile");
        Profile {
            image: image.clone(),
        }
    }

    pub fn get(&self, field: FieldId) -> Value {
        let img = self.image.bytes();
        match field {
            FieldId::Deadzone(a) => return Value::Deadzone(analog::decode_deadzone(img, a)),
            FieldId::Curve(a) => return Value::Curve(analog::decode_curve(img, a)),
            _ => {}
        }
        let b = &img[span(field)];
        match field {
            FieldId::Name => Value::Name(name::decode(b)),
            FieldId::Motor(_) => Value::Motor(b[0]),
            FieldId::Audio(a) if a.is_flag() => Value::Bool(flag(b[0])),
            FieldId::Extend(e) if e.is_flag() => Value::Bool(flag(b[0])),
            FieldId::Audio(_) | FieldId::Extend(_) => Value::Byte(b[0]),
            FieldId::KeyMap(_) => Value::KeyMap(keys::decode_map(b)),
            FieldId::KeyTurbo(_) => Value::Turbo(keys::decode_turbo(b)),
            FieldId::KeyToggle(_) => Value::Bool(flag(b[0])),
            FieldId::Macro(_) => Value::Macro(keys::decode_macro(b)),
            FieldId::StickRaw(_) => Value::Bool(sticks::decode_raw(b)),
            FieldId::StickOutput(s) => Value::Output(analog::decode_output(b, s.default_output())),
            // Motion shows the left stick's default (`g`, prettified 5506).
            FieldId::MotionOutput(_) => {
                Value::Output(analog::decode_output(b, Stick::Left.default_output()))
            }
            FieldId::HairTrigger(_) => Value::HairTrigger(triggers::decode_hair(b)),
            FieldId::MotionActivation(_) => Value::Byte(b[0]),
            FieldId::MotionKey(_) => Value::Key(KeyCode(b[0])),
            FieldId::MotionOrientation(_) => Value::Byte(motion::decode_orientation(b[0])),
            FieldId::Deadzone(_) | FieldId::Curve(_) => unreachable!("read above"),
        }
    }

    /// `base` with each edit encoded into its field's bytes, as the official app encodes it; every
    /// other byte is copied from `base`. Panics on the Light bank, or on a value of the wrong family
    /// or past its limits (`MAX_MAP_KEYS`, `MAX_STEPS`).
    pub fn apply(base: &Image, edits: &[(FieldId, Value)]) -> Image {
        assert_ne!(base.bank(), Bank::Light, "the Light bank is not a profile");
        let mut bytes = base.bytes().to_vec();
        for (field, value) in edits {
            match (*field, value) {
                (FieldId::Deadzone(a), Value::Deadzone(dz)) => {
                    analog::encode_deadzone(&mut bytes, a, dz);
                    continue;
                }
                (FieldId::Curve(a), Value::Curve(c)) => {
                    analog::encode_curve(&mut bytes, a, c);
                    continue;
                }
                _ => {}
            }
            let out = &mut bytes[span(*field)];
            match (*field, value) {
                (FieldId::Name, Value::Name(s)) => name::encode(s, out),
                (FieldId::Motor(_), Value::Motor(raw)) => out[0] = motor::snap(*raw),
                (FieldId::Audio(a), Value::Bool(on)) if a.is_flag() => out[0] = u8::from(*on),
                (FieldId::Extend(e), Value::Bool(on)) if e.is_flag() => out[0] = u8::from(*on),
                (FieldId::KeyToggle(_), Value::Bool(on)) => out[0] = u8::from(*on),
                (FieldId::Audio(a), Value::Byte(n)) if !a.is_flag() => out[0] = *n,
                (FieldId::Extend(e), Value::Byte(n)) if !e.is_flag() => out[0] = *n,
                (FieldId::KeyMap(_), Value::KeyMap(k)) => keys::encode_map(k, out),
                (FieldId::KeyTurbo(_), Value::Turbo(speed)) => keys::encode_turbo(*speed, out),
                (FieldId::Macro(_), Value::Macro(m)) => keys::encode_macro(m, out),
                (FieldId::StickRaw(_), Value::Bool(on)) => sticks::encode_raw(*on, out),
                (FieldId::StickOutput(_) | FieldId::MotionOutput(_), Value::Output(o)) => {
                    analog::encode_output(out, o)
                }
                (FieldId::HairTrigger(_), Value::HairTrigger(h)) => triggers::encode_hair(h, out),
                (FieldId::MotionActivation(_), Value::Byte(n)) => out[0] = *n,
                (FieldId::MotionKey(_), Value::Key(k)) => out[0] = k.0,
                (FieldId::MotionOrientation(_), Value::Byte(n)) => {
                    out[0] = motion::encode_orientation(*n)
                }
                (field, value) => panic!("{value:?} is not a value of {field:?}"),
            }
        }
        Image::new(base.bank(), bytes).expect("an edit never changes the image length")
    }
}

/// The one contiguous range every field of this codec owns.
fn span(field: FieldId) -> Range<usize> {
    match field.byte_ranges() {
        [r] => r.clone(),
        rs => unreachable!("{field:?} owns {} ranges", rs.len()),
    }
}
