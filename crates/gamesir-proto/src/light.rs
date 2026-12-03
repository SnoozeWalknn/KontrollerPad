//! Light bank (bank 32, 635 bytes) field codec.
//!
//! Ported from the official `va.fromBytes`/`va.fromModel` and helpers `j`, `Q`, `Z`, `ee`, `te`
//! (prettified 6105-6162, 11713-11780). Under the Fidelity rule, `LightProfile::apply` rewrites
//! only the edited field's bytes and leaves every other byte as read.
use std::ops::Range;

use crate::bank::Bank;
use crate::image::Image;

/// Animation slots stored in the Light bank (`En.Values.AnimationCount`).
pub const SLOTS: usize = 5;
/// Keyframes per animation slot (`En.Values.AnimationFrameCount`).
pub const FRAMES: usize = 8;
/// RGB zones per keyframe (`En.Values.RGBCount`).
pub const ZONES: usize = 5;
/// Bytes per animation slot record (`En.Values.SingleAnimationPacketLength`, `0x7C`).
pub const SLOT_STRIDE: usize = 124;
/// `KeyFrameCount == 1` produces a static/solid light (`lumen` calls this `type 0x01`).
pub const SOLID_KIND: u8 = 1;

const HEADER_LEN: usize = 4;
const FRAME_LEN: usize = ZONES * 3;
const TAIL_START: usize = 1 + SLOTS * SLOT_STRIDE;

/// The five RGB zones of a Cyclone 2 light frame (`RGB0`..`RGB4`), in wire order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Zone {
    LeftGrip = 0,
    RightGrip = 1,
    Unused = 2,
    Profile = 3,
    Home = 4,
}

impl Zone {
    pub const ALL: [Zone; ZONES] = [
        Zone::LeftGrip,
        Zone::RightGrip,
        Zone::Unused,
        Zone::Profile,
        Zone::Home,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn from_index(index: usize) -> Option<Zone> {
        match index {
            0 => Some(Zone::LeftGrip),
            1 => Some(Zone::RightGrip),
            2 => Some(Zone::Unused),
            3 => Some(Zone::Profile),
            4 => Some(Zone::Home),
            _ => None,
        }
    }
}

/// One editable field of the Light bank (bank 32, 635 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LightField {
    /// Active animation slot (`Light.ConfigIndex`, byte 0; `va.fromBytes` clamps values > 3 to 0).
    ActiveSlot,
    /// Keyframe count of slot `0..5` (`Light.Animation{s}.KeyFrameCount`, byte `1 + s*0x7C + 0`).
    /// `1` (`SOLID_KIND`) is a static/solid light.
    Kind(u8),
    /// Active zone count of slot `0..5` (`Light.Animation{s}.EffectCount`, byte `1 + s*0x7C + 1`).
    EffectCount(u8),
    /// Speed of slot `0..5` (`Light.Animation{s}.Speed`, byte `1 + s*0x7C + 2`, 0..=20, wire `20 - speed`).
    Speed(u8),
    /// Brightness of slot `0..5` (`Light.Animation{s}.Brightness`, byte `1 + s*0x7C + 3`, clamped to 100 on decode).
    Brightness(u8),
    /// One RGB triplet in slot `0..5`, frame `0..8`, zone `Zone` (`Light.Animation{s}.Frame{f}.RGB{z}`).
    Frame { slot: u8, frame: u8, zone: Zone },
    /// Audio-reactive lighting flag (`Light.AudioReactiveMode`, byte 621 bit 0).
    AudioReactive,
    /// User effect index (`Light.UserEffectIndex`, byte 622).
    UserEffectIndex,
    /// Profile indicator LED color (`Light.ProfileLed`, bytes 623..626).
    ProfileLed,
    /// Raise-to-wake flag (`Light.RaiseWakeUp`, byte 626 bit 0).
    RaiseWakeUp,
    /// Auto-sleep standby time in minutes (`Light.StandbyTime`, byte 627).
    StandbyTime,
}

/// Typed value of a [`LightField`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LightValue {
    /// `ActiveSlot`, `Kind`, `EffectCount`, `Speed`, `Brightness`, `UserEffectIndex`, `StandbyTime`.
    Byte(u8),
    /// `Frame`, `ProfileLed`.
    Rgb([u8; 3]),
    /// `AudioReactive`, `RaiseWakeUp`.
    Bool(bool),
}

fn slot_start(slot: u8) -> usize {
    assert!(
        usize::from(slot) < SLOTS,
        "light slot {slot} out of range 0..{SLOTS}"
    );
    1 + usize::from(slot) * SLOT_STRIDE
}

impl LightField {
    /// Every editable Light bank field, in a stable order.
    pub fn all() -> Vec<LightField> {
        let mut out = Vec::with_capacity(1 + SLOTS * (4 + FRAMES * ZONES) + 5);
        out.push(LightField::ActiveSlot);
        for slot in 0..SLOTS as u8 {
            out.extend([
                LightField::Kind(slot),
                LightField::EffectCount(slot),
                LightField::Speed(slot),
                LightField::Brightness(slot),
            ]);
            for frame in 0..FRAMES as u8 {
                for zone in Zone::ALL {
                    out.push(LightField::Frame { slot, frame, zone });
                }
            }
        }
        out.extend([
            LightField::AudioReactive,
            LightField::UserEffectIndex,
            LightField::ProfileLed,
            LightField::RaiseWakeUp,
            LightField::StandbyTime,
        ]);
        out
    }

