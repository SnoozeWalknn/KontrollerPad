//! End-to-end save, failure and hot-plug flows: the real shell and worker over the demo pad.
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::Vec2;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use gamesir_hid::{Command, DeviceEvent, DeviceHandle, HidError, PadInfo, SavePhase, Watcher};
use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::consts::PROFILE_LEN;
use gamesir_proto::fake_pad::FakePad;
use gamesir_proto::profile::{Button, FieldId};
use gamesir_proto::session::SessionEvent;
use kontrollerpad::app::App;
use kontrollerpad::demo;
use kontrollerpad::model::{AppModel, UiMsg};
use kontrollerpad::theme;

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
    let commands: Arc<Mutex<Vec<Command>>> = Arc::default();
    let cmd_log = commands.clone();
    let app = App::with_hotplug(
        AppModel::default(),
        watcher,
        Box::new(move |info: &PadInfo, model: &mut AppModel| {
            *open_count.lock().unwrap() += 1;
            model.on_connect(info.clone());
            let inner = demo::spawn_shared(dir.clone()).0;
            let (proxy_tx, proxy_rx) = mpsc::channel::<Command>();
            let log = cmd_log.clone();
            let inner_tx = inner.tx.clone();
            std::thread::spawn(move || {
                while let Ok(cmd) = proxy_rx.recv() {
                    log.lock().unwrap().push(cmd.clone());
                    let stop = matches!(cmd, Command::Shutdown);
                    let _ = inner_tx.send(cmd);
                    if stop {
                        break;
                    }
                }
            });
            // Keep inner alive via a forwarding event thread so drop joins cleanly.
            let (ev_tx, ev_rx) = mpsc::channel();
            std::thread::spawn(move || {
                while let Ok(ev) = inner.rx.recv() {
                    if ev_tx.send(ev).is_err() {
                        break;
                    }
                }
                drop(inner);
            });
            Ok(DeviceHandle::detached(proxy_tx, ev_rx))
        }),
    );
    let mut h = harness(app);
    step_until(&mut h, "the first connect", loaded);
    h.get_by_label("Connected by 2.4 GHz dongle");

    present.lock().unwrap().clear();
    h.state_mut().app.poll_hotplug();
    h.run_steps(2);
    h.get_by_label("Controller disconnected");
    assert!(
        h.state()
            .app
            .model()
            .image(Bank::Profile(Slot::new(1).unwrap()))
            .is_none(),
        "disconnect clears stale cached images so reconnect must perform a fresh load"
    );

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
    let sent = commands.lock().unwrap();
    assert!(
        !sent.iter().any(|c| matches!(c, Command::Switch(_))),
        "connect/reconnect must never send an unsolicited Switch command: {sent:?}"
    );
}

#[test]
fn disconnect_event_and_closed_channel_deliver_disconnected_once() {
    let (ev_tx, ev_rx) = mpsc::channel();
    let (cmd_tx, _cmd_rx) = mpsc::channel();
    let mut model = AppModel::default();
    let info = demo::demo_pad_info();
    model.on_connect(info);
    let bank = Bank::Profile(Slot::new(1).unwrap());
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank,
        bytes: vec![0u8; PROFILE_LEN],
    }));
    model.on_ui(UiMsg::Edit(
        FieldId::KeyTurbo(Button::A),
        gamesir_proto::profile::Value::Turbo(10),
    ));
    assert_eq!(model.on_ui(UiMsg::Save).len(), 1);

    // Worker emits a concrete save failure, then Disconnected, then drops the event channel.
    ev_tx
        .send(DeviceEvent::SaveProgress {
            bank,
            phase: SavePhase::Failed("hidraw write failed".into()),
        })
        .unwrap();
    ev_tx.send(DeviceEvent::Disconnected).unwrap();
    drop(ev_tx);

    let mut h = harness(App::new(model, Some(DeviceHandle::detached(cmd_tx, ev_rx))));
    h.run_steps(2);
    let m = h.state().app.model();
    assert!(!m.connected());
    assert_eq!(
        m.save_error(),
        Some("hidraw write failed"),
        "a single disconnect delivery preserves the worker's specific failure reason"
    );
    assert_eq!(m.staged().len(), 1);
}

/// A watcher over a shared, editable list of present pads.
fn shared_watcher(present: &Arc<Mutex<Vec<PadInfo>>>) -> Watcher {
    let present = present.clone();
    Watcher::with_discover(move || present.lock().unwrap().clone())
}

#[test]
fn failed_open_is_shown_and_retried_while_the_pad_is_present() {
    let info = demo::demo_pad_info();
    let present = Arc::new(Mutex::new(vec![info.clone()]));
    let backups = demo::DemoBackups::new();
    let dir = backups.dir().clone();
    let attempts = Arc::new(Mutex::new(0));
    let count = attempts.clone();
    let app = App::with_hotplug(
        AppModel::default(),
        shared_watcher(&present),
        Box::new(move |info: &PadInfo, model: &mut AppModel| {
            let mut n = count.lock().unwrap();
            *n += 1;
            if *n == 1 {
                // udev has not granted access yet.
                return Err(HidError::PermissionDenied(info.devnode.clone()));
            }
            model.on_connect(info.clone());
            Ok(demo::spawn_shared(dir.clone()).0)
        }),
    );
    let mut h = harness(app);
    h.get_by_label("Controller disconnected");
    let shown = HidError::PermissionDenied(info.devnode.clone()).to_string();
    assert!(
        h.query_by_label(&shown).is_some(),
        "the open error names the udev fix"
    );

    // Same devnode, same PadInfo: the watcher reports no change, yet the open is retried.
    h.state_mut().app.poll_hotplug();
    step_until(&mut h, "the retried open", loaded);
    assert_eq!(*attempts.lock().unwrap(), 2);
    assert!(
        h.query_by_label(&shown).is_none(),
        "the error clears once connected"
    );
}

