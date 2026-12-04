use egui::{Vec2, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use gamesir_hid::{Command, DeviceEvent, PadInfo};
use gamesir_proto::{
    bank::{Bank, Slot},
    consts::{LIGHT_LEN, PROFILE_LEN},
    light::{LightField, LightValue, Zone},
    session::SessionEvent,
};
use kontrollerpad::{
    model::{AppModel, Page},
    pages::lights,
    theme,
};

struct State {
    installed: bool,
    model: AppModel,
    commands: Vec<Command>,
}
fn harness(count: u8) -> Harness<'static, State> {
    let bank = Bank::Profile(Slot::new(1).unwrap());
    let mut model = AppModel::default();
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
    let mut bytes = vec![0; LIGHT_LEN];
    bytes[1] = count;
    bytes[4] = 88;
    bytes[5..8].copy_from_slice(&[200, 40, 10]);
    bytes[1 + 124] = 1;
    bytes[5 + 124..8 + 124].copy_from_slice(&[2, 3, 4]);
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank: Bank::Light,
        bytes,
    }));
    model.on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(bank)));
    model.on_ui(kontrollerpad::model::UiMsg::SelectPage(Page::Lights));
    let mut h = Harness::builder()
        .with_size(Vec2::new(360.0, 2200.0))
        .build_state(
            |ctx, s: &mut State| {
                if !s.installed {
                    theme::install(ctx);
                    s.installed = true;
                    return;
                }
                let messages = egui::CentralPanel::default()
                    .show(ctx, |ui| lights::show(ui, &s.model))
                    .inner;
                for message in messages {
                    s.commands.extend(s.model.on_ui(message));
                }
            },
            State {
                installed: false,
                model,
                commands: Vec::new(),
            },
        );
    h.run_steps(3);
    h
}
#[test]
fn preview_uses_selected_frame_plus_one_without_staging_a_write() {
    let mut h = harness(2);
    h.get_by_role_and_label(Role::Button, "Left grip, frame 2")
        .click();
    h.run_steps(3);
    assert!(
        h.state()
            .commands
            .contains(&Command::SetLightStatus { on: true, frame: 2 })
    );
    h.get_by_role_and_label(Role::CheckBox, "Play animation")
        .click();
    h.run_steps(3);
    assert!(h.state().commands.contains(&Command::SetLightStatus {
        on: false,
        frame: 2
    }));
    assert_eq!(h.state().model.staged_count(), 0);
    assert!(h.query_by_label("Left grip, frame 3").is_none());
}
#[test]
fn pulse_preset_blackens_unused_frames_and_leaves_other_animations_unchanged() {
    let mut h = harness(8);
    h.get_by_role_and_label(Role::Button, "Pulse").click();
    h.run_steps(3);
    let model = &h.state().model;
    assert_eq!(
        model.effective_light(LightField::Kind(0)),
        Some(LightValue::Byte(2))
    );
    assert_eq!(
        model.effective_light(LightField::Speed(0)),
        Some(LightValue::Byte(5))
    );
    assert_eq!(
        model.effective_light(LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::LeftGrip
        }),
        Some(LightValue::Rgb([128, 0, 255]))
    );
    for frame in 2..8 {
        for zone in Zone::ALL {
            assert_eq!(
                model.effective_light(LightField::Frame {
                    slot: 0,
                    frame,
                    zone
                }),
                Some(LightValue::Rgb([0; 3]))
            );
        }
    }
    assert_eq!(
        model.effective_light(LightField::Frame {
            slot: 1,
            frame: 0,
            zone: Zone::LeftGrip
        }),
        Some(LightValue::Rgb([2, 3, 4]))
    );
    assert!(h.query_by_label("Left grip, frame 3").is_none());
}
#[test]
fn copying_an_animation_copies_the_header_and_frames_to_the_selected_slot() {
    let mut h = harness(2);
    h.get_by_role_and_label(Role::Button, "To 2").click();
    h.run_steps(3);
    let m = &h.state().model;
    assert_eq!(
        m.effective_light(LightField::ActiveSlot),
        Some(LightValue::Byte(1))
    );
    assert_eq!(
        m.effective_light(LightField::Kind(1)),
        Some(LightValue::Byte(2))
    );
    assert_eq!(
        m.effective_light(LightField::Brightness(1)),
        Some(LightValue::Byte(88))
    );
    assert_eq!(
        m.effective_light(LightField::Frame {
            slot: 1,
            frame: 0,
            zone: Zone::LeftGrip
        }),
        Some(LightValue::Rgb([200, 40, 10]))
    );
}
#[test]
fn animation_speed_uses_its_full_zero_to_twenty_track() {
    let mut h = harness(2);
    let bounds = h
        .get_by_role_and_label(Role::Slider, "Animation speed")
        .raw_bounds()
        .unwrap();
    let pos = egui::Pos2::new(
        ((bounds.x0 + bounds.x1) / 2.0) as f32,
        ((bounds.y0 + bounds.y1) / 2.0) as f32,
    );
    h.input_mut().events.extend([
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    h.step();
    h.input_mut().events.push(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(3);
    assert_eq!(
        h.state().model.effective_light(LightField::Speed(0)),
        Some(LightValue::Byte(10))
    );
}

#[test]
fn playback_control_is_only_offered_for_animated_lighting() {
    let mut h = harness(1);
    assert!(h.query_by_label("Play animation").is_none());
    h.get_by_role_and_label(Role::Button, "Animated").click();
    h.run_steps(3);
    h.get_by_role_and_label(Role::CheckBox, "Play animation");
}

#[test]
fn only_four_persistent_slots_and_four_physical_zones_are_offered() {
    let mut h = harness(2);
    for slot in ["1", "2", "3", "4"] {
        assert!(h.query_by_role_and_label(Role::Button, slot).is_some());
    }
    assert!(h.query_by_role_and_label(Role::Button, "5").is_none());
    assert!(h.query_by_role_and_label(Role::Button, "To 5").is_none());
    assert!(h.query_by_label("Unused zone").is_none());

    // RGB3 (Zone::Profile) is physically Home button; RGB4 (Zone::Home) is physically Bottom light.
    h.get_by_role_and_label(Role::Button, "Home button, frame 1")
        .click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "White").click();
    h.run_steps(2);
    assert_eq!(
        h.state().model.effective_light(LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::Profile,
        }),
        Some(LightValue::Rgb([255, 255, 255]))
    );

    h.get_by_role_and_label(Role::Button, "Bottom light, frame 1")
        .click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Off").click();
    h.run_steps(2);
    assert_eq!(
        h.state().model.effective_light(LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::Home,
        }),
        Some(LightValue::Rgb([0, 0, 0]))
    );
}

