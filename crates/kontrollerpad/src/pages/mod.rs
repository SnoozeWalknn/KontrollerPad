//! Inspector pages for every tab, the stage overlay they share, and the
//! small widgets they are drawn with.

pub mod audio;
pub mod buttons;
pub mod buttons_modal;
pub mod lights;
pub mod motion;
pub mod settings;
pub mod sticks;
pub mod test;
pub mod triggers;
pub mod vibration;

use std::ops::RangeInclusive;

use egui::accesskit::Action;
use egui::{
    Align2, Color32, CornerRadius, Id, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, Vec2,
    WidgetInfo, WidgetType,
};
use gamesir_proto::profile::{Button, FieldId};

use crate::model::{AppModel, Page, StagedField, UiMsg};
use crate::pad_art::{self, PadVisual, Part};
use crate::theme;

/// Draws the controller on the stage. On the Buttons page a click selects the button under the
/// pointer (the D-pad by quadrant) and the back paddles get their leaders.
pub fn stage(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    let canvas = ui.available_rect_before_wrap();
    let art = pad_art::shared();
    let mut visual = PadVisual::from_model(model);
    visual.draw_in = crate::shell::draw_in(ui.ctx());
    let clicked = art.show(ui, &visual);
    if model.current_page() != Page::Buttons {
        return msgs;
    }
    if let Some(part) = clicked {
        let button = if part == Part::Dpad {
            let pos = ui.ctx().input(|i| i.pointer.interact_pos());
            match (pos, art.part_screen_bounds(canvas, Part::Dpad)) {
                (Some(pos), Some(bounds)) => Some(dpad_button(bounds, pos)),
                _ => part.to_button(),
            }
        } else {
            part.to_button()
        };
        if let Some(button) = button {
            msgs.push(UiMsg::SelectButton(button));
        }
    }
    buttons::leaders(ui, model, canvas, &mut msgs);
    msgs
}

/// The D-pad direction under `pos`, by quadrant of the D-pad's screen `bounds`.
pub fn dpad_button(bounds: Rect, pos: Pos2) -> Button {
    let d = pos - bounds.center();
    if d.x.abs() > d.y.abs() {
        if d.x < 0.0 {
            Button::Left
        } else {
            Button::Right
        }
    } else if d.y < 0.0 {
        Button::Up
    } else {
        Button::Down
    }
}

/// True when `field` on the active bank has a staged edit.
pub(crate) fn is_staged(model: &AppModel, field: FieldId) -> bool {
    let key = StagedField::Profile(model.active_bank(), field);
    model.staged().iter().any(|(f, _)| *f == key)
}

pub(crate) fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::chakra(24.0))
            .color(theme::INK),
    );
    ui.add_space(6.0);
}

pub(crate) fn para(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::plex(15.0))
            .color(theme::DIM),
    );
}

/// A dim field label with the mockup's 22 px above and 10 px below.
pub(crate) fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(22.0);
    ui.label(
        RichText::new(text)
            .font(theme::plex(15.0))
            .color(theme::DIM),
    );
    ui.add_space(10.0);
}

/// A full-width row with a top seam, `label` on the left and a 40×22 switch on the right.
/// Returns true when the switch was flipped.
pub(crate) fn switch(ui: &mut Ui, label: &str, on: bool) -> bool {
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, 54.0), Sense::hover());
    let painter = ui.painter();
    painter.hline(row.x_range(), row.top(), Stroke::new(1.0_f32, theme::SEAM));
    painter.text(
        Pos2::new(row.left(), row.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::plex(15.0),
        theme::INK,
    );
    let track = Rect::from_center_size(
        Pos2::new(row.right() - 20.0, row.center().y),
        Vec2::new(40.0, 22.0),
    );
    let response = ui.interact(
        track.expand(4.0),
        ui.id().with(("switch", label)),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, label));
    let painter = ui.painter();
    painter.rect_filled(
        track,
        CornerRadius::same(11),
        if on { theme::BRASS } else { theme::SEAM },
    );
    let knob_x = if on {
        track.right() - 11.0
    } else {
        track.left() + 11.0
    };
    painter.circle_filled(
        Pos2::new(knob_x, track.center().y),
        8.0,
        if on { theme::NIGHT } else { theme::DIM },
    );
    response.clicked()
}

/// A labelled percent slider in the mockup's style: name and value above a 4 px track with a
/// brass fill and a 20 px knob. Returns the new value when the user moved it.
pub(crate) fn pct_slider(
    ui: &mut Ui,
    label: &str,
    value: u8,
    range: RangeInclusive<u8>,
    edited: bool,
) -> Option<u8> {
    value_slider(ui, label, value, range, edited, true)
}

pub(crate) fn scalar_slider(
    ui: &mut Ui,
    label: &str,
    value: u8,
    range: RangeInclusive<u8>,
    edited: bool,
) -> Option<u8> {
    value_slider(ui, label, value, range, edited, false)
}

