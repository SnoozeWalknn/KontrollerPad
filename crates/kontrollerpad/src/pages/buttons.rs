//! Buttons page: press to pick, then choose what the button sends.

use egui::{
    Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType,
};
use gamesir_proto::commands::Paddle;
use gamesir_proto::profile::{Button, FieldId, KeyCode, MAX_STEPS, Macro, MacroStep, Value};

use super::{ghost_button, heading, is_staged, para, section_label, switch};
use crate::model::{AppModel, UiMsg};
use crate::theme;

/// `NC`: the official app's "no key" target.
const NOTHING: KeyCode = KeyCode(255);
/// Turbo speed set when the switch is turned on and the profile has none (the official medium rate).
const TURBO_ON: u8 = 12;
/// What a new macro step presses and for how long, in milliseconds.
const NEW_STEP: MacroStep = MacroStep {
    key: KeyCode(9),
    hold: 50,
    delay: 50,
};

/// The target grid, in the mockup's order: label and the key code it sends.
pub(crate) const TARGETS: [(&str, KeyCode); 17] = [
    ("Nothing", NOTHING),
    ("A", KeyCode(9)),
    ("B", KeyCode(10)),
    ("X", KeyCode(11)),
    ("Y", KeyCode(12)),
    ("LB", KeyCode(5)),
    ("RB", KeyCode(6)),
    ("LT", KeyCode(19)),
    ("RT", KeyCode(20)),
    ("L3", KeyCode(7)),
    ("R3", KeyCode(8)),
    ("Up", KeyCode(1)),
    ("Down", KeyCode(2)),
    ("Left", KeyCode(3)),
    ("Right", KeyCode(4)),
    ("Select", KeyCode(14)),
    ("Start", KeyCode(15)),
];

/// The inspector for the Buttons page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    let Some(button) = model.selected_button() else {
        idle(ui);
        return msgs;
    };
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| selected(ui, model, button, &mut msgs));
    msgs
}

fn idle(ui: &mut Ui) {
    heading(ui, "Buttons");
    para(
        ui,
        "Press any button on your controller to change what it does. You can also click it in the picture.",
    );
    ui.add_space(26.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
        // The mockup's ping: a brass ring growing from 60% to 115% while it fades out.
        let t = (ui.input(|i| i.time) % 1.4 / 1.4) as f32;
        let alpha = (1.0 - t).clamp(0.0, 1.0);
        ui.painter().circle_stroke(
            rect.center(),
            18.0 * (0.6 + 0.55 * t),
            Stroke::new(2.0_f32, theme::BRASS.gamma_multiply(alpha)),
        );
        ui.ctx().request_repaint();
        ui.add_space(14.0);
        ui.label(
            RichText::new("Waiting for a press")
                .font(theme::plex(15.0))
                .color(theme::DIM),
        );
    });
}

fn selected(ui: &mut Ui, model: &AppModel, button: Button, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    heading(ui, title(button));
    para(ui, &description(button));

    section_label(ui, "Sends");
    let keys = match model.effective_value(bank, FieldId::KeyMap(button)) {
        Some(Value::KeyMap(keys)) => keys,
        _ => Vec::new(),
    };
    let current = current_target(button, &keys);
    if let Some(code) = target_grid(ui, current, own_target(button)) {
        msgs.push(UiMsg::Edit(
            FieldId::KeyMap(button),
            Value::KeyMap(map_for(button, code)),
        ));
    }
    ui.add_space(22.0);

    let turbo = match model.effective_value(bank, FieldId::KeyTurbo(button)) {
        Some(Value::Turbo(n)) => n,
        _ => 0,
    };
    if switch(ui, "Turbo", turbo > 0) {
        let on = match model
            .profile(bank)
            .map(|p| p.get(FieldId::KeyTurbo(button)))
        {
            Some(Value::Turbo(n)) if n > 0 => n,
            _ => TURBO_ON,
        };
        let speed = if turbo > 0 { 0 } else { on };
        msgs.push(UiMsg::Edit(FieldId::KeyTurbo(button), Value::Turbo(speed)));
    }
    let toggle = matches!(
        model.effective_value(bank, FieldId::KeyToggle(button)),
        Some(Value::Bool(true))
    );
    if switch(ui, "Toggle on press", toggle) {
        msgs.push(UiMsg::Edit(
            FieldId::KeyToggle(button),
            Value::Bool(!toggle),
        ));
    }

    if let Some(paddle) = paddle_of(button) {
        macro_steps(ui, model, paddle, msgs);
    }
}

