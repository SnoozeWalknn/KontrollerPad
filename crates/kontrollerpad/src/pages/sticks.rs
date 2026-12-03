//! Sticks page: live plot with trail, deadzones, response curve and output.

use std::collections::VecDeque;

use egui::{Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType};
use gamesir_proto::key_state::KeyState;
use gamesir_proto::profile::{Analog, Curve, CurvePoint, Deadzone, FieldId, Output, Stick, Value};

use super::{
    heading, is_staged, local, para, pct_slider, section_label, segmented, set_local, switch,
};
use crate::model::{AppModel, UiMsg};
use crate::theme;

const PLOT: f32 = 230.0;
/// Radius of the full-travel ring inside the plot (the mockup's 104 of 115).
const RING: f32 = 104.0;
const TRAIL: usize = 70;
const CURVE_H: f32 = 170.0;

/// Stick output kinds the official app offers (`In`, prettified 10564), minus `Wheel` which
/// needs a key per direction.
const OUTPUTS: [(&str, u8); 3] = [("Left stick", 1), ("Right stick", 2), ("Mouse", 4)];
const WHEEL: u8 = 3;

/// The inspector for the Sticks page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    let right: bool = local(ui, "sticks.right");
    let stick = if right { Stick::Right } else { Stick::Left };
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            heading(ui, if right { "Right stick" } else { "Left stick" });
            para(ui, "Move the stick to see where it lands.");
            ui.add_space(12.0);
            if let Some(i) = segmented(ui, "stick", &["Left", "Right"], Some(usize::from(right))) {
                set_local(ui, "sticks.right", i == 1);
            }
            body(ui, model, stick, &mut msgs);
        });
    msgs
}

fn body(ui: &mut Ui, model: &AppModel, stick: Stick, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    let analog = Analog::Stick(stick);
    let dz = match model.effective_value(bank, FieldId::Deadzone(analog)) {
        Some(Value::Deadzone(dz)) => dz,
        _ => return,
    };
    let live = model.key_state().map(|ks| {
        let (x, y) = match stick {
            Stick::Left => ks.left_stick,
            Stick::Right => ks.right_stick,
        };
        live_point(x, y)
    });
    plot(ui, stick, live, &dz);

    let dz_edited = is_staged(model, FieldId::Deadzone(analog));
    let mut next = dz;
    if let Some(v) = pct_slider(
        ui,
        "Inner deadzone",
        dz.begin,
        0..=dz.end.saturating_sub(1),
        dz_edited,
    ) {
        next.begin = v;
    }
    if let Some(v) = pct_slider(
        ui,
        "Outer deadzone",
        dz.end,
        dz.begin.saturating_add(1).min(100)..=100,
        dz_edited,
    ) {
        next.end = v;
    }
    if let Some(v) = pct_slider(
        ui,
        "Anti-deadzone",
        dz.anti_begin,
        0..=dz.anti_end.saturating_sub(1),
        dz_edited,
    ) {
        next.anti_begin = v;
    }
    if next != dz {
        msgs.push(UiMsg::Edit(
            FieldId::Deadzone(analog),
            Value::Deadzone(next),
        ));
    }

    section_label(ui, "Response curve");
    if let Some(Value::Curve(curve)) = model.effective_value(bank, FieldId::Curve(analog))
        && let Some(edited) = curve_editor(ui, stick_key(stick), &curve, &dz)
    {
        msgs.push(UiMsg::Edit(FieldId::Curve(analog), Value::Curve(edited)));
    }

    if let Some(Value::Output(out)) = model.effective_value(bank, FieldId::StickOutput(stick)) {
        output(ui, stick, out, msgs);
    }
}

/// The plot position of a raw stick reading, in units of the travel ring (−1..=1 per axis).
pub fn live_point(x: i16, y: i16) -> Vec2 {
    Vec2::new(
        KeyState::normalize_axis(x) as f32,
        KeyState::normalize_axis(y) as f32,
    )
}

