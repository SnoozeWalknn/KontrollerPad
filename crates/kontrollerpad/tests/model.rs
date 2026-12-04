use std::path::PathBuf;
use std::time::Duration;

use gamesir_hid::{Command, DeviceEvent, PadInfo, SavePhase};
use gamesir_proto::bank::{Bank, Slot, SwitchTarget};
use gamesir_proto::commands::Paddle;
use gamesir_proto::consts::{LIGHT_LEN, PROFILE_LEN, REPORT_LEN, REPORT_STATE};
use gamesir_proto::image::Image;
use gamesir_proto::light::{LightField, LightProfile, LightValue, Zone};
use gamesir_proto::profile::{
    Analog, Button, Curve, CurvePoint, Deadzone, FieldId, HairTrigger, KeyCode, MAX_MAP_KEYS,
    MAX_STEPS, Macro, MacroStep, MotionKind, Motor, Output, Profile, Stick, Trigger, Value, Wheel,
};
use gamesir_proto::session::SessionEvent;
use kontrollerpad::model::{
    AppModel, Page, ResetScope, StagedField, StagedValue, UiMsg, connection_label_for_pid,
};

fn slot(n: u8) -> Slot {
    Slot::new(n).expect("valid slot 1..=4")
}

fn blank_profile_bytes() -> Vec<u8> {
    vec![0u8; PROFILE_LEN]
}

fn blank_light_bytes() -> Vec<u8> {
    vec![0u8; LIGHT_LEN]
}

fn load_bank(model: &mut AppModel, bank: Bank, bytes: Vec<u8>) {
    let cmds = model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank,
        bytes,
    }));
    assert!(cmds.is_empty(), "ImageLoaded must not emit commands");
}

fn key_state_report_for_button(button: Button) -> Vec<u8> {
    let mut report = vec![0u8; REPORT_LEN];
    report[0] = REPORT_STATE;
    // Neutral hat = 8 (no D-pad direction pressed)
    report[5] = 0x08;
    // Centered sticks
    report[1] = 128;
    report[2] = 128;
    report[3] = 128;
    report[4] = 128;
    match button {
        Button::Up => report[5] = 0,
        Button::Right => report[5] = 2,
        Button::Down => report[5] = 4,
        Button::Left => report[5] = 6,
        Button::X => report[5] |= 1 << 4,
        Button::A => report[5] |= 1 << 5,
        Button::B => report[5] |= 1 << 6,
        Button::Y => report[5] |= 1 << 7,
        Button::L1 => report[6] |= 1 << 0,
        Button::R1 => report[6] |= 1 << 1,
        Button::L2 => report[6] |= 1 << 2,
        Button::R2 => report[6] |= 1 << 3,
        Button::Select => report[6] |= 1 << 4,
        Button::Start => report[6] |= 1 << 5,
        Button::L3 => report[6] |= 1 << 6,
        Button::R3 => report[6] |= 1 << 7,
        Button::Capture => report[7] |= 1 << 1,
        Button::L4 => report[60] |= 1 << 3,
        Button::R4 => report[60] |= 1 << 4,
    }
    report
}

#[test]
fn refresh_keeps_staged_edits() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());

    let turbo_edit = Value::Turbo(15);
    assert!(
        model
            .on_ui(UiMsg::Edit(
                FieldId::KeyTurbo(Button::A),
                turbo_edit.clone()
            ))
            .is_empty()
    );
    assert_eq!(
        model.staged(),
        &[(
            StagedField::Profile(p1, FieldId::KeyTurbo(Button::A)),
            StagedValue::Profile(turbo_edit.clone()),
        )]
    );

    // Pad refreshes bytes elsewhere in Profile 1 (motor left = 50 at offset 32).
    let cmds = model.on_device(DeviceEvent::Session(SessionEvent::ImageRefreshed {
        bank: p1,
        offset: 32,
        bytes: vec![50],
    }));
    assert!(cmds.is_empty());

    // Base image was patched...
    assert_eq!(
        model.effective_value(p1, FieldId::Motor(Motor::Left)),
        Some(Value::Motor(50))
    );
    // ...and staged edit is preserved!
    assert_eq!(
        model.staged(),
        &[(
            StagedField::Profile(p1, FieldId::KeyTurbo(Button::A)),
            StagedValue::Profile(turbo_edit.clone()),
        )]
    );
    assert_eq!(
        model.effective_value(p1, FieldId::KeyTurbo(Button::A)),
        Some(turbo_edit)
    );
}

#[test]
fn key_press_selects_button_on_buttons_page_only() {
    let mut model = AppModel::default();
    assert_eq!(model.current_page(), Page::Buttons);
    assert_eq!(model.selected_button(), None);

    // Pressing B on the Buttons page selects B.
    let cmds = model.on_device(DeviceEvent::Session(SessionEvent::KeyState(
        key_state_report_for_button(Button::B),
    )));
    assert!(cmds.is_empty());
    assert_eq!(model.selected_button(), Some(Button::B));

    // Switch to Sticks page: pressing Y must NOT change selected_button.
    assert!(model.on_ui(UiMsg::SelectPage(Page::Sticks)).is_empty());
    let cmds = model.on_device(DeviceEvent::Session(SessionEvent::KeyState(
        key_state_report_for_button(Button::Y),
    )));
    assert!(cmds.is_empty());
    assert_eq!(model.selected_button(), Some(Button::B));
    // Live key state is still updated on non-Buttons pages.
    assert!(model.key_state().unwrap().pressed.contains(Button::Y));

    // Switch back to Buttons page: pressing X now selects X.
    assert!(model.on_ui(UiMsg::SelectPage(Page::Buttons)).is_empty());
    model.on_device(DeviceEvent::Session(SessionEvent::KeyState(
        key_state_report_for_button(Button::X),
    )));
    assert_eq!(model.selected_button(), Some(Button::X));
}

