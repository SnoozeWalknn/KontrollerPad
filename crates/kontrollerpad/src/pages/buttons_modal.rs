//! Visual button-mapping modal: Mouse diagram, QWERTY Keyboard, Numeric Keypad + Navigation,
//! Controller grid, and L4/R4 Macro editor, styled in KontrollerPad's obsidian & brass palette.

use egui::{
    Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
    WidgetInfo, WidgetType,
};
use gamesir_proto::commands::Paddle;
use gamesir_proto::profile::{
    Button, FieldId, KeyCode, MAX_MAP_KEYS, MAX_STEPS, Macro, MacroStep, Value,
};

use super::buttons::{TARGETS, key_label, key_picker, paddle_of, title};
use super::{ghost_button, segmented};
use crate::model::{AppModel, UiMsg};
use crate::theme;

const TURBO_MAX: u8 = 30;
const NEW_STEP: MacroStep = MacroStep {
    key: KeyCode(9),
    hold: 100,
    delay: 100,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapperTab {
    #[default]
    Keyboard,
    Numpad,
    Mouse,
    Controller,
    Macro,
}

fn open_id() -> Id {
    Id::new(("buttons.modal", "open"))
}

fn tab_id() -> Id {
    Id::new(("buttons.modal", "tab"))
}

fn multi_id() -> Id {
    Id::new(("buttons.modal", "multi"))
}

/// Opens the visual mapping modal on `tab`.
pub fn open(ui: &Ui, tab: MapperTab) {
    ui.ctx().data_mut(|d| {
        d.insert_temp(open_id(), true);
        d.insert_temp(tab_id(), tab);
    });
}

/// Closes the visual mapping modal.
pub fn close(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(open_id(), false));
}

/// True when the visual mapping modal is open.
pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.get_temp::<bool>(open_id()).unwrap_or(false))
}

fn get_tab(ctx: &egui::Context) -> MapperTab {
    ctx.data_mut(|d| d.get_temp::<MapperTab>(tab_id()).unwrap_or_default())
}

fn set_tab(ctx: &egui::Context, tab: MapperTab) {
    ctx.data_mut(|d| d.insert_temp(tab_id(), tab));
}

fn get_multi(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.get_temp::<bool>(multi_id()).unwrap_or(false))
}

fn set_multi(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(multi_id(), on));
}

/// Renders the centered visual mapping modal over the whole window when open.
pub fn show_overlay(ctx: &egui::Context, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    if !is_open(ctx) || !model.connected() {
        return;
    }
    let Some(button) = model.selected_button() else {
        close(ctx);
        return;
    };
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close(ctx);
        return;
    }

    let screen = ctx.screen_rect();
    // Dim backdrop; clicking outside the card closes the modal.
    egui::Area::new(Id::new("buttons.modal.backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            ui.painter()
                .rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(175));
            if resp.clicked() {
                close(ctx);
            }
        });

    let modal_w = (screen.width() - 64.0).clamp(620.0, 780.0);
    let modal_h = (screen.height() - 64.0).clamp(430.0, 520.0);
    let modal_rect = Rect::from_center_size(screen.center(), Vec2::new(modal_w, modal_h));

    egui::Area::new(Id::new("buttons.modal.card"))
        .order(Order::Tooltip)
        .fixed_pos(modal_rect.min)
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(theme::DECK)
                .stroke(Stroke::new(1.0_f32, theme::SEAM))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(egui::Margin::symmetric(24, 18));
            frame.show(ui, |ui| {
                ui.set_min_size(Vec2::new(modal_w - 48.0, modal_h - 36.0));
                ui.set_max_size(Vec2::new(modal_w - 48.0, modal_h - 36.0));
                modal_contents(ctx, ui, model, button, msgs);
            });
        });
}

