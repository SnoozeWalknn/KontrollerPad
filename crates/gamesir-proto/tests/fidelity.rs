//! Fidelity rule: an edit rewrites only the edited field's bytes; the official app's lossy re-encode of
//! everything else (`docs/deviations.md`) is not copied.
mod support;

use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::commands::Paddle;
use gamesir_proto::image::Image;
use gamesir_proto::profile::{
    Analog, Audio, Button, Curve, CurvePoint, Deadzone, Extend, FieldId, KeyCode, Macro, MacroStep,
    MotionKind, Motor, Output, Profile, Stick, Trigger, Value, Wheel,
};
use support::{bases, range_bytes, records, to_value};

fn pad_bank_1() -> Image {
    let bytes = include_bytes!("fixtures/pad/bank-1.bin").to_vec();
    Image::new(Bank::Profile(Slot::new(1).unwrap()), bytes).unwrap()
}

fn with(img: &Image, patch: &[(usize, u8)]) -> Image {
    let mut bytes = img.bytes().to_vec();
    for &(i, b) in patch {
        bytes[i] = b;
    }
    Image::new(img.bank(), bytes).unwrap()
}

fn changed(a: &Image, b: &Image) -> Vec<usize> {
    (0..a.bytes().len())
        .filter(|&i| a.bytes()[i] != b.bytes()[i])
        .collect()
}

#[test]
fn apply_touches_only_field_ranges() {
    let bases = bases();
    for r in records(&bases) {
        let base = &bases[r.base].img;
        let ours = Profile::apply(base, &[(r.field, to_value(r.field, &r.js_set, base))]);
        let owned = range_bytes(r.field);
        let outside: Vec<usize> = changed(base, &ours)
            .into_iter()
            .filter(|i| !owned.contains(i))
            .collect();
        assert!(
            outside.is_empty(),
            "{}: wrote bytes {outside:?}",
            r.label(&bases)
        );
    }
}

#[test]
fn long_utf8_name_truncates_on_char_boundary() {
    let base = pad_bank_1();
    let name = "Profil😀😀😀😀😀😀😀😀";
    assert!(name.len() > 32);
    let img = Profile::apply(&base, &[(FieldId::Name, Value::Name(name.to_owned()))]);
    assert_eq!(img.bytes().len(), 680);
    let stored = &img.bytes()[..32];
    let end = stored.iter().position(|&b| b == 0).unwrap_or(32);
    assert_eq!(
        std::str::from_utf8(&stored[..end]).unwrap(),
        "Profil😀😀😀😀😀😀"
    );
    assert!(stored[end..].iter().all(|&b| b == 0));
    assert_eq!(img.bytes()[32..], base.bytes()[32..]);
    assert_eq!(
        Profile::decode(&img).get(FieldId::Name),
        Value::Name("Profil😀😀😀😀😀😀".into())
    );
}

// Motor intensities between the official 25 % steps (`L`/`D`, prettified 5649-5654).
#[test]
fn motor_values_are_not_snapped_by_other_edits() {
    let base = with(&pad_bank_1(), &[(32, 80), (33, 7), (34, 99), (35, 255)]);
    let profile = Profile::decode(&base);
    assert_eq!(profile.get(FieldId::Motor(Motor::Left)), Value::Motor(80));
    assert_eq!(
        profile.get(FieldId::Motor(Motor::RightTrigger)),
        Value::Motor(255)
    );

    let img = Profile::apply(&base, &[(FieldId::Audio(Audio::Volume), Value::Byte(40))]);
    assert_eq!(img.bytes()[32..36], [80, 7, 99, 255]);

    // Editing a motor writes what the official app writes for that intensity.
    let img = Profile::apply(&base, &[(FieldId::Motor(Motor::Left), Value::Motor(80))]);
    assert_eq!(img.bytes()[32..36], [75, 7, 99, 255]);
}

// `turbo_speed` is only shown while `turbo_en` is set, and saved as 0 otherwise (prettified 5404, 5569).
#[test]
fn disabled_turbo_speed_survives_other_edits() {
    // CRO's 7-byte key packet is the ninth after the name and Fun_Data: turbo_en, turbo_speed at 120.
    let base = with(&pad_bank_1(), &[(120, 0), (121, 9)]);
    assert_eq!(
        Profile::decode(&base).get(FieldId::KeyTurbo(Button::A)),
        Value::Turbo(0)
    );
    let img = Profile::apply(&base, &[(FieldId::KeyToggle(Button::A), Value::Bool(true))]);
    assert_eq!(img.bytes()[120..122], [0, 9]);
    assert_eq!(img.bytes()[126], 1);
}