#[test]
fn save_applies_only_staged_fields() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    // Put a non-snapped motor intensity (70) and custom untouched bytes in base.
    // Under Fidelity rule (N2), untouched motor=70 must NOT be snapped to 50 on save!
    let mut base_bytes = blank_profile_bytes();
    base_bytes[32] = 70; // Motor::Left = 70 (unsnapped!)
    base_bytes[63] = 0xAB; // Untouched sentinel byte
    let expected_base = Image::new(p1, base_bytes.clone()).unwrap();
    load_bank(&mut model, p1, base_bytes);

    model.on_ui(UiMsg::Edit(
        FieldId::KeyToggle(Button::A),
        Value::Bool(true),
    ));

    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(cmds.len(), 1);
    let Command::Save { image, base } = &cmds[0] else {
        panic!("expected Command::Save, got {:?}", cmds[0]);
    };
    assert_eq!(base, &expected_base);
    let expected_image = Profile::apply(
        &expected_base,
        &[(FieldId::KeyToggle(Button::A), Value::Bool(true))],
    );
    assert_eq!(image, &expected_image);
    // Untouched motor byte stayed 70 (not snapped to 50) and sentinel byte stayed 0xAB.
    assert_eq!(image.bytes()[32], 70);
    assert_eq!(image.bytes()[63], 0xAB);
    // Only the KeyToggle(A) byte range changed.
    let changed: Vec<usize> = expected_base
        .bytes()
        .iter()
        .zip(image.bytes())
        .enumerate()
        .filter_map(|(i, (a, b))| (a != b).then_some(i))
        .collect();
    assert_eq!(
        changed,
        FieldId::KeyToggle(Button::A).byte_ranges()[0]
            .clone()
            .collect::<Vec<_>>()
    );
}

#[test]
fn save_label_tracks_phase() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());

    assert_eq!(model.save_label(), "Save to Profile 1");

    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(10)));
    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(cmds.len(), 1);

    model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::BackingUp,
    });
    assert_eq!(model.save_label(), "Writing");

    model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::Writing(0.5),
    });
    assert_eq!(model.save_label(), "Writing");

    model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::Checking,
    });
    assert_eq!(model.save_label(), "Checking");

    model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::Saved,
    });
    assert_eq!(model.save_label(), "Saved to Profile 1");
    assert!(model.staged().is_empty());

    // Subsequent edit returns label to idle "Save to Profile 1".
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::B), Value::Turbo(8)));
    assert_eq!(model.save_label(), "Save to Profile 1");
}

#[test]
fn light_rgb_follows_staged_light_edit() {
    let mut model = AppModel::default();
    let base_light = Image::new(Bank::Light, blank_light_bytes()).unwrap();
    let seeded_light = LightProfile::apply(
        &base_light,
        &[
            (LightField::ActiveSlot, LightValue::Byte(1)),
            (
                LightField::Frame {
                    slot: 1,
                    frame: 0,
                    zone: Zone::LeftGrip,
                },
                LightValue::Rgb([10, 20, 30]),
            ),
        ],
    );
    load_bank(&mut model, Bank::Light, seeded_light.bytes().to_vec());
    assert_eq!(model.light_rgb(), [10, 20, 30]);

    // Dragging/editing active slot's frame-0 color updates light_rgb immediately.
    model.on_ui(UiMsg::EditLight(
        LightField::Frame {
            slot: 1,
            frame: 0,
            zone: Zone::LeftGrip,
        },
        LightValue::Rgb([220, 64, 180]),
    ));
    assert_eq!(model.light_rgb(), [220, 64, 180]);

    // Switching ActiveSlot in staged edits follows the new slot's color.
    model.on_ui(UiMsg::EditLight(
        LightField::Frame {
            slot: 2,
            frame: 0,
            zone: Zone::LeftGrip,
        },
        LightValue::Rgb([0, 200, 120]),
    ));
    model.on_ui(UiMsg::EditLight(
        LightField::ActiveSlot,
        LightValue::Byte(2),
    ));
    assert_eq!(model.light_rgb(), [0, 200, 120]);
}

#[test]
fn switch_profile_never_sent_without_ui_msg() {
    let mut model = AppModel::default();
    let cmds = model.on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(
        Bank::Shift,
    )));
    assert!(
        cmds.is_empty(),
        "CurrentProfile(Shift) must never emit Command::Switch, got {cmds:?}"
    );
    assert_eq!(model.active_bank(), Bank::Shift);
    assert_eq!(model.save_label(), "Save to Shift");
}

#[test]
fn reset_mapping_stages_js_defaults() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    let base = Image::new(p1, blank_profile_bytes()).unwrap();
    // Mutate exactly four mapping fields away from the JS defaults:
    // KeyMap(A), KeyTurbo(X), KeyToggle(L1), Macro(L4).
    let non_default_macro = Macro {
        press_to_trigger: true,
        cycle: false,
        cycle_time: 100,
        steps: vec![MacroStep {
            key: KeyCode::from_name("CRO").unwrap(),
            hold: 50,
            delay: 25,
        }],
    };
    let customized = Profile::apply(
        &base,
        &[
            (
                FieldId::KeyMap(Button::A),
                Value::KeyMap(vec![KeyCode::from_name("CIR").unwrap()]),
            ),
            (FieldId::KeyTurbo(Button::X), Value::Turbo(12)),
            (FieldId::KeyToggle(Button::L1), Value::Bool(true)),
            (FieldId::Macro(Paddle::L4), Value::Macro(non_default_macro)),
            // Also customize a non-mapping field (Motor::Left) to ensure Reset(Mapping) leaves it untouched.
            (FieldId::Motor(Motor::Left), Value::Motor(25)),
        ],
    );
    load_bank(&mut model, p1, customized.bytes().to_vec());

    let cmds = model.on_ui(UiMsg::Reset(ResetScope::Mapping));
    assert!(cmds.is_empty());

    let staged = model.staged();
    assert_eq!(
        staged.len(),
        4,
        "expected exactly the 4 differing mapping fields, got {staged:?}"
    );
    assert!(staged.contains(&(
        StagedField::Profile(p1, FieldId::KeyMap(Button::A)),
        StagedValue::Profile(Value::KeyMap(Vec::new())),
    )));
    assert!(staged.contains(&(
        StagedField::Profile(p1, FieldId::KeyTurbo(Button::X)),
        StagedValue::Profile(Value::Turbo(0)),
    )));
    assert!(staged.contains(&(
        StagedField::Profile(p1, FieldId::KeyToggle(Button::L1)),
        StagedValue::Profile(Value::Bool(false)),
    )));
    assert!(staged.contains(&(
        StagedField::Profile(p1, FieldId::Macro(Paddle::L4)),
        StagedValue::Profile(Value::Macro(Macro::default())),
    )));
}

