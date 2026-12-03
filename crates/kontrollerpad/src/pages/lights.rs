//! Lights page: the hue ring that drives the room, brightness, Solid / Animated, the light switch
//! and the animated frames editor.

use egui::accesskit::{Action, ActionData};
use egui::epaint::{Mesh, Vertex};
use egui::{
    Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2,
    WidgetInfo, WidgetType,
};
use gamesir_proto::light::{FRAMES, LightField, LightValue, SLOTS, SOLID_KIND, Zone};

use super::{heading, local, para, pct_slider, section_label, segmented, set_local, switch};
use crate::model::{AppModel, StagedField, UiMsg};
use crate::theme;

/// Ring diameter, as in the mockup.
const RING: f32 = 250.0;
const OUTER: f32 = RING / 2.0;
/// The mockup insets the deck disc by 30 px, leaving a 30 px coloured band.
const INNER: f32 = OUTER - 30.0;
/// Handle centre: the middle of the band.
const HANDLE_R: f32 = OUTER - 15.0;
const CORE: f32 = OUTER - 62.0;
const SEGMENTS: usize = 180;
/// Saturation and lightness used when the current colour has none to keep (the mockup's drag).
const DEFAULT_SL: (f32, f32) = (0.92, 0.62);
/// The zones a solid colour paints: everything the official UI shows (it omits `Unused`).
const SOLID_ZONES: [Zone; 4] = [Zone::LeftGrip, Zone::RightGrip, Zone::Profile, Zone::Home];
const ZONE_ROWS: [(Zone, &str); 5] = [
    (Zone::LeftGrip, "Left grip"),
    (Zone::RightGrip, "Right grip"),
    (Zone::Profile, "Profile light"),
    (Zone::Home, "Home button"),
    (Zone::Unused, "Unused zone"),
];

/// Frames editor selection, kept in egui memory.
#[derive(Clone, Copy, Default)]
struct Cell {
    slot: Option<u8>,
    frame: u8,
    zone: usize,
}

/// The inspector for the Lights page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            heading(ui, "Grip lights");
            para(ui, "The colour your controller glows in this profile.");
            if model.light_profile().is_none() {
                ui.add_space(12.0);
                para(ui, "Reading the lights from the controller.");
                return;
            }
            body(ui, model, &mut msgs);
        });
    msgs
}

fn byte(model: &AppModel, field: LightField) -> u8 {
    match model.effective_light(field) {
        Some(LightValue::Byte(b)) => b,
        _ => 0,
    }
}

fn rgb(model: &AppModel, field: LightField) -> [u8; 3] {
    match model.effective_light(field) {
        Some(LightValue::Rgb(c)) => c,
        _ => [0; 3],
    }
}

fn light_edited(model: &AppModel, field: LightField) -> bool {
    model
        .staged()
        .iter()
        .any(|(f, _)| *f == StagedField::Light(field))
}

fn body(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    let active = byte(model, LightField::ActiveSlot);
    let active = if usize::from(active) < SLOTS {
        active
    } else {
        0
    };
    let kind = byte(model, LightField::Kind(active));
    let animated = kind != SOLID_KIND;
    let mut cell: Cell = local(ui, "lights.cell");
    let slot = cell.slot.unwrap_or(active);

    // The ring edits frame 0 of the active animation when solid, or the selected cell.
    let current = if animated {
        rgb(
            model,
            LightField::Frame {
                slot,
                frame: cell.frame,
                zone: ZONE_ROWS[cell.zone].0,
            },
        )
    } else {
        model.light_rgb()
    };
    if let Some(next) = hue_ring(ui, current) {
        if animated {
            msgs.push(UiMsg::EditLight(
                LightField::Frame {
                    slot,
                    frame: cell.frame,
                    zone: ZONE_ROWS[cell.zone].0,
                },
                LightValue::Rgb(next),
            ));
        } else {
            for zone in SOLID_ZONES {
                msgs.push(UiMsg::EditLight(
                    LightField::Frame {
                        slot: active,
                        frame: 0,
                        zone,
                    },
                    LightValue::Rgb(next),
                ));
            }
        }
    }

    let bright = LightField::Brightness(active);
    if let Some(v) = pct_slider(
        ui,
        "Brightness",
        byte(model, bright),
        0..=100,
        light_edited(model, bright),
    ) {
        msgs.push(UiMsg::EditLight(bright, LightValue::Byte(v)));
    }

    ui.add_space(18.0);
    if let Some(i) = segmented(
        ui,
        "lights.mode",
        &["Solid", "Animated"],
        Some(usize::from(animated)),
    ) {
        let base = model
            .light_profile()
            .map(|p| p.get(LightField::Kind(active)));
        let next = match (i, base) {
            (0, _) => SOLID_KIND,
            (_, Some(LightValue::Byte(k))) if k != SOLID_KIND && k > 0 => k,
            _ => FRAMES as u8,
        };
        msgs.push(UiMsg::EditLight(
            LightField::Kind(active),
            LightValue::Byte(next),
        ));
    }

    ui.add_space(14.0);
    // The official app sends the light switch at once; the pad does not report it, so the
    // switch remembers what it last sent.
    let off: bool = local(ui, "lights.off");
    if switch(ui, "Light on", !off) {
        set_local(ui, "lights.off", !off);
        msgs.push(UiMsg::ToggleLight(off));
    }

    if animated {
        frames_editor(ui, model, &mut cell, slot);
        set_local(ui, "lights.cell", cell);
    }
}