// `Pn.getButtonKey` drops codes it does not know; `fromModel` then writes them as 0 (prettified 5408-5415, 5574-5576).
#[test]
fn unknown_mapping_values_survive_other_edits() {
    let base = with(
        &pad_bank_1(),
        &[(122, 1), (123, 0x20), (124, 9), (125, 0xfe)],
    );
    assert_eq!(
        Profile::decode(&base).get(FieldId::KeyMap(Button::A)),
        Value::KeyMap(vec![KeyCode(0x20), KeyCode(9), KeyCode(0xfe)])
    );
    let img = Profile::apply(&base, &[(FieldId::KeyTurbo(Button::A), Value::Turbo(5))]);
    assert_eq!(img.bytes()[120..126], [1, 5, 1, 0x20, 9, 0xfe]);
}

// The 30th macro step has hold bytes but no delay bytes (`N`/`K`, prettified 5678-5753).
#[test]
fn last_macro_step_has_no_delay() {
    let step = |i: u16| MacroStep {
        key: KeyCode(9),
        hold: 0x100 + i,
        delay: 0x200 + i,
    };
    let m = Macro {
        press_to_trigger: false,
        cycle: false,
        cycle_time: 0,
        steps: (0..30).map(step).collect(),
    };
    let img = Profile::apply(
        &pad_bank_1(),
        &[(FieldId::Macro(Paddle::L4), Value::Macro(m))],
    );
    // FL1's macro block ends at 335, where FR1's packet starts.
    assert_eq!(img.bytes()[332..335], [9, 0x01, 29]);
    assert_eq!(img.bytes()[335..], pad_bank_1().bytes()[335..]);
    let Value::Macro(back) = Profile::decode(&img).get(FieldId::Macro(Paddle::L4)) else {
        panic!("not a macro")
    };
    assert_eq!(back.steps[28], step(28));
    assert_eq!(
        back.steps[29],
        MacroStep {
            delay: 0,
            ..step(29)
        }
    );
}

// `on.trim` and `on.utf8BytesToStr` rewrite a stored name on every official save (prettified 10694-10697).
#[test]
fn stored_name_survives_other_edits() {
    let mut name = b"  Pad \xff".to_vec();
    name.resize(32, 0);
    let patch: Vec<(usize, u8)> = name.iter().copied().enumerate().collect();
    let base = with(&pad_bank_1(), &patch);
    assert_eq!(
        Profile::decode(&base).get(FieldId::Name),
        Value::Name("Pad \u{fffd}".into())
    );
    let img = Profile::apply(&base, &[(FieldId::Motor(Motor::Left), Value::Motor(50))]);
    assert_eq!(img.bytes()[..32], name[..]);
}

// Flags are read from bit 0 and written back as 0 or 1 (prettified 10579-10599, 10635-10646, 5428, 5577).
#[test]
fn flag_bytes_survive_other_edits() {
    // Audio enable 0xfe (off), Shift enable 3 (on), CRO toggle 0x81 (on).
    let base = with(&pad_bank_1(), &[(36, 0xfe), (41, 3), (126, 0x81)]);
    let profile = Profile::decode(&base);
    assert_eq!(
        profile.get(FieldId::Audio(Audio::Enable)),
        Value::Bool(false)
    );
    assert_eq!(
        profile.get(FieldId::Extend(Extend::ShiftEnable)),
        Value::Bool(true)
    );
    assert_eq!(
        profile.get(FieldId::KeyToggle(Button::A)),
        Value::Bool(true)
    );
    let img = Profile::apply(&base, &[(FieldId::Audio(Audio::Volume), Value::Byte(9))]);
    assert_eq!(
        [img.bytes()[36], img.bytes()[41], img.bytes()[126]],
        [0xfe, 3, 0x81]
    );
}

// The official app re-encodes both macro blocks on every save (prettified 5435-5458, 5582-5605, 5724-5753).
#[test]
fn macro_block_survives_other_edits() {
    // FL1: status with reserved bits, 40 steps, the first with an unknown key.
    let base = with(
        &pad_bank_1(),
        &[(183, 0xf9), (186, 40), (187, 0x20), (189, 7)],
    );
    let Value::Macro(m) = Profile::decode(&base).get(FieldId::Macro(Paddle::L4)) else {
        panic!("not a macro")
    };
    assert_eq!(m.steps.len(), 30);
    assert_eq!(
        m.steps[0],
        MacroStep {
            key: KeyCode(0x20),
            hold: 7,
            delay: 0
        }
    );
    let img = Profile::apply(&base, &[(FieldId::KeyTurbo(Button::L4), Value::Turbo(3))]);
    assert_eq!(img.bytes()[183..335], base.bytes()[183..335]);
}