fn modal_contents(
    ctx: &egui::Context,
    ui: &mut Ui,
    model: &AppModel,
    button: Button,
    msgs: &mut Vec<UiMsg>,
) {
    let bank = model.active_bank();
    let paddle = paddle_of(button);
    let mut tab = get_tab(ctx);
    if tab == MapperTab::Macro && paddle.is_none() {
        tab = MapperTab::Keyboard;
    }

    let keys = match model.effective_value(bank, FieldId::KeyMap(button)) {
        Some(Value::KeyMap(k)) => k,
        _ => Vec::new(),
    };
    let mut multi = get_multi(ctx);
    if keys.len() > 1 && !multi {
        multi = true;
        set_multi(ctx, true);
    }

    // Header row: tabs on left, close button on right.
    let mut tabs: Vec<(MapperTab, &str)> = vec![
        (MapperTab::Mouse, "Mouse"),
        (MapperTab::Keyboard, "Keyboard"),
        (MapperTab::Numpad, "Numpad"),
        (MapperTab::Controller, "Controller"),
    ];
    if paddle.is_some() {
        tabs.push((MapperTab::Macro, "Macro"));
    }

    ui.horizontal(|ui| {
        for (t, lbl) in &tabs {
            let active = *t == tab;
            let text_color = if active { theme::INK } else { theme::DIM };
            let galley =
                ui.painter()
                    .layout_no_wrap((*lbl).to_owned(), theme::chakra(15.0), text_color);
            let (rect, resp) =
                ui.allocate_exact_size(galley.size() + Vec2::new(20.0, 14.0), Sense::click());
            resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, *lbl));
            let p = ui.painter();
            if active {
                p.rect_filled(rect, CornerRadius::same(8), theme::CAP);
                p.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(rect.left() + 8.0, rect.bottom() - 2.0),
                        Pos2::new(rect.right() - 8.0, rect.bottom()),
                    ),
                    CornerRadius::same(1),
                    theme::BRASS,
                );
            } else if resp.hovered() {
                p.rect_filled(rect, CornerRadius::same(8), theme::CAP.gamma_multiply(0.5));
            }
            p.galley(rect.center() - galley.size() * 0.5, galley, text_color);
            if resp.clicked() {
                tab = *t;
                set_tab(ctx, tab);
            }
            ui.add_space(4.0);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ghost_button(ui, "Done", true, Some(theme::BRASS)).clicked() {
                close(ctx);
            }
        });
    });

    ui.add_space(8.0);
    // Subtitle + currently mapped pills
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("Mapping for {}", title(button)))
                .font(theme::plex(14.0))
                .color(theme::DIM),
        );
        ui.add_space(8.0);
        if keys.is_empty() {
            ui.label(
                RichText::new("Default")
                    .font(theme::plex(13.0))
                    .color(theme::DIM),
            );
        } else {
            let mut remove_idx = None;
            for (i, &code) in keys.iter().enumerate() {
                if ghost_button(
                    ui,
                    &format!("{} ×", key_label(code)),
                    true,
                    Some(theme::BRASS),
                )
                .clicked()
                {
                    remove_idx = Some(i);
                }
            }
            if let Some(idx) = remove_idx {
                let mut next = keys.clone();
                next.remove(idx);
                msgs.push(UiMsg::Edit(FieldId::KeyMap(button), Value::KeyMap(next)));
            }
            if ghost_button(ui, "Clear", true, None).clicked() {
                msgs.push(UiMsg::Edit(
                    FieldId::KeyMap(button),
                    Value::KeyMap(Vec::new()),
                ));
            }
        }
    });

    ui.add_space(10.0);
    let mut picked_key: Option<KeyCode> = None;

    // Main visual tab content area
    let body_h = if tab == MapperTab::Macro {
        320.0
    } else {
        258.0
    };
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), body_h),
        egui::Layout::top_down(egui::Align::Min),
        |ui| match tab {
            MapperTab::Mouse => picked_key = draw_mouse_tab(ui, &keys),
            MapperTab::Keyboard => picked_key = draw_keyboard_tab(ui, &keys),
            MapperTab::Numpad => picked_key = draw_numpad_tab(ui, &keys),
            MapperTab::Controller => picked_key = draw_controller_tab(ui, &keys),
            MapperTab::Macro => {
                if let Some(p) = paddle {
                    draw_macro_tab(ui, model, p, msgs);
                }
            }
        },
    );

    if let Some(code) = picked_key {
        let next = apply_key_pick(&keys, code, multi);
        msgs.push(UiMsg::Edit(FieldId::KeyMap(button), Value::KeyMap(next)));
    }

    // Shared bottom bar for non-Macro tabs (Multi-button, Continuous trigger, Turbo slider)
    if tab != MapperTab::Macro {
        ui.add_space(8.0);
        let seam_y = ui.cursor().top();
        let x_range = ui.available_rect_before_wrap().x_range();
        ui.painter()
            .hline(x_range, seam_y, Stroke::new(1.0_f32, theme::SEAM));
        ui.add_space(10.0);

        let turbo = match model.effective_value(bank, FieldId::KeyTurbo(button)) {
            Some(Value::Turbo(n)) => n,
            _ => 0,
        };
        let toggle = matches!(
            model.effective_value(bank, FieldId::KeyToggle(button)),
            Some(Value::Bool(true))
        );

        let col_w = (ui.available_width() - 24.0) * 0.5;
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(col_w, 88.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    if modal_switch(ui, "Map multiple buttons (up to 3)", multi) {
                        multi = !multi;
                        set_multi(ctx, multi);
                        if !multi && keys.len() > 1 {
                            msgs.push(UiMsg::Edit(
                                FieldId::KeyMap(button),
                                Value::KeyMap(vec![keys[0]]),
                            ));
                        }
                    }
                    ui.add_space(6.0);
                    if modal_switch(ui, "Continuous trigger (toggle)", toggle) {
                        msgs.push(UiMsg::Edit(
                            FieldId::KeyToggle(button),
                            Value::Bool(!toggle),
                        ));
                    }
                },
            );
            ui.add_space(24.0);
            ui.allocate_ui_with_layout(
                Vec2::new(col_w, 88.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Turbo")
                                .font(theme::plex(14.0))
                                .color(theme::INK),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let val_text = if turbo == 0 {
                                "Off".to_owned()
                            } else {
                                format!("{turbo} Hz")
                            };
                            ui.label(
                                RichText::new(val_text)
                                    .font(theme::chakra(14.0))
                                    .color(if turbo > 0 { theme::BRASS } else { theme::DIM }),
                            );
                        });
                    });
                    ui.add_space(6.0);
                    let mut rate = turbo.min(TURBO_MAX);
                    ui.spacing_mut().slider_width = (col_w - 8.0).max(80.0);
                    let slider = egui::Slider::new(&mut rate, 0..=TURBO_MAX).show_value(false);
                    if ui.add(slider).changed() {
                        msgs.push(UiMsg::Edit(FieldId::KeyTurbo(button), Value::Turbo(rate)));
                    }
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Off")
                                .font(theme::plex(12.0))
                                .color(theme::DIM),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new("30 Hz")
                                    .font(theme::plex(12.0))
                                    .color(theme::DIM),
                            );
                        });
                    });
                },
            );
        });
    }
}

