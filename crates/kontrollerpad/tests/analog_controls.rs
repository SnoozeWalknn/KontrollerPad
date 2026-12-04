use egui::{
    Vec2,
    accesskit::{Action, ActionData, ActionRequest, Role},
};
use egui_kittest::{Harness, kittest::Queryable};
use gamesir_hid::{DeviceEvent, PadInfo};
use gamesir_proto::{
    bank::{Bank, Slot},
    consts::PROFILE_LEN,
    key_state::KeyState,
    profile::{Analog, FieldId, Stick, Trigger, Value},
    session::SessionEvent,
};
use kontrollerpad::{
    model::{AppModel, Page, UiMsg},
    pad_art::{PadVisual, Part},
    pages, theme,
};

struct State {
    installed: bool,
    model: AppModel,
}
fn model(page: Page) -> AppModel {
    let mut model = AppModel::default();
    let bank = Bank::Profile(Slot::new(1).unwrap());
    model.on_connect(PadInfo {
        devnode: "/dev/hidraw-test".into(),
        pid: 0x100B,
        name: "Cyclone 2".into(),
        uniq: "test".into(),
    });
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank,
        bytes: vec![0; PROFILE_LEN],
    }));
    model.on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(bank)));
    model.on_ui(UiMsg::SelectPage(page));
    model
}
fn harness(page: Page) -> Harness<'static, State> {
    let mut h = Harness::builder()
        .with_size(Vec2::new(360.0, 1600.0))
        .build_state(
            |ctx, state: &mut State| {
                if !state.installed {
                    theme::install(ctx);
                    state.installed = true;
                    return;
                }
                let msgs = egui::CentralPanel::default()
                    .show(ctx, |ui| match state.model.current_page() {
                        Page::Sticks => pages::sticks::show(ui, &state.model),
                        Page::Triggers => pages::triggers::show(ui, &state.model),
                        _ => unreachable!(),
                    })
                    .inner;
                for msg in msgs {
                    state.model.on_ui(msg);
                }
            },
            State {
                installed: false,
                model: model(page),
            },
        );
    h.run_steps(2);
    h
}
fn set_slider(h: &mut Harness<'static, State>, name: &str, value: f64) {
    let target = h.get_by_role_and_label(Role::Slider, name).id();
    h.input_mut()
        .events
        .push(egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::SetValue,
            target,
            data: Some(ActionData::NumericValue(value)),
        }));
    h.run_steps(3);
}
#[test]
fn right_stick_selection_highlights_the_right_stick() {
    let mut h = harness(Page::Sticks);
    h.get_by_role_and_label(Role::Button, "Right").click();
    h.run_steps(3);
    assert_eq!(h.state().model.selected_stick(), Stick::Right);
    assert_eq!(
        PadVisual::from_model(&h.state().model).selected,
        Some(Part::Rs)
    );
    assert_eq!(h.state().model.staged_count(), 0);
}
#[test]
fn raw_stick_switch_stages_only_raw_input() {
    let mut h = harness(Page::Sticks);
    let Some(Value::Bool(before)) = h.state().model.effective_value(
        h.state().model.active_bank(),
        FieldId::StickRaw(Stick::Left),
    ) else {
        panic!("raw input absent")
    };
    h.get_by_role_and_label(Role::CheckBox, "Raw stick input")
        .click();
    h.run_steps(3);
    let m = &h.state().model;
    assert_eq!(
        m.effective_value(m.active_bank(), FieldId::StickRaw(Stick::Left)),
        Some(Value::Bool(!before))
    );
    assert_eq!(m.staged_count(), 1);
}
#[test]
fn choosing_custom_curve_does_not_requantize_points() {
    let mut h = harness(Page::Sticks);
    let f = FieldId::Curve(Analog::Stick(Stick::Left));
    let Some(Value::Curve(before)) = h
        .state()
        .model
        .effective_value(h.state().model.active_bank(), f)
    else {
        panic!("curve absent")
    };
    h.get_by_role_and_label(Role::Button, "Custom").click();
    h.run_steps(3);
    let Some(Value::Curve(after)) = h
        .state()
        .model
        .effective_value(h.state().model.active_bank(), f)
    else {
        panic!("curve absent")
    };
    assert_eq!(after.kind, 3);
    assert_eq!(after.points, before.points);
    assert_eq!(h.state().model.staged_count(), 1);
}
#[test]
fn stick_keys_and_mouse_outputs_are_editable() {
    let mut h = harness(Page::Sticks);
    h.get_by_role_and_label(Role::Button, "Keys").click();
    h.run_steps(3);
    let f = FieldId::StickOutput(Stick::Left);
    assert!(
        matches!(h.state().model.effective_value(h.state().model.active_bank(), f), Some(Value::Output(o)) if o.kind == 3)
    );
    h.get_by_role_and_label(Role::Button, "Mouse").click();
    h.run_steps(3);
    set_slider(&mut h, "Mouse sensitivity", 37.0);
    assert!(
        matches!(h.state().model.effective_value(h.state().model.active_bank(), f), Some(Value::Output(o)) if o.kind == 4 && o.mouse_dpi == 37)
    );
    assert_eq!(h.state().model.staged_count(), 1);
}
#[test]
fn maximum_stick_output_is_editable_without_other_fields() {
    let mut h = harness(Page::Sticks);
    set_slider(&mut h, "Maximum output", 80.0);
    let m = &h.state().model;
    assert!(
        matches!(m.effective_value(m.active_bank(), FieldId::Deadzone(Analog::Stick(Stick::Left))), Some(Value::Deadzone(d)) if d.anti_end == 80)
    );
    assert_eq!(m.staged_count(), 1);
}
#[test]
fn trigger_hair_mode_can_be_changed_to_fixed() {
    let mut h = harness(Page::Triggers);
    h.get_by_role_and_label(Role::CheckBox, "Hair trigger")
        .click();
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Fixed").click();
    h.run_steps(3);
    let m = &h.state().model;
    assert!(
        matches!(m.effective_value(m.active_bank(), FieldId::HairTrigger(Trigger::Left)), Some(Value::HairTrigger(h)) if h.enabled && h.mode == 2)
    );
    assert_eq!(m.staged_count(), 1);
}
#[test]
fn recorded_up_then_right_points_up_then_right_on_screen() {
    let frames: Vec<_> = include_bytes!("../../gamesir-proto/tests/fixtures/pad/keys.bin")
        .chunks_exact(64)
        .collect();
    let up = frames
        .iter()
        .position(|frame| {
            let s = KeyState::parse(frame).unwrap();
            s.left_stick.1 < -100 && s.left_stick.0.abs() < 10
        })
        .expect("recorded left-stick up");
    let right = frames
        .iter()
        .enumerate()
        .skip(up + 1)
        .find(|(_, frame)| {
            let s = KeyState::parse(frame).unwrap();
            s.left_stick.0 > 100 && s.left_stick.1.abs() < 10
        })
        .map(|(i, _)| i)
        .expect("recorded right after up");
    let s = KeyState::parse(frames[up]).unwrap();
    assert!(pages::sticks::live_point(s.left_stick.0, s.left_stick.1).y < -0.9);
    let mut m = model(Page::Sticks);
    m.on_device(DeviceEvent::Session(SessionEvent::KeyState(
        frames[up].to_vec(),
    )));
    assert!(PadVisual::from_model(&m).ls_offset.y < -0.9);
    let s = KeyState::parse(frames[right]).unwrap();
    assert!(pages::sticks::live_point(s.left_stick.0, s.left_stick.1).x > 0.9);
}