// Byte offsets of the analog packets: the left stick at 550, the L2 trigger at 494, Aim motion at 614.
const STICK_EN: usize = 550;
const STICK_SQUARE: usize = 551;
const STICK_DEAD_EN: usize = 552;
const STICK_LINEAR_EN: usize = 557;
const STICK_POINTS: std::ops::Range<usize> = 562..568;
const STICK_MAP_EN: usize = 570;
const L2_DEAD_EN: usize = 496;
const L2_QUICK: usize = 506;
const L2_LINEAR_EN: usize = 509;
const AIM_KEY: usize = 615;
const AIM_AXIS: usize = 616;
const AIM_DEAD_EN: usize = 617;
const AIM_LINEAR_EN: usize = 622;
const AIM_MAP_EN: usize = 635;

const LEFT: Analog = Analog::Stick(Stick::Left);

fn left_motor(level: u8) -> (FieldId, Value) {
    (FieldId::Motor(Motor::Left), Value::Motor(level))
}

// `fromModel` re-encodes curve points through percent of the deadzone (`l`/`d`, `y`/`S`, prettified
// 5354-5364, 5536-5547) and writes the fixed end points 0 and 255, on every save.
#[test]
fn untouched_curve_does_not_drift() {
    // Pad bank 1, left stick: dead 7..100, points (41,41) (129,128) (214,214); JS writes 42/128/215.
    let base = with(&pad_bank_1(), &[(560, 3), (569, 250)]);
    let img = Profile::apply(&base, &[left_motor(50)]);
    assert_eq!(img.bytes()[494..], base.bytes()[494..]);

    // Moving only the anti-deadzone re-encodes the y bytes; the x bytes stay as stored.
    let Value::Deadzone(dz) = Profile::decode(&base).get(FieldId::Deadzone(LEFT)) else {
        panic!("not a deadzone")
    };
    let edit = Deadzone {
        anti_begin: 20,
        ..dz
    };
    let img = Profile::apply(&base, &[(FieldId::Deadzone(LEFT), Value::Deadzone(edit))]);
    for i in [562, 564, 566, 560, 561, 568, 569] {
        assert_eq!(img.bytes()[i], base.bytes()[i], "byte {i}");
    }
    assert_ne!(img.bytes()[563], base.bytes()[563]);
}

// `I`, `m`, `h`, `E` and `v` set `stick_en`, `dead_en`, `linear_module_en` and `map_en` on every save, and
// a disabled module's bytes are replaced by the app's defaults (prettified 5314-5398, 5508-5565, 5623-5648).
#[test]
fn disabled_flags_stay_disabled() {
    let off = [
        STICK_EN,
        STICK_DEAD_EN,
        STICK_LINEAR_EN,
        STICK_MAP_EN,
        L2_DEAD_EN,
        L2_LINEAR_EN,
        AIM_DEAD_EN,
        AIM_LINEAR_EN,
        AIM_MAP_EN,
    ];
    // Point 1 and point 5 hold what a disabled curve left there.
    let mut patch: Vec<(usize, u8)> = off.iter().map(|&i| (i, 0)).collect();
    patch.extend([(560, 3), (561, 4), (568, 250), (569, 251)]);
    let base = with(&pad_bank_1(), &patch);
    let img = Profile::apply(&base, &[left_motor(50)]);
    for i in off {
        assert_eq!(img.bytes()[i], 0, "byte {i}");
    }

    // Shown as the official defaults.
    let profile = Profile::decode(&base);
    assert_eq!(
        profile.get(FieldId::StickRaw(Stick::Left)),
        Value::Bool(true)
    );
    assert_eq!(
        profile.get(FieldId::Deadzone(Analog::Trigger(Trigger::Left))),
        Value::Deadzone(Deadzone {
            begin: 5,
            end: 100,
            anti_begin: 0,
            anti_end: 100
        })
    );
    let Value::Output(out) = profile.get(FieldId::MotionOutput(MotionKind::Aim)) else {
        panic!("not an output")
    };
    assert_eq!((out.kind, out.axis_ratio, out.mouse_dpi), (1, 50, 50));

    // A deadzone edit enables the deadzone; a disabled curve stays disabled and untouched.
    let dz = Deadzone {
        begin: 20,
        end: 80,
        anti_begin: 0,
        anti_end: 100,
    };
    let img = Profile::apply(&base, &[(FieldId::Deadzone(LEFT), Value::Deadzone(dz))]);
    assert_eq!(img.bytes()[552..557], [1, 20, 80, 0, 100]);
    assert_eq!(img.bytes()[557..570], base.bytes()[557..570]);

    // A curve edit enables the curve and writes its fixed end points.
    let curve = Curve {
        kind: 1,
        curvature: 60,
        points: [
            CurvePoint { x: 10, y: 20 },
            CurvePoint { x: 30, y: 40 },
            CurvePoint { x: 50, y: 60 },
        ],
    };
    let img = Profile::apply(&base, &[(FieldId::Curve(LEFT), Value::Curve(curve))]);
    assert_eq!(
        img.bytes()[557..570],
        [1, 1, 60, 0, 0, 10, 20, 30, 40, 50, 60, 255, 255]
    );
    assert_eq!(img.bytes()[STICK_DEAD_EN], 0);
}

