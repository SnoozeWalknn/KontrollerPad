//! Buttons page: press to pick, then choose what the button sends.

use std::sync::LazyLock;

use egui::{
    Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType,
};
use gamesir_proto::commands::Paddle;
use gamesir_proto::profile::{
    Button, FieldId, KeyCode, MAX_MAP_KEYS, MAX_STEPS, Macro, MacroStep, Value,
};

use super::buttons_modal::{self, MapperTab};
use super::{ghost_button, heading, is_staged, para, section_label, switch};
use crate::model::{AppModel, UiMsg};
use crate::pad_art;
use crate::theme;

/// Turbo speed set when the switch is turned on and the profile has none (the official medium rate).
const TURBO_ON: u8 = 12;
/// The official turbo slider runs from 1 to 30 (renderer module 160, `RangeSlideBar`).
const TURBO_MAX: u8 = 30;
/// What a new macro step presses and for how long, in milliseconds.
const NEW_STEP: MacroStep = MacroStep {
    key: KeyCode(9),
    hold: 100,
    delay: 100,
};
/// The official macro number boxes, in milliseconds (renderer module 160).
const HOLD_MIN: u16 = 10;
const HOLD_MAX: u16 = 5000;
const WAIT_MIN: u16 = 0;
const WAIT_MAX: u16 = 3000;
const CYCLE_MIN: u16 = 0;
const CYCLE_MAX: u16 = 1000;

/// Where the rear-paddle leaders sit, as a fraction of the drawn pad. The mockup places L4 at
/// 60/720 of the pad's width and R4 at 496/720, both 36/476 below the pad.
const L4_X: f32 = 60.0 / 720.0;
const R4_X: f32 = 496.0 / 720.0;
const LEADER_DROP: f32 = 36.0 / 476.0;

/// The groups the official picker shows its keys in.
const FAMILIES: [&str; 7] = [
    "Nothing",
    "Gamepad",
    "Keyboard",
    "Numpad",
    "Mouse",
    "Wheel",
    "Modifiers",
];

/// The 20-button quick target grid (5x4), matching the official quick-mapping sheet:
/// face, shoulders, triggers, sticks, D-pad, Select/Start, Capture, Mute, Shift and Nothing.
pub(crate) const TARGETS: [(&str, KeyCode); 20] = [
    ("Nothing", KeyCode::NC),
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
    ("Capture", KeyCode(16)),
    ("Mute", KeyCode(230)),
    ("Shift", KeyCode(231)),
];

/// The inspector for the Buttons page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    let Some(button) = model.selected_button() else {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| idle(ui, model, &mut msgs));
        return msgs;
    };
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| selected(ui, model, button, &mut msgs));
    msgs
}

