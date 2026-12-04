use gamesir_proto::profile::{Button, FieldId, KeyCode, Value};
use kontrollerpad::{app::App, model::UiMsg, theme};
use std::time::Duration;

#[test]
fn demo_shutdown_removes_real_prewrite_backups() {
    let mut app = App::demo();
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let tick = |app: &mut App| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.update(ctx));
    };
    for _ in 0..500 {
        tick(&mut app);
        if app.model().image(app.model().active_bank()).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        app.model().image(app.model().active_bank()).is_some(),
        "demo loaded"
    );
    let bank = app.model().active_bank();
    let before = app
        .model()
        .effective_value(bank, FieldId::KeyMap(Button::L4));
    let code = if before == Some(Value::KeyMap(vec![KeyCode(11)])) {
        KeyCode(9)
    } else {
        KeyCode(11)
    };
    app.send_ui(UiMsg::Edit(
        FieldId::KeyMap(Button::L4),
        Value::KeyMap(vec![code]),
    ));
    app.send_ui(UiMsg::Save);
    for _ in 0..500 {
        tick(&mut app);
        if !app.model().is_saving() && app.model().staged_count() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!app.model().is_saving());
    assert_eq!(app.model().staged_count(), 0);
    let dir = app.model().backup_dir().unwrap();
    assert!(
        dir.file_for(bank).is_file(),
        "worker created the prewrite backup"
    );
    let root = dir.path().parent().unwrap().to_path_buf();
    app.shutdown();
    assert!(!root.exists(), "closing demo removes its backup directory");
}
