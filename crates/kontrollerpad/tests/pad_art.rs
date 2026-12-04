use std::path::PathBuf;

use egui::{Color32, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use egui_kittest::Harness;
use gamesir_hid::{DeviceEvent, PadInfo};
use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::consts::{PROFILE_LEN, REPORT_LEN, REPORT_STATE};
use gamesir_proto::profile::Button;
use gamesir_proto::session::SessionEvent;
use kontrollerpad::model::{AppModel, Page, UiMsg};
use kontrollerpad::pad_art::{PadArt, PadVisual, Part, PartSet};
use kontrollerpad::shell;
use kontrollerpad::theme;

fn click_at<S>(harness: &mut Harness<'_, S>, pos: Pos2) {
    harness.input_mut().events.push(Event::PointerMoved(pos));
    harness.input_mut().events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.step();

    harness.input_mut().events.push(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.step();
}

#[test]
fn group_indices_match_mockup() {
    let art = PadArt::load();
    assert_eq!(
        art.shape_count(),
        100,
        "c2.svg must yield exactly 100 shapes in document order matching mockup/index.html"
    );

    // Core assertions mandated by Task 14 brief
    assert_eq!(PadArt::part_of(25), Some(Part::A));
    assert_eq!(PadArt::part_of(12), Some(Part::Dpad));
    assert_eq!(PadArt::part_of(5), Some(Part::Shell));

    // Full GROUPS parity against mockup/index.html lines 235-242
    let expected: &[(usize, Option<Part>)] = &[
        (0, None), // defs clipPath
        (1, Some(Part::Lt)),
        (2, Some(Part::Rt)),
        (3, Some(Part::Lb)),
        (4, Some(Part::Rb)),
        (5, Some(Part::Shell)),
        (6, None), // faint seam
        (12, Some(Part::Dpad)),
        (16, Some(Part::Home)),
        (17, Some(Part::Ls)),
        (18, Some(Part::Ls)),
        (56, Some(Part::Ls)),
        (61, Some(Part::LsCap)),
        (62, Some(Part::LsCap)),
        (63, Some(Part::LsCap)),
        (28, Some(Part::Rs)),
        (30, Some(Part::Rs)),
        (65, Some(Part::RsCap)),
        (66, Some(Part::RsCap)),
        (67, Some(Part::RsCap)),
        (22, Some(Part::Y)),
        (57, Some(Part::Y)),
        (23, Some(Part::X)),
        (58, Some(Part::X)),
        (24, Some(Part::B)),
        (59, Some(Part::B)),
        (25, Some(Part::A)),
        (60, Some(Part::A)),
        (19, Some(Part::Capture)),
        (68, Some(Part::Capture)),
        (20, Some(Part::M)),
        (64, Some(Part::M)),
        (21, Some(Part::Select)),
        (69, Some(Part::Select)),
        (29, Some(Part::Start)),
        (70, Some(Part::Start)),
        (31, None),  // homeLogo
        (74, None),  // Y glyph
        (77, None),  // A glyph
        (71, None),  // icon
        (88, None),  // GAMESIR logo
        (99, None),  // faint trim
        (100, None), // out of range
    ];

    for &(idx, part) in expected {
        assert_eq!(
            PadArt::part_of(idx),
            part,
            "index {idx} part mapping drifted from mockup/index.html"
        );
    }

    // Every semantic part must have valid, non-empty SVG bounds
    for part in Part::ALL {
        let bounds = art
            .part_bounds(part)
            .unwrap_or_else(|| panic!("missing SVG bounds for {part:?}"));
        assert!(
            bounds.width() > 0.0 && bounds.height() > 0.0,
            "degenerate bounds for {part:?}: {bounds:?}"
        );
    }

    // Geometric sanity check proving usvg indices landed on the actual physical controls:
    // ABXY diamond orientation (Y top, A bottom, X left, B right), D-pad on left half, Shell full width.
    let a = art.part_bounds(Part::A).unwrap().center();
    let b = art.part_bounds(Part::B).unwrap().center();
    let x = art.part_bounds(Part::X).unwrap().center();
    let y = art.part_bounds(Part::Y).unwrap().center();
    let dpad = art.part_bounds(Part::Dpad).unwrap().center();
    let ls = art.part_bounds(Part::LsCap).unwrap().center();
    let shell = art.part_bounds(Part::Shell).unwrap();
    assert!(y.y < x.y && x.y < a.y, "Y above X above A");
    assert!(x.x < a.x && a.x < b.x, "X left of A left of B");
    assert!(
        dpad.x < shell.center().x && dpad.y > ls.y,
        "D-pad below left stick on left half"
    );
    assert!(
        shell.width() > 400.0 && shell.height() > 250.0,
        "Shell spans full controller"
    );
}

#[test]
fn hit_test_a_button() {
    struct State {
        art: PadArt,
        visual: PadVisual,
        stage_rect: Rect,
        last_clicked: Option<Part>,
    }

    let art = PadArt::load();
    let mut harness = Harness::builder()
        .with_size(Vec2::new(900.0, 610.0))
        .build_state(
            |ctx, state: &mut State| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        state.stage_rect = ui.max_rect();
                        if let Some(clicked) = state.art.show(ui, &state.visual) {
                            state.last_clicked = Some(clicked);
                        }
                    });
            },
            State {
                art,
                visual: PadVisual::default(),
                stage_rect: Rect::NOTHING,
                last_clicked: None,
            },
        );
    harness.step();

    let stage_rect = harness.state().stage_rect;
    let a_rect = harness
        .state()
        .art
        .part_screen_bounds(stage_rect, Part::A)
        .expect("Part::A must have screen bounds");

    // Clicking the center of A's rendered bounds returns Some(Part::A)
    click_at(&mut harness, a_rect.center());
    assert_eq!(
        harness.state().last_clicked,
        Some(Part::A),
        "clicking center of A bounds {a_rect:?} should return Some(Part::A)"
    );

    // Clicking empty space outside the controller must not return Part::A
    harness.state_mut().last_clicked = None;
    click_at(&mut harness, Pos2::new(4.0, 4.0));
    assert_eq!(
        harness.state().last_clicked,
        None,
        "clicking outside the controller must return None"
    );

    // Clicking open shell space must not return Part::A
    harness.state_mut().last_clicked = None;
    let shell_rect = harness
        .state()
        .art
        .part_screen_bounds(stage_rect, Part::Shell)
        .expect("Part::Shell must have screen bounds");
    // Lower-left grip interior (away from D-pad and buttons)
    let grip_pos = Pos2::new(
        shell_rect.left() + shell_rect.width() * 0.14,
        shell_rect.top() + shell_rect.height() * 0.80,
    );
    click_at(&mut harness, grip_pos);
    assert_ne!(
        harness.state().last_clicked,
        Some(Part::A),
        "clicking grip shell must not hit Part::A"
    );
}