#[test]
fn back_to_last_switches_to_previous_non_shift() {
    // Case 1: Nothing chosen yet, pad starts on Shift -> BackToLast goes to Profile 1.
    let mut model = AppModel::default();
    model.on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(
        Bank::Shift,
    )));
    let cmds = model.on_ui(UiMsg::BackToLast);
    assert_eq!(cmds, vec![Command::Switch(SwitchTarget::Profile(slot(1)))]);
    assert_eq!(model.active_bank(), Bank::Profile(slot(1)));

    // Case 2: Switch to Profile 3, then to Shift -> BackToLast returns to Profile 3.
    let cmds = model.on_ui(UiMsg::SwitchProfile(SwitchTarget::Profile(slot(3))));
    assert_eq!(cmds, vec![Command::Switch(SwitchTarget::Profile(slot(3)))]);
    let cmds = model.on_ui(UiMsg::SwitchProfile(SwitchTarget::Shift));
    assert_eq!(cmds, vec![Command::Switch(SwitchTarget::Shift)]);
    assert_eq!(model.active_bank(), Bank::Shift);

    let cmds = model.on_ui(UiMsg::BackToLast);
    assert_eq!(cmds, vec![Command::Switch(SwitchTarget::Profile(slot(3)))]);
    assert_eq!(model.active_bank(), Bank::Profile(slot(3)));

    // Case 3: Previous was Shift (we just came from Shift to Profile 3) -> BackToLast falls back to Profile 1.
    let cmds = model.on_ui(UiMsg::BackToLast);
    assert_eq!(cmds, vec![Command::Switch(SwitchTarget::Profile(slot(1)))]);
    assert_eq!(model.active_bank(), Bank::Profile(slot(1)));
}

#[test]
fn deadzone_applied_before_curve_in_both_edit_orders() {
    let p1 = Bank::Profile(slot(1));
    let analog = Analog::Stick(Stick::Left);
    let initial_dz = Deadzone {
        begin: 5,
        end: 100,
        anti_begin: 0,
        anti_end: 100,
    };
    let new_dz = Deadzone {
        begin: 20,
        end: 90,
        anti_begin: 5,
        anti_end: 95,
    };
    let desired_pcts = [(30u8, 40u8), (55u8, 60u8), (80u8, 85u8)];

    let base = Profile::apply(
        &Image::new(p1, blank_profile_bytes()).unwrap(),
        &[(FieldId::Deadzone(analog), Value::Deadzone(initial_dz))],
    );

    // Order A: Edit Deadzone first, then Curve (computed against new_dz).
    let mut m_a = AppModel::default();
    load_bank(&mut m_a, p1, base.bytes().to_vec());
    m_a.on_ui(UiMsg::Edit(
        FieldId::Deadzone(analog),
        Value::Deadzone(new_dz),
    ));
    let curve_for_new_dz = Curve {
        kind: 1,
        curvature: 80,
        points: desired_pcts.map(|(x, y)| CurvePoint::from_percent(x, y, &new_dz)),
    };
    m_a.on_ui(UiMsg::Edit(
        FieldId::Curve(analog),
        Value::Curve(curve_for_new_dz),
    ));
    let cmds_a = m_a.on_ui(UiMsg::Save);
    let Command::Save { image: img_a, .. } = &cmds_a[0] else {
        panic!("expected Command::Save");
    };

    // Order B: Edit Curve first (computed against initial_dz), then Deadzone.
    let mut m_b = AppModel::default();
    load_bank(&mut m_b, p1, base.bytes().to_vec());
    let curve_for_initial_dz = Curve {
        kind: 1,
        curvature: 80,
        points: desired_pcts.map(|(x, y)| CurvePoint::from_percent(x, y, &initial_dz)),
    };
    m_b.on_ui(UiMsg::Edit(
        FieldId::Curve(analog),
        Value::Curve(curve_for_initial_dz),
    ));
    m_b.on_ui(UiMsg::Edit(
        FieldId::Deadzone(analog),
        Value::Deadzone(new_dz),
    ));
    let cmds_b = m_b.on_ui(UiMsg::Save);
    let Command::Save { image: img_b, .. } = &cmds_b[0] else {
        panic!("expected Command::Save");
    };

    // Both orders must produce the exact same saved image with deadzone = new_dz and desired curve percents!
    assert_eq!(img_a, img_b);
    let decoded = Profile::decode(img_b);
    assert_eq!(
        decoded.get(FieldId::Deadzone(analog)),
        Value::Deadzone(new_dz)
    );
    let Value::Curve(saved_curve) = decoded.get(FieldId::Curve(analog)) else {
        panic!("expected Curve");
    };
    assert_eq!(saved_curve.kind, 1);
    assert_eq!(saved_curve.curvature, 80);
    assert_eq!(saved_curve.points.map(|p| p.percent(&new_dz)), desired_pcts);
}

#[test]
fn edit_clamps_keymap_and_macro_limits_without_panicking() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());
    load_bank(&mut model, Bank::Light, blank_light_bytes());

    // > 3 mapping targets must be clamped to MAX_MAP_KEYS (3).
    let five_keys = vec![KeyCode(1), KeyCode(2), KeyCode(3), KeyCode(4), KeyCode(5)];
    model.on_ui(UiMsg::Edit(
        FieldId::KeyMap(Button::A),
        Value::KeyMap(five_keys),
    ));
    assert_eq!(
        model.effective_value(p1, FieldId::KeyMap(Button::A)),
        Some(Value::KeyMap(vec![KeyCode(1), KeyCode(2), KeyCode(3)]))
    );

    // > 30 macro steps must be clamped to MAX_STEPS (30).
    let forty_steps = vec![
        MacroStep {
            key: KeyCode(9),
            hold: 10,
            delay: 10,
        };
        MAX_STEPS + 10
    ];
    model.on_ui(UiMsg::Edit(
        FieldId::Macro(Paddle::L4),
        Value::Macro(Macro {
            press_to_trigger: false,
            cycle: false,
            cycle_time: 0,
            steps: forty_steps,
        }),
    ));
    let Some(Value::Macro(m)) = model.effective_value(p1, FieldId::Macro(Paddle::L4)) else {
        panic!("expected Macro");
    };
    assert_eq!(m.steps.len(), MAX_STEPS);

    // Mismatched Value variant and out-of-range LightField slot/frame must be safely ignored.
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Bool(true)));
    model.on_ui(UiMsg::EditLight(
        LightField::Brightness(99),
        LightValue::Byte(50),
    ));
    model.on_ui(UiMsg::EditLight(
        LightField::Frame {
            slot: 0,
            frame: 99,
            zone: Zone::LeftGrip,
        },
        LightValue::Rgb([1, 2, 3]),
    ));
    model.on_ui(UiMsg::EditLight(
        LightField::AudioReactive,
        LightValue::Byte(1),
    ));

    // Save must NOT panic!
    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(cmds.len(), 1);
    let Command::Save { image, .. } = &cmds[0] else {
        panic!("expected Command::Save");
    };
    let decoded = Profile::decode(image);
    let Value::KeyMap(keys) = decoded.get(FieldId::KeyMap(Button::A)) else {
        panic!("expected KeyMap");
    };
    assert_eq!(keys.len(), MAX_MAP_KEYS);
}