/// True when a trail point lies inside the inner deadzone and is drawn dim.
pub fn is_dim(p: Vec2, dz: &Deadzone) -> bool {
    p.length() < f32::from(dz.begin) / 100.0
}

/// The 230 px plot: travel ring, axes, inner deadzone, a 70-point trail (dim inside the inner
/// deadzone) and the live dot.
fn plot(ui: &mut Ui, stick: Stick, live: Option<Vec2>, dz: &Deadzone) {
    ui.add_space(18.0);
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), PLOT), Sense::hover());
    let rect = Rect::from_center_size(row.center(), Vec2::splat(PLOT));
    let c = rect.center();
    let key = match stick {
        Stick::Left => "sticks.trail.left",
        Stick::Right => "sticks.trail.right",
    };
    let mut trail: VecDeque<Vec2> = local(ui, key);
    if let Some(p) = live {
        trail.push_back(p);
        while trail.len() > TRAIL {
            trail.pop_front();
        }
        set_local(ui, key, trail.clone());
    }
    let painter = ui.painter_at(rect);
    painter.circle_stroke(c, RING, Stroke::new(1.0_f32, theme::SEAM));
    painter.line_segment(
        [c - Vec2::X * RING, c + Vec2::X * RING],
        Stroke::new(1.0_f32, theme::SEAM),
    );
    painter.line_segment(
        [c - Vec2::Y * RING, c + Vec2::Y * RING],
        Stroke::new(1.0_f32, theme::SEAM),
    );
    let inner = RING * f32::from(dz.begin) / 100.0;
    painter.circle_filled(c, inner, theme::SIGNAL.gamma_multiply(0.14));
    dashed_circle(&painter, c, inner, Stroke::new(1.0_f32, theme::SIGNAL));
    if dz.end < 100 {
        dashed_circle(
            &painter,
            c,
            RING * f32::from(dz.end) / 100.0,
            Stroke::new(1.0_f32, theme::DIM),
        );
    }
    let n = trail.len() as f32;
    for (i, p) in trail.iter().enumerate() {
        let color = if is_dim(*p, dz) {
            theme::DIM
        } else {
            theme::BRASS
        };
        painter.circle_filled(c + *p * RING, 2.4, color.gamma_multiply(i as f32 / n * 0.8));
    }
    if let Some(p) = live {
        painter.circle_filled(c + p * RING, 6.0, theme::BRASS);
    }
}

fn dashed_circle(painter: &egui::Painter, c: Pos2, r: f32, stroke: Stroke) {
    if r <= 0.5 {
        return;
    }
    let steps = ((r * std::f32::consts::TAU) / 3.0).max(8.0) as usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = i as f32 / steps as f32 * std::f32::consts::TAU;
            c + Vec2::angled(a) * r
        })
        .collect();
    painter.extend(Shape::dashed_line(&pts, stroke, 3.0, 3.0));
}

