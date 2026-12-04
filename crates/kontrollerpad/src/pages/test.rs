//! Controller Test page: live inspection of every button (including Home, M, L4/R4),
//! dual sticks with radial circularity error measurement, and analog trigger bars.
//!
//! Matches official Cyclone 2 `/C2/buttonTest` (`ControllerInspection` + `StickInspection` +
//! `TriggerBar`) without exposing forbidden HID calibration commands.

use egui::{Align2, CornerRadius, Id, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use gamesir_proto::key_state::KeyState;
use gamesir_proto::profile::{Button, FieldId, Stick, Trigger, Value};

use super::{ghost_button, heading, para, section_label};
use crate::model::{AppModel, UiMsg};
use crate::theme;

const SECTORS: usize = 36;
const RIM_THRESHOLD: f32 = 0.72;

#[derive(Clone, Debug)]
struct CircularityState {
    last_seq: u64,
    left_max: [f32; SECTORS],
    right_max: [f32; SECTORS],
    tested_buttons: u32,
    tested_home: bool,
    tested_m: bool,
}

impl Default for CircularityState {
    fn default() -> Self {
        Self {
            last_seq: 0,
            left_max: [0.0; SECTORS],
            right_max: [0.0; SECTORS],
            tested_buttons: 0,
            tested_home: false,
            tested_m: false,
        }
    }
}

impl CircularityState {
    fn record(&mut self, seq: u64, ks: &KeyState) {
        if seq == self.last_seq {
            return;
        }
        self.last_seq = seq;
        record_stick(&mut self.left_max, ks.left_stick);
        record_stick(&mut self.right_max, ks.right_stick);
        for (i, b) in Button::ALL.iter().enumerate() {
            if ks.pressed.contains(*b) {
                self.tested_buttons |= 1 << i;
            }
        }
        if ks.home {
            self.tested_home = true;
        }
        if ks.m_button {
            self.tested_m = true;
        }
    }

    fn clear(&mut self) {
        self.left_max = [0.0; SECTORS];
        self.right_max = [0.0; SECTORS];
        self.tested_buttons = 0;
        self.tested_home = false;
        self.tested_m = false;
    }
}

fn record_stick(sectors: &mut [f32; SECTORS], raw: (i16, i16)) {
    let x = KeyState::normalize_axis(raw.0) as f32;
    let y = KeyState::normalize_axis(raw.1) as f32;
    let r = (x * x + y * y).sqrt();
    if r < RIM_THRESHOLD {
        return;
    }
    let angle = y.atan2(x).rem_euclid(std::f32::consts::TAU);
    let idx = ((angle / std::f32::consts::TAU) * SECTORS as f32).floor() as usize % SECTORS;
    if r > sectors[idx] {
        sectors[idx] = r;
    }
}

/// Average radial circularity error in percent across sampled outer-rim sectors.
/// Matches standard gamepad circularity tests: `mean(|r - 1.0|) * 100`.
pub(crate) fn circularity_error_pct(sectors: &[f32; SECTORS]) -> Option<f32> {
    let mut sum = 0.0_f32;
    let mut count = 0_u32;
    for &r in sectors {
        if r >= RIM_THRESHOLD {
            sum += (r - 1.0).abs();
            count += 1;
        }
    }
    (count >= 4).then(|| (sum / count as f32) * 100.0)
}

/// The inspector for the Controller Test page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let state_id = Id::new("kontrollerpad.test.state");
    let mut state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<CircularityState>(state_id).unwrap_or_default());

    if let Some(ks) = model.key_state() {
        state.record(model.key_state_sequence(), ks);
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                heading(ui, "Controller test");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ghost_button(ui, "Clear test", true, None).clicked() {
                        state.clear();
                    }
                });
            });
            para(
                ui,
                "Press buttons, rotate both sticks along the rim for circularity, and pull both triggers. Hardware calibration is on-pad (View + Menu + Home).",
            );

            let ks = model.key_state().copied().unwrap_or_default();
            let bank = model.active_bank();
            let left_raw = matches!(
                model.effective_value(bank, FieldId::StickRaw(Stick::Left)),
                Some(Value::Bool(true))
            );
            let right_raw = matches!(
                model.effective_value(bank, FieldId::StickRaw(Stick::Right)),
                Some(Value::Bool(true))
            );
            let lt_hair = matches!(
                model.effective_value(bank, FieldId::HairTrigger(Trigger::Left)),
                Some(Value::HairTrigger(h)) if h.enabled
            );
            let rt_hair = matches!(
                model.effective_value(bank, FieldId::HairTrigger(Trigger::Right)),
                Some(Value::HairTrigger(h)) if h.enabled
            );

            section_label(ui, "Sticks & circularity");
            let gap = 12.0;
            let card_w = ((ui.available_width() - gap) / 2.0).max(120.0);
            ui.horizontal(|ui| {
                stick_card(
                    ui,
                    card_w,
                    "Left stick",
                    ks.left_stick,
                    left_raw,
                    &state.left_max,
                );
                ui.add_space(gap);
                stick_card(
                    ui,
                    card_w,
                    "Right stick",
                    ks.right_stick,
                    right_raw,
                    &state.right_max,
                );
            });

            section_label(ui, "Triggers");
            trigger_bar(ui, "LT", ks.lt, lt_hair);
            ui.add_space(8.0);
            trigger_bar(ui, "RT", ks.rt, rt_hair);

            section_label(ui, "Buttons");
            button_grid(ui, &ks, &state);
        });

    ui.ctx().data_mut(|d| d.insert_temp(state_id, state));
    Vec::new()
}

