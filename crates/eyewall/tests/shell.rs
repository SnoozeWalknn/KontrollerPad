use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::Vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use eyewall::demo;
use eyewall::model::{AppModel, Page, UiMsg};
use eyewall::shell;
use eyewall::theme;
use gamesir_hid::{Command, DeviceEvent, PadInfo, SavePhase};
use gamesir_proto::bank::{Bank, Slot, SwitchTarget};
use gamesir_proto::consts::{PROFILE_LEN, REPORT_LEN, REPORT_STATE};
use gamesir_proto::profile::{Button, FieldId, Motor, Value};
use gamesir_proto::session::SessionEvent;

const TEST_WINDOW_SIZE: Vec2 = Vec2::new(1280.0, 800.0);

fn slot(n: u8) -> Slot {
    Slot::new(n).expect("valid slot 1..=4")
}

fn dongle_info() -> PadInfo {
    PadInfo {
        devnode: PathBuf::from("/dev/hidraw-test"),
        pid: 0x100B,
        name: "GameSir-Cyclone 2".into(),
        uniq: "test-dongle".into(),
    }
}

fn usb_info() -> PadInfo {
    PadInfo {
        devnode: PathBuf::from("/dev/hidraw-test"),
        pid: 0x101D,
        name: "GameSir-Cyclone 2".into(),
        uniq: "test-usb".into(),
    }
}

fn key_state_report(battery: u8, charge_state: u8) -> Vec<u8> {
    let mut r = vec![0u8; REPORT_LEN];
    r[0] = REPORT_STATE;
    r[1] = 128;
    r[2] = 128;
    r[3] = 128;
    r[4] = 128;
    r[5] = 0x08;
    r[35] = charge_state;
    r[36] = battery;
    r
}

fn connected_model() -> AppModel {
    let mut model = AppModel::default();
    model.on_connect(dongle_info());
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank: Bank::Profile(slot(1)),
        bytes: vec![0u8; PROFILE_LEN],
    }));
    model.on_device(DeviceEvent::Session(SessionEvent::CurrentProfile(
        Bank::Profile(slot(1)),
    )));
    model.on_device(DeviceEvent::Session(SessionEvent::KeyState(
        key_state_report(80, 0),
    )));
    model
}

struct ShellHarnessState {
    installed: bool,
    model: AppModel,
    emitted: Vec<UiMsg>,
}

impl ShellHarnessState {
    fn new(model: AppModel) -> Self {
        Self {
            installed: false,
            model,
            emitted: Vec::new(),
        }
    }
}

fn build_harness(model: AppModel) -> Harness<'static, ShellHarnessState> {
    let mut harness = Harness::builder().with_size(TEST_WINDOW_SIZE).build_state(
        |ctx, state: &mut ShellHarnessState| {
            if !state.installed {
                theme::install(ctx);
                state.installed = true;
                return;
            }
            let msgs = shell::show(ctx, &state.model);
            state.emitted.extend(msgs);
        },
        ShellHarnessState::new(model),
    );
    harness.step();
    harness
}

#[test]
fn header_shows_profiles_and_connection() {
    let mut harness = build_harness(connected_model());

    harness.get_by_label("Cyclone 2");
    harness.get_by_label("Profile");
    harness.get_by_label("1");
    harness.get_by_label("2");
    harness.get_by_label("3");
    harness.get_by_label("4");
    harness.get_by_label("Shift");
    harness.get_by_label("Connected by 2.4 GHz dongle");
    harness.get_by_label("80%");
    assert!(
        harness.query_by_label("Charging").is_none(),
        "charging mark must be hidden when charge_state == 0"
    );

    // Plug in charger (charge_state != 0): charging mark appears alongside 80%.
    harness
        .state_mut()
        .model
        .on_device(DeviceEvent::Session(SessionEvent::KeyState(
            key_state_report(80, 1),
        )));
    harness.step();

    harness.get_by_label("80%");
    harness.get_by_label("Charging");

    // USB PID switches connection label to wired.
    harness.state_mut().model.on_connect(usb_info());
    harness.step();
    harness.get_by_label("Connected by USB cable");

    // Disconnect switches label to disconnected.
    harness
        .state_mut()
        .model
        .on_device(DeviceEvent::Disconnected);
    harness.step();
    harness.get_by_label("Controller disconnected");
}

#[test]
fn save_button_reads_save_to_profile_1() {
    let mut harness = build_harness(connected_model());
    harness.get_by_label("Save to Profile 1");

    harness
        .state_mut()
        .model
        .on_ui(UiMsg::SwitchProfile(SwitchTarget::Profile(slot(2))));
    harness.step();
    harness.get_by_label("Save to Profile 2");
}

#[test]
fn tray_counts_staged_changes() {
    let mut harness = build_harness(connected_model());
    harness.get_by_label("No unsaved changes");

    harness
        .state_mut()
        .model
        .on_ui(UiMsg::Edit(FieldId::Motor(Motor::Left), Value::Motor(50)));
    harness.step();
    harness.get_by_label("1 change");

    harness
        .state_mut()
        .model
        .on_ui(UiMsg::Edit(FieldId::KeyTurbo(Button::A), Value::Turbo(10)));
    harness.step();
    harness.get_by_label("2 changes");
}