#[test]
fn save_failure_keeps_staged_edits_and_exposes_error() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());

    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(20)));
    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(cmds.len(), 1);

    model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::Failed("verification failed for bank 1".into()),
    });

    assert_eq!(model.save_label(), "Save failed");
    assert_eq!(model.save_error(), Some("verification failed for bank 1"));
    assert_eq!(
        model.staged(),
        &[(
            StagedField::Profile(p1, FieldId::KeyTurbo(Button::A)),
            StagedValue::Profile(Value::Turbo(20)),
        )]
    );
}

#[test]
fn switch_profile_preserves_other_banks_and_saves_only_active_plus_light() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    let p2 = Bank::Profile(slot(2));
    load_bank(&mut model, p1, blank_profile_bytes());
    load_bank(&mut model, p2, blank_profile_bytes());
    load_bank(&mut model, Bank::Light, blank_light_bytes());

    // Stage edit on Profile 1.
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(10)));
    // Switch to Profile 2: Profile 1's staged edit must stay intact.
    let cmds = model.on_ui(UiMsg::SwitchProfile(SwitchTarget::Profile(slot(2))));
    assert_eq!(cmds, vec![Command::Switch(SwitchTarget::Profile(slot(2)))]);
    assert_eq!(model.staged().len(), 1);
    assert_eq!(model.save_label(), "Save to Profile 2");

    // Stage edits on Profile 2 and Light.
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::B), Value::Turbo(15)));
    model.on_ui(UiMsg::EditLight(
        LightField::Brightness(0),
        LightValue::Byte(80),
    ));
    assert_eq!(model.staged().len(), 3);

    // Save on Profile 2 must save Profile 2 and Light, NOT Profile 1!
    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(cmds.len(), 2);
    let saved_banks: Vec<Bank> = cmds
        .iter()
        .map(|c| match c {
            Command::Save { image, .. } => image.bank(),
            other => panic!("expected Command::Save, got {other:?}"),
        })
        .collect();
    assert_eq!(saved_banks, vec![p2, Bank::Light]);

    // Saved for Profile 2 clears ONLY Profile 2's edit (Light & Profile 1 remain).
    model.on_device(DeviceEvent::SaveProgress {
        bank: p2,
        phase: SavePhase::Saved,
    });
    assert_eq!(model.staged().len(), 2);
    assert!(!model.has_staged(p2));
    assert!(model.has_staged(p1));
    assert!(model.has_staged(Bank::Light));

    // Saved for Light clears ONLY Light's edit (Profile 1 still preserved!).
    model.on_device(DeviceEvent::SaveProgress {
        bank: Bank::Light,
        phase: SavePhase::Saved,
    });
    assert_eq!(
        model.staged(),
        &[(
            StagedField::Profile(p1, FieldId::KeyTurbo(Button::A)),
            StagedValue::Profile(Value::Turbo(10)),
        )]
    );
}

#[test]
fn connection_label_matches_r4_pids() {
    assert_eq!(connection_label_for_pid(None), "Controller disconnected");
    assert_eq!(
        connection_label_for_pid(Some(0x101D)),
        "Connected by USB cable"
    );
    assert_eq!(
        connection_label_for_pid(Some(0x1053)),
        "Connected by USB cable"
    );
    assert_eq!(
        connection_label_for_pid(Some(0x0575)),
        "Connected by 2.4 GHz dongle"
    );
    assert_eq!(
        connection_label_for_pid(Some(0x100B)),
        "Connected by 2.4 GHz dongle"
    );
    assert_eq!(
        connection_label_for_pid(Some(0x102A)),
        "Connected by 2.4 GHz dongle"
    );

    let mut model = AppModel::default();
    assert!(!model.connected());
    assert_eq!(model.connection_label(), "Controller disconnected");

    model.on_connect(PadInfo {
        devnode: PathBuf::from("/dev/hidraw0"),
        pid: 0x101D,
        name: "GameSir Cyclone 2".into(),
        uniq: String::new(),
    });
    assert!(model.connected());
    assert_eq!(model.connection_label(), "Connected by USB cable");

    model.on_device(DeviceEvent::Disconnected);
    assert!(!model.connected());
    assert_eq!(model.connection_label(), "Controller disconnected");
}