/// Applies clicking `code` in single-output or multi-output (up to 3) mode.
pub(crate) fn apply_key_pick(current: &[KeyCode], code: KeyCode, multi: bool) -> Vec<KeyCode> {
    if code == KeyCode::NC {
        return vec![KeyCode::NC];
    }
    if !multi {
        if current == [code] {
            return Vec::new();
        }
        return vec![code];
    }
    let mut next: Vec<KeyCode> = current
        .iter()
        .copied()
        .filter(|&c| c != KeyCode::NC)
        .collect();
    if let Some(pos) = next.iter().position(|&c| c == code) {
        next.remove(pos);
    } else {
        if next.len() >= MAX_MAP_KEYS {
            next.remove(0);
        }
        next.push(code);
    }
    next
}

fn modal_switch(ui: &mut Ui, label: &str, on: bool) -> bool {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
    ui.painter().text(
        Pos2::new(row.left(), row.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::plex(14.0),
        theme::INK,
    );
    let track = Rect::from_center_size(
        Pos2::new(row.right() - 20.0, row.center().y),
        Vec2::new(38.0, 20.0),
    );
    let resp = ui.interact(track, ui.id().with(("msw", label)), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, label));
    let p = ui.painter();
    p.rect_filled(
        track,
        CornerRadius::same(10),
        if on { theme::BRASS } else { theme::CAP },
    );
    p.rect_stroke(
        track,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, if on { theme::BRASS } else { theme::SEAM }),
        egui::StrokeKind::Inside,
    );
    let knob_x = if on {
        track.right() - 10.0
    } else {
        track.left() + 10.0
    };
    p.circle_filled(
        Pos2::new(knob_x, track.center().y),
        7.0,
        if on { theme::NIGHT } else { theme::INK },
    );
    resp.clicked()
}