fn stick_card(
    ui: &mut Ui,
    width: f32,
    title: &str,
    raw: (i16, i16),
    raw_mode: bool,
    sectors: &[f32; SECTORS],
) {
    let x = KeyState::normalize_axis(raw.0) as f32;
    let y = KeyState::normalize_axis(raw.1) as f32;
    let err = circularity_error_pct(sectors);
    let mode_label = if raw_mode { "Raw" } else { "Radial" };

    ui.vertical(|ui| {
        ui.set_width(width);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(title)
                    .font(theme::chakra(14.0))
                    .color(theme::INK),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(mode_label)
                        .font(theme::plex(12.0))
                        .color(if raw_mode { theme::SIGNAL } else { theme::DIM }),
                );
            });
        });
        ui.add_space(6.0);

        let side = width.min(180.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(10), theme::CAP);
        p.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0_f32, theme::SEAM),
            egui::StrokeKind::Inside,
        );

        let center = rect.center();
        let radius = side * 0.36;
        // Crosshair
        p.line_segment(
            [
                Pos2::new(center.x - radius, center.y),
                Pos2::new(center.x + radius, center.y),
            ],
            Stroke::new(1.0_f32, theme::SEAM),
        );
        p.line_segment(
            [
                Pos2::new(center.x, center.y - radius),
                Pos2::new(center.x, center.y + radius),
            ],
            Stroke::new(1.0_f32, theme::SEAM),
        );
        // Unit circle reference
        p.circle_stroke(center, radius, Stroke::new(1.0_f32, theme::DIM));
        if raw_mode {
            p.rect_stroke(
                Rect::from_center_size(center, Vec2::splat(radius * 2.0)),
                CornerRadius::ZERO,
                Stroke::new(1.0_f32, theme::SEAM),
                egui::StrokeKind::Middle,
            );
        }

        // Circularity trace points
        let mut prev: Option<Pos2> = None;
        for (i, &r) in sectors.iter().enumerate() {
            if r < RIM_THRESHOLD {
                prev = None;
                continue;
            }
            let a = (i as f32 + 0.5) / SECTORS as f32 * std::f32::consts::TAU;
            let clamped_r = r.min(1.42) * radius;
            let pt = Pos2::new(
                center.x + a.cos() * clamped_r,
                center.y + a.sin() * clamped_r,
            );
            p.circle_filled(pt, 2.0, theme::SIGNAL);
            if let Some(prev_pt) = prev {
                p.line_segment([prev_pt, pt], Stroke::new(1.5_f32, theme::SIGNAL));
            }
            prev = Some(pt);
        }

        // Live stick position
        let dot = Pos2::new(center.x + x * radius, center.y + y * radius);
        p.line_segment([center, dot], Stroke::new(1.5_f32, theme::BRASS));
        p.circle_filled(dot, 4.5, theme::BRASS);

        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("X {x:+.2}  Y {y:+.2}"))
                .font(theme::plex(12.5))
                .color(theme::INK),
        );
        let err_text = match err {
            Some(e) => format!("Avg error: {e:.1}%"),
            None => "Rotate rim to measure".to_owned(),
        };
        ui.label(
            RichText::new(err_text)
                .font(theme::plex(12.0))
                .color(theme::DIM),
        );
    });
}

