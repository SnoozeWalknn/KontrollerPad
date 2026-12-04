//! Triggers page: live travel, trigger range and output.

use egui::{CornerRadius, Pos2, Rect, Sense, Ui, Vec2};
use gamesir_proto::profile::{Analog, Button, FieldId, KeyCode, Trigger, Value};

use super::buttons::key_picker;
use super::sticks::curve_editor;
use super::{
    heading, is_staged, local, para, pct_slider, section_label, segmented, set_local, switch,
};
use crate::model::{AppModel, UiMsg};
use crate::theme;

const LT: KeyCode = KeyCode(19);
const RT: KeyCode = KeyCode(20);

/// The inspector for the Triggers page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    let right: bool = local(ui, "triggers.right");
    let trigger = if right { Trigger::Right } else { Trigger::Left };
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            heading(
                ui,
                if right {
                    "Right trigger"
                } else {
                    "Left trigger"
                },
            );
            para(ui, "Pull the trigger to see how far it travels.");
            ui.add_space(12.0);
            if let Some(i) = segmented(ui, "trigger", &["Left", "Right"], Some(usize::from(right)))
            {
                set_local(ui, "triggers.right", i == 1);
            }
            body(ui, model, trigger, &mut msgs);
        });
    msgs
}

fn body(ui: &mut Ui, model: &AppModel, trigger: Trigger, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    let analog = Analog::Trigger(trigger);
    let Some(Value::Deadzone(dz)) = model.effective_value(bank, FieldId::Deadzone(analog)) else {
        return;
    };
    let pull = model.key_state().map(|ks| match trigger {
        Trigger::Left => ks.lt,
        Trigger::Right => ks.rt,
    });
    travel(ui, pull, dz.begin, dz.end);

    section_label(ui, "Trigger range");
    let edited = is_staged(model, FieldId::Deadzone(analog));
    let mut next = dz;
    if let Some(v) = pct_slider(
        ui,
        "Starts at",
        dz.begin,
        0..=dz.end.saturating_sub(1),
        edited,
    ) {
        next.begin = v;
    }
    if let Some(v) = pct_slider(
        ui,
        "Full at",
        dz.end,
        dz.begin.saturating_add(1).min(100)..=100,
        edited,
    ) {
        next.end = v;
    }
    if let Some(value) = pct_slider(
        ui,
        "Minimum output",
        dz.anti_begin,
        0..=dz.anti_end.saturating_sub(1).min(100),
        edited,
    ) {
        next.anti_begin = value;
    }
    if let Some(value) = pct_slider(
        ui,
        "Maximum output",
        dz.anti_end,
        dz.anti_begin.saturating_add(1).min(100)..=100,
        edited,
    ) {
        next.anti_end = value;
    }
    if next != dz {
        msgs.push(UiMsg::Edit(
            FieldId::Deadzone(analog),
            Value::Deadzone(next),
        ));
    }
    section_label(ui, "Response curve");
    if let Some(Value::Curve(curve)) = model.effective_value(bank, FieldId::Curve(analog))
        && let Some(next) = curve_editor(ui, "trigger", &curve, &dz)
    {
        msgs.push(UiMsg::Edit(FieldId::Curve(analog), Value::Curve(next)));
    }

    section_label(ui, "Output");
    let button = match trigger {
        Trigger::Left => Button::L2,
        Trigger::Right => Button::R2,
    };
    let own = if trigger == Trigger::Left { LT } else { RT };
    let keys = match model.effective_value(bank, FieldId::KeyMap(button)) {
        Some(Value::KeyMap(keys)) => keys,
        _ => Vec::new(),
    };
    let current = keys.first().copied().unwrap_or(own);
    let options = [("LT", LT), ("RT", RT), ("Nothing", KeyCode::NC)];
    let names: Vec<&str> = options.iter().map(|(n, _)| *n).collect();
    let at = options.iter().position(|(_, c)| *c == current);
    if let Some(i) = segmented(ui, "trigger.output", &names, at) {
        let code = options[i].1;
        let map = if code == own { Vec::new() } else { vec![code] };
        msgs.push(UiMsg::Edit(FieldId::KeyMap(button), Value::KeyMap(map)));
    }
    ui.label("Other output");
    if let Some(code) = key_picker(ui, "trigger.key", current) {
        let map = if code == own { Vec::new() } else { vec![code] };
        msgs.push(UiMsg::Edit(FieldId::KeyMap(button), Value::KeyMap(map)));
    }
    ui.add_space(14.0);
    if let Some(Value::HairTrigger(hair)) =
        model.effective_value(bank, FieldId::HairTrigger(trigger))
    {
        let mut next = hair;
        if switch(ui, "Hair trigger", hair.enabled) {
            next.enabled = !hair.enabled;
        }
        if next.enabled {
            let at = match hair.mode {
                1 => Some(0),
                2 => Some(1),
                _ => None,
            };
            if let Some(i) = segmented(ui, "trigger.mode", &["Adaptive", "Fixed"], at) {
                next.mode = i as u8 + 1;
            }
            let edited = is_staged(model, FieldId::HairTrigger(trigger));
            if let Some(value) = pct_slider(
                ui,
                "Hair trigger starts at",
                hair.begin,
                1..=hair.end.saturating_sub(1).clamp(1, 100),
                edited,
            ) {
                next.begin = value;
            }
            if let Some(value) = pct_slider(
                ui,
                "Hair trigger full at",
                hair.end,
                hair.begin.saturating_add(1).min(100)..=100,
                edited,
            ) {
                next.end = value;
            }
        }
        if next != hair {
            msgs.push(UiMsg::Edit(
                FieldId::HairTrigger(trigger),
                Value::HairTrigger(next),
            ));
        }
    }
}

/// A horizontal bar of the live pull with the active range marked and live % readout.
fn travel(ui: &mut Ui, pull: Option<u8>, begin: u8, end: u8) {
    ui.add_space(14.0);
    if let Some(p) = pull {
        let pct = (f32::from(p) / 255.0 * 100.0).round() as u8;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Live pull")
                    .font(theme::plex(13.0))
                    .color(theme::DIM),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("{pct}%"))
                        .font(theme::chakra(14.0))
                        .color(if pct > 0 { theme::BRASS } else { theme::DIM }),
                );
            });
        });
        ui.add_space(4.0);
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(7), theme::NIGHT);
    let x = |pct: f32| rect.left() + rect.width() * pct / 100.0;
    let range = Rect::from_min_max(
        Pos2::new(x(f32::from(begin)), rect.top()),
        Pos2::new(x(f32::from(end)), rect.bottom()),
    );
    painter.rect_filled(range, CornerRadius::same(7), theme::SEAM);
    if let Some(p) = pull {
        let pct = f32::from(p) / 255.0 * 100.0;
        let fill = Rect::from_min_max(rect.min, Pos2::new(x(pct), rect.bottom()));
        painter.rect_filled(fill, CornerRadius::same(7), theme::BRASS);
    }
}