fn key_cap(
    ui: &mut Ui,
    rect: Rect,
    id: impl std::hash::Hash,
    label: &str,
    selected: bool,
    font_size: f32,
) -> bool {
    let resp = ui.interact(rect, ui.id().with(id), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, label));
    let fill = if selected {
        theme::BRASS
    } else if resp.hovered() {
        theme::SEAM
    } else {
        theme::CAP
    };
    let border = if selected {
        theme::BRASS
    } else if resp.hovered() {
        theme::DIM
    } else {
        theme::SEAM
    };
    let ink = if selected { theme::NIGHT } else { theme::INK };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::plex(font_size),
        ink,
    );
    resp.clicked()
}

fn draw_mouse_tab(ui: &mut Ui, keys: &[KeyCode]) -> Option<KeyCode> {
    let mut picked = None;
    let rect = ui.available_rect_before_wrap();
    let total_w = rect.width();
    let side_w = ((total_w - 200.0) * 0.5).clamp(160.0, 220.0);
    let mid_w = total_w - side_w * 2.0;

    let left_items = [
        ("Left Mouse Button", KeyCode(200)),
        ("Middle Mouse Button", KeyCode(201)),
        ("Right Mouse Button", KeyCode(202)),
        ("Mouse Button 4", KeyCode(204)),
        ("Mouse Button 5", KeyCode(203)),
    ];
    let right_items = [("Scroll Up", KeyCode(205)), ("Scroll Down", KeyCode(206))];

    ui.horizontal(|ui| {
        // Left column: 5 mouse buttons
        ui.allocate_ui_with_layout(
            Vec2::new(side_w, 240.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.add_space(10.0);
                for (i, &(lbl, code)) in left_items.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(side_w, 34.0), Sense::hover());
                    if key_cap(ui, r, ("ms_l", i), lbl, keys.contains(&code), 13.5) {
                        picked = Some(code);
                    }
                    ui.add_space(if i == 2 { 16.0 } else { 8.0 });
                }
            },
        );

        // Center: bespoke interactive vector mouse diagram
        let (mid, _) = ui.allocate_exact_size(Vec2::new(mid_w, 240.0), Sense::hover());
        let body = Rect::from_center_size(mid.center(), Vec2::new(108.0, 178.0));
        let p = ui.painter();
        p.rect_filled(body, CornerRadius::same(42), theme::NIGHT);
        p.rect_stroke(
            body,
            CornerRadius::same(42),
            Stroke::new(1.5_f32, theme::DIM),
            egui::StrokeKind::Inside,
        );
        // Horizontal split between top buttons & palm rest
        let split_y = body.top() + 74.0;
        p.line_segment(
            [
                Pos2::new(body.left() + 2.0, split_y),
                Pos2::new(body.right() - 2.0, split_y),
            ],
            Stroke::new(1.0_f32, theme::SEAM),
        );
        // Vertical center seam between LMB & RMB
        p.line_segment(
            [
                Pos2::new(body.center().x, body.top() + 2.0),
                Pos2::new(body.center().x, split_y),
            ],
            Stroke::new(1.0_f32, theme::SEAM),
        );

        // Interactive LMB / RMB / Wheel / Side4 / Side5 hit regions on the diagram
        let lmb = Rect::from_min_max(
            Pos2::new(body.left() + 6.0, body.top() + 6.0),
            Pos2::new(body.center().x - 10.0, split_y - 4.0),
        );
        let rmb = Rect::from_min_max(
            Pos2::new(body.center().x + 10.0, body.top() + 6.0),
            Pos2::new(body.right() - 6.0, split_y - 4.0),
        );
        let wheel = Rect::from_center_size(
            Pos2::new(body.center().x, body.top() + 40.0),
            Vec2::new(14.0, 34.0),
        );
        let side5 = Rect::from_min_size(
            Pos2::new(body.left() - 7.0, body.top() + 56.0),
            Vec2::new(8.0, 26.0),
        );
        let side4 = Rect::from_min_size(
            Pos2::new(body.left() - 7.0, body.top() + 88.0),
            Vec2::new(8.0, 26.0),
        );

        for (tag, r, code, rad) in [
            ("lmb", lmb, KeyCode(200), 18_u8),
            ("rmb", rmb, KeyCode(202), 18_u8),
            ("whl", wheel, KeyCode(201), 7_u8),
            ("s5", side5, KeyCode(203), 3_u8),
            ("s4", side4, KeyCode(204), 3_u8),
        ] {
            let resp = ui.interact(r, ui.id().with(("ms_art", tag)), Sense::click());
            let on = keys.contains(&code)
                || (tag == "whl" && (keys.contains(&KeyCode(205)) || keys.contains(&KeyCode(206))));
            let fill = if on {
                theme::BRASS
            } else if resp.hovered() {
                theme::SEAM
            } else if tag == "whl" || tag == "s4" || tag == "s5" {
                theme::INK.gamma_multiply(0.55)
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(r, CornerRadius::same(rad), fill);
            if resp.clicked() {
                picked = Some(code);
            }
        }

        // Right column: Scroll Up / Scroll Down
        ui.allocate_ui_with_layout(
            Vec2::new(side_w, 240.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.add_space(10.0);
                for (i, &(lbl, code)) in right_items.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(side_w, 34.0), Sense::hover());
                    if key_cap(ui, r, ("ms_r", i), lbl, keys.contains(&code), 13.5) {
                        picked = Some(code);
                    }
                    ui.add_space(8.0);
                }
            },
        );
    });
    picked
}

