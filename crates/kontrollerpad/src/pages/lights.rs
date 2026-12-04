//! Global lighting, saved-animation preview and frame editing.

use egui::accesskit::{Action, ActionData};
use egui::epaint::{Mesh, Vertex};
use egui::{
    Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2,
    WidgetInfo, WidgetType,
};
use gamesir_proto::light::{FRAMES, LightField, LightValue, SOLID_KIND, Zone};

use super::{
    ghost_button, heading, local, para, pct_slider, scalar_slider, section_label, segmented,
    set_local, switch,
};
use crate::model::{AppModel, StagedField, UiMsg};
use crate::profiles::{
    SWATCH_COUNT, default_gamesir_vuex_path, default_swatches_path, load_gamesir_vuex,
    load_swatches, save_swatches,
};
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
/// Persistent animation slots exposed by the official Cyclone 2 UI (`ConfigIndex` 0..=3).
/// Slot index 4 is temporary preview storage that `LightProfile::get(ActiveSlot)` clamps to 0.
const PERSISTENT_SLOTS: usize = 4;
/// The four physical Cyclone 2 RGB zones in official `LightBulbs` order (verified via `0x12`):
/// RGB0 = Left grip, RGB3 = Home button, RGB1 = Right grip, RGB4 = Bottom light.
/// RGB2 (`Zone::Unused`) is not wired on Cyclone 2 and is omitted from the UI.
const PHYSICAL_ZONES: [(Zone, &str); 4] = [
    (Zone::LeftGrip, "Left grip"),
    (Zone::Profile, "Home button"),
    (Zone::RightGrip, "Right grip"),
    (Zone::Home, "Bottom light"),
];
/// The zones a solid "All zones" edit paints: every physical Cyclone 2 zone (omits `Unused`).
const SOLID_ZONES: [Zone; 4] = [Zone::LeftGrip, Zone::Profile, Zone::RightGrip, Zone::Home];

/// Frames editor selection, kept in egui memory.
#[derive(Clone, Copy, Default)]
struct Cell {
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
            para(ui, "Global lighting, shared by every controller profile.");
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
    let active = byte(model, LightField::ActiveSlot).min((PERSISTENT_SLOTS - 1) as u8);
    let count = byte(model, LightField::Kind(active)).clamp(1, FRAMES as u8);
    let animated = count > SOLID_KIND;
    let playing = model.light_preview_playing();

    let prev_slot: Option<u8> = local(ui, "lights.prev_slot");
    let slot_changed = prev_slot.is_some() && prev_slot != Some(active);
    set_local(ui, "lights.prev_slot", Some(active));

    let mut cell: Cell = if slot_changed {
        set_local(ui, "lights.hue.sl", None::<(f32, f32)>);
        Cell::default()
    } else {
        local(ui, "lights.cell")
    };
    cell.frame = cell.frame.min(count - 1);
    cell.zone = cell.zone.min(PHYSICAL_ZONES.len() - 1);
    let mut solid_zone: Option<usize> = if slot_changed {
        None
    } else {
        local(ui, "lights.solid_zone")
    };
    solid_zone = solid_zone.map(|z| z.min(PHYSICAL_ZONES.len() - 1));
    let previous_frame = cell.frame;
    let mut switched_slot_now = false;