// `v` writes `active_axis` from `orientation` alone; `g` reads a byte with neither bit 0 nor bit 1 set as
// that raw number, so 0 becomes orientation 0 and is saved as 2 (prettified 5493-5507, 5632-5648).
#[test]
fn motion_axis_survives_other_edits() {
    let base = with(&pad_bank_1(), &[(AIM_AXIS, 0)]);
    let field = FieldId::MotionOrientation(MotionKind::Aim);
    assert_eq!(Profile::decode(&base).get(field), Value::Byte(0));
    let img = Profile::apply(&base, &[left_motor(50)]);
    assert_eq!(img.bytes()[AIM_AXIS], 0);
    // Editing the orientation writes what the official app writes for it.
    let img = Profile::apply(&base, &[(field, Value::Byte(0))]);
    assert_eq!(img.bytes()[AIM_AXIS], 2);
    let img = Profile::apply(&base, &[(field, Value::Byte(9))]);
    assert_eq!(img.bytes()[AIM_AXIS], 0);
}

// `rawEnabled` is read as `stick_square != 0`, the flips from bit 0, the hair-trigger status from bits 7,
// 0 and 1; every save writes them back normalized (prettified 5373-5386, 5466-5477, 5552-5553, 5615-5621).
#[test]
fn analog_flag_bytes_survive_other_edits() {
    let base = with(
        &pad_bank_1(),
        &[(STICK_SQUARE, 7), (571, 0xfe), (572, 3), (L2_QUICK, 0x83)],
    );
    let profile = Profile::decode(&base);
    assert_eq!(
        profile.get(FieldId::StickRaw(Stick::Left)),
        Value::Bool(true)
    );
    let Value::Output(out) = profile.get(FieldId::StickOutput(Stick::Left)) else {
        panic!("not an output")
    };
    assert_eq!((out.invert_x, out.invert_y), (false, true));
    let img = Profile::apply(&base, &[left_motor(50)]);
    assert_eq!(img.bytes()[STICK_SQUARE], 7);
    assert_eq!(img.bytes()[571..573], [0xfe, 3]);
    assert_eq!(img.bytes()[L2_QUICK], 0x83);
}

// `Pn.getButtonKey` drops codes it does not know, so every save writes them as 0 (prettified 5387-5394,
// 5500, 5554-5562, 5634).
#[test]
fn unknown_analog_codes_survive_other_edits() {
    let base = with(&pad_bank_1(), &[(577, 0x20), (AIM_KEY, 0x21)]);
    let profile = Profile::decode(&base);
    let Value::Output(out) = profile.get(FieldId::StickOutput(Stick::Left)) else {
        panic!("not an output")
    };
    assert_eq!(out.wheel.up, KeyCode(0x20));
    assert_eq!(
        profile.get(FieldId::MotionKey(MotionKind::Aim)),
        Value::Key(KeyCode(0x21))
    );
    let img = Profile::apply(&base, &[left_motor(50)]);
    assert_eq!(img.bytes()[577], 0x20);
    assert_eq!(img.bytes()[AIM_KEY], 0x21);
}