fn draw_keyboard_tab(ui: &mut Ui, keys: &[KeyCode]) -> Option<KeyCode> {
    // (label, KeyCode, width in standard key units)
    const ROWS: &[&[(&str, u8, f32)]] = &[
        &[
            ("ESC", 50, 1.15),
            ("F1", 51, 1.0),
            ("F2", 52, 1.0),
            ("F3", 53, 1.0),
            ("F4", 54, 1.0),
            ("F5", 55, 1.0),
            ("F6", 56, 1.0),
            ("F7", 57, 1.0),
            ("F8", 58, 1.0),
            ("F9", 59, 1.0),
            ("F10", 60, 1.0),
            ("F11", 61, 1.0),
            ("F12", 62, 1.0),
        ],
        &[
            ("`", 63, 1.0),
            ("1", 64, 1.0),
            ("2", 65, 1.0),
            ("3", 66, 1.0),
            ("4", 67, 1.0),
            ("5", 68, 1.0),
            ("6", 69, 1.0),
            ("7", 70, 1.0),
            ("8", 71, 1.0),
            ("9", 72, 1.0),
            ("0", 73, 1.0),
            ("-", 74, 1.0),
            ("=", 75, 1.0),
            ("Backspace", 76, 2.0),
        ],
        &[
            ("Tab", 77, 1.5),
            ("Q", 78, 1.0),
            ("W", 79, 1.0),
            ("E", 80, 1.0),
            ("R", 81, 1.0),
            ("T", 82, 1.0),
            ("Y", 83, 1.0),
            ("U", 84, 1.0),
            ("I", 85, 1.0),
            ("O", 86, 1.0),
            ("P", 87, 1.0),
            ("[", 88, 1.0),
            ("]", 89, 1.0),
            ("\\", 90, 1.5),
        ],
        &[
            ("Caps", 91, 1.75),
            ("A", 92, 1.0),
            ("S", 93, 1.0),
            ("D", 94, 1.0),
            ("F", 95, 1.0),
            ("G", 96, 1.0),
            ("H", 97, 1.0),
            ("J", 98, 1.0),
            ("K", 99, 1.0),
            ("L", 100, 1.0),
            (";", 101, 1.0),
            ("'", 102, 1.0),
            ("Enter", 103, 2.25),
        ],
        &[
            ("Shift", 104, 2.25),
            ("Z", 105, 1.0),
            ("X", 106, 1.0),
            ("C", 107, 1.0),
            ("V", 108, 1.0),
            ("B", 109, 1.0),
            ("N", 110, 1.0),
            ("M", 111, 1.0),
            (",", 112, 1.0),
            (".", 113, 1.0),
            ("/", 114, 1.0),
            ("Shift", 115, 2.75),
        ],
        &[
            ("Ctrl", 116, 1.5),
            ("Win", 117, 1.25),
            ("Alt", 118, 1.25),
            ("Space", 119, 6.75),
            ("Alt", 120, 1.25),
            ("Ctrl", 121, 1.5),
        ],
    ];

    const GAP: f32 = 4.0;
    const ROW_H: f32 = 36.0;
    let total_w = ui.available_width();
    let mut picked = None;

    for (r_idx, row) in ROWS.iter().enumerate() {
        let units: f32 = row.iter().map(|(_, _, u)| *u).sum();
        let usable = total_w - GAP * (row.len().saturating_sub(1)) as f32;
        let unit_w = usable / units;
        let (line, _) = ui.allocate_exact_size(Vec2::new(total_w, ROW_H), Sense::hover());
        let mut x = line.left();
        for (c_idx, &(lbl, raw, u)) in row.iter().enumerate() {
            let w = unit_w * u;
            let rect = Rect::from_min_size(Pos2::new(x, line.top()), Vec2::new(w, ROW_H));
            let code = KeyCode(raw);
            let font = if lbl.len() > 3 { 11.5 } else { 13.0 };
            if key_cap(
                ui,
                rect,
                ("kb", r_idx, c_idx),
                lbl,
                keys.contains(&code),
                font,
            ) {
                picked = Some(code);
            }
            x += w + GAP;
        }
        ui.add_space(GAP);
    }
    picked
}