fn macro_steps(ui: &mut Ui, model: &AppModel, paddle: Paddle, msgs: &mut Vec<UiMsg>) {
    let field = FieldId::Macro(paddle);
    let mac = match model.effective_value(model.active_bank(), field) {
        Some(Value::Macro(m)) => m,
        _ => Macro::default(),
    };
    section_label(ui, "Macro");
    let recording = model
        .key_state()
        .is_some_and(|ks| ks.macro_recording && ks.recording_paddle == Some(paddle));
    ui.horizontal(|ui| {
        let record = if recording {
            "Stop recording"
        } else {
            "Record"
        };
        let accent = recording.then_some(theme::SIGNAL);
        if ghost_button(ui, record, model.connected(), accent).clicked() {
            msgs.push(UiMsg::SetMacroRecord {
                paddle,
                on: !recording,
            });
        }
        let can_add = mac.steps.len() < MAX_STEPS;
        if ghost_button(ui, "Add step", can_add, None).clicked() && can_add {
            let mut next = mac.clone();
            next.steps.push(NEW_STEP);
            msgs.push(UiMsg::Edit(field, Value::Macro(next)));
        }
    });
    ui.add_space(10.0);
    if mac.steps.is_empty() {
        para(
            ui,
            "No steps yet. Record one on the controller or add a step.",
        );
        return;
    }
    let mut remove = None;
    for (i, step) in mac.steps.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{}", i + 1))
                    .font(theme::chakra(15.0))
                    .color(theme::DIM),
            );
            ui.label(
                RichText::new(key_label(step.key))
                    .font(theme::chakra(15.0))
                    .color(theme::INK),
            );
            ui.label(
                RichText::new(format!(
                    "hold {} ms, then wait {} ms",
                    step.hold, step.delay
                ))
                .font(theme::plex(14.0))
                .color(theme::DIM),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ghost_button(ui, "Remove", true, None).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        let mut next = mac;
        next.steps.remove(i);
        msgs.push(UiMsg::Edit(field, Value::Macro(next)));
    }
}

/// The 5-column grid of targets. `current` is filled brass; `own` (what the button does by
/// default) gets a seam outline. Returns the code the user picked.
fn target_grid(ui: &mut Ui, current: Option<KeyCode>, own: KeyCode) -> Option<KeyCode> {
    const COLS: usize = 5;
    const GAP: f32 = 8.0;
    const H: f32 = 46.0;
    let width = ui.available_width();
    let cell_w = (width - GAP * (COLS - 1) as f32) / COLS as f32;
    let rows = TARGETS.len().div_ceil(COLS);
    let (grid, _) = ui.allocate_exact_size(
        Vec2::new(width, rows as f32 * H + (rows - 1) as f32 * GAP),
        Sense::hover(),
    );
    let mut picked = None;
    for (i, &(label, code)) in TARGETS.iter().enumerate() {
        let (r, c) = (i / COLS, i % COLS);
        let cell = Rect::from_min_size(
            Pos2::new(
                grid.left() + c as f32 * (cell_w + GAP),
                grid.top() + r as f32 * (H + GAP),
            ),
            Vec2::new(cell_w, H),
        );
        let round = matches!(label, "A" | "B" | "X" | "Y");
        let shape = if round {
            Rect::from_center_size(cell.center(), Vec2::splat(H))
        } else {
            cell
        };
        let on = current == Some(code);
        let response = ui.interact(shape, ui.id().with(("target", i)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, label));
        let radius = if round {
            CornerRadius::same(23)
        } else {
            CornerRadius::same(10)
        };
        let fill = if on { theme::BRASS } else { theme::CAP };
        let border = if !on && code == own {
            theme::SEAM
        } else if response.hovered() && !on {
            theme::DIM
        } else {
            Color32::TRANSPARENT
        };
        let painter = ui.painter();
        painter.rect_filled(shape, radius, fill);
        painter.rect_stroke(
            shape,
            radius,
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        let (font, color) = match (on, code == NOTHING) {
            (true, _) => (theme::chakra(15.0), theme::NIGHT),
            (false, true) => (theme::plex(14.0), theme::DIM),
            (false, false) => (theme::chakra(15.0), theme::INK),
        };
        painter.text(shape.center(), Align2::CENTER_CENTER, label, font, color);
        if response.clicked() && !on {
            picked = Some(code);
        }
    }
    picked
}

/// Draws the "L4 sends …" and "R4 sends …" leaders under the controller; clicking one selects
/// that paddle.
pub(crate) fn leaders(ui: &mut Ui, model: &AppModel, canvas: Rect, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    for (button, fx) in [(Button::L4, 150.0 / 900.0), (Button::R4, 586.0 / 900.0)] {
        let keys = match model.effective_value(bank, FieldId::KeyMap(button)) {
            Some(Value::KeyMap(keys)) => keys,
            _ => Vec::new(),
        };
        let sends = match current_target(button, &keys) {
            Some(NOTHING) | None => "nothing".to_owned(),
            Some(code) => key_label(code),
        };
        let edited = is_staged(model, FieldId::KeyMap(button));
        let pressed = model
            .key_state()
            .is_some_and(|ks| ks.pressed.contains(button));
        let selected = model.selected_button() == Some(button);
        let origin = Pos2::new(
            canvas.left() + canvas.width() * fx,
            canvas.top() + canvas.height() * (546.0 / 610.0),
        );
        let key = button_name(button);
        let galley = ui.painter().layout_no_wrap(
            key.to_owned(),
            theme::chakra(15.0),
            if pressed { theme::NIGHT } else { theme::INK },
        );
        let chip = Rect::from_min_size(origin, galley.size() + Vec2::new(18.0, 12.0));
        let chip_resp = ui.interact(chip, ui.id().with(("leader", key)), Sense::click());
        chip_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, key));
        let painter = ui.painter();
        let border = if pressed {
            theme::BRASS
        } else if selected {
            theme::SIGNAL
        } else {
            theme::SEAM
        };
        painter.rect_filled(
            chip,
            CornerRadius::same(7),
            if pressed {
                theme::BRASS
            } else {
                Color32::TRANSPARENT
            },
        );
        painter.rect_stroke(
            chip,
            CornerRadius::same(7),
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        painter.galley(chip.min + Vec2::new(9.0, 6.0), galley, theme::INK);

        let mut job = egui::text::LayoutJob::default();
        let fmt = |color| egui::TextFormat::simple(theme::plex(15.0), color);
        job.append("sends ", 0.0, fmt(theme::DIM));
        job.append(
            &sends,
            0.0,
            egui::TextFormat::simple(
                theme::chakra(15.0),
                if edited { theme::SIGNAL } else { theme::INK },
            ),
        );
        let size = ui.fonts(|f| f.layout_job(job.clone())).size();
        let text_rect =
            Align2::LEFT_CENTER.anchor_size(Pos2::new(chip.right() + 10.0, chip.center().y), size);
        ui.put(text_rect, egui::Label::new(job).selectable(false));
        if chip_resp.clicked() {
            msgs.push(UiMsg::SelectButton(button));
        }
    }
}