#[test]
fn solid_mode_supports_per_zone_and_custom_colors() {
    let mut h = harness(1);
    // Default "All zones" in Solid mode: clicking White paints all 4 physical zones, not Unused.
    h.get_by_role_and_label(Role::Button, "White").click();
    h.run_steps(2);
    for zone in [Zone::LeftGrip, Zone::Profile, Zone::RightGrip, Zone::Home] {
        assert_eq!(
            h.state().model.effective_light(LightField::Frame {
                slot: 0,
                frame: 0,
                zone,
            }),
            Some(LightValue::Rgb([255, 255, 255]))
        );
    }
    assert_eq!(
        h.state().model.effective_light(LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::Unused,
        }),
        Some(LightValue::Rgb([0, 0, 0]))
    );

    // Picking a single physical zone in Solid mode edits only that zone.
    h.get_by_role_and_label(Role::Button, "Home button").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Off").click();
    h.run_steps(2);
    assert_eq!(
        h.state().model.effective_light(LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::Profile,
        }),
        Some(LightValue::Rgb([0, 0, 0]))
    );
    assert_eq!(
        h.state().model.effective_light(LightField::Frame {
            slot: 0,
            frame: 0,
            zone: Zone::LeftGrip,
        }),
        Some(LightValue::Rgb([255, 255, 255]))
    );
}

#[test]
fn switching_to_solid_resumes_paused_animation_preview() {
    let mut h = harness(2);
    h.get_by_role_and_label(Role::CheckBox, "Play animation")
        .click();
    h.run_steps(2);
    assert!(h.state().commands.contains(&Command::SetLightStatus {
        on: false,
        frame: 1
    }));
    h.state_mut().commands.clear();
    h.get_by_role_and_label(Role::Button, "Solid").click();
    h.run_steps(2);
    assert!(
        h.state()
            .commands
            .contains(&Command::SetLightStatus { on: true, frame: 1 }),
        "switching to Solid while paused must resume playback so firmware applies edits"
    );
}

#[test]
fn clicking_light_slot_saves_immediately_when_clean_and_stages_when_dirty() {
    let mut h = harness(1);
    h.state_mut().commands.clear();
    h.get_by_role_and_label(Role::Button, "2").click();
    h.run_steps(2);
    assert!(
        h.state().commands.iter().any(|c| matches!(
            c,
            Command::Save { image, .. } if image.bank() == Bank::Light && image.bytes()[0] == 1
        )),
        "clean LED slot switch should immediately write byte 0 to the pad: {:?}",
        h.state().commands
    );

    // Complete that save, then stage a color edit on slot 2 and switch to slot 3:
    // with pending color edits, switching slots stages ActiveSlot instead of saving prematurely.
    h.state_mut().model.on_device(DeviceEvent::SaveProgress {
        bank: Bank::Light,
        phase: gamesir_hid::SavePhase::Saved,
    });
    h.state_mut().commands.clear();
    h.get_by_role_and_label(Role::Button, "White").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "3").click();
    h.run_steps(2);
    assert!(
        !h.state()
            .commands
            .iter()
            .any(|c| matches!(c, Command::Save { .. })),
        "switching slots with unsaved color edits must not silently save them"
    );
    assert_eq!(
        h.state().model.effective_light(LightField::ActiveSlot),
        Some(LightValue::Byte(2))
    );
}

#[test]
fn switching_solid_to_animated_seeds_blank_frame_one_from_frame_zero() {
    let mut h = harness(1);
    h.get_by_role_and_label(Role::Button, "Animated").click();
    h.run_steps(2);
    assert_eq!(
        h.state().model.effective_light(LightField::Kind(0)),
        Some(LightValue::Byte(2))
    );
    assert_eq!(
        h.state().model.effective_light(LightField::Frame {
            slot: 0,
            frame: 1,
            zone: Zone::LeftGrip,
        }),
        Some(LightValue::Rgb([200, 40, 10]))
    );
}