/// Curve editor: input percent across, output percent up, the deadzone corners fixed, and the
/// three stored points draggable. Percentages are against the current (staged) deadzone.
pub(crate) fn curve_editor(ui: &mut Ui, key: &str, curve: &Curve, dz: &Deadzone) -> Option<Curve> {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, CURVE_H), Sense::hover());
    let area = rect.shrink(8.0);
    let to_screen = |x: f32, y: f32| {
        Pos2::new(
            area.left() + area.width() * x / 100.0,
            area.bottom() - area.height() * y / 100.0,
        )
    };
    let from_screen = |p: Pos2| {
        (
            ((p.x - area.left()) / area.width() * 100.0).round(),
            ((area.bottom() - p.y) / area.height() * 100.0).round(),
        )
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, egui::CornerRadius::same(10), theme::NIGHT);
    for f in [25.0, 50.0, 75.0] {
        painter.line_segment(
            [to_screen(f, 0.0), to_screen(f, 100.0)],
            Stroke::new(1.0_f32, theme::SEAM),
        );
        painter.line_segment(
            [to_screen(0.0, f), to_screen(100.0, f)],
            Stroke::new(1.0_f32, theme::SEAM),
        );
    }
    let mut pct: Vec<(u8, u8)> = curve.points.iter().map(|p| p.percent(dz)).collect();
    let mut changed = None;
    for i in 0..pct.len() {
        let (x, y) = pct[i];
        let pos = to_screen(f32::from(x), f32::from(y));
        let id = ui.id().with(("curve", key, i));
        let resp = ui.interact(
            Rect::from_center_size(pos, Vec2::splat(22.0)),
            id,
            Sense::drag(),
        );
        resp.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Slider, true, format!("Curve point {}", i + 1))
        });
        if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let (nx, ny) = from_screen(p);
            let lo_x = if i == 0 { dz.begin } else { pct[i - 1].0 };
            let hi_x = if i + 1 == pct.len() {
                dz.end
            } else {
                pct[i + 1].0
            };
            let nx = (nx.max(0.0) as u8).clamp(lo_x, hi_x.max(lo_x));
            let ny = (ny.max(0.0) as u8).clamp(dz.anti_begin, dz.anti_end.max(dz.anti_begin));
            if (nx, ny) != (x, y) {
                pct[i] = (nx, ny);
                changed = Some(i);
            }
        }
    }
    let mut line = vec![to_screen(f32::from(dz.begin), f32::from(dz.anti_begin))];
    line.extend(
        pct.iter()
            .map(|&(x, y)| to_screen(f32::from(x), f32::from(y))),
    );
    line.push(to_screen(f32::from(dz.end), f32::from(dz.anti_end)));
    painter.add(Shape::line(line, Stroke::new(2.0_f32, theme::BRASS)));
    for (i, &(x, y)) in pct.iter().enumerate() {
        let pos = to_screen(f32::from(x), f32::from(y));
        painter.circle_filled(pos, 7.0, theme::DECK);
        painter.circle_filled(
            pos,
            5.0,
            if changed == Some(i) {
                theme::SIGNAL
            } else {
                theme::INK
            },
        );
    }
    ui.add_space(8.0);
    let readout = pct
        .iter()
        .map(|(x, y)| format!("{x}% in, {y}% out"))
        .collect::<Vec<_>>()
        .join("   ");
    ui.label(
        RichText::new(readout)
            .font(theme::plex(13.0))
            .color(theme::DIM),
    );
    changed.map(|_| {
        let mut next = *curve;
        for (p, &(x, y)) in next.points.iter_mut().zip(&pct) {
            *p = CurvePoint::from_percent(x, y, dz);
        }
        next
    })
}

fn output(ui: &mut Ui, stick: Stick, out: Output, msgs: &mut Vec<UiMsg>) {
    section_label(ui, "Works as");
    let mut names: Vec<&str> = OUTPUTS.iter().map(|(n, _)| *n).collect();
    if out.kind == WHEEL {
        names.push("Keys");
    }
    let current = OUTPUTS
        .iter()
        .position(|(_, k)| *k == out.kind)
        .or((out.kind == WHEEL).then_some(OUTPUTS.len()));
    if let Some(i) = segmented(ui, stick_key(stick), &names, current)
        && let Some(&(_, kind)) = OUTPUTS.get(i)
    {
        msgs.push(UiMsg::Edit(
            FieldId::StickOutput(stick),
            Value::Output(Output { kind, ..out }),
        ));
    }
    ui.add_space(14.0);
    if switch(ui, "Invert horizontal", out.invert_x) {
        msgs.push(UiMsg::Edit(
            FieldId::StickOutput(stick),
            Value::Output(Output {
                invert_x: !out.invert_x,
                ..out
            }),
        ));
    }
    if switch(ui, "Invert vertical", out.invert_y) {
        msgs.push(UiMsg::Edit(
            FieldId::StickOutput(stick),
            Value::Output(Output {
                invert_y: !out.invert_y,
                ..out
            }),
        ));
    }
}

fn stick_key(stick: Stick) -> &'static str {
    match stick {
        Stick::Left => "left",
        Stick::Right => "right",
    }
}