/// The target the grid shows as chosen: the first mapped key, `None` when the button keeps its
/// own function. Paddles have no function of their own, so an empty map reads as "Nothing".
fn current_target(button: Button, keys: &[KeyCode]) -> Option<KeyCode> {
    match keys.first() {
        Some(&k) => Some(k),
        None if paddle_of(button).is_some() => Some(NOTHING),
        None => Some(own_target(button)),
    }
}

/// The code this button sends unmapped.
fn own_target(button: Button) -> KeyCode {
    if paddle_of(button).is_some() {
        return NOTHING;
    }
    KeyCode::from_name(button.js_name()).unwrap_or(NOTHING)
}

/// The map that makes `button` send `code`: empty when that is what it does anyway, so picking a
/// button's own function clears the mapping rather than writing a redundant one.
fn map_for(button: Button, code: KeyCode) -> Vec<KeyCode> {
    if code == own_target(button) {
        Vec::new()
    } else {
        vec![code]
    }
}

fn paddle_of(button: Button) -> Option<Paddle> {
    match button {
        Button::L4 => Some(Paddle::L4),
        Button::R4 => Some(Paddle::R4),
        _ => None,
    }
}

fn key_label(code: KeyCode) -> String {
    if let Some(&(label, _)) = TARGETS.iter().find(|(_, c)| *c == code) {
        return label.to_owned();
    }
    match code.name() {
        Some("CRO") => "A".to_owned(),
        Some("Camera") => "Capture".to_owned(),
        Some("FL1") => "L4".to_owned(),
        Some("FR1") => "R4".to_owned(),
        Some("PS") => "Home".to_owned(),
        Some(name) => name.strip_prefix("KB_").unwrap_or(name).to_owned(),
        None => format!("key {}", code.0),
    }
}

fn button_name(button: Button) -> &'static str {
    match button {
        Button::A => "A",
        Button::B => "B",
        Button::X => "X",
        Button::Y => "Y",
        Button::L1 => "LB",
        Button::R1 => "RB",
        Button::L2 => "LT",
        Button::R2 => "RT",
        Button::L3 => "L3",
        Button::R3 => "R3",
        Button::Up => "Up",
        Button::Down => "Down",
        Button::Left => "Left",
        Button::Right => "Right",
        Button::L4 => "L4",
        Button::R4 => "R4",
        Button::Select => "Select",
        Button::Start => "Start",
        Button::Capture => "Capture",
    }
}

/// The inspector heading for a selected button.
pub fn title(button: Button) -> &'static str {
    match button {
        Button::A => "A button",
        Button::B => "B button",
        Button::X => "X button",
        Button::Y => "Y button",
        Button::L1 => "Left bumper",
        Button::R1 => "Right bumper",
        Button::L2 => "Left trigger",
        Button::R2 => "Right trigger",
        Button::L3 => "Left stick click",
        Button::R3 => "Right stick click",
        Button::Up => "D-pad up",
        Button::Down => "D-pad down",
        Button::Left => "D-pad left",
        Button::Right => "D-pad right",
        Button::L4 => "Back L4",
        Button::R4 => "Back R4",
        Button::Select => "Select",
        Button::Start => "Start",
        Button::Capture => "Capture",
    }
}

fn description(button: Button) -> String {
    let what = match button {
        Button::L4 => "Left rear paddle. ",
        Button::R4 => "Right rear paddle. ",
        _ => "",
    };
    format!("{what}Choose what it sends when pressed.")
}
