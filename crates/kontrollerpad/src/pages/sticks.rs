//! Sticks page: live plot with trail, deadzones, response curve and output.

use std::collections::VecDeque;

use egui::{Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType};
use gamesir_proto::key_state::KeyState;
use gamesir_proto::profile::{Analog, Curve, CurvePoint, Deadzone, FieldId, Output, Stick, Value};

use super::buttons::key_picker;
use super::{heading, is_staged, para, pct_slider, section_label, segmented, switch};
use crate::model::{AppModel, UiMsg};
use crate::theme;

const PLOT: f32 = 230.0;
/// Radius of the full-travel ring inside the plot (the mockup's 104 of 115).
const RING: f32 = 104.0;
const TRAIL: usize = 70;
const CURVE_H: f32 = 170.0;

const OUTPUTS: [(&str, u8); 4] = [
    ("Left stick", 1),
    ("Right stick", 2),
    ("Keys", 3),
    ("Mouse", 4),
];
const WHEEL: u8 = 3;

#[derive(Clone, Default)]
struct Trail {
    sample: Option<u64>,
    points: VecDeque<Vec2>,
}

/// The inspector for the Sticks page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    let stick = model.selected_stick();
    let right = stick == Stick::Right;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            heading(ui, if right { "Right stick" } else { "Left stick" });
            para(ui, "Move the stick to see where it lands.");
            ui.add_space(12.0);
            if let Some(i) = segmented(ui, "stick", &["Left", "Right"], Some(usize::from(right))) {
                msgs.push(UiMsg::SelectStick(if i == 1 {
                    Stick::Right
                } else {
                    Stick::Left
                }));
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
    let raw = matches!(
        model.effective_value(bank, FieldId::StickRaw(stick)),
        Some(Value::Bool(true))
    );
    plot(ui, stick, live, model.key_state_sequence(), &dz, raw);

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
    if let Some(v) = pct_slider(
        ui,
        "Maximum output",
        dz.anti_end,
        dz.anti_begin.saturating_add(1).min(100)..=100,
        dz_edited,
    ) {
        next.anti_end = v;
    }
    if next != dz {
        msgs.push(UiMsg::Edit(
            FieldId::Deadzone(analog),
            Value::Deadzone(next),
        ));
    }
    if let Some(Value::Bool(raw)) = model.effective_value(bank, FieldId::StickRaw(stick))
        && switch(ui, "Raw stick input", raw)
    {
        msgs.push(UiMsg::Edit(FieldId::StickRaw(stick), Value::Bool(!raw)));
    }

    section_label(ui, "Response curve");
    if let Some(Value::Curve(curve)) = model.effective_value(bank, FieldId::Curve(analog))
        && let Some(edited) = curve_editor(ui, stick_key(stick), &curve, &dz)
    {
        msgs.push(UiMsg::Edit(FieldId::Curve(analog), Value::Curve(edited)));
    }

    if let Some(Value::Output(out)) = model.effective_value(bank, FieldId::StickOutput(stick)) {
        output(
            ui,
            stick_key(stick),
            FieldId::StickOutput(stick),
            out,
            is_staged(model, FieldId::StickOutput(stick)),
            msgs,
        );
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

/// The 230 px plot: travel ring (plus outer square guide in Raw mode), axes, inner deadzone,
/// a 70-point trail (dim inside the inner deadzone), live dot, and live XY readout.
fn plot(ui: &mut Ui, stick: Stick, live: Option<Vec2>, sample: u64, dz: &Deadzone, raw: bool) {
    ui.add_space(14.0);
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), PLOT), Sense::hover());
    let rect = Rect::from_center_size(row.center(), Vec2::splat(PLOT));
    let c = rect.center();
    let key = match stick {
        Stick::Left => "sticks.trail.left",
        Stick::Right => "sticks.trail.right",
    };
    let painter = ui.painter_at(rect);
    if raw {
        painter.rect_stroke(
            Rect::from_center_size(c, Vec2::splat(RING * 2.0)),
            egui::CornerRadius::same(16),
            Stroke::new(1.0_f32, theme::SEAM),
            egui::StrokeKind::Middle,
        );
    }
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
    let id = ui.id().with(key);
    // Painting also locks Context; own the trail before issuing painter calls.
    let mut trail = ui
        .ctx()
        .data_mut(|data| data.remove_temp::<Trail>(id))
        .unwrap_or_default();
    if let Some(p) = live
        && trail.sample != Some(sample)
    {
        trail.sample = Some(sample);
        if trail.points.len() == TRAIL {
            trail.points.pop_front();
        }
        trail.points.push_back(p);
    }
    let n = trail.points.len() as f32;
    for (i, p) in trail.points.iter().enumerate() {
        let color = if is_dim(*p, dz) {
            theme::DIM
        } else {
            theme::BRASS
        };
        painter.circle_filled(c + *p * RING, 2.4, color.gamma_multiply(i as f32 / n * 0.8));
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, trail));
    if let Some(p) = live {
        painter.circle_filled(c + p * RING, 6.0, theme::BRASS);
        ui.add_space(4.0);
        let readout = format!(
            "X {:+.2}   Y {:+.2}   ·   {}",
            p.x,
            p.y,
            if raw { "Raw" } else { "Radial" }
        );
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(readout)
                    .font(theme::plex(13.0))
                    .color(theme::DIM),
            );
        });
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