fn idle(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    heading(ui, "Buttons");
    para(
        ui,
        "Press any button on your controller to change what it does. You can also click it in the picture.",
    );
    ui.add_space(18.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
        // The mockup's ping: a brass ring growing from 60% to 115% while it fades out.
        let t = (ui.input(|i| i.time) % 1.4 / 1.4) as f32;
        let alpha = (1.0 - t).clamp(0.0, 1.0);
        ui.painter().circle_stroke(
            rect.center(),
            16.0 * (0.6 + 0.55 * t),
            Stroke::new(2.0_f32, theme::BRASS.gamma_multiply(alpha)),
        );
        ui.ctx().request_repaint();
        ui.add_space(12.0);
        ui.label(
            RichText::new("Waiting for a press")
                .font(theme::plex(15.0))
                .color(theme::DIM),
        );
    });

    let bank = model.active_bank();
    let mut custom: Vec<(Button, String)> = Vec::new();
    for button in Button::ALL {
        if let Some(summary) = button_custom_summary(model, bank, button) {
            custom.push((button, summary));
        }
    }
    section_label(ui, "Active custom bindings");
    if custom.is_empty() {
        para(ui, "All buttons are at their default functions.");
    } else {
        for (button, summary) in &custom {
            ui.horizontal(|ui| {
                if ghost_button(ui, button_name(*button), true, Some(theme::SIGNAL)).clicked() {
                    msgs.push(UiMsg::SelectButton(*button));
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(summary)
                        .font(theme::plex(14.0))
                        .color(theme::INK),
                );
            });
            ui.add_space(4.0);
        }
    }

    section_label(ui, "All buttons");
    const ORDERED: [Button; 19] = [
        Button::A,
        Button::B,
        Button::X,
        Button::Y,
        Button::Capture,
        Button::L1,
        Button::R1,
        Button::L2,
        Button::R2,
        Button::Select,
        Button::L3,
        Button::R3,
        Button::L4,
        Button::R4,
        Button::Start,
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
    ];
    const COLS: usize = 5;
    const GAP: f32 = 6.0;
    const H: f32 = 34.0;
    let width = ui.available_width();
    let cell_w = (width - GAP * (COLS - 1) as f32) / COLS as f32;
    let rows = ORDERED.len().div_ceil(COLS);
    let (grid, _) = ui.allocate_exact_size(
        Vec2::new(width, rows as f32 * H + (rows - 1) as f32 * GAP),
        Sense::hover(),
    );
    for (i, &button) in ORDERED.iter().enumerate() {
        let (r, c) = (i / COLS, i % COLS);
        let cell = Rect::from_min_size(
            Pos2::new(
                grid.left() + c as f32 * (cell_w + GAP),
                grid.top() + r as f32 * (H + GAP),
            ),
            Vec2::new(cell_w, H),
        );
        let label = button_name(button);
        let resp = ui.interact(cell, ui.id().with(("btn_pick", i)), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        let has_custom = custom.iter().any(|(b, _)| *b == button);
        let border = if has_custom {
            theme::SIGNAL
        } else if resp.hovered() {
            theme::DIM
        } else {
            theme::SEAM
        };
        let p = ui.painter();
        p.rect_filled(cell, CornerRadius::same(8), theme::CAP);
        p.rect_stroke(
            cell,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
        p.text(
            cell.center(),
            Align2::CENTER_CENTER,
            label,
            theme::chakra(13.5),
            theme::INK,
        );
        if resp.clicked() {
            msgs.push(UiMsg::SelectButton(button));
        }
    }
}

fn button_custom_summary(
    model: &AppModel,
    bank: gamesir_proto::bank::Bank,
    button: Button,
) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(Value::KeyMap(keys)) = model.effective_value(bank, FieldId::KeyMap(button))
        && !keys.is_empty()
    {
        let own = own_target(button);
        if !(keys.len() == 1 && keys[0] == own) {
            let names: Vec<String> = keys.iter().map(|&k| key_label(k)).collect();
            parts.push(names.join(" + "));
        }
    }
    if let Some(Value::Turbo(speed)) = model.effective_value(bank, FieldId::KeyTurbo(button))
        && speed > 0
    {
        parts.push(format!("Turbo {speed}"));
    }
    if matches!(
        model.effective_value(bank, FieldId::KeyToggle(button)),
        Some(Value::Bool(true))
    ) {
        parts.push("Toggle".to_owned());
    }
    if let Some(paddle) = paddle_of(button)
        && let Some(Value::Macro(mac)) = model.effective_value(bank, FieldId::Macro(paddle))
        && !mac.steps.is_empty()
    {
        parts.push(format!("Macro ({} steps)", mac.steps.len()));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn selected(ui: &mut Ui, model: &AppModel, button: Button, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    ui.horizontal(|ui| {
        heading(ui, title(button));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ghost_button(ui, "All buttons", true, None).clicked() {
                msgs.push(UiMsg::ClearSelectedButton);
            }
        });
    });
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
    if keys.len() > 1 {
        ui.add_space(8.0);
        para(ui, "The quick grid above replaces every output.");
    }
    ui.add_space(14.0);
    mapping_editor(ui, button, &keys, msgs);
    ui.add_space(22.0);

    let turbo = match model.effective_value(bank, FieldId::KeyTurbo(button)) {
        Some(Value::Turbo(n)) => n,
        _ => 0,
    };
    let toggled = switch(ui, "Turbo", turbo > 0);
    if toggled {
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
    if turbo > 0 && !toggled {
        ui.add_space(6.0);
        if let Some(speed) = turbo_speed(ui, turbo) {
            msgs.push(UiMsg::Edit(FieldId::KeyTurbo(button), Value::Turbo(speed)));
        }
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

/// The turbo rate, on the official 1..30 scale. The app shows a plain rate: the unit the
/// official slider hints at is not one we can verify from the profile.
fn turbo_speed(ui: &mut Ui, value: u8) -> Option<u8> {
    let mut speed = value.clamp(1, TURBO_MAX);
    let changed = ui
        .add(egui::Slider::new(&mut speed, 1..=TURBO_MAX).text("Turbo speed"))
        .changed();
    changed.then_some(speed)
}

/// The output list and visual Keyboard / Mouse / Numpad / Controller / Macro picker launcher.
fn mapping_editor(ui: &mut Ui, button: Button, keys: &[KeyCode], msgs: &mut Vec<UiMsg>) {
    let field = FieldId::KeyMap(button);
    let mut next = keys.to_vec();
    let mut changed = false;
    let mut remove = None;
    if keys.is_empty() {
        para(ui, "This button keeps its own function.");
    } else {
        ui.horizontal_wrapped(|ui| {
            for (i, &code) in keys.iter().enumerate() {
                if ghost_button(
                    ui,
                    &format!("{} ×", key_label(code)),
                    true,
                    Some(theme::BRASS),
                )
                .clicked()
                {
                    remove = Some(i);
                }
            }
        });
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        if keys.len() < MAX_MAP_KEYS {
            if ghost_button(ui, "Add output", true, Some(theme::BRASS)).clicked() {
                buttons_modal::open(ui, MapperTab::Keyboard);
            }
        } else if ghost_button(ui, "Edit outputs", true, Some(theme::BRASS)).clicked() {
            buttons_modal::open(ui, MapperTab::Keyboard);
        }
        if ghost_button(ui, "Mouse", true, None).clicked() {
            buttons_modal::open(ui, MapperTab::Mouse);
        }
        if ghost_button(ui, "Keyboard", true, None).clicked() {
            buttons_modal::open(ui, MapperTab::Keyboard);
        }
        if ghost_button(ui, "Numpad", true, None).clicked() {
            buttons_modal::open(ui, MapperTab::Numpad);
        }
        if paddle_of(button).is_some() && ghost_button(ui, "Macro editor", true, None).clicked() {
            buttons_modal::open(ui, MapperTab::Macro);
        }
        if !keys.is_empty() && ghost_button(ui, "Clear outputs", true, None).clicked() {
            next.clear();
            changed = true;
        }
    });
    if let Some(i) = remove {
        next.remove(i);
        changed = true;
    }
    if changed {
        msgs.push(UiMsg::Edit(field, Value::KeyMap(next)));
    }
}

fn macro_steps(ui: &mut Ui, model: &AppModel, paddle: Paddle, msgs: &mut Vec<UiMsg>) {
    let field = FieldId::Macro(paddle);
    let mac = match model.effective_value(model.active_bank(), field) {
        Some(Value::Macro(m)) => m,
        _ => Macro::default(),
    };
    let mut next = mac.clone();
    let mut remove = None;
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
            next.steps.push(NEW_STEP);
        }
    });
    ui.add_space(10.0);
    if switch(ui, "Press to trigger", mac.press_to_trigger) {
        next.press_to_trigger = !mac.press_to_trigger;
    }
    if switch(ui, "Loop", mac.cycle) {
        next.cycle = !mac.cycle;
    }
    if mac.cycle {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Cycle time")
                    .font(theme::plex(15.0))
                    .color(theme::INK),
            );
            if let Some(value) = ms_field(ui, mac.cycle_time, CYCLE_MIN, CYCLE_MAX) {
                next.cycle_time = value;
            }
        });
    }
    ui.add_space(10.0);
    if mac.steps.is_empty() {
        para(
            ui,
            "No steps yet. Record one on the controller or add a step.",
        );
    }
    for (i, step) in mac.steps.iter().enumerate() {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{}", i + 1))
                        .font(theme::chakra(15.0))
                        .color(theme::DIM),
                );
                let key_id = format!("macro.{}.step.{i}.key", paddle_label(paddle));
                if let Some(code) = key_picker(ui, &key_id, step.key) {
                    next.steps[i].key = code;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ghost_button(ui, "Remove", true, None).clicked() {
                        remove = Some(i);
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Hold")
                        .font(theme::plex(14.0))
                        .color(theme::DIM),
                );
                if let Some(value) = ms_field(ui, step.hold, HOLD_MIN, HOLD_MAX) {
                    next.steps[i].hold = value;
                }
                // The 30th step has no stored wait bytes.
                if i + 1 < MAX_STEPS {
                    ui.label(
                        RichText::new("Wait")
                            .font(theme::plex(14.0))
                            .color(theme::DIM),
                    );
                    if let Some(value) = ms_field(ui, step.delay, WAIT_MIN, WAIT_MAX) {
                        next.steps[i].delay = value;
                    }
                }
            });
        });
        ui.add_space(6.0);
    }
    if let Some(i) = remove {
        next.steps.remove(i);
    }
    if next != mac {
        msgs.push(UiMsg::Edit(field, Value::Macro(next)));
    }
}

