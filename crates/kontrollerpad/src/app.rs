//! The running application: the model, the device worker it talks to, and hot-plug.
//!
//! [`App::update`] is one frame: drain worker events, poll the [`Watcher`] once a second, draw
//! the shell, and feed every UI message back through the model to the worker.
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use eframe::egui;
use gamesir_hid::{
    BackupDir, Command, DeviceEvent, DeviceHandle, HidError, HidrawTransport, PadInfo, WatchEvent,
    Watcher,
};

use crate::demo;
use crate::model::{AppModel, UiMsg};
use crate::shell;

/// How often a frame is requested while a worker is attached.
const WORKER_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// How often LT/RT live vibration preview refreshes while enabled.
const VIBRATION_PREVIEW_INTERVAL: Duration = Duration::from_millis(25);
/// How often the [`Watcher`] rescans for controllers.
pub const HOTPLUG_POLL_INTERVAL: Duration = Duration::from_millis(1000);
const MAX_RECONNECT_DELAY: Duration = Duration::from_secs(30);
const STABLE_CONNECTION: Duration = Duration::from_secs(10);

/// Opens a worker for a controller the [`Watcher`] found, recording the connection in the model.
pub type Opener = Box<dyn FnMut(&PadInfo, &mut AppModel) -> Result<DeviceHandle, HidError>>;

struct Hotplug {
    watcher: Watcher,
    open: Opener,
    next_poll: Instant,
    retry_delay: Duration,
    opened_at: Option<Instant>,
}

pub struct App {
    model: AppModel,
    handle: Option<DeviceHandle>,
    hotplug: Option<Hotplug>,
    demo_backups: Option<demo::DemoBackups>,
    focused: bool,
    next_vibration_preview: Instant,
}

impl App {
    /// An app attached to `handle` (if any), without hot-plug.
    pub fn new(model: AppModel, handle: Option<DeviceHandle>) -> App {
        App {
            model,
            handle,
            hotplug: None,
            demo_backups: None,
            focused: true,
            next_vibration_preview: Instant::now(),
        }
    }

    /// `--demo`: the real worker over a seeded fake pad, backed up to a temp directory that
    /// [`App::shutdown`] removes.
    pub fn demo() -> App {
        let mut model = AppModel::default();
        model.set_demo_mode();
        model.on_connect(demo::demo_pad_info());
        let backups = demo::DemoBackups::new();
        model.set_backup_dir(backups.dir().clone());
        let mut app = App::new(model, Some(demo::spawn(backups.dir().clone())));
        app.demo_backups = Some(backups);
        app
    }

    /// Live mode: the first controller found connects now; later ones are picked up by hot-plug.
    pub fn live() -> App {
        App::with_hotplug(AppModel::default(), Watcher::new(), Box::new(open_live))
    }

    /// An app whose controllers come from `watcher`, opened with `open`. Polls once immediately.
    pub fn with_hotplug(model: AppModel, watcher: Watcher, open: Opener) -> App {
        let mut app = App::new(model, None);
        app.hotplug = Some(Hotplug {
            watcher,
            open,
            next_poll: Instant::now(),
            retry_delay: HOTPLUG_POLL_INTERVAL,
            opened_at: None,
        });
        app.poll_hotplug();
        app
    }

    pub fn model(&self) -> &AppModel {
        &self.model
    }

    pub fn model_mut(&mut self) -> &mut AppModel {
        &mut self.model
    }

    /// Feeds a UI message through the model and sends the resulting commands to the worker.
    pub fn send_ui(&mut self, msg: UiMsg) {
        let cmds = self.model.on_ui(msg);
        self.dispatch(cmds);
    }

    /// One frame.
    pub fn update(&mut self, ctx: &egui::Context) {
        let now_focused = ctx.input(|i| i.focused);
        if now_focused != self.focused {
            self.focused = now_focused;
            self.send_ui(UiMsg::Focus(now_focused));
        }

        self.drain_device_events();
        if self.model.trigger_vibration_test() && Instant::now() >= self.next_vibration_preview {
            self.next_vibration_preview = Instant::now() + VIBRATION_PREVIEW_INTERVAL;
            self.send_ui(UiMsg::VibrationPreviewTick);
        }
        if self
            .hotplug
            .as_ref()
            .is_some_and(|h| Instant::now() >= h.next_poll)
        {
            self.poll_hotplug();
        }

        for msg in shell::show(ctx, &self.model) {
            self.send_ui(msg);
        }

        if self.handle.is_some() {
            let interval = if self.model.trigger_vibration_test() {
                VIBRATION_PREVIEW_INTERVAL
            } else {
                WORKER_POLL_INTERVAL
            };
            ctx.request_repaint_after(interval);
        } else if self.hotplug.is_some() {
            ctx.request_repaint_after(HOTPLUG_POLL_INTERVAL);
        }
    }