/// Official `DeadzoneIndicator` cubic Bezier control points `[p0, c1, c2, p3]`
/// (renderer module 21, lines 3785..3854) in input/output percent space `(0..=100, 0..=100)`.
fn bezier_controls(kind: u8, curvature: u8, dz: &Deadzone) -> [(f32, f32); 4] {
    let p0 = (f32::from(dz.begin), f32::from(dz.anti_begin));
    let p3 = (f32::from(dz.end), f32::from(dz.anti_end));
    let hx = (p3.0 - p0.0) / 2.0;
    let hy = (p3.1 - p0.1) / 2.0;
    let c = f32::from(curvature.min(100)) / 100.0;
    match kind {
        1 => [
            p0,
            (p0.0 + hx * c, p0.1 + hy * (1.0 - c)),
            (p3.0 - hx * (1.0 - c), p3.1 - hy * c),
            p3,
        ],
        2 => [
            p0,
            (p0.0 + hx * (1.0 - c), p0.1 + hy * c),
            (p3.0 - hx * (1.0 - c), p3.1 - hy * c),
            p3,
        ],
        _ => [p0, p0, p3, p3],
    }
}

fn sample_cubic_bezier([p0, c1, c2, p3]: [(f32, f32); 4], steps: usize) -> Vec<(f32, f32)> {
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let uu = u * u;
            let tt = t * t;
            let x = uu * u * p0.0 + 3.0 * uu * t * c1.0 + 3.0 * u * tt * c2.0 + tt * t * p3.0;
            let y = uu * u * p0.1 + 3.0 * uu * t * c1.1 + 3.0 * u * tt * c2.1 + tt * t * p3.1;
            (x, y)
        })
        .collect()
}

/// Curve editor: input percent across, output percent up, the deadzone corners fixed.
/// Types 0..=2 draw a read-only official cubic Bezier without touching stored custom points;
/// type 3 draws a polyline with the three stored points draggable.
pub(crate) fn curve_editor(ui: &mut Ui, key: &str, curve: &Curve, dz: &Deadzone) -> Option<Curve> {
    let mut selected = *curve;
    let mut settings_changed = false;
    if let Some(kind) = ui
        .push_id(("curve.kind", key), |ui| {
            segmented(
                ui,
                "kind",
                &["Linear", "Smooth", "Delayed", "Custom"],
                (curve.kind <= 3).then_some(usize::from(curve.kind)),
            )
        })
        .inner
    {
        selected.kind = kind as u8;
        settings_changed = selected.kind != curve.kind;
    }
    if matches!(selected.kind, 1 | 2)
        && let Some(value) = pct_slider(ui, "Curvature", selected.curvature, 0..=100, false)
    {
        selected.curvature = value;
        settings_changed = true;
    }
    ui.add_space(10.0);
    let width = ui.available_width();
    let (rect, graph_resp) = ui.allocate_exact_size(Vec2::new(width, CURVE_H), Sense::hover());
    graph_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, "Response curve graph"));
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

    if selected.kind != 3 {
        let ctrl = bezier_controls(selected.kind, selected.curvature, dz);
        let pts: Vec<Pos2> = sample_cubic_bezier(ctrl, 32)
            .into_iter()
            .map(|(x, y)| to_screen(x, y))
            .collect();
        painter.add(Shape::line(pts, Stroke::new(2.0_f32, theme::BRASS)));
        for (x, y) in [ctrl[0], ctrl[3]] {
            painter.circle_filled(to_screen(x, y), 4.0, theme::INK);
        }
        return settings_changed.then_some(selected);
    }

    let mut pct = curve.points.map(|p| p.percent(dz));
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
    changed
        .map(|i| {
            let mut next = selected;
            let (x, y) = pct[i];
            next.points[i] = CurvePoint::from_percent(x, y, dz);
            next
        })
        .or_else(|| settings_changed.then_some(selected))
}