#[test]
fn reset_sticks_motion_and_all_stage_js_defaults() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    let base = Image::new(p1, blank_profile_bytes()).unwrap();
    // Blank profile bytes have:
    // - stick_en=0 -> rawEnabled=true (JS default is false!)
    // - dead_en=0 -> deadzone {5, 100, 0, 100} (JS stick/motion default is {10, 100, 0, 100}, trigger is {5, 95, 0, 100})
    // - MotionKey=0 (JS default is NC = 255)
    // - MotionOutput(Tilt) decodes default kind=1 (JS default for Tilt is Right=2)
    // - Motor=0 (JS default is 75)
    let modified = Profile::apply(
        &base,
        &[(
            FieldId::HairTrigger(Trigger::Left),
            Value::HairTrigger(HairTrigger {
                enabled: true,
                mode: 2,
                begin: 20,
                end: 80,
            }),
        )],
    );
    load_bank(&mut model, p1, modified.bytes().to_vec());

    // Reset(Sticks)
    model.on_ui(UiMsg::Reset(ResetScope::Sticks));
    assert_eq!(
        model.effective_value(p1, FieldId::StickRaw(Stick::Left)),
        Some(Value::Bool(false))
    );
    assert_eq!(
        model.effective_value(p1, FieldId::Deadzone(Analog::Stick(Stick::Left))),
        Some(Value::Deadzone(Deadzone {
            begin: 10,
            end: 100,
            anti_begin: 0,
            anti_end: 100,
        }))
    );

    // Reset(Motion)
    model.on_ui(UiMsg::Revert);
    model.on_ui(UiMsg::Reset(ResetScope::Motion));
    assert_eq!(
        model.effective_value(p1, FieldId::MotionKey(MotionKind::Aim)),
        Some(Value::Key(KeyCode(255)))
    );
    assert_eq!(
        model.effective_value(p1, FieldId::MotionOutput(MotionKind::Tilt)),
        Some(Value::Output(Output {
            kind: 2,
            invert_x: false,
            invert_y: false,
            cross: 0,
            axis_ratio: 50,
            mouse_dpi: 50,
            wheel: Wheel {
                center: KeyCode::NONE,
                up: KeyCode::NONE,
                down: KeyCode::NONE,
                left: KeyCode::NONE,
                right: KeyCode::NONE,
            },
        }))
    );

    // Reset(All) includes Triggers + Motors too.
    model.on_ui(UiMsg::Revert);
    model.on_ui(UiMsg::Reset(ResetScope::All));
    assert_eq!(
        model.effective_value(p1, FieldId::Deadzone(Analog::Trigger(Trigger::Left))),
        Some(Value::Deadzone(Deadzone {
            begin: 5,
            end: 95,
            anti_begin: 0,
            anti_end: 100,
        }))
    );
    assert_eq!(
        model.effective_value(p1, FieldId::Motor(Motor::Left)),
        Some(Value::Motor(75))
    );
    let Some(Value::HairTrigger(ht)) =
        model.effective_value(p1, FieldId::HairTrigger(Trigger::Left))
    else {
        panic!("expected HairTrigger");
    };
    assert!(!ht.enabled);
}

#[test]
fn vibration_animation_preview_and_focus_emit_commands() {
    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: "/dev/hidraw-test".into(),
        pid: 0x100B,
        name: "Cyclone 2".into(),
        uniq: "test".into(),
    });
    let p1 = Bank::Profile(slot(1));
    let base = Profile::apply(
        &Image::new(p1, blank_profile_bytes()).unwrap(),
        &[
            (FieldId::Motor(Motor::Left), Value::Motor(100)),
            (FieldId::Motor(Motor::Right), Value::Motor(50)),
        ],
    );
    load_bank(&mut model, p1, base.bytes().to_vec());

    assert_eq!(
        model.on_ui(UiMsg::Vibrate),
        vec![Command::Vibrate {
            left: 255,
            right: 128,
            duration: Duration::from_millis(1000),
        }]
    );
    assert_eq!(
        model.on_ui(UiMsg::PlayAnimation {
            playing: true,
            frame: 3,
        }),
        vec![Command::SetLightStatus { on: true, frame: 3 }]
    );
    assert_eq!(
        model.on_ui(UiMsg::Focus(false)),
        vec![Command::SetFocused(false)]
    );
}

#[test]
fn saving_lights_resumes_paused_preview_and_normalizes_out_of_range_slot() {
    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: "/dev/hidraw-test".into(),
        pid: 0x100B,
        name: "Cyclone 2".into(),
        uniq: "test".into(),
    });
    let mut light_bytes = blank_light_bytes();
    light_bytes[0] = 4; // out-of-range temporary preview slot 5
    light_bytes[1] = 2;
    load_bank(&mut model, Bank::Light, light_bytes);
    model.on_ui(UiMsg::SelectPage(Page::Lights));

    // Pause animation preview on frame 2.
    assert_eq!(
        model.on_ui(UiMsg::PlayAnimation {
            playing: false,
            frame: 2,
        }),
        vec![Command::SetLightStatus {
            on: false,
            frame: 2,
        }]
    );

    // Edit slot 0 frame 0 color and save.
    model.on_ui(UiMsg::EditLight(
        LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::LeftGrip,
        },
        LightValue::Rgb([0x12, 0x34, 0x56]),
    ));
    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(
        cmds.len(),
        2,
        "expected SetLightStatus resume + Save: {cmds:?}"
    );
    assert_eq!(
        cmds[0],
        Command::SetLightStatus { on: true, frame: 1 },
        "resume op 13 must precede Light bank write"
    );
    match &cmds[1] {
        Command::Save { image, .. } => {
            assert_eq!(image.bank(), Bank::Light);
            assert_eq!(
                image.bytes()[0],
                0,
                "saving edits to slot 0 when raw byte 0 was 4 must normalize ConfigIndex to 0"
            );
        }
        other => panic!("expected Command::Save, got {other:?}"),
    }

    // Leaving Lights page while paused also resumes playback.
    model.on_ui(UiMsg::PlayAnimation {
        playing: false,
        frame: 2,
    });
    assert_eq!(
        model.on_ui(UiMsg::SelectPage(Page::Buttons)),
        vec![Command::SetLightStatus { on: true, frame: 1 }]
    );
}