fn value_slider(
    ui: &mut Ui,
    label: &str,
    value: u8,
    range: RangeInclusive<u8>,
    edited: bool,
    percent: bool,
) -> Option<u8> {
    ui.add_space(16.0);
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::hover());
    let text = RichText::new(format!("{value}{}", if percent { "%" } else { "" }))
        .font(theme::chakra(16.0))
        .color(if edited { theme::SIGNAL } else { theme::INK });
    let galley = egui::WidgetText::from(text.clone()).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let value_rect = Align2::RIGHT_CENTER.anchor_size(row.right_center(), galley.size());
    ui.painter().text(
        row.left_center(),
        Align2::LEFT_CENTER,
        label,
        theme::plex(15.0),
        theme::INK,
    );
    ui.put(value_rect, egui::Label::new(text).selectable(false));
    ui.add_space(9.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::click_and_drag());
    let (lo, hi) = (*range.start(), *range.end());
    let offset = if percent { 0.0 } else { f32::from(lo) };
    let scale = if percent {
        100.0
    } else {
        f32::from(hi.saturating_sub(lo)).max(1.0)
    };
    let mut next = None;
    if let Some(pos) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
    {
        let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        next = Some(
            (offset + t * scale)
                .round()
                .clamp(f32::from(lo), f32::from(hi)) as u8,
        );
    }
    let requested: Option<f64> = ui.input(|i| {
        i.accesskit_action_requests(response.id, Action::SetValue)
            .filter_map(|r| match r.data {
                Some(egui::accesskit::ActionData::NumericValue(v)) => Some(v),
                _ => None,
            })
            .last()
    });
    if let Some(v) = requested {
        next = Some(v.round().clamp(f64::from(lo), f64::from(hi)) as u8);
    }
    response.widget_info(|| WidgetInfo::slider(true, f64::from(value), label));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_min_numeric_value(f64::from(lo));
        node.set_max_numeric_value(f64::from(hi));
        node.add_action(Action::SetValue);
    });
    let position = ((f32::from(next.unwrap_or(value)) - offset) / scale).clamp(0.0, 1.0);
    paint_track(ui, rect, (position * 100.0).round() as u8);
    next.filter(|&v| v != value)
}

fn paint_track(ui: &Ui, rect: Rect, value: u8) {
    let painter = ui.painter();
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 4.0));
    painter.rect_filled(track, CornerRadius::same(2), theme::SEAM);
    let x = track.left() + track.width() * f32::from(value) / 100.0;
    painter.rect_filled(
        Rect::from_min_max(track.min, Pos2::new(x, track.bottom())),
        CornerRadius::same(2),
        theme::BRASS,
    );
    let knob = Pos2::new(x, track.center().y);
    painter.circle_filled(knob, 14.0, theme::DECK);
    painter.circle_filled(knob, 10.0, theme::INK);
}

/// A row of equal segments on a `NIGHT` well; returns the index the user picked.
pub(crate) fn segmented(
    ui: &mut Ui,
    id: &str,
    options: &[&str],
    current: Option<usize>,
) -> Option<usize> {
    let width = ui.available_width();
    let (well, _) = ui.allocate_exact_size(Vec2::new(width, 36.0), Sense::hover());
    ui.painter()
        .rect_filled(well, CornerRadius::same(9), theme::NIGHT);
    let inner = well.shrink(3.0);
    let seg_w = inner.width() / options.len() as f32;
    let mut picked = None;
    for (i, &name) in options.iter().enumerate() {
        let seg = Rect::from_min_size(
            Pos2::new(inner.left() + seg_w * i as f32, inner.top()),
            Vec2::new(seg_w, inner.height()),
        );
        let on = current == Some(i);
        let response = ui.interact(seg, ui.id().with((id, i)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, name));
        if on {
            ui.painter()
                .rect_filled(seg, CornerRadius::same(6), theme::SEAM);
        }
        ui.painter().text(
            seg.center(),
            Align2::CENTER_CENTER,
            name,
            theme::plex(14.0),
            if on || response.hovered() {
                theme::INK
            } else {
                theme::DIM
            },
        );
        if response.clicked() && !on {
            picked = Some(i);
        }
    }
    picked
}

/// A small ghost button; disabled buttons are dim and do not respond.
pub(crate) fn ghost_button(
    ui: &mut Ui,
    label: &str,
    enabled: bool,
    accent: Option<Color32>,
) -> Response {
    let text = RichText::new(label)
        .font(theme::plex(14.0))
        .color(match (enabled, accent) {
            (false, _) => theme::SEAM,
            (true, Some(c)) => c,
            (true, None) => theme::INK,
        });
    ui.add_enabled(
        enabled,
        egui::Button::new(text)
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0_f32, theme::SEAM))
            .corner_radius(CornerRadius::same(7))
            .min_size(Vec2::new(0.0, 30.0)),
    )
}

/// Page-local UI state (which stick or trigger is shown) kept in egui memory.
pub(crate) fn local<T: Clone + Default + Send + Sync + 'static>(ui: &Ui, key: &str) -> T {
    ui.data(|d| {
        d.get_temp::<T>(Id::new(("kontrollerpad.pages", key)))
            .unwrap_or_default()
    })
}

pub(crate) fn set_local<T: Clone + Send + Sync + 'static>(ui: &Ui, key: &str, value: T) {
    ui.data_mut(|d| d.insert_temp(Id::new(("kontrollerpad.pages", key)), value));
}