    /// Rescans for controllers. A removed devnode disconnects its worker (after its last events
    /// are drained). While no worker runs, every present controller is tried on each poll, so a
    /// failed open (udev not yet ready), a dead worker, a fast replug on the same devnode or a
    /// second interface all recover without a change the watcher would report.
    pub fn poll_hotplug(&mut self) {
        let Some(hotplug) = &mut self.hotplug else {
            return;
        };
        hotplug.next_poll = Instant::now() + HOTPLUG_POLL_INTERVAL;
        let events = hotplug.watcher.poll();
        for event in events {
            if let WatchEvent::Removed(path) = event
                && self.model.device().is_some_and(|d| d.devnode == path)
            {
                self.drain_device_events();
                if let Some(handle) = self.handle.take() {
                    let _ = handle.tx.send(Command::Shutdown);
                    self.model.on_device(DeviceEvent::Disconnected);
                }
            }
        }
        // A worker that died this frame is noticed before trying to reopen.
        self.drain_device_events();
        if self.handle.is_some() {
            if let Some(hotplug) = &mut self.hotplug
                && hotplug
                    .opened_at
                    .is_some_and(|at| at.elapsed() >= STABLE_CONNECTION)
            {
                hotplug.retry_delay = HOTPLUG_POLL_INTERVAL;
            }
            return;
        }
        let Some(hotplug) = &mut self.hotplug else {
            return;
        };
        let present: Vec<PadInfo> = hotplug.watcher.present().cloned().collect();
        let mut error = None;
        for info in &present {
            match (hotplug.open)(info, &mut self.model) {
                Ok(handle) => {
                    let _ = handle.tx.send(Command::SetFocused(self.focused));
                    hotplug.opened_at = Some(Instant::now());
                    self.handle = Some(handle);
                    error = None;
                    break;
                }
                Err(err) => error = Some(err.to_string()),
            }
        }
        if present.is_empty() {
            hotplug.retry_delay = HOTPLUG_POLL_INTERVAL;
            hotplug.opened_at = None;
        } else {
            hotplug.next_poll = Instant::now() + hotplug.retry_delay;
            hotplug.retry_delay = (hotplug.retry_delay * 2).min(MAX_RECONNECT_DELAY);
        }
        self.model.set_connect_error(error);
    }

    /// Stops the worker and removes the demo's temp backups.
    pub fn shutdown(&mut self) {
        if let Some(mut handle) = self.handle.take() {
            handle.shutdown_and_join();
        }
        self.demo_backups = None;
    }

    fn dispatch(&mut self, cmds: Vec<Command>) {
        let Some(handle) = &self.handle else {
            return;
        };
        if cmds.into_iter().any(|cmd| handle.tx.send(cmd).is_err()) {
            self.handle = None;
            self.model.on_device(DeviceEvent::Disconnected);
        }
    }

    /// Feeds every pending worker event to the model. The model sees `Disconnected` once,
    /// whether the worker reported it, its channel closed, or both.
    fn drain_device_events(&mut self) {
        let Some(handle) = &self.handle else {
            return;
        };
        let mut disconnected = false;
        let mut outgoing = Vec::new();
        loop {
            match handle.rx.try_recv() {
                Ok(ev) => {
                    disconnected |= matches!(ev, DeviceEvent::Disconnected);
                    outgoing.extend(self.model.on_device(ev));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !disconnected {
                        disconnected = true;
                        self.model.on_device(DeviceEvent::Disconnected);
                    }
                    break;
                }
            }
            if disconnected {
                break;
            }
        }

        if disconnected {
            self.handle = None;
        } else {
            self.dispatch(outgoing);
        }
    }
}

fn open_live(info: &PadInfo, model: &mut AppModel) -> Result<DeviceHandle, HidError> {
    let transport = HidrawTransport::open(&info.devnode)?;
    let backups = BackupDir::default_for(info);
    model.on_connect(info.clone());
    model.set_backup_dir(backups.clone());
    Ok(gamesir_hid::spawn(
        info.clone(),
        Box::new(transport),
        backups,
    ))
}
