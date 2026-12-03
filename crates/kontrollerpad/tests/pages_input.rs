use std::path::PathBuf;

use egui::accesskit::{Action, ActionData, ActionRequest, Role};
use egui::{Pos2, Rect, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kontrollerpad::model::{AppModel, Page, UiMsg};
use kontrollerpad::pad_art::{self, Part};
use kontrollerpad::pages;
use kontrollerpad::shell;
use kontrollerpad::theme;
use gamesir_hid::{DeviceEvent, PadInfo};
use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::commands::Paddle;
use gamesir_proto::consts::{PROFILE_LEN, REPORT_LEN, REPORT_STATE};
use gamesir_proto::profile::{Button, KeyCode, MAX_STEPS, Macro, MacroStep};
use gamesir_proto::profile::{FieldId, Value};
use gamesir_proto::session::SessionEvent;

fn key_report(l4: bool) -> Vec<u8> {
    let mut r = vec![0u8; REPORT_LEN];
    r[0] = REPORT_STATE;
    r[1..5].fill(128);
    r[5] = 0x08;
    r[36] = 80;
    if l4 {
        r[60] |= 1 << 3;
    }
    r
}

fn connected_model() -> AppModel {
    let slot = Bank::Profile(Slot::new(1).unwrap());
    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: PathBuf::from("/dev/hidraw-test"),
        pid: 0x100B,
        name: "GameSir-Cyclone 2".into(),
        uniq: "test".into(),
    });
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank: slot,
        bytes: vec![0u8; PROFILE_LEN],
    }));
    model.on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(slot)));
    model.on_device(DeviceEvent::Session(SessionEvent::KeyState(key_report(
        false,
    ))));
    model
}

struct State {
    installed: bool,
    model: AppModel,
}

/// The real shell, with every message fed back into the model as the app does.
fn harness(model: AppModel) -> Harness<'static, State> {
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
                    s.model.on_ui(msg);
                }
            },
            State {
                installed: false,
                model,
            },
        );
    h.step();
    h
}

fn press_l4(h: &mut Harness<'static, State>) {
    let ev = |l4| DeviceEvent::Session(SessionEvent::KeyState(key_report(l4)));
    h.state_mut().model.on_device(ev(true));
    h.state_mut().model.on_device(ev(false));
    h.run_steps(3);
}

#[test]
fn idle_buttons_page_asks_for_a_press() {
    let h = harness(connected_model());
    h.get_by_label(
        "Press any button on your controller to change what it does. You can also click it in the picture.",
    );
    h.get_by_label("Waiting for a press");
}

#[test]
fn press_l4_opens_back_l4() {
    let mut h = harness(connected_model());
    press_l4(&mut h);
    h.get_by_label("Back L4");
    h.get_by_label("Left rear paddle. Choose what it sends when pressed.");
    h.get_by_label("Turbo");
    h.get_by_label("Toggle on press");
    h.get_by_role_and_label(Role::Button, "Record");
}

#[test]
fn pick_a_stages_change() {
    let mut h = harness(connected_model());
    press_l4(&mut h);
    assert_eq!(
        h.get_all_by_label("sends nothing").count(),
        2,
        "L4 and R4 leaders"
    );
    h.get_by_role_and_label(Role::Button, "A").click();
    h.run_steps(3);
    h.get_by_label("1 change");
    h.get_by_label("sends A");
    let staged = h.state().model.staged();
    assert_eq!(
        staged.len(),
        1,
        "only the edited field is staged: {staged:?}"
    );
}

#[test]
fn turbo_switch_stages_only_turbo() {
    let mut h = harness(connected_model());
    press_l4(&mut h);
    h.get_by_role_and_label(Role::CheckBox, "Turbo").click();
    h.run_steps(3);
    let bank = h.state().model.active_bank();
    assert_eq!(h.state().model.staged().len(), 1);
    assert!(matches!(
        h.state().model.effective_value(bank, FieldId::KeyTurbo(Button::L4)),
        Some(Value::Turbo(n)) if n > 0
    ));
}

#[test]
fn add_step_disabled_at_macro_limit() {
    let mut model = connected_model();
    let step = MacroStep {
        key: KeyCode(9),
        hold: 50,
        delay: 50,
    };
    model.on_ui(UiMsg::Edit(
        FieldId::Macro(Paddle::L4),
        Value::Macro(Macro {
            steps: vec![step; MAX_STEPS],
            ..Macro::default()
        }),
    ));
    let mut h = harness(model);
    press_l4(&mut h);
    assert!(
        h.get_by_role_and_label(Role::Button, "Add step")
            .is_disabled()
    );
}

#[test]
fn deadzone_drag_updates_label() {
    let mut model = connected_model();
    model.on_ui(UiMsg::SelectPage(Page::Sticks));
    let mut h = harness(model);
    let target = h.get_by_role_and_label(Role::Slider, "Inner deadzone").id();
    h.input_mut()
        .events
        .push(egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::SetValue,
            target,
            data: Some(ActionData::NumericValue(14.0)),
        }));
    h.run_steps(3);
    // The tray chip also reads "14%"; the slider's own value label sits in the inspector.
    let in_inspector = h
        .get_all_by_label("14%")
        .filter(|n| n.raw_bounds().is_some_and(|b| b.x0 >= 900.0))
        .count();
    assert_eq!(in_inspector, 1);
    assert_eq!(h.state().model.staged().len(), 1);
}

#[test]
fn dpad_click_picks_quadrant() {
    let art = pad_art::shared();
    let available = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 610.0));
    let b = art
        .part_screen_bounds(available, Part::Dpad)
        .expect("dpad bounds");
    let c = b.center();
    let dx = b.width() * 0.35;
    let dy = b.height() * 0.35;
    assert_eq!(pages::dpad_button(b, c - Vec2::new(0.0, dy)), Button::Up);
    assert_eq!(pages::dpad_button(b, c + Vec2::new(0.0, dy)), Button::Down);
    assert_eq!(pages::dpad_button(b, c - Vec2::new(dx, 0.0)), Button::Left);
    assert_eq!(pages::dpad_button(b, c + Vec2::new(dx, 0.0)), Button::Right);
}

#[test]
fn full_deflection_reaches_ring_and_is_not_dim() {
    use kontrollerpad::pages::sticks;
    use gamesir_proto::profile::Deadzone;
    let dz = Deadzone {
        begin: 14,
        end: 100,
        anti_begin: 0,
        anti_end: 100,
    };
    let right = sticks::live_point(127, 0);
    assert!(
        (right.length() - 1.0).abs() < 1e-3,
        "full deflection at ring edge: {right:?}"
    );
    assert!(!sticks::is_dim(right, &dz));
    let left = sticks::live_point(-128, 0);
    assert!((left.x + 1.0).abs() < 1e-3);
    assert!(
        sticks::is_dim(sticks::live_point(5, 5), &dz),
        "centre drift stays dim"
    );
}
