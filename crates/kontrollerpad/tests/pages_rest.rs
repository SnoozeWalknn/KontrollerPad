use std::path::PathBuf;
use std::time::Duration;

use egui::accesskit::Role;
use egui::{Pos2, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use gamesir_hid::{BackupDir, Command, DeviceEvent, PadInfo};
use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::consts::{LIGHT_LEN, PROFILE_LEN, REPORT_LEN, REPORT_STATE};
use gamesir_proto::profile::{Extend, FieldId, KeyCode, MotionKind, Value};
use gamesir_proto::session::SessionEvent;
use kontrollerpad::model::{AppModel, Page, UiMsg};
use kontrollerpad::shell;
use kontrollerpad::theme;

fn key_report() -> Vec<u8> {
    let mut r = vec![0u8; REPORT_LEN];
    r[0] = REPORT_STATE;
    r[1..5].fill(128);
    r[5] = 0x08;
    r[36] = 80;
    r
}

fn connected_model(profile: Vec<u8>) -> AppModel {
    let slot = Bank::Profile(Slot::new(1).unwrap());
    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: PathBuf::from("/dev/hidraw-test"),
        pid: 0x100B,
        name: "GameSir-Cyclone 2".into(),
        uniq: "test".into(),
    });
    let load = |model: &mut AppModel, bank, bytes| {
        model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
            bank,
            bytes,
        }));
    };
    load(&mut model, slot, profile);
    let mut light = vec![0u8; LIGHT_LEN];
    light[1] = gamesir_proto::light::SOLID_KIND;
    load(&mut model, Bank::Light, light);
    model.on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(slot)));
    model.on_device(DeviceEvent::Session(SessionEvent::KeyState(key_report())));
    model
}

struct State {
    installed: bool,
    model: AppModel,
    cmds: Vec<Command>,
}

/// The real shell, with every message fed back into the model and its commands recorded.
fn harness(model: AppModel, page: Page) -> Harness<'static, State> {
    let mut model = model;
    model.on_ui(UiMsg::SelectPage(page));
    let mut h = Harness::builder()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_state(
            |ctx, s: &mut State| {
                if !s.installed {
                    theme::install(ctx);
                    s.installed = true;
                    return;
                }
                for msg in shell::show(ctx, &s.model) {
                    let cmds = s.model.on_ui(msg);
                    s.cmds.extend(cmds);
                }
            },
            State {
                installed: false,
                model,
                cmds: Vec::new(),
            },
        );
    h.step();
    h.run_steps(2);
    h
}

fn pointer(h: &mut Harness<'static, State>, ev: egui::Event) {
    h.input_mut().events.push(ev);
    h.step();
}

fn press(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn solid_hue_drag_changes_ambient_and_stages_four_zones() {
    let mut h = harness(connected_model(vec![0u8; PROFILE_LEN]), Page::Lights);
    let ring = h
        .get_by_role_and_label(Role::Slider, "Hue")
        .raw_bounds()
        .unwrap();
    let c = Pos2::new(
        ((ring.x0 + ring.x1) / 2.0) as f32,
        ((ring.y0 + ring.y1) / 2.0) as f32,
    );
    // Hue 0 sits at the top and runs clockwise, as in the mockup.
    let at = |hue: f32| {
        let a = (hue - 90.0).to_radians();
        c + Vec2::new(a.cos(), a.sin()) * 110.0
    };
    pointer(&mut h, egui::Event::PointerMoved(at(50.0)));
    pointer(&mut h, press(at(50.0), true));
    for hue in [90.0, 150.0, 210.0, 250.0, 272.0] {
        pointer(&mut h, egui::Event::PointerMoved(at(hue)));
    }
    pointer(&mut h, press(at(272.0), false));
    h.run_steps(2);

    // The mockup's violet: hsl(272 92% 62%).
    let want = [164u8, 69, 247];
    let got = h.state().model.light_rgb();
    for (g, w) in got.iter().zip(want) {
        assert!(g.abs_diff(w) <= 3, "ambient {got:?}, want ≈ {want:?}");
    }
    assert!(h.get_by_label("#A445F7").raw_bounds().is_some());
    assert_eq!(
        h.state().model.staged_count(),
        4,
        "one solid edit stages exactly the four visible zones"
    );
}

#[test]
fn vibration_shows_unsnapped_value() {
    let mut profile = vec![0u8; PROFILE_LEN];
    profile[32] = 37; // left grip motor
    let h = harness(connected_model(profile), Page::Vibration);
    h.get_by_label("37%");
    assert!(h.state().model.staged().is_empty());
}

#[test]
fn vibration_test_is_sent_at_once_for_one_second() {
    let mut h = harness(connected_model(vec![0u8; PROFILE_LEN]), Page::Vibration);
    h.get_by_role_and_label(Role::Button, "Test vibration")
        .click();
    h.run_steps(2);
    let s = h.state();
    assert!(s.model.staged().is_empty());
    assert!(s.cmds.iter().any(|c| matches!(
        c,
        Command::Vibrate { duration, .. } if *duration == Duration::from_millis(1000)
    )));
}

#[test]
fn animation_preview_is_sent_at_once_with_one_based_frame() {
    let mut model = connected_model(vec![0u8; PROFILE_LEN]);
    let mut bytes = vec![0; LIGHT_LEN];
    bytes[1] = 2;
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank: Bank::Light,
        bytes,
    }));
    let mut h = harness(model, Page::Lights);
    h.get_by_role_and_label(Role::CheckBox, "Play animation")
        .click();
    h.run_steps(2);
    let s = h.state();
    assert!(s.model.staged().is_empty());
    assert!(s.cmds.contains(&Command::SetLightStatus {
        on: false,
        frame: 1
    }));
}