// `P` (prettified 5542-5547) encodes a point outside the new deadzone as a number outside 0..=255, and an
// empty range as `Infinity` or `NaN` (written as 0 by `formatBytes`).
#[test]
fn curve_points_clamp_to_the_deadzone() {
    let base = pad_bank_1();
    let narrow = Deadzone {
        begin: 30,
        end: 60,
        anti_begin: 30,
        anti_end: 60,
    };
    let img = Profile::apply(&base, &[(FieldId::Deadzone(LEFT), Value::Deadzone(narrow))]);
    // Pad bank 1's points show as (22, 16) (54, 50) (85, 84): below, inside and above 30..60.
    assert_eq!(img.bytes()[STICK_POINTS], [0, 0, 204, 170, 255, 255]);

    let empty = Deadzone {
        begin: 40,
        end: 40,
        anti_begin: 0,
        anti_end: 100,
    };
    let img = Profile::apply(&base, &[(FieldId::Deadzone(LEFT), Value::Deadzone(empty))]);
    assert_eq!(img.bytes()[562], 0, "Infinity");
    assert_eq!(img.bytes()[564], 255, "Infinity");
    assert_eq!(
        CurvePoint::from_percent(40, 0, &empty),
        CurvePoint { x: 0, y: 0 },
        "NaN"
    );
}

// Values a user can set never panic.
#[test]
fn any_output_value_encodes() {
    let out = Output {
        kind: 255,
        invert_x: true,
        invert_y: true,
        cross: 255,
        axis_ratio: 255,
        mouse_dpi: 255,
        wheel: Wheel {
            center: KeyCode(0xfe),
            up: KeyCode(0),
            down: KeyCode(0),
            left: KeyCode(0),
            right: KeyCode(0),
        },
    };
    let img = Profile::apply(
        &pad_bank_1(),
        &[(FieldId::MotionOutput(MotionKind::Tilt), Value::Output(out))],
    );
    assert_eq!(
        img.bytes()[668..680],
        [1, 1, 1, 255, 255, 255, 255, 0, 0, 0, 0, 0xfe]
    );
}

// When `dead_en == 0` and `linear_module_en != 0`, `s` shows the default deadzone (5/100/0/100) while
// `u` reads curve percentages against the raw disabled `dead_module` bytes (prettified 5314-5361).
// We use `Deadzone::OFF` consistently for both display and `Deadzone` edits, so enabling a disabled
// deadzone does not collapse active curve points against stale/zeroed bytes.
#[test]
fn disabled_deadzone_reencodes_curve_from_defaults() {
    // Left stick: dead_en = 0 with zeroed dead_module bytes, curve enabled with points at (25,25)
    // (50,50) (75,75) percent of `Deadzone::OFF` (5..100 / 0..100).
    let base = with(
        &pad_bank_1(),
        &[
            (STICK_DEAD_EN, 0),
            (553, 0),
            (554, 0),
            (555, 0),
            (556, 0),
            (STICK_LINEAR_EN, 1),
            (562, 54),
            (563, 64),
            (564, 121),
            (565, 128),
            (566, 188),
            (567, 191),
        ],
    );
    let profile = Profile::decode(&base);
    let Value::Deadzone(shown_dz) = profile.get(FieldId::Deadzone(LEFT)) else {
        panic!("not a deadzone")
    };
    let Value::Curve(shown_curve) = profile.get(FieldId::Curve(LEFT)) else {
        panic!("not a curve")
    };
    assert_eq!(
        shown_curve.points.map(|p| p.percent(&shown_dz)),
        [(25, 25), (50, 50), (75, 75)]
    );

    // Editing begin from 5 to 10 (leaving anti-deadzone at 0..100) re-encodes x from 5..100 -> 10..100
    // and preserves y bytes without collapsing them from [0, 0, 0, 0].
    let edit_x = Deadzone {
        begin: 10,
        end: 100,
        anti_begin: 0,
        anti_end: 100,
    };
    let img = Profile::apply(&base, &[(FieldId::Deadzone(LEFT), Value::Deadzone(edit_x))]);
    assert_eq!(img.bytes()[552..557], [1, 10, 100, 0, 100]);
    assert_eq!(img.bytes()[STICK_POINTS], [43, 64, 113, 128, 184, 191]);
    let Value::Curve(after) = Profile::decode(&img).get(FieldId::Curve(LEFT)) else {
        panic!("not a curve")
    };
    assert_eq!(
        after.points.map(|p| p.percent(&edit_x)),
        [(25, 25), (50, 50), (75, 75)]
    );

    // Editing both axes re-encodes both from `Deadzone::OFF`.
    let edit_both = Deadzone {
        begin: 10,
        end: 100,
        anti_begin: 10,
        anti_end: 100,
    };
    let img = Profile::apply(
        &base,
        &[(FieldId::Deadzone(LEFT), Value::Deadzone(edit_both))],
    );
    assert_eq!(img.bytes()[STICK_POINTS], [43, 43, 113, 113, 184, 184]);
}