#[test]
fn vibration_fallback_and_trigger_preview_use_full_byte_scale_and_stop_safely() {
    let mut model = AppModel::default();
    // Disconnected timed test emits nothing.
    assert!(model.on_ui(UiMsg::Vibrate).is_empty());

    let info = PadInfo {
        devnode: "/dev/hidraw-test".into(),
        pid: 0x100B,
        name: "Cyclone 2".into(),
        uniq: "test".into(),
    };
    model.on_connect(info.clone());
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());

    // When both profile grip motors are 0%, timed test falls back to full 255/255 like official identify.
    assert_eq!(
        model.on_ui(UiMsg::Vibrate),
        vec![Command::Vibrate {
            left: 255,
            right: 255,
            duration: Duration::from_millis(1000),
        }]
    );

    let send_triggers = |m: &mut AppModel, lt: u8, rt: u8| {
        let mut rep = vec![0u8; 64];
        rep[0] = 0x12;
        rep[8] = lt;
        rep[9] = rt;
        m.on_device(DeviceEvent::Session(SessionEvent::KeyState(rep)));
    };

    model.on_ui(UiMsg::SelectPage(Page::Vibration));
    model.on_ui(UiMsg::SetTriggerVibrationTest(true));
    assert!(model.trigger_vibration_test());

    // Idle triggers emit nothing.
    send_triggers(&mut model, 0, 0);
    assert!(model.on_ui(UiMsg::VibrationPreviewTick).is_empty());

    // Holding LT/RT emits raw 0..=255 values and refreshes while held.
    send_triggers(&mut model, 200, 127);
    let expected_hold = vec![Command::Vibrate {
        left: 200,
        right: 127,
        duration: Duration::from_millis(150),
    }];
    assert_eq!(model.on_ui(UiMsg::VibrationPreviewTick), expected_hold);
    assert_eq!(model.on_ui(UiMsg::VibrationPreviewTick), expected_hold);

    // Releasing sends zero once, then nothing.
    send_triggers(&mut model, 0, 0);
    assert_eq!(
        model.on_ui(UiMsg::VibrationPreviewTick),
        vec![Command::Vibrate {
            left: 0,
            right: 0,
            duration: Duration::ZERO,
        }]
    );
    assert!(model.on_ui(UiMsg::VibrationPreviewTick).is_empty());

    // Disabling test while held stops motors immediately.
    send_triggers(&mut model, 255, 0);
    assert!(!model.on_ui(UiMsg::VibrationPreviewTick).is_empty());
    assert_eq!(
        model.on_ui(UiMsg::SetTriggerVibrationTest(false)),
        vec![Command::Vibrate {
            left: 0,
            right: 0,
            duration: Duration::ZERO,
        }]
    );

    // Leaving Vibration page while held stops motors immediately.
    model.on_ui(UiMsg::SetTriggerVibrationTest(true));
    assert!(!model.on_ui(UiMsg::VibrationPreviewTick).is_empty());
    assert_eq!(
        model.on_ui(UiMsg::SelectPage(Page::Buttons)),
        vec![Command::Vibrate {
            left: 0,
            right: 0,
            duration: Duration::ZERO,
        }]
    );

    // Losing focus while held stops motors immediately.
    model.on_ui(UiMsg::SelectPage(Page::Vibration));
    assert!(!model.on_ui(UiMsg::VibrationPreviewTick).is_empty());
    assert_eq!(
        model.on_ui(UiMsg::Focus(false)),
        vec![
            Command::SetFocused(false),
            Command::Vibrate {
                left: 0,
                right: 0,
                duration: Duration::ZERO,
            },
        ]
    );
    assert!(model.on_ui(UiMsg::VibrationPreviewTick).is_empty());

    // Disconnect and reconnect reset trigger preview state.
    model.on_ui(UiMsg::Focus(true));
    assert!(model.trigger_vibration_test());
    model.on_device(DeviceEvent::Disconnected);
    assert!(!model.trigger_vibration_test());
    model.on_connect(info);
    assert!(!model.trigger_vibration_test());
}

#[test]
fn edit_deduplicates_and_unstages_when_reverted_to_base() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());

    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(10)));
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(18)));
    assert_eq!(
        model.staged(),
        &[(
            StagedField::Profile(p1, FieldId::KeyTurbo(Button::A)),
            StagedValue::Profile(Value::Turbo(18)),
        )]
    );

    // Editing back to base value (0) removes the staged entry cleanly.
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(0)));
    assert!(model.staged().is_empty());
}

#[test]
fn revert_clears_active_and_light_while_keeping_other_banks() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    let p2 = Bank::Profile(slot(2));
    load_bank(&mut model, p1, blank_profile_bytes());
    load_bank(&mut model, p2, blank_profile_bytes());
    load_bank(&mut model, Bank::Light, blank_light_bytes());

    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(10)));
    model.on_ui(UiMsg::SwitchProfile(SwitchTarget::Profile(slot(2))));
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::B), Value::Turbo(12)));
    model.on_ui(UiMsg::EditLight(
        LightField::Brightness(0),
        LightValue::Byte(60),
    ));

    assert!(model.on_ui(UiMsg::Revert).is_empty());
    assert_eq!(
        model.staged(),
        &[(
            StagedField::Profile(p1, FieldId::KeyTurbo(Button::A)),
            StagedValue::Profile(Value::Turbo(10)),
        )]
    );
}

#[test]
fn saved_updates_base_image_and_preserves_mid_save_edits() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());

    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(12)));
    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(cmds.len(), 1);

    // Edit another field while save is in flight.
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::B), Value::Turbo(20)));
    model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::Saved,
    });

    // Base image now has KeyTurbo(A) == 12, and only KeyTurbo(B) == 20 remains staged.
    assert_eq!(
        model.profile(p1).unwrap().get(FieldId::KeyTurbo(Button::A)),
        Value::Turbo(12)
    );
    assert_eq!(
        model.staged(),
        &[(
            StagedField::Profile(p1, FieldId::KeyTurbo(Button::B)),
            StagedValue::Profile(Value::Turbo(20)),
        )]
    );
}

#[test]
fn restore_triggers_reread_on_saved_and_updates_base_image() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    let pre_restore = Profile::apply(
        &Image::new(p1, blank_profile_bytes()).unwrap(),
        &[(FieldId::KeyTurbo(Button::A), Value::Turbo(12))],
    );
    load_bank(&mut model, p1, pre_restore.bytes().to_vec());

    // Stage an unrelated edit before restoring.
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::B), Value::Turbo(8)));

    let backup_path = PathBuf::from("/tmp/backups/bank-1.bin");
    let cmds = model.on_ui(UiMsg::Restore(backup_path.clone()));
    assert_eq!(cmds, vec![Command::Restore(backup_path)]);
    assert!(model.is_saving());

    // Worker finishes restore with SavePhase::Saved (no ImageLoaded yet).
    // Model must clear staged edits for p1 and emit Command::Reread(p1).
    let cmds = model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::Saved,
    });
    assert_eq!(cmds, vec![Command::Reread(p1)]);
    assert!(model.staged().is_empty());
    assert!(!model.is_saving());

    // Worker answers reread with restored image (KeyTurbo(A) = 0, Motor::Left = 50).
    let restored = Profile::apply(
        &Image::new(p1, blank_profile_bytes()).unwrap(),
        &[(FieldId::Motor(Motor::Left), Value::Motor(50))],
    );
    load_bank(&mut model, p1, restored.bytes().to_vec());

    assert_eq!(
        model.effective_value(p1, FieldId::KeyTurbo(Button::A)),
        Some(Value::Turbo(0))
    );
    assert_eq!(
        model.effective_value(p1, FieldId::Motor(Motor::Left)),
        Some(Value::Motor(50))
    );

    // A subsequent edit + Save must use the restored image as base, not pre_restore.
    model.on_ui(UiMsg::Edit(
        FieldId::KeyToggle(Button::X),
        Value::Bool(true),
    ));
    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(cmds.len(), 1);
    let Command::Save { image, base } = &cmds[0] else {
        panic!("expected Command::Save");
    };
    assert_eq!(base, &restored);
    assert_eq!(
        Profile::decode(image).get(FieldId::KeyTurbo(Button::A)),
        Value::Turbo(0)
    );
    assert_eq!(
        Profile::decode(image).get(FieldId::Motor(Motor::Left)),
        Value::Motor(50)
    );
}