#[test]
fn dead_worker_is_reopened_while_the_pad_is_present() {
    let present = Arc::new(Mutex::new(vec![demo::demo_pad_info()]));
    let backups = demo::DemoBackups::new();
    let dir = backups.dir().clone();
    let senders: Arc<Mutex<Vec<Sender<Command>>>> = Arc::default();
    let tx_log = senders.clone();
    let app = App::with_hotplug(
        AppModel::default(),
        shared_watcher(&present),
        Box::new(move |info: &PadInfo, model: &mut AppModel| {
            model.on_connect(info.clone());
            let handle = demo::spawn_shared(dir.clone()).0;
            tx_log.lock().unwrap().push(handle.tx.clone());
            Ok(handle)
        }),
    );
    let mut h = harness(app);
    step_until(&mut h, "the first connect", loaded);

    // The worker dies (as on a transport error or a replug within one poll); the node stays.
    senders.lock().unwrap()[0].send(Command::Shutdown).unwrap();
    senders.lock().unwrap().clear();
    step_until(&mut h, "the worker to die", |h| {
        !h.state().app.model().connected()
    });

    h.state_mut().app.poll_hotplug();
    step_until(&mut h, "the reopen", |h| {
        h.state().app.model().connected() && loaded(h)
    });
    assert_eq!(senders.lock().unwrap().len(), 1, "one new worker");
}

/// Saves one edit, queues `queued` from the worker, then unplugs the pad before a frame runs.
fn unplug_after(queued: SavePhase) -> App {
    let info = demo::demo_pad_info();
    let present = Arc::new(Mutex::new(vec![info.clone()]));
    let (event_tx, event_rx) = mpsc::channel();
    let (cmd_tx, _cmd_rx) = mpsc::channel();
    let handle = Mutex::new(Some(DeviceHandle::detached(cmd_tx, event_rx)));
    let mut app = App::with_hotplug(
        AppModel::default(),
        shared_watcher(&present),
        Box::new(move |info: &PadInfo, model: &mut AppModel| {
            model.on_connect(info.clone());
            handle.lock().unwrap().take().ok_or(HidError::Gone)
        }),
    );
    let bank = Bank::Profile(Slot::new(1).unwrap());
    let model = app.model_mut();
    model.on_device(DeviceEvent::Session(SessionEvent::ImageLoaded {
        bank,
        bytes: vec![0u8; PROFILE_LEN],
    }));
    model.on_ui(UiMsg::Edit(
        FieldId::KeyTurbo(Button::A),
        gamesir_proto::profile::Value::Turbo(10),
    ));
    assert_eq!(model.on_ui(UiMsg::Save).len(), 1);

    // The worker's progress is still queued when the node disappears.
    event_tx
        .send(DeviceEvent::SaveProgress {
            bank,
            phase: queued,
        })
        .unwrap();
    present.lock().unwrap().clear();
    app.poll_hotplug();

    assert!(!app.model().connected());
    app
}

#[test]
fn unplug_mid_save_reports_failure_and_keeps_staged() {
    let app = unplug_after(SavePhase::Checking);
    let model = app.model();
    assert_eq!(model.save_label(), "Save failed");
    assert_eq!(
        model.save_error(),
        Some("The controller disconnected during the save")
    );
    assert_eq!(model.staged().len(), 1, "staged edits are kept");
    assert!(!model.is_saving());
}

#[test]
fn unplug_drains_a_save_that_already_finished() {
    let app = unplug_after(SavePhase::Saved);
    let model = app.model();
    assert_eq!(model.save_label(), "Saved to Profile 1");
    assert!(model.staged().is_empty());
}

#[test]
fn disconnect_during_save_reports_failure() {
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
    model.on_ui(UiMsg::Edit(
        FieldId::KeyTurbo(Button::A),
        gamesir_proto::profile::Value::Turbo(10),
    ));
    model.on_ui(UiMsg::Save);
    // Disconnected before the worker reported any progress, then mid-write.
    for progress in [None, Some(SavePhase::Writing(0.4))] {
        let mut m = model.clone();
        if let Some(phase) = progress {
            m.on_device(DeviceEvent::SaveProgress { bank, phase });
        }
        m.on_device(DeviceEvent::Disconnected);
        assert_eq!(m.save_label(), "Save failed");
        assert_eq!(
            m.save_error(),
            Some("The controller disconnected during the save")
        );
        assert_eq!(m.staged().len(), 1);
        assert!(!m.is_saving());
    }
}