/// Five animations × eight frames × five zones: pick an animation, then a cell; the ring above
/// edits the picked cell.
fn frames_editor(ui: &mut Ui, model: &AppModel, cell: &mut Cell, slot: u8) {
    section_label(ui, "Animation");
    let names: Vec<String> = (1..=SLOTS).map(|n| n.to_string()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    if let Some(i) = segmented(ui, "lights.slot", &names, Some(usize::from(slot))) {
        cell.slot = Some(i as u8);
    }
    section_label(ui, "Frames");
    const LABEL_W: f32 = 104.0;
    const GAP: f32 = 5.0;
    let width = ui.available_width();
    let sw = ((width - LABEL_W) / FRAMES as f32 - GAP).max(10.0);
    for (z, (zone, name)) in ZONE_ROWS.iter().enumerate() {
        let (row, _) = ui.allocate_exact_size(Vec2::new(width, sw + GAP), Sense::hover());
        ui.painter().text(
            Pos2::new(row.left(), row.center().y),
            Align2::LEFT_CENTER,
            *name,
            theme::plex(13.0),
            theme::DIM,
        );
        for f in 0..FRAMES as u8 {
            let rect = Rect::from_min_size(
                Pos2::new(row.left() + LABEL_W + f32::from(f) * (sw + GAP), row.top()),
                Vec2::splat(sw),
            );
            let field = LightField::Frame {
                slot,
                frame: f,
                zone: *zone,
            };
            let c = rgb(model, field);
            let resp = ui.interact(rect, ui.id().with(("lights.cell", z, f)), Sense::click());
            let picked = cell.frame == f && cell.zone == z;
            resp.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::Button,
                    true,
                    picked,
                    format!("{name}, frame {}", f + 1),
                )
            });
            if resp.clicked() {
                cell.frame = f;
                cell.zone = z;
            }
            let painter = ui.painter();
            painter.rect_filled(
                rect,
                CornerRadius::same(5),
                Color32::from_rgb(c[0], c[1], c[2]),
            );
            let ring = if picked {
                Stroke::new(2.0_f32, theme::INK)
            } else if light_edited(model, field) {
                Stroke::new(2.0_f32, theme::SIGNAL)
            } else {
                Stroke::new(1.0_f32, theme::SEAM)
            };
            painter.rect_stroke(rect, CornerRadius::same(5), ring, egui::StrokeKind::Inside);
        }
    }
}

