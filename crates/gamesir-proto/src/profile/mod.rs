//! The profile codec: typed fields read from, and written into, a raw profile image.
//!
//! A port of the official `Tn.fromBytes`/`Tn.fromModel` and `vn` (prettified 10565-10859), applied
//! field by field: an edit rewrites only its field's bytes, encoded as the official app encodes
//! them, and every other byte stays as read (spec "Fidelity rule").
mod audio;
mod extend;
mod field;
mod keys;
mod motor;
mod name;

use std::ops::Range;

pub use audio::Audio;
pub use extend::Extend;
pub use field::{FieldId, Value};
pub use keys::{Button, KeyCode, MAX_MAP_KEYS, MAX_STEPS, Macro, MacroStep};
pub use motor::Motor;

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
        let b = &self.image.bytes()[span(field)];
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
        }
    }

    /// `base` with each edit encoded into its field's bytes, as the official app encodes it; every
    /// other byte is copied from `base`. Panics on the Light bank, or on a value of the wrong family
    /// or past its limits (`MAX_MAP_KEYS`, `MAX_STEPS`).
    pub fn apply(base: &Image, edits: &[(FieldId, Value)]) -> Image {
        assert_ne!(base.bank(), Bank::Light, "the Light bank is not a profile");
        let mut bytes = base.bytes().to_vec();
        for (field, value) in edits {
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