/// A number box for a macro time, in milliseconds, as the official app shows it.
fn ms_field(ui: &mut Ui, value: u16, min: u16, max: u16) -> Option<u16> {
    let mut v = value;
    let changed = ui
        .add(
            egui::DragValue::new(&mut v)
                .range(min..=max)
                .suffix(" ms")
                .speed(1.0)
                .min_decimals(0)
                .max_decimals(0),
        )
        .changed();
    changed.then_some(v)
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
        let (font, color) = match (on, code == KeyCode::NC) {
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
/// that paddle. The leaders hang off the drawn pad, not off fixed fractions of the canvas.
pub(crate) fn leaders(ui: &mut Ui, model: &AppModel, canvas: Rect, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    let pad = pad_art::shared().pad_screen_rect(canvas);
    for (button, x) in [(Button::L4, L4_X), (Button::R4, R4_X)] {
        let keys = match model.effective_value(bank, FieldId::KeyMap(button)) {
            Some(Value::KeyMap(keys)) => keys,
            _ => Vec::new(),
        };
        let sends = match current_target(button, &keys) {
            Some(KeyCode::NC) | None => "nothing".to_owned(),
            Some(code) => key_label(code),
        };
        let edited = is_staged(model, FieldId::KeyMap(button));
        let pressed = model
            .key_state()
            .is_some_and(|ks| ks.pressed.contains(button));
        let selected = model.selected_button() == Some(button);
        let origin = Pos2::new(
            pad.left() + pad.width() * x,
            pad.bottom() + pad.height() * LEADER_DROP,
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

/// A drop-down that picks any key the official app knows: the pad's own buttons, the keyboard
/// and numpad keys, the mouse buttons, the wheel, the two modifiers and `NC` ("Nothing"). The
/// code in use is always shown, even when the official app has no name for it. Returns the
/// newly picked code.
pub(crate) fn key_picker(ui: &mut egui::Ui, id: &str, selected: KeyCode) -> Option<KeyCode> {
    key_menu(ui, id, key_label(selected), Some(selected))
}

/// The key drop-down itself. `selected` is `None` for an empty slot, which reads as "Add output".
fn key_menu(
    ui: &mut egui::Ui,
    id: &str,
    label: String,
    selected: Option<KeyCode>,
) -> Option<KeyCode> {
    let mut picked = None;
    let known = known_keys();
    let known_code = selected.is_some_and(|code| known.iter().any(|(c, _)| *c == code));
    egui::ComboBox::from_id_salt(id)
        .selected_text(label.clone())
        .show_ui(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    if let Some(code) = selected
                        && !known_code
                        && ui.selectable_label(false, label.clone()).clicked()
                    {
                        picked = Some(code);
                    }
                    if !known_code {
                        ui.separator();
                    }
                    for (family, entries) in key_families(known) {
                        if entries.is_empty() {
                            continue;
                        }
                        ui.label(
                            RichText::new(family)
                                .font(theme::plex(13.0))
                                .color(theme::DIM),
                        );
                        for (code, name) in entries {
                            if ui.selectable_label(Some(code) == selected, name).clicked() {
                                picked = Some(code);
                            }
                        }
                    }
                });
        });
    picked
}

/// Every key code the official app knows, taken from the profile codec's own name table so the
/// picker never drifts from the wire format.
fn known_keys() -> &'static [(KeyCode, &'static str)] {
    static KEYS: LazyLock<Vec<(KeyCode, &'static str)>> = LazyLock::new(|| {
        (0u8..=255)
            .filter_map(|c| KeyCode(c).name().map(|name| (KeyCode(c), name)))
            .collect()
    });
    &KEYS
}