/// The 250 px hue ring with its handle and the hex readout in a core of the current colour.
/// Returns the new colour while the user drags (or sets the accessible value).
fn hue_ring(ui: &mut Ui, current: [u8; 3]) -> Option<[u8; 3]> {
    ui.add_space(24.0);
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), RING), Sense::hover());
    let rect = Rect::from_center_size(row.center(), Vec2::splat(RING));
    let c = rect.center();
    let resp = ui.interact(rect, ui.id().with("lights.hue"), Sense::click_and_drag());

    let (h0, s0, l0) = rgb_to_hsl(current);
    // Saturation and lightness are fixed for the length of a drag so they cannot drift.
    let sl_key = "lights.hue.sl";
    if resp.drag_started() || resp.clicked() {
        let sl = if s0 > 0.15 && (0.1..=0.9).contains(&l0) {
            (s0, l0)
        } else {
            DEFAULT_SL
        };
        set_local(ui, sl_key, Some(sl));
    }
    let mut hue = None;
    if let Some(p) = resp.interact_pointer_pos()
        && (resp.dragged() || resp.clicked())
        && (p - c).length() > 8.0
    {
        hue = Some(hue_at(c, p));
    }
    let requested = ui.input(|i| {
        i.accesskit_action_requests(resp.id, Action::SetValue)
            .filter_map(|r| match r.data {
                Some(ActionData::NumericValue(v)) => Some(v.rem_euclid(360.0) as f32),
                _ => None,
            })
            .last()
    });
    if requested.is_some() {
        set_local(ui, sl_key, Some(DEFAULT_SL));
        hue = requested;
    }
    let shown_hue = hue.unwrap_or(h0);
    resp.widget_info(|| WidgetInfo::slider(true, f64::from(shown_hue.round()), "Hue"));
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(359.0);
        node.add_action(Action::SetValue);
    });

    let next = hue.map(|h| {
        let (s, l) = local::<Option<(f32, f32)>>(ui, sl_key).unwrap_or(DEFAULT_SL);
        hsl_to_rgb(h.round().rem_euclid(360.0), s, l)
    });
    let shown = next.unwrap_or(current);
    paint_ring(ui, c, shown_hue, shown);
    let hex = format!("#{:02X}{:02X}{:02X}", shown[0], shown[1], shown[2]);
    let text = RichText::new(hex)
        .font(theme::chakra(18.0))
        .color(theme::NIGHT);
    // A child ui keeps the readout from moving this ui's cursor back up into the ring.
    let mut core = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_center_size(c, Vec2::new(CORE * 2.0, 24.0)))
            .layout(egui::Layout::centered_and_justified(
                egui::Direction::TopDown,
            )),
    );
    core.add(egui::Label::new(text).selectable(false));
    ui.add_space(8.0);
    next.filter(|n| *n != current)
}

fn paint_ring(ui: &Ui, c: Pos2, hue: f32, colour: [u8; 3]) {
    let painter = ui.painter();
    let mut mesh = Mesh::default();
    for i in 0..=SEGMENTS {
        let h = 360.0 * i as f32 / SEGMENTS as f32;
        let [r, g, b] = hsl_to_rgb(h % 360.0, 0.9, 0.58);
        let col = Color32::from_rgb(r, g, b);
        let d = dir(h);
        mesh.vertices.push(Vertex {
            pos: c + d * OUTER,
            uv: egui::epaint::WHITE_UV,
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: c + d * INNER,
            uv: egui::epaint::WHITE_UV,
            color: col,
        });
        if i > 0 {
            let k = (2 * i) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    painter.add(Shape::mesh(mesh));
    painter.circle_filled(c, INNER, theme::DECK);
    let col = Color32::from_rgb(colour[0], colour[1], colour[2]);
    for (grow, alpha) in [(18.0, 0.10), (10.0, 0.18), (4.0, 0.30)] {
        painter.circle_filled(c, CORE + grow, col.gamma_multiply(alpha));
    }
    painter.circle_filled(c, CORE, col);
    let handle = c + dir(hue) * HANDLE_R;
    painter.circle_filled(
        handle + Vec2::new(0.0, 2.0),
        16.0,
        theme::NIGHT.gamma_multiply(0.6),
    );
    painter.circle_filled(handle, 14.0, theme::INK);
    painter.circle_filled(handle, 11.0, col);
}

/// Screen direction of `hue` degrees: 0 at the top, increasing clockwise, as in the mockup.
fn dir(hue: f32) -> Vec2 {
    let a = (hue - 90.0).to_radians();
    Vec2::new(a.cos(), a.sin())
}

/// The hue under `p` on a ring centred at `c`, in whole degrees 0..360.
pub fn hue_at(c: Pos2, p: Pos2) -> f32 {
    let d = p - c;
    (d.y.atan2(d.x).to_degrees() + 90.0)
        .rem_euclid(360.0)
        .round()
        % 360.0
}

/// CSS `hsl()` to 8-bit RGB; `h` in degrees, `s` and `l` in 0..=1.
pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    [to(r), to(g), to(b)]
}

/// 8-bit RGB to (hue degrees, saturation, lightness).
pub fn rgb_to_hsl([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, s, l)
}