#[test]
fn duplicate_save_while_in_flight_is_ignored_and_preserves_mid_save_edits() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());

    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(12)));
    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(cmds.len(), 1);
    // is_saving() must be true immediately after Save, before SavePhase::BackingUp arrives.
    assert!(model.is_saving());

    // Immediate double-click must not queue a second overlapping save for p1.
    assert!(model.on_ui(UiMsg::Save).is_empty());

    // Mid-save edit followed by another Save must also not overwrite the in-flight snapshot.
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::B), Value::Turbo(20)));
    assert!(model.on_ui(UiMsg::Save).is_empty());

    // First save completes: KeyTurbo(A) is committed, KeyTurbo(B) stays staged.
    let cmds = model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::Saved,
    });
    assert!(cmds.is_empty());
    assert!(!model.is_saving());
    assert_eq!(
        model.profile(p1).unwrap().get(FieldId::KeyTurbo(Button::A)),
        Value::Turbo(12)
    );
    assert_eq!(
        model.staged(),
        &[(
            StagedField::Profile(p1, FieldId::KeyTurbo(Button::B)),
            StagedValue::Profile(Value::Turbo(20)),
        )]
    );

    // Now Save can commit KeyTurbo(B) on top of the updated base image.
    let cmds = model.on_ui(UiMsg::Save);
    assert_eq!(cmds.len(), 1);
    let Command::Save { image, base } = &cmds[0] else {
        panic!("expected Command::Save");
    };
    assert_eq!(
        Profile::decode(base).get(FieldId::KeyTurbo(Button::A)),
        Value::Turbo(12)
    );
    assert_eq!(
        Profile::decode(image).get(FieldId::KeyTurbo(Button::B)),
        Value::Turbo(20)
    );
}

#[test]
fn light_rgb_follows_re_edited_staged_zone() {
    let mut model = AppModel::default();
    load_bank(&mut model, Bank::Light, blank_light_bytes());

    model.on_ui(UiMsg::EditLight(
        LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::LeftGrip,
        },
        LightValue::Rgb([10, 20, 30]),
    ));
    assert_eq!(model.light_rgb(), [10, 20, 30]);

    model.on_ui(UiMsg::EditLight(
        LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::RightGrip,
        },
        LightValue::Rgb([40, 50, 60]),
    ));
    assert_eq!(model.light_rgb(), [40, 50, 60]);

    // Re-editing the already-staged LeftGrip must immediately become the active light_rgb().
    model.on_ui(UiMsg::EditLight(
        LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::LeftGrip,
        },
        LightValue::Rgb([200, 100, 50]),
    ));
    assert_eq!(model.light_rgb(), [200, 100, 50]);
}

#[test]
fn combined_save_label_names_both_targets() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());
    load_bank(&mut model, Bank::Light, blank_light_bytes());

    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(10)));
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::B), Value::Turbo(8)));
    model.on_ui(UiMsg::EditLight(
        LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::LeftGrip,
        },
        LightValue::Rgb([10, 20, 30]),
    ));
    assert_eq!(model.on_ui(UiMsg::Save).len(), 2);

    for bank in [p1, Bank::Light] {
        for phase in [SavePhase::BackingUp, SavePhase::Checking, SavePhase::Saved] {
            model.on_device(DeviceEvent::SaveProgress { bank, phase });
            if bank == p1
                && model
                    .save_phase()
                    .is_some_and(|(_, p)| *p == SavePhase::Saved)
            {
                panic!("Saved shown before the Light half finished");
            }
        }
    }
    let label = model.save_label();
    assert!(
        label.starts_with("Saved to ") && label.contains("Profile 1") && label.contains("Lights"),
        "{label}"
    );
    assert_eq!(model.last_saved_count(), Some(3));
    assert!(!model.is_saving());
}

#[test]
fn failure_in_combined_save_is_not_overwritten_by_the_other_half() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());
    load_bank(&mut model, Bank::Light, blank_light_bytes());
    model.on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(10)));
    model.on_ui(UiMsg::EditLight(
        LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::LeftGrip,
        },
        LightValue::Rgb([10, 20, 30]),
    ));
    model.on_ui(UiMsg::Save);
    model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::Failed("write Profile 1: timeout".into()),
    });
    for phase in [SavePhase::BackingUp, SavePhase::Saved] {
        model.on_device(DeviceEvent::SaveProgress {
            bank: Bank::Light,
            phase,
        });
    }
    assert_eq!(model.save_label(), "Save failed");
    assert_eq!(model.save_error(), Some("write Profile 1: timeout"));
    assert_eq!(
        model.staged().len(),
        1,
        "the failed profile edit stays staged"
    );
}

#[test]
fn reconnect_clears_in_flight_progress() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());
    model.on_device(DeviceEvent::SaveProgress {
        bank: p1,
        phase: SavePhase::Checking,
    });
    model.on_connect(PadInfo {
        devnode: PathBuf::from("/dev/hidraw-test"),
        pid: 0x100B,
        name: "GameSir-Cyclone 2".into(),
        uniq: "t".into(),
    });
    assert!(model.save_phase().is_none());
}