#[test]
fn part_set_and_button_conversions() {
    let mut set = PartSet::EMPTY;
    assert!(set.is_empty());
    assert_eq!(set.len(), 0);

    set.insert(Part::A);
    set.insert(Part::Dpad);
    set.insert(Part::LsCap);
    assert!(!set.is_empty());
    assert_eq!(set.len(), 3);
    assert!(set.contains(Part::A));
    assert!(set.contains(Part::Dpad));
    assert!(set.contains(Part::LsCap));
    assert!(!set.contains(Part::B));

    set.remove(Part::Dpad);
    assert_eq!(set.len(), 2);
    assert!(!set.contains(Part::Dpad));

    let collected: PartSet = [Part::X, Part::Y].into_iter().collect();
    assert_eq!(collected.len(), 2);
    assert!(collected.contains(Part::X));
    assert!(collected.contains(Part::Y));

    assert_eq!(Part::from_button(Button::A), Some(Part::A));
    assert_eq!(Part::A.to_button(), Some(Button::A));
    assert_eq!(Part::from_button(Button::L1), Some(Part::Lb));
    assert_eq!(Part::Lb.to_button(), Some(Button::L1));
    assert_eq!(Part::from_button(Button::L2), Some(Part::Lt));
    assert_eq!(Part::Lt.to_button(), Some(Button::L2));
    assert_eq!(Part::from_button(Button::L3), Some(Part::LsCap));
    assert_eq!(Part::LsCap.to_button(), Some(Button::L3));
    assert_eq!(Part::Ls.to_button(), Some(Button::L3));
    assert_eq!(Part::from_button(Button::Up), Some(Part::Dpad));
    assert_eq!(Part::from_button(Button::L4), None);
    assert_eq!(Part::Shell.to_button(), None);
}