pub(crate) fn output(
    ui: &mut Ui,
    key: &str,
    field: FieldId,
    out: Output,
    edited: bool,
    msgs: &mut Vec<UiMsg>,
) {
    section_label(ui, "Works as");
    let mut next = out;
    let names = OUTPUTS.map(|(name, _)| name);
    let current = OUTPUTS.iter().position(|(_, kind)| *kind == out.kind);
    ui.push_id(key, |ui| {
        if let Some(i) = segmented(ui, "sticks", &names[..2], current.filter(|&i| i < 2)) {
            next.kind = OUTPUTS[i].1;
        }
        if let Some(i) = segmented(
            ui,
            "other",
            &names[2..],
            current.and_then(|i| i.checked_sub(2)),
        ) {
            next.kind = OUTPUTS[i + 2].1;
        }
    });
    ui.add_space(14.0);
    if switch(ui, "Invert horizontal", out.invert_x) {
        next.invert_x = !out.invert_x;
    }
    if switch(ui, "Invert vertical", out.invert_y) {
        next.invert_y = !out.invert_y;
    }
    if let Some(value) = pct_slider(ui, "Axis balance", out.axis_ratio, 0..=100, edited) {
        next.axis_ratio = value;
    }
    if next.kind == 4
        && let Some(value) = pct_slider(ui, "Mouse sensitivity", out.mouse_dpi, 0..=100, edited)
    {
        next.mouse_dpi = value;
    }
    if next.kind == WHEEL {
        if let Some(value) = pct_slider(ui, "Direction overlap", out.cross, 0..=100, edited) {
            next.cross = value;
        }
        ui.push_id(key, |ui| {
            if matches!(field, FieldId::StickOutput(_)) {
                ui.label("Center");
                if let Some(value) = key_picker(ui, "Center", next.wheel.center) {
                    next.wheel.center = value;
                }
            }
            for (label, key) in [
                ("Up", &mut next.wheel.up),
                ("Down", &mut next.wheel.down),
                ("Left", &mut next.wheel.left),
                ("Right", &mut next.wheel.right),
            ] {
                ui.label(label);
                if let Some(value) = key_picker(ui, label, *key) {
                    *key = value;
                }
            }
        });
    }
    if next != out {
        msgs.push(UiMsg::Edit(field, Value::Output(next)));
    }
}