fn trigger_bar(ui: &mut Ui, name: &str, raw: u8, hair_on: bool) {
    let pct = (f32::from(raw) / 255.0 * 100.0).round() as u8;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(name)
                .font(theme::chakra(14.0))
                .color(theme::INK),
        );
        if hair_on {
            ui.label(
                RichText::new("Hair trigger")
                    .font(theme::plex(12.0))
                    .color(theme::SIGNAL),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{pct}% ({raw}/255)"))
                    .font(theme::plex(13.0))
                    .color(theme::DIM),
            );
        });
    });
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 14.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(7), theme::CAP);
    let fill_w = rect.width() * (f32::from(raw) / 255.0);
    if fill_w > 1.0 {
        let filled = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        p.rect_filled(filled, CornerRadius::same(7), theme::BRASS);
    }
    p.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0_f32, theme::SEAM),
        egui::StrokeKind::Inside,
    );
}

fn button_grid(ui: &mut Ui, ks: &KeyState, state: &CircularityState) {
    const ITEMS: [(&str, Option<Button>); 21] = [
        ("A", Some(Button::A)),
        ("B", Some(Button::B)),
        ("X", Some(Button::X)),
        ("Y", Some(Button::Y)),
        ("LB", Some(Button::L1)),
        ("RB", Some(Button::R1)),
        ("LT", Some(Button::L2)),
        ("RT", Some(Button::R2)),
        ("L3", Some(Button::L3)),
        ("R3", Some(Button::R3)),
        ("L4", Some(Button::L4)),
        ("R4", Some(Button::R4)),
        ("Up", Some(Button::Up)),
        ("Down", Some(Button::Down)),
        ("Left", Some(Button::Left)),
        ("Right", Some(Button::Right)),
        ("Select", Some(Button::Select)),
        ("Start", Some(Button::Start)),
        ("Capture", Some(Button::Capture)),
        ("Home", None),
        ("M", None),
    ];

    const COLS: usize = 5;
    const GAP: f32 = 6.0;
    const H: f32 = 36.0;
    let width = ui.available_width();
    let cell_w = (width - GAP * (COLS - 1) as f32) / COLS as f32;
    let rows = ITEMS.len().div_ceil(COLS);
    let (grid, _) = ui.allocate_exact_size(
        Vec2::new(width, rows as f32 * H + (rows - 1) as f32 * GAP),
        Sense::hover(),
    );
    let p = ui.painter();
    for (i, &(label, btn)) in ITEMS.iter().enumerate() {
        let (r, c) = (i / COLS, i % COLS);
        let cell = Rect::from_min_size(
            Pos2::new(
                grid.left() + c as f32 * (cell_w + GAP),
                grid.top() + r as f32 * (H + GAP),
            ),
            Vec2::new(cell_w, H),
        );
        let (pressed, tested) = match btn {
            Some(b) => {
                let idx = Button::ALL.iter().position(|x| *x == b).unwrap_or(0);
                (
                    ks.pressed.contains(b),
                    state.tested_buttons & (1 << idx) != 0,
                )
            }
            None if label == "Home" => (ks.home, state.tested_home),
            None => (ks.m_button, state.tested_m),
        };
        let fill = if pressed { theme::BRASS } else { theme::CAP };
        let border = if pressed {
            theme::BRASS
        } else if tested {
            theme::SIGNAL
        } else {
            theme::SEAM
        };
        let ink = if pressed { theme::NIGHT } else { theme::INK };
        p.rect_filled(cell, CornerRadius::same(8), fill);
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
            ink,
        );
    }
    ui.add_space(8.0);
    let tested_count = state.tested_buttons.count_ones()
        + u32::from(state.tested_home)
        + u32::from(state.tested_m);
    ui.label(
        RichText::new(format!(
            "Tested {tested_count} / 21 buttons (orange outline = tested)"
        ))
        .font(theme::plex(12.5))
        .color(theme::DIM),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circularity_error_reports_zero_for_unit_circle_and_positive_for_square() {
        let mut circle = [0.0_f32; SECTORS];
        circle.fill(1.0);
        let err = circularity_error_pct(&circle).unwrap();
        assert!(err < 0.01, "unit circle should have ~0% error, got {err}");

        let mut square = [0.0_f32; SECTORS];
        for (i, s) in square.iter_mut().enumerate() {
            let a = (i as f32 + 0.5) / SECTORS as f32 * std::f32::consts::TAU;
            *s = 1.0 / a.cos().abs().max(a.sin().abs());
        }
        let sq_err = circularity_error_pct(&square).unwrap();
        assert!(
            (sq_err - 12.0).abs() < 3.0,
            "raw square circularity error should be ~11-12%, got {sq_err}"
        );
    }
}
