//! Fidelity rule: an edit rewrites only the edited field's bytes; the official app's lossy re-encode of
//! everything else (`docs/deviations.md`) is not copied.
mod support;

use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::commands::Paddle;
use gamesir_proto::image::Image;
use gamesir_proto::profile::{
    Audio, Button, Extend, FieldId, KeyCode, Macro, MacroStep, Motor, Profile, Value,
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
        let ours = Profile::apply(base, &[(r.field, to_value(r.field, &r.js_set))]);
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
