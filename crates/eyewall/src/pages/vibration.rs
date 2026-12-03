//! Vibration page: the four motor strengths and a live test.

use egui::Ui;
use gamesir_proto::profile::{FieldId, Motor, Value};

use super::{ghost_button, heading, is_staged, para, pct_slider, section_label};
use crate::model::{AppModel, UiMsg};

const MOTORS: [(Motor, &str); 4] = [
    (Motor::Left, "Left grip"),
    (Motor::Right, "Right grip"),
    (Motor::LeftTrigger, "Left trigger"),
    (Motor::RightTrigger, "Right trigger"),
];

/// The official app stores strength in 25 % steps; an edit snaps to the nearest one so the
/// slider shows what will be written. Read values are shown exactly.
pub fn snap(v: u8) -> u8 {
    ((u16::from(v.min(100)) + 12) / 25 * 25) as u8
}

/// The inspector for the Vibration page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            heading(ui, "Vibration");
            para(ui, "How strongly each motor rumbles in this profile.");
            section_label(ui, "Strength");
            let bank = model.active_bank();
            for (motor, name) in MOTORS {
                let field = FieldId::Motor(motor);
                let Some(Value::Motor(v)) = model.effective_value(bank, field) else {
                    continue;
                };
                if let Some(next) = pct_slider(ui, name, v, 0..=100, is_staged(model, field))
                    .map(snap)
                    .filter(|&n| n != v)
                {
                    msgs.push(UiMsg::Edit(field, Value::Motor(next)));
                }
            }
            ui.add_space(22.0);
            // Sent at once for one second, as in the official app; nothing is staged.
            if ghost_button(ui, "Test vibration", model.connected(), None).clicked() {
                msgs.push(UiMsg::Vibrate);
            }
        });
    msgs
}