#[test]
fn render_with_grips_pressed_selected_and_stick_offset() {
    let art = PadArt::load();
    let mut pressed = PartSet::EMPTY;
    pressed.insert(Part::A);
    pressed.insert(Part::Dpad);
    pressed.insert(Part::Home);

    let mut visual = PadVisual {
        pressed,
        selected: Some(Part::Ls),
        ls_offset: Vec2::new(0.75, -0.5),
        rs_offset: Vec2::new(-0.6, 0.5),
        light: Color32::from_rgb(0xFF, 0xD2, 0x1A),
        grips_on: true,
        draw_in: None,
    };

    let mut harness = Harness::builder()
        .with_size(Vec2::new(900.0, 610.0))
        .build_state(
            |ctx, v: &mut PadVisual| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = art.show(ui, v);
                });
            },
            visual.clone(),
        );
    harness.step();

    // Turning grips off and zeroing stick offset also renders cleanly
    visual.grips_on = false;
    visual.ls_offset = Vec2::ZERO;
    visual.selected = Some(Part::A);
    *harness.state_mut() = visual;
    harness.step();
}

#[test]
fn shell_click_on_pad_emits_select_button() {
    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: PathBuf::from("/dev/hidraw-test"),
        pid: 0x100B,
        name: "GameSir-Cyclone 2".into(),
        uniq: "test".into(),
    });
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank: Bank::Profile(Slot::new(1).unwrap()),
        bytes: vec![0u8; PROFILE_LEN],
    }));
    let mut report = vec![0u8; REPORT_LEN];
    report[0] = REPORT_STATE;
    report[1..5].fill(128);
    report[5] = 0x08;
    report[36] = 80;
    model.on_device(DeviceEvent::Session(SessionEvent::KeyState(report)));
    assert_eq!(model.current_page(), Page::Buttons);

    struct ShellState {
        installed: bool,
        model: AppModel,
        emitted: Vec<UiMsg>,
    }

    let mut harness = Harness::builder()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_state(
            |ctx, state: &mut ShellState| {
                if !state.installed {
                    theme::install(ctx);
                    state.installed = true;
                    return;
                }
                state.emitted.extend(shell::show(ctx, &state.model));
            },
            ShellState {
                installed: false,
                model,
                emitted: Vec::new(),
            },
        );
    harness.step();
    harness.state_mut().emitted.clear();

    // Stage canvas rect is (0, 60)..(900, 736 - 66 = 670)
    let stage_canvas = Rect::from_min_max(Pos2::new(0.0, 60.0), Pos2::new(900.0, 670.0));
    let a_rect = kontrollerpad::pad_art::shared()
        .part_screen_bounds(stage_canvas, Part::A)
        .expect("Part::A screen bounds");
    click_at(&mut harness, a_rect.center());

    assert!(
        harness
            .state()
            .emitted
            .contains(&UiMsg::SelectButton(Button::A)),
        "clicking A on the stage pad should emit UiMsg::SelectButton(Button::A), got {:?}",
        harness.state().emitted
    );
}