fn draw_numpad_tab(ui: &mut Ui, keys: &[KeyCode]) -> Option<KeyCode> {
    let mut picked = None;
    let total_w = ui.available_width();
    let left_w = (total_w - 24.0) * 0.48;
    let right_w = total_w - left_w - 24.0;
    const GAP: f32 = 5.0;
    const H: f32 = 38.0;

    ui.horizontal(|ui| {
        // Left: Navigation + Arrows + Media
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, 248.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let nav_rows: &[&[(&str, u8)]] = &[
                    &[("Ins", 122), ("Home", 123), ("PgUp", 124)],
                    &[("Del", 125), ("End", 126), ("PgDn", 127)],
                ];
                for (ri, row) in nav_rows.iter().enumerate() {
                    let cw = (left_w - GAP * 2.0) / 3.0;
                    let (line, _) = ui.allocate_exact_size(Vec2::new(left_w, H), Sense::hover());
                    for (ci, &(lbl, raw)) in row.iter().enumerate() {
                        let r = Rect::from_min_size(
                            Pos2::new(line.left() + ci as f32 * (cw + GAP), line.top()),
                            Vec2::new(cw, H),
                        );
                        if key_cap(
                            ui,
                            r,
                            ("nav", ri, ci),
                            lbl,
                            keys.contains(&KeyCode(raw)),
                            13.0,
                        ) {
                            picked = Some(KeyCode(raw));
                        }
                    }
                    ui.add_space(GAP);
                }
                ui.add_space(6.0);
                // Arrow cluster (Up centered, Left/Down/Right below)
                let cw = (left_w - GAP * 2.0) / 3.0;
                let (up_line, _) = ui.allocate_exact_size(Vec2::new(left_w, H), Sense::hover());
                let up_r = Rect::from_min_size(
                    Pos2::new(up_line.left() + cw + GAP, up_line.top()),
                    Vec2::new(cw, H),
                );
                if key_cap(ui, up_r, "arr_up", "↑", keys.contains(&KeyCode(128)), 15.0) {
                    picked = Some(KeyCode(128));
                }
                ui.add_space(GAP);
                let (bot_line, _) = ui.allocate_exact_size(Vec2::new(left_w, H), Sense::hover());
                for (ci, &(lbl, raw)) in [("←", 130_u8), ("↓", 129), ("→", 131)].iter().enumerate()
                {
                    let r = Rect::from_min_size(
                        Pos2::new(bot_line.left() + ci as f32 * (cw + GAP), bot_line.top()),
                        Vec2::new(cw, H),
                    );
                    if key_cap(ui, r, ("arr", ci), lbl, keys.contains(&KeyCode(raw)), 15.0) {
                        picked = Some(KeyCode(raw));
                    }
                }
                ui.add_space(10.0);
                // Media keys row
                let media: [(&str, u8); 7] = [
                    ("Play", 149),
                    ("Stop", 150),
                    ("Prev", 152),
                    ("Next", 151),
                    ("Vol-", 154),
                    ("Vol+", 153),
                    ("Mute", 155),
                ];
                let mw = (left_w - GAP * 6.0) / 7.0;
                let (mline, _) = ui.allocate_exact_size(Vec2::new(left_w, 34.0), Sense::hover());
                for (ci, &(lbl, raw)) in media.iter().enumerate() {
                    let r = Rect::from_min_size(
                        Pos2::new(mline.left() + ci as f32 * (mw + GAP), mline.top()),
                        Vec2::new(mw, 34.0),
                    );
                    if key_cap(ui, r, ("med", ci), lbl, keys.contains(&KeyCode(raw)), 11.0) {
                        picked = Some(KeyCode(raw));
                    }
                }
            },
        );

        ui.add_space(24.0);

        // Right: Numeric Keypad (4 columns × 5 rows)
        ui.allocate_ui_with_layout(
            Vec2::new(right_w, 248.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let cw = (right_w - GAP * 3.0) / 4.0;
                let num_rows: &[&[(&str, u8, f32)]] = &[
                    &[
                        ("Num", 132, 1.0),
                        ("/", 133, 1.0),
                        ("*", 134, 1.0),
                        ("-", 135, 1.0),
                    ],
                    &[
                        ("7", 146, 1.0),
                        ("8", 147, 1.0),
                        ("9", 148, 1.0),
                        ("+", 136, 1.0),
                    ],
                    &[("4", 143, 1.0), ("5", 144, 1.0), ("6", 145, 1.0)],
                    &[
                        ("1", 140, 1.0),
                        ("2", 141, 1.0),
                        ("3", 142, 1.0),
                        ("Ent", 138, 1.0),
                    ],
                    &[("0", 139, 2.0), (".", 137, 1.0)],
                ];
                for (ri, row) in num_rows.iter().enumerate() {
                    let (line, _) = ui.allocate_exact_size(Vec2::new(right_w, H), Sense::hover());
                    let mut x = line.left();
                    for (ci, &(lbl, raw, span)) in row.iter().enumerate() {
                        let w = cw * span + GAP * (span - 1.0).max(0.0);
                        let r = Rect::from_min_size(Pos2::new(x, line.top()), Vec2::new(w, H));
                        if key_cap(
                            ui,
                            r,
                            ("num", ri, ci),
                            lbl,
                            keys.contains(&KeyCode(raw)),
                            13.5,
                        ) {
                            picked = Some(KeyCode(raw));
                        }
                        x += w + GAP;
                    }
                    ui.add_space(GAP);
                }
            },
        );
    });
    picked
}