fn stick_key(stick: Stick) -> &'static str {
    match stick {
        Stick::Left => "left",
        Stick::Right => "right",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton};
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn dragging_one_curve_point_preserves_other_raw_points() {
        let dz = Deadzone {
            begin: 10,
            end: 100,
            anti_begin: 0,
            anti_end: 100,
        };
        let original = Curve {
            kind: 3,
            curvature: 100,
            points: [
                CurvePoint { x: 60, y: 60 },
                CurvePoint { x: 128, y: 128 },
                CurvePoint { x: 200, y: 200 },
            ],
        };
        let mut h = Harness::builder()
            .with_size(Vec2::new(480.0, 240.0))
            .build_state(
                move |ctx, curve: &mut Curve| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if let Some(next) = curve_editor(ui, "test", curve, &dz) {
                            *curve = next;
                        }
                    });
                },
                original,
            );
        h.run_steps(2);
        let bounds = h.get_by_label("Curve point 2").raw_bounds().unwrap();
        let start = Pos2::new(
            ((bounds.x0 + bounds.x1) / 2.0) as f32,
            ((bounds.y0 + bounds.y1) / 2.0) as f32,
        );
        h.input_mut().events.extend([
            Event::PointerMoved(start),
            Event::PointerButton {
                pos: start,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ]);
        h.step();
        let end = start + Vec2::new(18.0, -12.0);
        h.input_mut().events.push(Event::PointerMoved(end));
        h.step();
        h.input_mut().events.push(Event::PointerButton {
            pos: end,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        h.step();
        assert_ne!(h.state().points[1], original.points[1]);
        assert_eq!(h.state().points[0], original.points[0]);
        assert_eq!(h.state().points[2], original.points[2]);
    }

    #[test]
    fn trail_adds_one_point_per_sample_not_per_rendered_frame() {
        struct State {
            sample: u64,
            count: usize,
        }
        let dz = Deadzone {
            begin: 10,
            end: 100,
            anti_begin: 0,
            anti_end: 100,
        };
        let mut h = Harness::builder()
            .with_size(Vec2::new(320.0, 320.0))
            .build_state(
                move |ctx, state: &mut State| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let id = ui.id().with("sticks.trail.left");
                        plot(
                            ui,
                            Stick::Left,
                            Some(Vec2::new(0.4, -0.6)),
                            state.sample,
                            &dz,
                            false,
                        );
                        state.count = ui.ctx().data_mut(|data| {
                            data.get_temp_mut_or_default::<Trail>(id).points.len()
                        });
                    });
                },
                State {
                    sample: 1,
                    count: 0,
                },
            );
        h.run_steps(10);
        assert_eq!(h.state().count, 1);
        h.state_mut().sample = 2;
        h.run_steps(10);
        assert_eq!(
            h.state().count,
            2,
            "a new sample at the same position still adds a point"
        );
    }

    #[test]
    fn non_custom_curve_graph_matches_official_bezier_and_preserves_points() {
        let dz = Deadzone {
            begin: 10,
            end: 90,
            anti_begin: 0,
            anti_end: 100,
        };
        let original_points = [
            CurvePoint { x: 60, y: 60 },
            CurvePoint { x: 128, y: 128 },
            CurvePoint { x: 200, y: 200 },
        ];
        // Type 0 (Linear): c1 = p0, c2 = p3.
        let [p0, c1, c2, p3] = bezier_controls(0, 100, &dz);
        assert_eq!(p0, (10.0, 0.0));
        assert_eq!(p3, (90.0, 100.0));
        assert_eq!(c1, p0);
        assert_eq!(c2, p3);

        // Type 1 (Smooth), curvature 80: h = (40, 50), c = 0.8
        // c1 = (10 + 32, 0 + 10) = (42, 10); c2 = (90 - 8, 100 - 40) = (82, 60)
        let [_, c1, c2, _] = bezier_controls(1, 80, &dz);
        assert!((c1.0 - 42.0).abs() < 1e-4 && (c1.1 - 10.0).abs() < 1e-4);
        assert!((c2.0 - 82.0).abs() < 1e-4 && (c2.1 - 60.0).abs() < 1e-4);

        // Type 2 (Delayed), curvature 80:
        // c1 = (10 + 8, 0 + 40) = (18, 40); c2 = (82, 60)
        let [_, c1, c2, _] = bezier_controls(2, 80, &dz);
        assert!((c1.0 - 18.0).abs() < 1e-4 && (c1.1 - 40.0).abs() < 1e-4);
        assert!((c2.0 - 82.0).abs() < 1e-4 && (c2.1 - 60.0).abs() < 1e-4);

        // Rendering Linear, Smooth, and Delayed shows the graph read-only and never edits points.
        for kind in [0u8, 1, 2] {
            let curve = Curve {
                kind,
                curvature: 80,
                points: original_points,
            };
            let mut h = Harness::builder()
                .with_size(Vec2::new(360.0, 320.0))
                .build_state(
                    move |ctx, state: &mut (bool, Option<Curve>)| {
                        if !state.0 {
                            theme::install(ctx);
                            state.0 = true;
                            return;
                        }
                        egui::CentralPanel::default().show(ctx, |ui| {
                            if let Some(next) = curve_editor(ui, "test-ro", &curve, &dz) {
                                state.1 = Some(next);
                            }
                        });
                    },
                    (false, None),
                );
            h.run_steps(3);
            assert!(
                h.query_by_label("Response curve graph").is_some(),
                "expected read-only graph for kind {kind}"
            );
            assert!(
                h.query_by_label("Curve point 1").is_none(),
                "non-custom kind {kind} must not expose draggable points"
            );
            assert_eq!(h.state().1, None);
        }
    }
}