#[test]
fn clicking_profile_tab_save_and_revert_emits_ui_msgs() {
    let mut model = connected_model();
    model.on_ui(UiMsg::Edit(FieldId::Motor(Motor::Left), Value::Motor(50)));
    let mut harness = build_harness(model);
    harness.state_mut().emitted.clear();

    harness.get_by_label("2").click();
    harness.step();
    assert!(
        harness
            .state()
            .emitted
            .contains(&UiMsg::SwitchProfile(SwitchTarget::Profile(slot(2)))),
        "expected SwitchProfile(2), got {:?}",
        harness.state().emitted
    );

    harness.state_mut().emitted.clear();
    harness.get_by_label("Sticks").click();
    harness.step();
    assert!(
        harness
            .state()
            .emitted
            .contains(&UiMsg::SelectPage(Page::Sticks)),
        "expected SelectPage(Sticks), got {:?}",
        harness.state().emitted
    );

    harness.state_mut().emitted.clear();
    harness.get_by_label("Save to Profile 1").click();
    harness.step();
    assert!(
        harness.state().emitted.contains(&UiMsg::Save),
        "expected Save, got {:?}",
        harness.state().emitted
    );

    harness.state_mut().emitted.clear();
    harness.get_by_label("Revert").click();
    harness.step();
    assert!(
        harness.state().emitted.contains(&UiMsg::Revert),
        "expected Revert, got {:?}",
        harness.state().emitted
    );
}

#[test]
fn shift_banner_emits_back_to_last() {
    let mut model = connected_model();
    model.on_ui(UiMsg::SwitchProfile(SwitchTarget::Shift));
    let mut harness = build_harness(model);
    harness.state_mut().emitted.clear();

    harness.get_by_label("Back to last").click();
    harness.step();
    assert!(
        harness.state().emitted.contains(&UiMsg::BackToLast),
        "expected BackToLast, got {:?}",
        harness.state().emitted
    );
}

#[test]
fn save_error_shows_failure_and_staged_notice() {
    let mut model = connected_model();
    model.on_ui(UiMsg::Edit(FieldId::Motor(Motor::Left), Value::Motor(50)));
    model.on_device(DeviceEvent::SaveProgress {
        bank: Bank::Profile(slot(1)),
        phase: SavePhase::Failed("write timed out".into()),
    });
    let harness = build_harness(model);

    harness.get_by_label("Save failed");
    harness.get_by_label("write timed out");
    harness.get_by_label("Your changes are still staged.");
}

#[test]
fn theme_installs_chakra_family_and_spec_tokens() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |_| {});

    let has_chakra = ctx.fonts(|fonts| {
        fonts
            .families()
            .contains(&egui::FontFamily::Name(theme::FONT_CHAKRA.into()))
    });
    assert!(
        has_chakra,
        "theme::install must register Chakra font family"
    );
    assert_eq!(ctx.style().visuals.panel_fill, theme::NIGHT);
    assert_eq!(ctx.style().visuals.window_fill, theme::DECK);
}

#[test]
fn demo_spawn_loads_all_six_banks_firmware_and_key_state() {
    let handle = demo::spawn();
    let deadline = Instant::now() + Duration::from_secs(5);

    let mut banks = HashSet::new();
    let mut firmware = None;
    let mut current_profile = None;
    let mut key_state = None;

    while Instant::now() < deadline
        && (banks.len() < 6
            || firmware.is_none()
            || current_profile.is_none()
            || key_state.is_none())
    {
        match handle.rx.recv_timeout(Duration::from_millis(200)) {
            Ok(DeviceEvent::Session(SessionEvent::ImageLoaded { bank, bytes })) => {
                assert_eq!(bytes.len(), bank.image_len());
                banks.insert(bank);
            }
            Ok(DeviceEvent::Session(SessionEvent::Firmware { device, dongle })) => {
                firmware = Some((device, dongle));
            }
            Ok(DeviceEvent::Session(SessionEvent::CurrentProfile(bank))) => {
                current_profile = Some(bank);
            }
            Ok(DeviceEvent::Session(SessionEvent::KeyState(bytes))) => {
                key_state = gamesir_proto::key_state::KeyState::parse(&bytes);
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }

    let _ = handle.tx.send(Command::Shutdown);

    assert_eq!(banks.len(), 6, "expected all 6 banks loaded, got {banks:?}");
    assert_eq!(
        firmware,
        Some(("3.5.2".to_owned(), "1.2.1".to_owned())),
        "demo firmware should match Task 5 dump"
    );
    assert_eq!(current_profile, Some(Bank::Profile(slot(1))));
    let ks = key_state.expect("demo should emit initial KeyState");
    assert_eq!(ks.battery, 80);
    assert_eq!(ks.charge_state, 0);
}