fn draw_controller_tab(ui: &mut Ui, keys: &[KeyCode]) -> Option<KeyCode> {
    const COLS: usize = 5;
    const GAP: f32 = 8.0;
    const H: f32 = 48.0;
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
        let on = keys.contains(&code);
        let resp = ui.interact(shape, ui.id().with(("ctrl_t", i)), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, label));
        let rad = if round { 24 } else { 8 };
        let fill = if on {
            theme::BRASS
        } else if resp.hovered() {
            theme::SEAM
        } else {
            theme::CAP
        };
        let ink = if on { theme::NIGHT } else { theme::INK };
        let p = ui.painter();
        p.rect_filled(shape, CornerRadius::same(rad), fill);
        p.rect_stroke(
            shape,
            CornerRadius::same(rad),
            Stroke::new(1.0_f32, if on { theme::BRASS } else { theme::SEAM }),
            egui::StrokeKind::Inside,
        );
        p.text(
            shape.center(),
            Align2::CENTER_CENTER,
            label,
            theme::chakra(15.0),
            ink,
        );
        if resp.clicked() {
            picked = Some(code);
        }
    }
    picked
}

fn draw_macro_tab(ui: &mut Ui, model: &AppModel, paddle: Paddle, msgs: &mut Vec<UiMsg>) {
    let field = FieldId::Macro(paddle);
    let mac = match model.effective_value(model.active_bank(), field) {
        Some(Value::Macro(m)) => m,
        _ => Macro::default(),
    };
    let mut next = mac.clone();
    let recording = model
        .key_state()
        .is_some_and(|ks| ks.macro_recording && ks.recording_paddle == Some(paddle));

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "Configurable actions: {} / {MAX_STEPS}",
                mac.steps.len()
            ))
            .font(theme::plex(13.5))
            .color(theme::DIM),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ghost_button(ui, "Clear all", !mac.steps.is_empty(), None).clicked() {
                next.steps.clear();
            }
            if ghost_button(ui, "+ Add step", mac.steps.len() < MAX_STEPS, None).clicked() {
                next.steps.push(NEW_STEP);
            }
            let rec_lbl = if recording {
                "Stop recording"
            } else {
                "Start recording"
            };
            if ghost_button(
                ui,
                rec_lbl,
                model.connected(),
                recording.then_some(theme::SIGNAL),
            )
            .clicked()
            {
                msgs.push(UiMsg::SetMacroRecord {
                    paddle,
                    on: !recording,
                });
            }
        });
    });
    ui.add_space(8.0);

    // Step table
    let mut remove = None;
    let table_w = ui.available_width();
    egui::Frame::new()
        .fill(theme::NIGHT)
        .stroke(Stroke::new(1.0_f32, theme::SEAM))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(table_w - 24.0, 180.0));
            egui::ScrollArea::vertical()
                .max_height(180.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if next.steps.is_empty() {
                        ui.label(
                            RichText::new(
                                "No macro steps yet. Click + Add step or Start recording.",
                            )
                            .font(theme::plex(13.5))
                            .color(theme::DIM),
                        );
                    }
                    for (i, step) in next.steps.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("#{}", i + 1))
                                    .font(theme::chakra(13.0))
                                    .color(theme::DIM),
                            );
                            if let Some(code) =
                                key_picker(ui, &format!("modal.mac.{paddle:?}.{i}"), step.key)
                            {
                                step.key = code;
                            }
                            ui.label(
                                RichText::new("Hold")
                                    .font(theme::plex(12.5))
                                    .color(theme::DIM),
                            );
                            let mut hold = step.hold.clamp(10, 5000);
                            if ui
                                .add(
                                    egui::DragValue::new(&mut hold)
                                        .range(10..=5000)
                                        .suffix(" ms"),
                                )
                                .changed()
                            {
                                step.hold = hold;
                            }
                            ui.label(
                                RichText::new("Delay")
                                    .font(theme::plex(12.5))
                                    .color(theme::DIM),
                            );
                            let mut delay = step.delay.min(3000);
                            if ui
                                .add(
                                    egui::DragValue::new(&mut delay)
                                        .range(0..=3000)
                                        .suffix(" ms"),
                                )
                                .changed()
                            {
                                step.delay = delay;
                            }
                            if ghost_button(ui, "×", true, None).clicked() {
                                remove = Some(i);
                            }
                        });
                        ui.add_space(4.0);
                    }
                });
        });
    if let Some(i) = remove {
        next.steps.remove(i);
    }

    ui.add_space(10.0);
    // Trigger method + Loop footer (matching official Macro modal)
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Trigger method")
                .font(theme::plex(13.5))
                .color(theme::DIM),
        );
        ui.allocate_ui(Vec2::new(220.0, 34.0), |ui| {
            if let Some(i) = segmented(
                ui,
                "modal.mac.trigger",
                &["Single Press", "Long Press"],
                Some(usize::from(next.press_to_trigger)),
            ) {
                next.press_to_trigger = i == 1;
            }
        });
        ui.add_space(16.0);
        if modal_switch(ui, "Loop", next.cycle) {
            next.cycle = !next.cycle;
        }
    });
    if next.cycle {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Loop delay")
                    .font(theme::plex(13.0))
                    .color(theme::DIM),
            );
            let mut cyc = next.cycle_time.min(1000);
            if ui
                .add(egui::DragValue::new(&mut cyc).range(0..=1000).suffix(" ms"))
                .changed()
            {
                next.cycle_time = cyc;
            }
        });
    }

    if next != mac {
        msgs.push(UiMsg::Edit(field, Value::Macro(next)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_key_pick_handles_single_and_multi_up_to_three() {
        let a = KeyCode(9);
        let b = KeyCode(10);
        let c = KeyCode(11);
        let d = KeyCode(12);

        // Single mode replaces and toggles off on re-click.
        assert_eq!(apply_key_pick(&[], a, false), vec![a]);
        assert_eq!(apply_key_pick(&[a], b, false), vec![b]);
        assert_eq!(apply_key_pick(&[b], b, false), Vec::<KeyCode>::new());

        // Multi mode toggles up to 3 and drops oldest on 4th.
        let m1 = apply_key_pick(&[], a, true);
        let m2 = apply_key_pick(&m1, b, true);
        let m3 = apply_key_pick(&m2, c, true);
        assert_eq!(m3, vec![a, b, c]);
        let m4 = apply_key_pick(&m3, d, true);
        assert_eq!(m4, vec![b, c, d]);
        assert_eq!(apply_key_pick(&m4, c, true), vec![b, d]);
    }
}