    ui.add_space(10.0);
    if let Some(i) = segmented(
        ui,
        "lights.slot",
        &["1", "2", "3", "4"],
        Some(usize::from(active)),
    ) {
        msgs.push(UiMsg::SelectLightSlot(i as u8));
        cell = Cell::default();
        solid_zone = None;
        switched_slot_now = true;
    }
    ui.add_space(8.0);
    if let Some(i) = segmented(
        ui,
        "lights.mode",
        &["Solid", "Animated"],
        Some(usize::from(animated)),
    ) {
        let next = if i == 0 { 1 } else { count.max(2) };
        msgs.push(UiMsg::EditLight(
            LightField::Kind(active),
            LightValue::Byte(next),
        ));
        // When switching Solid -> Animated, seed Frame 1 from Frame 0 if Frame 1 is all black
        // so the animation doesn't immediately flash black.
        if i == 1 && count == 1 {
            let f1_blank = SOLID_ZONES.iter().all(|&z| {
                rgb(
                    model,
                    LightField::Frame {
                        slot: active,
                        frame: 1,
                        zone: z,
                    },
                ) == [0, 0, 0]
            });
            if f1_blank {
                for zone in SOLID_ZONES {
                    let c = rgb(
                        model,
                        LightField::Frame {
                            slot: active,
                            frame: 0,
                            zone,
                        },
                    );
                    msgs.push(UiMsg::EditLight(
                        LightField::Frame {
                            slot: active,
                            frame: 1,
                            zone,
                        },
                        LightValue::Rgb(c),
                    ));
                }
            }
        }
        if i == 0 && !playing {
            msgs.push(UiMsg::PlayAnimation {
                playing: true,
                frame: 1,
            });
        }
    }
    let current = if animated {
        rgb(
            model,
            LightField::Frame {
                slot: active,
                frame: cell.frame,
                zone: PHYSICAL_ZONES[cell.zone].0,
            },
        )
    } else {
        let zone = solid_zone.map_or(Zone::LeftGrip, |z| PHYSICAL_ZONES[z].0);
        rgb(
            model,
            LightField::Frame {
                slot: active,
                frame: 0,
                zone,
            },
        )
    };
    if animated {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "Editing Frame {} · {}",
                    cell.frame + 1,
                    PHYSICAL_ZONES[cell.zone].1
                ))
                .font(theme::plex(13.0))
                .color(theme::DIM),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ghost_button(ui, "Apply to frame", true, None).clicked() {
                    for zone in SOLID_ZONES {
                        msgs.push(UiMsg::EditLight(
                            LightField::Frame {
                                slot: active,
                                frame: cell.frame,
                                zone,
                            },
                            LightValue::Rgb(current),
                        ));
                    }
                }
            });
        });
    }
    let mut next_color = hue_ring(ui, current);
    if let Some(custom) = color_controls(
        ui,
        current,
        (active, animated, cell.frame, cell.zone, solid_zone),
    ) {
        next_color = Some(custom);
    }
    if let Some(swatch) = color_swatches(ui, current) {
        next_color = Some(swatch);
    }
    if let Some(next) = next_color {
        if animated {
            msgs.push(UiMsg::EditLight(
                LightField::Frame {
                    slot: active,
                    frame: cell.frame,
                    zone: PHYSICAL_ZONES[cell.zone].0,
                },
                LightValue::Rgb(next),
            ));
        } else if let Some(z) = solid_zone {
            msgs.push(UiMsg::EditLight(
                LightField::Frame {
                    slot: active,
                    frame: 0,
                    zone: PHYSICAL_ZONES[z].0,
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
    if !animated {
        solid_zone_picker(ui, model, active, &mut solid_zone);
    }
    let bright = LightField::Brightness(active);
    if let Some(value) = pct_slider(
        ui,
        "Brightness",
        byte(model, bright),
        0..=100,
        light_edited(model, bright),
    ) {
        msgs.push(UiMsg::EditLight(bright, LightValue::Byte(value)));
    }
    if animated {
        if switch(ui, "Play animation", playing) {
            msgs.push(UiMsg::PlayAnimation {
                playing: !playing,
                frame: cell.frame + 1,
            });
        }
        if model
            .staged()
            .iter()
            .any(|(field, _)| matches!(field, StagedField::Light(_)))
        {
            para(
                ui,
                "Preview uses the saved animation. Save first to preview your edits.",
            );
        }
        let speed = LightField::Speed(active);
        if let Some(value) = scalar_slider(
            ui,
            "Animation speed",
            byte(model, speed),
            0..=20,
            light_edited(model, speed),
        ) {
            msgs.push(UiMsg::EditLight(speed, LightValue::Byte(value)));
        }
        frames_editor(ui, model, &mut cell, active, count);
        ui.horizontal_wrapped(|ui| {
            if ghost_button(ui, "Add frame", usize::from(count) < FRAMES, None).clicked() {
                msgs.push(UiMsg::EditLight(
                    LightField::Kind(active),
                    LightValue::Byte(count + 1),
                ));
            }
            if ghost_button(ui, "Remove frame", count > 1, None).clicked() {
                msgs.push(UiMsg::EditLight(
                    LightField::Kind(active),
                    LightValue::Byte(count - 1),
                ));
                cell.frame = cell.frame.min(count - 2);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ghost_button(ui, "Move frame left", cell.frame > 0, None).clicked() {
                swap_frames(model, active, cell.frame, cell.frame - 1, msgs);
                cell.frame -= 1;
            }
            if ghost_button(ui, "Move frame right", cell.frame + 1 < count, None).clicked() {
                swap_frames(model, active, cell.frame, cell.frame + 1, msgs);
                cell.frame += 1;
            }
        });
        if !switched_slot_now && cell.frame != previous_frame {
            msgs.push(UiMsg::PlayAnimation {
                playing,
                frame: cell.frame + 1,
            });
        }
    }
    section_label(ui, "Presets");
    ui.horizontal_wrapped(|ui| {
        for (name, speed, frames) in PRESETS {
            if ghost_button(ui, name, true, None).clicked() {
                apply_preset(model, active, name, *speed, frames, msgs);
                cell.frame = 0;
            }
        }
    });
    section_label(ui, "Copy animation");
    ui.horizontal_wrapped(|ui| {
        for (destination, name) in ["To 1", "To 2", "To 3", "To 4"].iter().enumerate() {
            if ghost_button(ui, name, destination != usize::from(active), None).clicked() {
                copy_animation(model, active, destination as u8, msgs);
                msgs.push(UiMsg::EditLight(
                    LightField::ActiveSlot,
                    LightValue::Byte(destination as u8),
                ));
                cell.frame = 0;
            }
        }
    });
    section_label(ui, "Lighting options");
    for (field, name) in [
        (LightField::AudioReactive, "Audio-reactive lighting"),
        (LightField::RaiseWakeUp, "Raise to wake"),
    ] {
        if let Some(LightValue::Bool(on)) = model.effective_light(field)
            && switch(ui, name, on)
        {
            msgs.push(UiMsg::EditLight(field, LightValue::Bool(!on)));
        }
    }
    section_label(ui, "Sleep after");
    const TIMES: [u8; 5] = [0, 1, 5, 10, 20];
    let at = TIMES
        .iter()
        .position(|&value| value == byte(model, LightField::StandbyTime));
    if let Some(i) = segmented(
        ui,
        "lights.sleep.short",
        &["Never", "1 min", "5 min"],
        at.filter(|&i| i < 3),
    ) {
        msgs.push(UiMsg::EditLight(
            LightField::StandbyTime,
            LightValue::Byte(TIMES[i]),
        ));
    }
    if let Some(i) = segmented(
        ui,
        "lights.sleep.long",
        &["10 min", "20 min"],
        at.and_then(|i| i.checked_sub(3)),
    ) {
        msgs.push(UiMsg::EditLight(
            LightField::StandbyTime,
            LightValue::Byte(TIMES[i + 3]),
        ));
    }
    set_local(ui, "lights.cell", cell);
    set_local(ui, "lights.solid_zone", solid_zone);
}

/// Saturation/lightness sliders, hex input, and White/Off quick buttons so any custom RGB color
/// can be picked (not only fixed-saturation ring hues).
fn color_controls(
    ui: &mut Ui,
    current: [u8; 3],
    target_key: (u8, bool, u8, usize, Option<usize>),
) -> Option<[u8; 3]> {
    let mut picked = None;
    let (h, s, l) = rgb_to_hsl(current);
    let sat_pct = (s * 100.0).round().clamp(0.0, 100.0) as u8;
    let light_pct = (l * 100.0).round().clamp(0.0, 100.0) as u8;

    ui.horizontal_wrapped(|ui| {
        if ghost_button(ui, "White", true, None).clicked() {
            picked = Some([255, 255, 255]);
        }
        if ghost_button(ui, "Off", true, None).clicked() {
            picked = Some([0, 0, 0]);
        }
        let hex_key = "lights.hex.buf";
        let hex_src_key = "lights.hex.src";
        let hex_ctx_key = "lights.hex.ctx";
        let expected = format!("#{:02X}{:02X}{:02X}", current[0], current[1], current[2]);
        let mut buf: String = local(ui, hex_key);
        let prev_src: Option<[u8; 3]> = local(ui, hex_src_key);
        let prev_ctx: Option<(u8, bool, u8, usize, Option<usize>)> = local(ui, hex_ctx_key);
        if prev_src != Some(current) || prev_ctx != Some(target_key) || buf.is_empty() {
            buf = expected;
            set_local(ui, hex_src_key, Some(current));
            set_local(ui, hex_ctx_key, Some(target_key));
        }
        let resp = ui.add(
            egui::TextEdit::singleline(&mut buf)
                .id_salt(("lights.hex", target_key))
                .desired_width(88.0)
                .char_limit(7)
                .hint_text("#RRGGBB"),
        );
        if resp.changed()
            && let Some(rgb) = parse_hex_rgb(&buf)
            && rgb != current
        {
            picked = Some(rgb);
            set_local(ui, hex_src_key, Some(rgb));
        }
        set_local(ui, hex_key, buf);
    });

    if let Some(next_s) = pct_slider(ui, "Saturation", sat_pct, 0..=100, false) {
        let use_l = if l <= 0.01 || l >= 0.99 { 0.5 } else { l };
        let rgb = hsl_to_rgb(h, f32::from(next_s) / 100.0, use_l);
        if rgb != current {
            picked = Some(rgb);
        }
    }
    if let Some(next_l) = pct_slider(ui, "Lightness", light_pct, 0..=100, false) {
        let rgb = hsl_to_rgb(h, s, f32::from(next_l) / 100.0);
        if rgb != current {
            picked = Some(rgb);
        }
    }
    picked
}

fn parse_hex_rgb(input: &str) -> Option<[u8; 3]> {
    let s = input.trim().strip_prefix('#').unwrap_or(input.trim());
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Lets the user paint all four physical zones together or select an individual bulb in Solid mode.
fn solid_zone_picker(ui: &mut Ui, model: &AppModel, slot: u8, solid_zone: &mut Option<usize>) {
    section_label(ui, "Light zones");
    ui.horizontal_wrapped(|ui| {
        let all_accent = solid_zone.is_none().then_some(theme::BRASS);
        if ghost_button(ui, "All zones", true, all_accent).clicked() {
            *solid_zone = None;
        }
        for (idx, (zone, name)) in PHYSICAL_ZONES.iter().enumerate() {
            let field = LightField::Frame {
                slot,
                frame: 0,
                zone: *zone,
            };
            let c = rgb(model, field);
            let accent = if *solid_zone == Some(idx) {
                Some(theme::BRASS)
            } else if light_edited(model, field) {
                Some(theme::SIGNAL)
            } else {
                Some(Color32::from_rgb(c[0], c[1], c[2]))
            };
            if ghost_button(ui, name, true, accent).clicked() {
                *solid_zone = Some(idx);
            }
        }
    });
}

fn frames_editor(ui: &mut Ui, model: &AppModel, cell: &mut Cell, slot: u8, count: u8) {
    section_label(ui, "Frames");
    const LABEL_W: f32 = 104.0;
    const GAP: f32 = 5.0;
    let width = ui.available_width();
    let sw = ((width - LABEL_W) / f32::from(count) - GAP).clamp(10.0, 32.0);
    for (z, (zone, name)) in PHYSICAL_ZONES.iter().enumerate() {
        let (row, _) = ui.allocate_exact_size(Vec2::new(width, sw + GAP), Sense::hover());
        ui.painter().text(
            Pos2::new(row.left(), row.center().y),
            Align2::LEFT_CENTER,
            *name,
            theme::plex(13.0),
            theme::DIM,
        );
        for f in 0..count {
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

fn copy_animation(model: &AppModel, source: u8, destination: u8, msgs: &mut Vec<UiMsg>) {
    for (from, to) in [
        (LightField::Kind(source), LightField::Kind(destination)),
        (
            LightField::EffectCount(source),
            LightField::EffectCount(destination),
        ),
        (LightField::Speed(source), LightField::Speed(destination)),
        (
            LightField::Brightness(source),
            LightField::Brightness(destination),
        ),
    ] {
        if let Some(value) = model.effective_light(from) {
            msgs.push(UiMsg::EditLight(to, value));
        }
    }
    for frame in 0..FRAMES as u8 {
        for zone in Zone::ALL {
            let from = LightField::Frame {
                slot: source,
                frame,
                zone,
            };
            let to = LightField::Frame {
                slot: destination,
                frame,
                zone,
            };
            if let Some(value) = model.effective_light(from) {
                msgs.push(UiMsg::EditLight(to, value));
            }
        }
    }
}

fn swap_frames(model: &AppModel, slot: u8, a: u8, b: u8, msgs: &mut Vec<UiMsg>) {
    for zone in Zone::ALL {
        let first = LightField::Frame {
            slot,
            frame: a,
            zone,
        };
        let second = LightField::Frame {
            slot,
            frame: b,
            zone,
        };
        msgs.push(UiMsg::EditLight(first, LightValue::Rgb(rgb(model, second))));
        msgs.push(UiMsg::EditLight(second, LightValue::Rgb(rgb(model, first))));
    }
}

fn apply_preset(
    model: &AppModel,
    slot: u8,
    name: &str,
    speed: u8,
    frames: &[[u32; 5]],
    msgs: &mut Vec<UiMsg>,
) {
    msgs.push(UiMsg::EditLight(
        LightField::EffectCount(slot),
        LightValue::Byte(5),
    ));
    if name != "Disable" && byte(model, LightField::Brightness(slot)) == 0 {
        msgs.push(UiMsg::EditLight(
            LightField::Brightness(slot),
            LightValue::Byte(100),
        ));
    }
    msgs.push(UiMsg::EditLight(
        LightField::Speed(slot),
        LightValue::Byte(speed),
    ));
    msgs.push(UiMsg::EditLight(
        LightField::Kind(slot),
        LightValue::Byte(frames.len() as u8),
    ));
    for frame in 0..FRAMES as u8 {
        for zone in Zone::ALL {
            let color = frames
                .get(usize::from(frame))
                .map_or(0, |colors| colors[zone.index()]);
            let color = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
            msgs.push(UiMsg::EditLight(
                LightField::Frame { slot, frame, zone },
                LightValue::Rgb(color),
            ));
        }
    }
}

// Official renderer module 65; convertFrame in C2 module1741 maps RGB0..4 in this order.
const PRESETS: &[(&str, u8, &[[u32; 5]])] = &[
    (
        "Flow",
        17,
        &[
            [0x00FF00, 0xFFFF00, 0x0000FF, 0xFF0000, 0xFF0000],
            [0x0000FF, 0x00FF80, 0xFF0000, 0xFF8000, 0xFFFF00],
            [0x800080, 0x0000FF, 0xFF80FF, 0xFFFF00, 0x00FF00],
            [0xFF0000, 0xFF0000, 0x808000, 0x14FF01, 0x0000FF],
            [0xFF0000, 0x808000, 0x008000, 0x000FFF, 0xFF0080],
        ],
    ),
    (
        "Rainbow",
        10,
        &[
            [0xFF0000; 5],
            [0xFFA500; 5],
            [0xFFFF00; 5],
            [0x00FF00; 5],
            [0x00FFFF; 5],
            [0x0000FF; 5],
            [0xFF00FF; 5],
            [0xFF0000; 5],
        ],
    ),
    (
        "Pulse",
        5,
        &[
            [0x8000FF, 0x8000FF, 0xFF0000, 0xFF00C8, 0xFF0000],
            [0x0080FF, 0x0080FF, 0x000000, 0x0080FF, 0x000000],
        ],
    ),
    (
        "Standoff",
        10,
        &[[0x0040FF, 0xFF0500, 0x00B3FF, 0xFFFFFF, 0xFF0500]],
    ),
    (
        "Alarm",
        18,
        &[[0xFF0000; 5], [0; 5], [0xFF0000; 5], [0; 5], [0; 5], [0; 5]],
    ),
    ("Disable", 10, &[[0; 5]]),
];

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
    let luma =
        0.2126 * f32::from(shown[0]) + 0.7152 * f32::from(shown[1]) + 0.0722 * f32::from(shown[2]);
    let hex_ink = if luma >= 128.0 {
        theme::NIGHT
    } else {
        theme::INK
    };
    let text = RichText::new(hex).font(theme::chakra(18.0)).color(hex_ink);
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

/// Up to 7 saved custom color swatches (matches GameSir Connect `customizeColors`), persisted to
/// `~/.local/share/kontrollerpad/swatches.json`.
fn color_swatches(ui: &mut Ui, current: [u8; 3]) -> Option<[u8; 3]> {
    let loaded_id = "lights.swatches.loaded";
    let list_id = "lights.swatches.list";
    let loaded: bool = local(ui, loaded_id);
    let mut swatches: Vec<[u8; 3]> = if !loaded {
        let mut s = default_swatches_path()
            .map(|p| load_swatches(&p))
            .unwrap_or_default();
        if s.is_empty()
            && let Some(vuex) = default_gamesir_vuex_path().filter(|p| p.is_file())
            && let Ok(imp) = load_gamesir_vuex(&vuex)
        {
            s = imp.swatches;
        }
        set_local(ui, list_id, s.clone());
        set_local(ui, loaded_id, true);
        s
    } else {
        local(ui, list_id)
    };

    ui.add_space(10.0);
    let mut picked = None;
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Swatches")
                .font(theme::plex(13.0))
                .color(theme::DIM),
        );
        let mut remove_idx = None;
        for (i, &rgb) in swatches.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
            let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let border = if rgb == current {
                theme::BRASS
            } else if resp.hovered() {
                theme::INK
            } else {
                theme::SEAM
            };
            ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.5_f32, border),
                egui::StrokeKind::Inside,
            );
            resp.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Button,
                    true,
                    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
                )
            });
            if resp.clicked() {
                picked = Some(rgb);
            }
            if resp.secondary_clicked() {
                remove_idx = Some(i);
            }
            resp.on_hover_text(format!(
                "#{:02X}{:02X}{:02X} (right-click to remove)",
                rgb[0], rgb[1], rgb[2]
            ));
        }
        if let Some(idx) = remove_idx {
            swatches.remove(idx);
            changed = true;
        }
        let can_save = swatches.len() < SWATCH_COUNT && !swatches.contains(&current);
        if ghost_button(ui, "+ Save color", can_save, None).clicked() {
            swatches.push(current);
            changed = true;
        }
    });
    if changed {
        if let Some(path) = default_swatches_path() {
            let _ = save_swatches(&path, &swatches);
        }
        set_local(ui, list_id, swatches);
    }
    picked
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
