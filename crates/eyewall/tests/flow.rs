//! End-to-end save, failure and hot-plug flows: the real shell and worker over the demo pad.
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::Vec2;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use eyewall::app::App;
use eyewall::demo;
use eyewall::model::{AppModel, UiMsg};
use eyewall::theme;
use gamesir_hid::{Command, DeviceEvent, PadInfo, SavePhase, Watcher};
use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::consts::PROFILE_LEN;
use gamesir_proto::fake_pad::FakePad;
use gamesir_proto::profile::{Button, FieldId};
use gamesir_proto::session::SessionEvent;

struct State {
    installed: bool,
    app: App,
}

fn harness(app: App) -> Harness<'static, State> {
    let mut h = Harness::builder()
        .with_size(Vec2::new(1280.0, 800.0))
        .build_state(
            |ctx, s: &mut State| {
                if !s.installed {
                    theme::install(ctx);
                    s.installed = true;
                    return;
                }
                s.app.update(ctx);
            },
            State {
                installed: false,
                app,
            },
        );
    h.step();
    h
}

/// Steps frames (letting the worker thread run) until `done` holds; panics after ~5 s.
fn step_until(
    h: &mut Harness<'static, State>,
    what: &str,
    done: impl Fn(&Harness<'static, State>) -> bool,
) {
    for _ in 0..500 {
        h.step();
        if done(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {what}");
}

fn demo_app() -> (App, Arc<Mutex<FakePad>>, demo::DemoBackups) {
    let backups = demo::DemoBackups::new();
    let (handle, pad) = demo::spawn_shared(backups.dir().clone());
    let mut model = AppModel::default();
    model.on_connect(demo::demo_pad_info());
    model.set_backup_dir(backups.dir().clone());
    (App::new(model, Some(handle)), pad, backups)
}

fn loaded(h: &Harness<'static, State>) -> bool {
    let m = h.state().app.model();
    m.image(m.active_bank()).is_some() && m.key_state().is_some()
}

/// Picks L4 and maps it to X through the inspector, as a user would. (The demo dump's L4
/// already sends A.)
fn stage_l4_to_x(h: &mut Harness<'static, State>) {
    h.state_mut().app.send_ui(UiMsg::SelectButton(Button::L4));
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "X").click();
    h.run_steps(2);
    assert_eq!(h.state().app.model().staged().len(), 1, "L4 → X is staged");
}

#[test]
fn save_flow_end_to_end_demo() {
    let (app, pad, _backups) = demo_app();
    let mut h = harness(app);
    step_until(&mut h, "the demo pad to load", loaded);

    let bank = h.state().app.model().active_bank();
    assert_eq!(
        bank,
        Bank::Profile(Slot::new(1).unwrap()),
        "demo starts on Profile 1"
    );
    let before = pad.lock().unwrap().image(bank).to_vec();

    stage_l4_to_x(&mut h);
    h.get_by_label("1 change");
    h.get_by_role_and_label(Role::Button, "Save to Profile 1")
        .click();

    let mut seen = Vec::new();
    step_until(&mut h, "Saved to Profile 1", |h| {
        h.query_by_role_and_label(Role::Button, "Saved to Profile 1")
            .is_some()
    });
    for label in ["Writing", "Checking"] {
        if h.query_by_label(label).is_some() {
            seen.push(label);
        }
    }
    assert!(
        seen.is_empty(),
        "progress labels are gone once saved: {seen:?}"
    );
    h.get_by_label(
        "Only your 1 change was written. Everything else on the controller is as it was.",
    );
    assert_eq!(h.state().app.model().staged_count(), 0);

    let after = pad.lock().unwrap().image(bank).to_vec();
    assert_ne!(before, after, "the pad's Profile 1 changed");
    let l4 = FieldId::KeyMap(Button::L4).byte_ranges();
    for (i, (b, a)) in before.iter().zip(&after).enumerate() {
        if b != a {
            assert!(
                l4.iter().any(|r| r.contains(&i)),
                "byte {i} outside the L4 mapping range {l4:?} changed"
            );
        }
    }
}

#[test]
fn save_progress_labels_the_button() {
    let (app, _pad, _backups) = demo_app();
    let mut h = harness(app);
    step_until(&mut h, "the demo pad to load", loaded);
    stage_l4_to_x(&mut h);
    let bank = h.state().app.model().active_bank();
    let progress = |h: &mut Harness<'static, State>, phase| {
        h.state_mut()
            .app
            .model_mut()
            .on_device(DeviceEvent::SaveProgress { bank, phase });
        h.run_steps(2);
    };
    // Drive the labels directly; the demo worker is too fast to observe each phase.
    progress(&mut h, SavePhase::Writing(0.5));
    h.get_by_role_and_label(Role::Button, "Writing");
    progress(&mut h, SavePhase::Checking);
    h.get_by_role_and_label(Role::Button, "Checking");
}

#[test]
fn save_failure_keeps_staged() {
    let (app, _pad, _backups) = demo_app();
    let mut h = harness(app);
    step_until(&mut h, "the demo pad to load", loaded);
    stage_l4_to_x(&mut h);
    let staged = h.state().app.model().staged().to_vec();
    assert_eq!(staged.len(), 1);

    let bank = h.state().app.model().active_bank();
    h.state_mut()
        .app
        .model_mut()
        .on_device(DeviceEvent::SaveProgress {
            bank,
            phase: SavePhase::Failed("The controller did not confirm the write".into()),
        });
    h.run_steps(2);

    h.get_by_role_and_label(Role::Button, "Save failed");
    h.get_by_label("The controller did not confirm the write");
    h.get_by_label("Your changes are still staged.");
    h.get_by_label("1 change");
    assert_eq!(h.state().app.model().staged(), staged.as_slice());
}

#[test]
fn disconnect_disables_editing() {
    let backups = demo::DemoBackups::new();
    let (handle, _pad) = demo::spawn_shared(backups.dir().clone());
    let tx = handle.tx.clone();
    let mut model = AppModel::default();
    model.on_connect(demo::demo_pad_info());
    let mut h = harness(App::new(model, Some(handle)));
    step_until(&mut h, "the demo pad to load", loaded);
    stage_l4_to_x(&mut h);

    tx.send(Command::Shutdown).unwrap();
    drop(tx);
    step_until(&mut h, "the disconnect", |h| {
        !h.state().app.model().connected()
    });
    h.run_steps(2);

    h.get_by_label("Controller disconnected");
    let staged = h.state().app.model().staged().to_vec();
    assert_eq!(staged.len(), 1, "staged edits survive the disconnect");
    let save = h.get_by_role_and_label(Role::Button, "Save to Profile 1");
    assert!(save.is_disabled(), "Save is disabled while disconnected");

    h.get_by_role_and_label(Role::Button, "B").click();
    h.run_steps(2);
    assert_eq!(
        h.state().app.model().staged(),
        staged.as_slice(),
        "the inspector does not edit while disconnected"
    );
}

#[test]
fn hotplug_reconnects_without_switching_profile() {
    let info = demo::demo_pad_info();
    let present: Arc<Mutex<Vec<PadInfo>>> = Arc::new(Mutex::new(vec![info.clone()]));
    let watcher = {
        let present = present.clone();
        Watcher::with_discover(move || present.lock().unwrap().clone())
    };
    let backups = demo::DemoBackups::new();
    let dir = backups.dir().clone();
    let opens = Arc::new(Mutex::new(0));
    let open_count = opens.clone();
    let app = App::with_hotplug(
        AppModel::default(),
        watcher,
        Box::new(move |info: &PadInfo, model: &mut AppModel| {
            *open_count.lock().unwrap() += 1;
            model.on_connect(info.clone());
            Some(demo::spawn_shared(dir.clone()).0)
        }),
    );
    let mut h = harness(app);
    step_until(&mut h, "the first connect", loaded);
    h.get_by_label("Connected by 2.4 GHz dongle");

    present.lock().unwrap().clear();
    h.state_mut().app.poll_hotplug();
    h.run_steps(2);
    h.get_by_label("Controller disconnected");

    present.lock().unwrap().push(info);
    h.state_mut().app.poll_hotplug();
    step_until(&mut h, "the reconnect", |h| {
        h.state().app.model().connected() && loaded(h)
    });
    h.get_by_label("Connected by 2.4 GHz dongle");
    assert_eq!(*opens.lock().unwrap(), 2);
    assert_eq!(
        h.state().app.model().active_bank(),
        Bank::Profile(Slot::new(1).unwrap())
    );
}

#[test]
fn disconnected_during_save_clears_progress() {
    let mut model = AppModel::default();
    model.on_connect(PadInfo {
        devnode: PathBuf::from("/dev/hidraw-test"),
        pid: 0x100B,
        name: "GameSir-Cyclone 2".into(),
        uniq: "t".into(),
    });
    let bank = Bank::Profile(Slot::new(1).unwrap());
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank,
        bytes: vec![0u8; PROFILE_LEN],
    }));
    model.on_device(DeviceEvent::SaveProgress {
        bank,
        phase: SavePhase::Writing(0.4),
    });
    model.on_device(DeviceEvent::Disconnected);
    assert!(model.save_phase().is_none());
    assert!(!model.is_saving());
    assert_eq!(model.save_label(), "Save to Profile 1");
}