#[test]
fn reconnect_requires_fresh_images_and_saves_against_the_new_base() {
    let mut model = AppModel::default();
    let bank = Bank::Profile(slot(1));
    let info = PadInfo {
        devnode: "/dev/hidraw-test".into(),
        pid: 0x100B,
        name: "Cyclone 2".into(),
        uniq: "test".into(),
    };
    model.on_connect(info.clone());
    load_bank(&mut model, bank, blank_profile_bytes());
    model.on_ui(UiMsg::Edit(
        FieldId::KeyMap(Button::L4),
        Value::KeyMap(vec![KeyCode(11)]),
    ));
    model.on_device(DeviceEvent::Disconnected);
    model.on_connect(info);
    assert!(model.image(bank).is_none());
    assert!(!model.save_ready());
    assert!(model.on_ui(UiMsg::Save).is_empty());
    assert_eq!(model.staged_count(), 1);
    let mut fresh = blank_profile_bytes();
    fresh[32] = 37;
    load_bank(&mut model, bank, fresh.clone());
    assert!(model.save_ready());
    let commands = model.on_ui(UiMsg::Save);
    assert!(commands.iter().any(|command| matches!(command, Command::Save { base, image } if base.bytes() == fresh && image.bytes()[32] == 37)));
}

#[test]
fn refresh_during_save_survives_outside_the_edited_range() {
    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: "/dev/hidraw-test".into(),
        pid: 0x100B,
        name: "Cyclone 2".into(),
        uniq: "test".into(),
    });
    let bank = Bank::Profile(slot(1));
    load_bank(&mut model, bank, blank_profile_bytes());
    model.on_ui(UiMsg::Edit(
        FieldId::KeyMap(Button::L4),
        Value::KeyMap(vec![KeyCode(11)]),
    ));
    assert!(
        model
            .on_ui(UiMsg::Save)
            .iter()
            .any(|command| matches!(command, Command::Save { .. }))
    );
    model.on_device(DeviceEvent::Session(SessionEvent::ImageRefreshed {
        bank,
        offset: 32,
        bytes: vec![37],
    }));
    model.on_device(DeviceEvent::SaveProgress {
        bank,
        phase: SavePhase::Saved,
    });
    assert_eq!(model.image(bank).unwrap().bytes()[32], 37);
    assert_eq!(
        model.effective_value(bank, FieldId::KeyMap(Button::L4)),
        Some(Value::KeyMap(vec![KeyCode(11)]))
    );
}

#[test]
fn copy_profile_from_stages_source_fields_without_modifying_source() {
    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: "/dev/hidraw-test".into(),
        pid: 0x100B,
        name: "Cyclone 2".into(),
        uniq: "test".into(),
    });
    let p1 = Bank::Profile(slot(1));
    let p2 = Bank::Profile(slot(2));
    let p1_img = gamesir_proto::image::Image::new(p1, blank_profile_bytes()).unwrap();
    let p2_img = Profile::apply(
        &gamesir_proto::image::Image::new(p2, blank_profile_bytes()).unwrap(),
        &[
            (FieldId::KeyMap(Button::L4), Value::KeyMap(vec![KeyCode(9)])),
            (FieldId::Motor(Motor::LeftTrigger), Value::Motor(75)),
            (FieldId::StickRaw(Stick::Left), Value::Bool(true)),
        ],
    );
    load_bank(&mut model, p1, p1_img.bytes().to_vec());
    load_bank(&mut model, p2, p2_img.bytes().to_vec());

    model.on_ui(UiMsg::CopyProfileFrom(p2));
    assert_eq!(
        model.effective_value(p1, FieldId::KeyMap(Button::L4)),
        Some(Value::KeyMap(vec![KeyCode(9)]))
    );
    assert_eq!(
        model.effective_value(p1, FieldId::Motor(Motor::LeftTrigger)),
        Some(Value::Motor(75))
    );
    assert_eq!(
        model.effective_value(p1, FieldId::StickRaw(Stick::Left)),
        Some(Value::Bool(true))
    );
    assert!(!model.has_staged(p2));
}

#[test]
fn reset_triggers_and_vibration_scopes_are_independent() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    let img = Profile::apply(
        &gamesir_proto::image::Image::new(p1, blank_profile_bytes()).unwrap(),
        &[
            (FieldId::Motor(Motor::Left), Value::Motor(25)),
            (
                FieldId::HairTrigger(Trigger::Right),
                Value::HairTrigger(HairTrigger {
                    enabled: true,
                    mode: 1,
                    begin: 2,
                    end: 30,
                }),
            ),
        ],
    );
    load_bank(&mut model, p1, img.bytes().to_vec());

    model.on_ui(UiMsg::Reset(ResetScope::Triggers));
    assert!(matches!(
        model.effective_value(p1, FieldId::HairTrigger(Trigger::Right)),
        Some(Value::HairTrigger(h)) if !h.enabled
    ));
    // Vibration motor untouched by ResetScope::Triggers
    assert_eq!(
        model.effective_value(p1, FieldId::Motor(Motor::Left)),
        Some(Value::Motor(25))
    );

    model.on_ui(UiMsg::Reset(ResetScope::Vibration));
    assert_eq!(
        model.effective_value(p1, FieldId::Motor(Motor::Left)),
        Some(Value::Motor(75))
    );
}

#[test]
fn apply_profile_and_light_edits_stage_cleanly_and_clear_selected_button() {
    let mut model = AppModel::default();
    let p1 = Bank::Profile(slot(1));
    load_bank(&mut model, p1, blank_profile_bytes());
    load_bank(&mut model, Bank::Light, blank_light_bytes());

    model.on_ui(UiMsg::SelectButton(Button::L4));
    assert_eq!(model.selected_button(), Some(Button::L4));
    model.on_ui(UiMsg::ClearSelectedButton);
    assert_eq!(model.selected_button(), None);

    model.on_ui(UiMsg::ApplyProfileEdits(vec![
        (FieldId::KeyMap(Button::L4), Value::KeyMap(vec![KeyCode(9)])),
        (FieldId::Motor(Motor::RightTrigger), Value::Motor(75)),
    ]));
    assert_eq!(
        model.effective_value(p1, FieldId::KeyMap(Button::L4)),
        Some(Value::KeyMap(vec![KeyCode(9)]))
    );
    assert_eq!(
        model.effective_value(p1, FieldId::Motor(Motor::RightTrigger)),
        Some(Value::Motor(75))
    );

    model.on_ui(UiMsg::ApplyLightEdits(vec![
        (LightField::ActiveSlot, LightValue::Byte(3)),
        (LightField::StandbyTime, LightValue::Byte(10)),
    ]));
    assert_eq!(
        model.effective_light(LightField::ActiveSlot),
        Some(LightValue::Byte(3))
    );
    assert_eq!(
        model.effective_light(LightField::StandbyTime),
        Some(LightValue::Byte(10))
    );
}
