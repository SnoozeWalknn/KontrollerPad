use egui::{
    Vec2,
    accesskit::{Action, ActionData, ActionRequest, Role},
};
use egui_kittest::{Harness, kittest::Queryable};
use gamesir_hid::{DeviceEvent, PadInfo};
use gamesir_proto::{
    bank::{Bank, Slot},
    commands::Paddle,
    consts::PROFILE_LEN,
    profile::{Button, Extend, FieldId, Value},
    session::SessionEvent,
};
use kontrollerpad::{
    model::{AppModel, Page, UiMsg},
    pages, theme,
};
struct State {
    installed: bool,
    model: AppModel,
}
fn harness(page: Page) -> Harness<'static, State> {
    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: "/dev/hidraw-test".into(),
        pid: 0x100B,
        name: "Cyclone 2".into(),
        uniq: "test".into(),
    });
    let bank = Bank::Profile(Slot::new(1).unwrap());
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank,
        bytes: vec![0; PROFILE_LEN],
    }));
    model.on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(bank)));
    model.on_ui(UiMsg::SelectPage(page));
    model.on_ui(UiMsg::SelectButton(Button::L4));
    let mut h = Harness::builder()
        .with_size(Vec2::new(360.0, 2200.0))
        .build_state(
            |ctx, s: &mut State| {
                if !s.installed {
                    theme::install(ctx);
                    s.installed = true;
                    return;
                }
                let msgs = egui::CentralPanel::default()
                    .show(ctx, |ui| match s.model.current_page() {
                        Page::Settings => pages::settings::show(ui, &s.model),
                        _ => pages::buttons::show(ui, &s.model),
                    })
                    .inner;
                for message in msgs {
                    s.model.on_ui(message);
                }
            },
            State {
                installed: false,
                model,
            },
        );
    h.run_steps(3);
    h
}
#[test]
fn turbo_speed_can_be_edited_then_reset_without_renaming_the_profile() {
    let mut h = harness(Page::Buttons);
    h.get_by_role_and_label(Role::CheckBox, "Turbo").click();
    h.run_steps(3);
    let target = h.get_by_role_and_label(Role::Slider, "Turbo speed").id();
    h.input_mut()
        .events
        .push(egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::SetValue,
            target,
            data: Some(ActionData::NumericValue(19.0)),
        }));
    h.run_steps(3);
    let bank = h.state().model.active_bank();
    assert_eq!(
        h.state()
            .model
            .effective_value(bank, FieldId::KeyTurbo(Button::L4)),
        Some(Value::Turbo(19))
    );
    h.state_mut()
        .model
        .on_ui(UiMsg::Edit(FieldId::Name, Value::Name("Keep this".into())));
    h.state_mut().model.on_ui(UiMsg::SelectPage(Page::Settings));
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Reset mapping")
        .click();
    h.run_steps(3);
    assert_eq!(
        h.state()
            .model
            .effective_value(bank, FieldId::KeyTurbo(Button::L4)),
        Some(Value::Turbo(0))
    );
    assert_eq!(
        h.state().model.effective_value(bank, FieldId::Name),
        Some(Value::Name("Keep this".into()))
    );
}
#[test]
fn macro_press_and_loop_options_are_editable() {
    let mut h = harness(Page::Buttons);
    h.get_by_role_and_label(Role::Button, "Add step").click();
    h.run_steps(3);
    h.get_by_role_and_label(Role::CheckBox, "Press to trigger")
        .click();
    h.run_steps(3);
    h.get_by_role_and_label(Role::CheckBox, "Loop").click();
    h.run_steps(3);
    let m = &h.state().model;
    assert!(
        matches!(m.effective_value(m.active_bank(), FieldId::Macro(Paddle::L4)), Some(Value::Macro(mac)) if mac.press_to_trigger && mac.cycle && !mac.steps.is_empty())
    );
}
#[test]
fn swap_control_stages_both_official_extend_fields() {
    let mut h = harness(Page::Settings);
    h.get_by_role_and_label(Role::CheckBox, "Swap left stick and D-pad")
        .click();
    h.run_steps(3);
    let m = &h.state().model;
    assert_eq!(
        m.effective_value(m.active_bank(), FieldId::Extend(Extend::ShiftEnable)),
        Some(Value::Bool(true))
    );
    assert_eq!(
        m.effective_value(m.active_bank(), FieldId::Extend(Extend::ShiftValue)),
        Some(Value::Byte(1))
    );
}
#[test]
fn profile_name_editor_tracks_a_profile_switch_instead_of_reusing_the_old_buffer() {
    let mut h = harness(Page::Settings);
    h.get_by_role(Role::TextInput).type_text("First");
    h.run_steps(3);
    let first = h.state().model.active_bank();
    assert_eq!(
        h.state().model.effective_value(first, FieldId::Name),
        Some(Value::Name("First".into()))
    );
    let second = Bank::Profile(Slot::new(2).unwrap());
    let mut bytes = vec![0; PROFILE_LEN];
    bytes[..6].copy_from_slice(b"Second");
    h.state_mut()
        .model
        .on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
            bank: second,
            bytes,
        }));
    h.state_mut()
        .model
        .on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(second)));
    h.run_steps(3);
    h.get_by_role(Role::TextInput).type_text("2");
    h.run_steps(3);
    let Some(Value::Name(name)) = h.state().model.effective_value(second, FieldId::Name) else {
        panic!("name absent")
    };
    assert_eq!(name.replace('2', ""), "Second", "{name}");
    assert_eq!(
        h.state().model.effective_value(first, FieldId::Name),
        Some(Value::Name("First".into()))
    );
}