    /// Dot-separated path in the official `va.fromBytes` model.
    pub fn js_path(&self) -> String {
        match *self {
            LightField::ActiveSlot => "Light.ConfigIndex".to_owned(),
            LightField::Kind(s) => format!("Light.Animation{s}.KeyFrameCount"),
            LightField::EffectCount(s) => format!("Light.Animation{s}.EffectCount"),
            LightField::Speed(s) => format!("Light.Animation{s}.Speed"),
            LightField::Brightness(s) => format!("Light.Animation{s}.Brightness"),
            LightField::Frame { slot, frame, zone } => {
                format!("Light.Animation{slot}.Frame{frame}.RGB{}", zone.index())
            }
            LightField::AudioReactive => "Light.AudioReactiveMode".to_owned(),
            LightField::UserEffectIndex => "Light.UserEffectIndex".to_owned(),
            LightField::ProfileLed => "Light.ProfileLed".to_owned(),
            LightField::RaiseWakeUp => "Light.RaiseWakeUp".to_owned(),
            LightField::StandbyTime => "Light.StandbyTime".to_owned(),
        }
    }

    /// The contiguous byte range in the 635-byte Light image owned by this field.
    /// Panics if `slot >= SLOTS` or `frame >= FRAMES`.
    pub fn byte_range(&self) -> Range<usize> {
        match *self {
            LightField::ActiveSlot => 0..1,
            LightField::Kind(s) => {
                let start = slot_start(s);
                start..start + 1
            }
            LightField::EffectCount(s) => {
                let start = slot_start(s) + 1;
                start..start + 1
            }
            LightField::Speed(s) => {
                let start = slot_start(s) + 2;
                start..start + 1
            }
            LightField::Brightness(s) => {
                let start = slot_start(s) + 3;
                start..start + 1
            }
            LightField::Frame { slot, frame, zone } => {
                assert!(
                    usize::from(frame) < FRAMES,
                    "light frame {frame} out of range 0..{FRAMES}"
                );
                let start = slot_start(slot)
                    + HEADER_LEN
                    + usize::from(frame) * FRAME_LEN
                    + zone.index() * 3;
                start..start + 3
            }
            LightField::AudioReactive => TAIL_START..TAIL_START + 1,
            LightField::UserEffectIndex => TAIL_START + 1..TAIL_START + 2,
            LightField::ProfileLed => TAIL_START + 2..TAIL_START + 5,
            LightField::RaiseWakeUp => TAIL_START + 5..TAIL_START + 6,
            LightField::StandbyTime => TAIL_START + 6..TAIL_START + 7,
        }
    }

    /// Slice-compatible wrapper around [`LightField::byte_range`], matching `FieldId::byte_ranges`.
    pub fn byte_ranges(&self) -> [Range<usize>; 1] {
        [self.byte_range()]
    }
}

/// Official `Z(raw, true)` (prettified 6129-6140): wire byte `0..=20` maps to speed `20..=0`;
/// values above 20 decode as 0.
fn decode_speed(raw: u8) -> u8 {
    20u8.saturating_sub(raw)
}

/// Official `Z(speed, false)` (prettified 6129-6140): `clamp(|speed - 20|, 0, 20)`.
fn encode_speed(speed: u8) -> u8 {
    speed.abs_diff(20).min(20)
}

/// A decoded Light bank image (bank 32), read field by field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LightProfile {
    image: Image,
}

impl LightProfile {
    /// Panics if `image` is not `Bank::Light`.
    pub fn decode(image: &Image) -> LightProfile {
        assert_eq!(image.bank(), Bank::Light, "expected Bank::Light image");
        LightProfile {
            image: image.clone(),
        }
    }

    pub fn get(&self, field: LightField) -> LightValue {
        let b = &self.image.bytes()[field.byte_range()];
        match field {
            LightField::ActiveSlot => LightValue::Byte(if b[0] > 3 { 0 } else { b[0] }),
            LightField::Kind(_)
            | LightField::EffectCount(_)
            | LightField::UserEffectIndex
            | LightField::StandbyTime => LightValue::Byte(b[0]),
            LightField::Speed(_) => LightValue::Byte(decode_speed(b[0])),
            LightField::Brightness(_) => LightValue::Byte(b[0].min(100)),
            LightField::Frame { .. } | LightField::ProfileLed => {
                LightValue::Rgb([b[0], b[1], b[2]])
            }
            LightField::AudioReactive | LightField::RaiseWakeUp => LightValue::Bool(b[0] & 1 != 0),
        }
    }

    /// Returns `base` with each edit encoded into its field's bytes as `va.fromModel` encodes it;
    /// every untouched byte is copied verbatim from `base`. Panics on a non-Light bank, an
    /// out-of-range slot/frame, or a `LightValue` of the wrong variant for its `LightField`.
    pub fn apply(base: &Image, edits: &[(LightField, LightValue)]) -> Image {
        assert_eq!(base.bank(), Bank::Light, "expected Bank::Light image");
        let mut bytes = base.bytes().to_vec();
        for &(field, value) in edits {
            let out = &mut bytes[field.byte_range()];
            match (field, value) {
                (
                    LightField::ActiveSlot
                    | LightField::Kind(_)
                    | LightField::EffectCount(_)
                    | LightField::Brightness(_)
                    | LightField::UserEffectIndex
                    | LightField::StandbyTime,
                    LightValue::Byte(n),
                ) => out[0] = n,
                (LightField::Speed(_), LightValue::Byte(n)) => out[0] = encode_speed(n),
                (LightField::Frame { .. } | LightField::ProfileLed, LightValue::Rgb(rgb)) => {
                    out.copy_from_slice(&rgb);
                }
                (LightField::AudioReactive | LightField::RaiseWakeUp, LightValue::Bool(on)) => {
                    out[0] = u8::from(on);
                }
                (field, value) => panic!("{value:?} is not a value of {field:?}"),
            }
        }
        Image::new(Bank::Light, bytes).expect("an edit never changes the image length")
    }
}
