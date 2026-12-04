//! kontrollerpad: native configurator for the GameSir Cyclone 2.
use std::process::ExitCode;

use eframe::egui;
use kontrollerpad::app::App;
use kontrollerpad::theme;

const USAGE: &str = "Usage: kontrollerpad [--demo]";
const WINDOW_WIDTH: f32 = 1280.0;
const WINDOW_HEIGHT: f32 = 800.0;
const MIN_WINDOW_WIDTH: f32 = 960.0;
const MIN_WINDOW_HEIGHT: f32 = 640.0;

fn main() -> ExitCode {
    let mut demo_mode = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--demo" => demo_mode = true,
            other => {
                eprintln!("kontrollerpad: unrecognized argument '{other}'\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if demo_mode {
                "KontrollerPad — Demo"
            } else {
                "KontrollerPad"
            })
            .with_app_id("kontrollerpad")
            .with_inner_size([WINDOW_WIDTH, WINDOW_HEIGHT])
            .with_min_inner_size([MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT]),
        ..Default::default()
    };

    let result = eframe::run_native(
        "KontrollerPad",
        native_options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            let app = if demo_mode { App::demo() } else { App::live() };
            Ok(Box::new(KontrollerPadApp(app)))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("kontrollerpad: {err}");
            ExitCode::FAILURE
        }
    }
}

struct KontrollerPadApp(App);

impl eframe::App for KontrollerPadApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.0.update(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.0.shutdown();
    }
}