#[test]
fn macro_step_remove_fits_the_inspector_and_removes_the_step() {
    let mut h = harness(Page::Buttons);
    h.get_by_role_and_label(Role::Button, "Add step").click();
    h.run_steps(3);
    let remove = h.get_by_role_and_label(Role::Button, "Remove");
    assert!(remove.raw_bounds().unwrap().x1 <= 360.0);
    remove.click();
    h.run_steps(3);
    let m = &h.state().model;
    assert!(
        matches!(m.effective_value(m.active_bank(), FieldId::Macro(Paddle::L4)), Some(Value::Macro(mac)) if mac.steps.is_empty())
    );
}

#[test]
fn quick_mapping_includes_special_targets_and_multi_output_caps_at_three() {
    use gamesir_proto::profile::KeyCode;

    let mut h = harness(Page::Buttons);
    let bank = h.state().model.active_bank();
    for (label, code) in [
        ("Capture", KeyCode(16)),
        ("Mute", KeyCode(230)),
        ("Shift", KeyCode(231)),
    ] {
        h.get_by_role_and_label(Role::Button, label).click();
        h.run_steps(2);
        assert_eq!(
            h.state()
                .model
                .effective_value(bank, FieldId::KeyMap(Button::L4)),
            Some(Value::KeyMap(vec![code])),
            "quick mapping {label} must emit {code:?}"
        );
    }

    // Stage 3 simultaneous outputs across keyboard, mouse, and numpad families.
    let triple = vec![
        KeyCode::from_name("KB_W").unwrap(),
        KeyCode::from_name("MS_LEFT_CLICK").unwrap(),
        KeyCode::from_name("KB_NUM_1").unwrap(),
    ];
    h.state_mut().model.on_ui(UiMsg::Edit(
        FieldId::KeyMap(Button::L4),
        Value::KeyMap(triple.clone()),
    ));
    h.run_steps(2);
    assert_eq!(
        h.state()
            .model
            .effective_value(bank, FieldId::KeyMap(Button::L4)),
        Some(Value::KeyMap(triple))
    );
    assert!(
        h.query_by_label("Add output").is_none(),
        "Add output must hide once three outputs are mapped"
    );

    // Continuous trigger (toggle on press) stages KeyToggle(true).
    h.get_by_role_and_label(Role::CheckBox, "Toggle on press")
        .click();
    h.run_steps(2);
    assert_eq!(
        h.state()
            .model
            .effective_value(bank, FieldId::KeyToggle(Button::L4)),
        Some(Value::Bool(true))
    );
}

#[test]
fn visual_mapping_modal_opens_switches_tabs_picks_mouse_and_closes() {
    use gamesir_proto::profile::KeyCode;
    use kontrollerpad::shell;

    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: "/dev/hidraw-test".into(),
        pid: 0x100B,
        name: "Cyclone 2".into(),
        uniq: "test".into(),
    });
    let bank = Bank::Profile(Slot::new(1).unwrap());
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank,
        bytes: vec![0; PROFILE_LEN],
    }));
    model.on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(bank)));
    model.on_ui(UiMsg::SelectPage(Page::Buttons));
    model.on_ui(UiMsg::SelectButton(Button::R4));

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
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Mouse").click();
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Right Mouse Button")
        .click();
    h.run_steps(2);
    assert_eq!(
        h.state()
            .model
            .effective_value(bank, FieldId::KeyMap(Button::R4)),
        Some(Value::KeyMap(vec![KeyCode(202)]))
    );
    h.get_by_role_and_label(Role::Button, "Done").click();
    h.run_steps(2);
    assert!(h.query_by_label("Right Mouse Button").is_none());
}