#[test]
fn settings_shows_holder_warning() {
    let mut model = connected_model(vec![0u8; PROFILE_LEN]);
    model.on_device(DeviceEvent::Holders(vec![(4242, "lumen".into())]));
    let h = harness(model, Page::Settings);
    h.get_by_label("lumen is also using the controller. Close it before saving lights.");
}

#[test]
fn settings_shows_both_firmware_versions() {
    let mut model = connected_model(vec![0u8; PROFILE_LEN]);
    model.on_device(DeviceEvent::Session(SessionEvent::Firmware {
        device: "3.5.2".into(),
        dongle: "1.2.1".into(),
    }));
    let h = harness(model, Page::Settings);
    h.get_by_label("3.5.2");
    h.get_by_label("1.2.1");
}

#[test]
fn settings_restore_sends_the_backup() {
    let root =
        std::env::temp_dir().join(format!("kontrollerpad-pages-rest-{}", std::process::id()));
    let session = root.join("1764720000");
    std::fs::create_dir_all(&session).unwrap();
    let file = session.join("bank-1.bin");
    std::fs::write(&file, vec![0u8; PROFILE_LEN]).unwrap();

    let mut model = connected_model(vec![0u8; PROFILE_LEN]);
    model.set_backup_dir(BackupDir::at(root.join("1764720999")));
    let mut h = harness(model, Page::Settings);
    h.get_by_role_and_label(Role::Button, "Restore Profile 1")
        .click();
    h.run_steps(2);
    let sent = h.state().cmds.contains(&Command::Restore(file.clone()));
    std::fs::remove_dir_all(&root).unwrap();
    assert!(sent);
}

fn effective(h: &Harness<'static, State>, field: FieldId) -> Option<Value> {
    let m = &h.state().model;
    m.effective_value(m.active_bank(), field)
}

#[test]
fn settings_offers_the_c2_report_rates() {
    let mut h = harness(connected_model(vec![0u8; PROFILE_LEN]), Page::Settings);
    assert!(h.query_by_label("4000 Hz").is_none());
    assert!(h.query_by_label("8000 Hz").is_none());
    h.get_by_role_and_label(Role::Button, "500 Hz").click();
    h.run_steps(2);
    assert_eq!(
        effective(&h, FieldId::Extend(Extend::ReportRate)),
        Some(Value::Byte(1))
    );
}

#[test]
fn motion_activation_turns_the_other_mode_off() {
    let mut model = connected_model(vec![0u8; PROFILE_LEN]);
    let tilt = FieldId::MotionActivation(MotionKind::Tilt);
    model.on_ui(UiMsg::Edit(tilt, Value::Byte(2)));
    let mut h = harness(model, Page::Motion);
    h.get_by_role_and_label(Role::Button, "Hold").click();
    h.run_steps(2);
    let aim = FieldId::MotionActivation(MotionKind::Aim);
    assert_eq!(effective(&h, aim), Some(Value::Byte(1)));
    assert_eq!(effective(&h, tilt), Some(Value::Byte(0)));
}

#[test]
fn motion_key_row_offers_b_and_hides_for_always() {
    let mut model = connected_model(vec![0u8; PROFILE_LEN]);
    let aim = FieldId::MotionActivation(MotionKind::Aim);
    model.on_ui(UiMsg::Edit(aim, Value::Byte(1)));
    let mut h = harness(model, Page::Motion);
    h.get_by_role_and_label(Role::Button, "B").click();
    h.run_steps(2);
    assert_eq!(
        effective(&h, FieldId::MotionKey(MotionKind::Aim)),
        Some(Value::Key(KeyCode::from_name("CIR").unwrap()))
    );
    h.get_by_role_and_label(Role::Button, "Always").click();
    h.run_steps(2);
    assert!(h.query_by_label("Held or toggled with").is_none());
    assert!(h.query_by_label("Both").is_some(), "Aim keeps Combine");
}

#[test]
fn tilt_axis_has_no_combine() {
    let mut h = harness(connected_model(vec![0u8; PROFILE_LEN]), Page::Motion);
    h.get_by_role_and_label(Role::Button, "Tilt").click();
    h.run_steps(2);
    assert!(h.query_by_label("Roll").is_some());
    assert!(h.query_by_label("Both").is_none());
}

#[test]
fn stored_tilt_combine_is_visible_but_not_offered_as_a_new_choice() {
    let mut model = connected_model(vec![0u8; PROFILE_LEN]);
    let field = FieldId::MotionOrientation(MotionKind::Tilt);
    model.on_ui(UiMsg::Edit(field, Value::Byte(2)));
    let mut h = harness(model, Page::Motion);
    h.get_by_role_and_label(Role::Button, "Tilt").click();
    h.run_steps(3);
    assert!(
        h.get_by_role_and_label(Role::Button, "Both (stored)")
            .is_disabled()
    );
    h.get_by_role_and_label(Role::Button, "Yaw").click();
    h.run_steps(3);
    assert_eq!(effective(&h, field), Some(Value::Byte(0)));
    assert!(h.query_by_label("Both (stored)").is_none());
}