/// The official picker's groups, in the order it shows them.
fn key_families(known: &[(KeyCode, &'static str)]) -> Vec<(&'static str, Vec<(KeyCode, String)>)> {
    let mut out: Vec<(&'static str, Vec<(KeyCode, String)>)> =
        FAMILIES.iter().map(|f| (*f, Vec::new())).collect();
    for &(code, name) in known {
        let (family, label) = key_group(name);
        out[family].1.push((code, label));
    }
    out
}

/// Which group a key belongs to, and how it reads in the picker.
fn key_group(name: &str) -> (usize, String) {
    if name == "NC" {
        return (0, "Nothing".to_owned());
    }
    if let Some(rest) = name.strip_prefix("KB_NUM_") {
        return (3, numpad_label(rest));
    }
    if let Some(rest) = name.strip_prefix("KB_") {
        return (2, keyboard_label(rest));
    }
    if let Some(rest) = name.strip_prefix("MS_WHEEL_") {
        return (5, format!("Wheel {}", wheel_label(rest)));
    }
    if let Some(rest) = name.strip_prefix("MS_") {
        return (4, mouse_label(rest));
    }
    if name == "Mute" || name == "Shift" {
        return (6, name.to_owned());
    }
    (1, gamepad_label(name))
}

fn gamepad_label(name: &str) -> String {
    match name {
        "CRO" => "A".to_owned(),
        "CIR" => "B".to_owned(),
        "SQU" => "X".to_owned(),
        "TRI" => "Y".to_owned(),
        "L1" => "LB".to_owned(),
        "R1" => "RB".to_owned(),
        "L2" => "LT".to_owned(),
        "R2" => "RT".to_owned(),
        "L3" => "L3".to_owned(),
        "R3" => "R3".to_owned(),
        "FL1" => "L4".to_owned(),
        "FR1" => "R4".to_owned(),
        "PS" => "Home".to_owned(),
        "Sel" => "Select".to_owned(),
        "Sta" => "Start".to_owned(),
        "Camera" => "Capture".to_owned(),
        "Up" => "Up".to_owned(),
        "Under" => "Down".to_owned(),
        "Left" => "Left".to_owned(),
        "Right" => "Right".to_owned(),
        "LSUp" => "Left stick up".to_owned(),
        "LSUnder" => "Left stick down".to_owned(),
        "LSLeft" => "Left stick left".to_owned(),
        "LSRight" => "Left stick right".to_owned(),
        "RSUp" => "Right stick up".to_owned(),
        "RSUnder" => "Right stick down".to_owned(),
        "RSLeft" => "Right stick left".to_owned(),
        "RSRight" => "Right stick right".to_owned(),
        _ => name.to_owned(),
    }
}

fn keyboard_label(name: &str) -> String {
    match name {
        "ESC" => "Esc".to_owned(),
        "BACKQUOTE" => "`".to_owned(),
        "DEC" => "-".to_owned(),
        "ADD" => "+".to_owned(),
        "BACKSPACE" => "Backspace".to_owned(),
        "TAB" => "Tab".to_owned(),
        "LBRACKETS" => "[".to_owned(),
        "RBRACKETS" => "]".to_owned(),
        "BACKSLASH" => "\\".to_owned(),
        "CAPSLOCK" => "Caps lock".to_owned(),
        "SEMI" => ";".to_owned(),
        "QUOTE" => "'".to_owned(),
        "ENTER" => "Enter".to_owned(),
        "LSHIFT" => "Left shift".to_owned(),
        "RSHIFT" => "Right shift".to_owned(),
        "LCTRL" => "Left ctrl".to_owned(),
        "RCTRL" => "Right ctrl".to_owned(),
        "WIN" => "Win".to_owned(),
        "LALT" => "Left alt".to_owned(),
        "RALT" => "Right alt".to_owned(),
        "SPACE" => "Space".to_owned(),
        "COMMA" => ",".to_owned(),
        "DOT" => ".".to_owned(),
        "SLASH" => "/".to_owned(),
        _ => name.to_owned(),
    }
}

fn numpad_label(name: &str) -> String {
    match name {
        "INSERT" => "Num insert".to_owned(),
        "HOME" => "Num home".to_owned(),
        "PGUP" => "Num page up".to_owned(),
        "DELETE" => "Num delete".to_owned(),
        "END" => "Num end".to_owned(),
        "PGDN" => "Num page down".to_owned(),
        "UP" => "Num up".to_owned(),
        "DOWN" => "Num down".to_owned(),
        "LEFT" => "Num left".to_owned(),
        "RIGHT" => "Num right".to_owned(),
        "LOCK" => "Num lock".to_owned(),
        "DIV" => "Num /".to_owned(),
        "MUL" => "Num *".to_owned(),
        "DEC" => "Num -".to_owned(),
        "ADD" => "Num +".to_owned(),
        "DOT" => "Num .".to_owned(),
        "ENTER" => "Num enter".to_owned(),
        "PLAY" => "Num play".to_owned(),
        "STOP" => "Num stop".to_owned(),
        "NEXT" => "Num next".to_owned(),
        "PREV" => "Num prev".to_owned(),
        "VOL_UP" => "Num volume up".to_owned(),
        "VOL_DOWN" => "Num volume down".to_owned(),
        "MUTE" => "Num mute".to_owned(),
        _ => format!("Num {name}"),
    }
}

fn mouse_label(name: &str) -> String {
    match name {
        "LEFT_CLICK" => "Left click".to_owned(),
        "MID_CLICK" => "Middle click".to_owned(),
        "RIGHT_CLICK" => "Right click".to_owned(),
        "BUTTON4" => "Button 4".to_owned(),
        "BUTTON5" => "Button 5".to_owned(),
        _ => name.to_owned(),
    }
}

fn wheel_label(name: &str) -> String {
    match name {
        "UP" => "up".to_owned(),
        "DOWN" => "down".to_owned(),
        _ => name.to_owned(),
    }
}

/// The target the grid shows as chosen: the first mapped key, `None` when the button keeps its
/// own function. Paddles have no function of their own, so an empty map reads as "Nothing".
fn current_target(button: Button, keys: &[KeyCode]) -> Option<KeyCode> {
    match keys.first() {
        Some(&k) => Some(k),
        None if paddle_of(button).is_some() => Some(KeyCode::NC),
        None => Some(own_target(button)),
    }
}

/// The code this button sends unmapped.
fn own_target(button: Button) -> KeyCode {
    if paddle_of(button).is_some() {
        return KeyCode::NC;
    }
    KeyCode::from_name(button.js_name()).unwrap_or(KeyCode::NC)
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

pub(crate) fn paddle_of(button: Button) -> Option<Paddle> {
    match button {
        Button::L4 => Some(Paddle::L4),
        Button::R4 => Some(Paddle::R4),
        _ => None,
    }
}

/// How a key reads in the user interface.
pub(crate) fn key_label(code: KeyCode) -> String {
    if let Some(&(label, _)) = TARGETS.iter().find(|(_, c)| *c == code) {
        return label.to_owned();
    }
    match code.name() {
        Some(name) => key_group(name).1,
        None => format!("key {}", code.0),
    }
}

/// The name of a button on the pad.
pub(crate) fn button_name(button: Button) -> &'static str {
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

/// The name of a rear paddle, for the user interface.
pub(crate) fn paddle_label(paddle: Paddle) -> &'static str {
    match paddle {
        Paddle::L4 => "L4",
        Paddle::R4 => "R4",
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
