//! eyewall: native configurator for the GameSir Cyclone 2.
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

use eframe::egui;
use eyewall::demo;
use eyewall::model::{AppModel, UiMsg};
use eyewall::{shell, theme};
use gamesir_hid::{BackupDir, Command, DeviceEvent, DeviceHandle, HidrawTransport, discover};

const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const MIN_WINDOW_WIDTH: f32 = 960.0;
const MIN_WINDOW_HEIGHT: f32 = 640.0;
const WORKER_POLL_INTERVAL: Duration = Duration::from_millis(50);

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: eyewall [--demo]");
        return Ok(());
    }
    let demo_mode = args.iter().any(|a| a == "--demo");

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Cyclone 2")
            .with_inner_size([WINDOW_WIDTH, WINDOW_HEIGHT])
            .with_min_inner_size([MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT]),
        ..Default::default()
    };

    eframe::run_native(
        "Cyclone 2",
        native_options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(EyewallApp::new(demo_mode)))
        }),
    )
}

struct EyewallApp {
    model: AppModel,
    handle: Option<DeviceHandle>,
    focused: bool,
}

impl EyewallApp {
    fn new(demo_mode: bool) -> Self {
        let mut model = AppModel::default();
        let handle = if demo_mode {
            model.on_connect(demo::demo_pad_info());
            let backups = demo::backup_dir();
            model.set_backup_dir(backups.clone());
            Some(demo::spawn(backups))
        } else {
            connect_live_pad(&mut model)
        };

        Self {
            model,
            handle,
            focused: true,
        }
    }

    fn dispatch(&mut self, cmds: Vec<Command>) {
        if let Some(handle) = &self.handle {
            for cmd in cmds {
                if handle.tx.send(cmd).is_err() {
                    self.handle = None;
                    self.model.on_device(DeviceEvent::Disconnected);
                    break;
                }
            }
        }
    }

    fn drain_device_events(&mut self) {
        let mut disconnected = false;
        let mut outgoing = Vec::new();

        if let Some(handle) = &self.handle {
            loop {
                match handle.rx.try_recv() {
                    Ok(ev) => {
                        if matches!(ev, DeviceEvent::Disconnected) {
                            disconnected = true;
                        }
                        outgoing.extend(self.model.on_device(ev));
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        self.model.on_device(DeviceEvent::Disconnected);
                        break;
                    }
                }
            }
        }

        if disconnected {
            self.handle = None;
        } else if !outgoing.is_empty() {
            self.dispatch(outgoing);
        }
    }
}

impl eframe::App for EyewallApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now_focused = ctx.input(|i| i.focused);
        if now_focused != self.focused {
            self.focused = now_focused;
            let cmds = self.model.on_ui(UiMsg::Focus(now_focused));
            self.dispatch(cmds);
        }

        self.drain_device_events();

        let ui_msgs = shell::show(ctx, &self.model);
        for msg in ui_msgs {
            let cmds = self.model.on_ui(msg);
            self.dispatch(cmds);
        }

        if self.handle.is_some() {
            ctx.request_repaint_after(WORKER_POLL_INTERVAL);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.tx.send(Command::Shutdown);
        }
    }
}

fn connect_live_pad(model: &mut AppModel) -> Option<DeviceHandle> {
    for info in discover() {
        if let Ok(transport) = HidrawTransport::open(&info.devnode) {
            let backups = BackupDir::default_for(&info);
            model.on_connect(info.clone());
            model.set_backup_dir(backups.clone());
            return Some(gamesir_hid::spawn(info, Box::new(transport), backups));
        }
    }
    None
}
