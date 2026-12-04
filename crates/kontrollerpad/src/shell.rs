//! Main application shell layout: header, stage + ambient glow + tabs, right inspector, and footer tray.
use std::f32::consts::TAU;

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Mesh, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, epaint::Vertex,
};
use gamesir_hid::SavePhase;
use gamesir_proto::bank::{Bank, Slot, SwitchTarget};
use gamesir_proto::light::LightField;
use gamesir_proto::profile::{
    Analog, Audio, Button, Extend, FieldId, MotionKind, Motor, Stick, Trigger,
};

use crate::model::{AppModel, Page, StagedField, StagedValue, UiMsg};
use crate::pages;
use crate::theme;
use crate::theme::srgb_premultiplied;

const HEADER_HEIGHT: f32 = 60.0;
const FOOTER_HEIGHT: f32 = 64.0;
const INSPECTOR_WIDTH: f32 = 380.0;
const TAB_BAR_HEIGHT: f32 = 66.0;
const SAVE_BUTTON_SIZE: Vec2 = Vec2::new(220.0, 42.0);
const GLOW_RX: f32 = 600.0;
const GLOW_RY: f32 = 420.0;
const GLOW_CUTOFF: f32 = 0.72;
const GLOW_PEAK_ALPHA: f32 = 0.26;
const GLOW_RINGS: usize = 20;
const GLOW_SEGMENTS: usize = 64;
const STAGE_REF_W: f32 = 900.0;
const STAGE_REF_H: f32 = 676.0;
const MAX_TRAY_CHIPS: usize = 4;

/// Draws the complete `kontrollerpad` window shell with default stage and inspector placeholders.
pub fn show(ctx: &egui::Context, model: &AppModel) -> Vec<UiMsg> {
    show_with(ctx, model, default_stage, default_inspector)
}

/// Draws the `kontrollerpad` shell while delegating the stage canvas and inspector body to callers.
pub fn show_with(
    ctx: &egui::Context,
    model: &AppModel,
    draw_stage: impl FnOnce(&mut Ui, &AppModel, &mut Vec<UiMsg>),
    draw_inspector: impl FnOnce(&mut Ui, &AppModel, &mut Vec<UiMsg>),
) -> Vec<UiMsg> {
    let mut msgs = Vec::new();

    track_draw_in(ctx, model.connected());
    show_header(ctx, model, &mut msgs);
    show_banners(ctx, model, &mut msgs);
    show_footer(ctx, model, &mut msgs);
    show_inspector_panel(ctx, model, &mut msgs, draw_inspector);
    show_stage_panel(ctx, model, &mut msgs, draw_stage);
    pages::buttons_modal::show_overlay(ctx, model, &mut msgs);

    msgs
}

/// The tray note after a save: which changes were written, and that nothing else was.
fn saved_note(count: Option<usize>, was_restore: bool) -> String {
    const REST: &str = "Everything else on the controller is as it was.";
    if was_restore {
        return format!("The backup was restored to the controller. {REST}");
    }
    match count {
        Some(1) => format!("Only your 1 change was written. {REST}"),
        Some(n) => format!("Only your {n} changes were written. {REST}"),
        None => format!("Only your changes were written. {REST}"),
    }
}

/// How long the line art takes to draw itself after a controller connects, including the
/// stagger of the last stroke ([`crate::pad_art::DRAW_IN_SECS`] plus its delay).
const DRAW_IN_TOTAL_SECS: f64 = crate::pad_art::DRAW_IN_TOTAL_SECS as f64;

#[derive(Clone, Copy, Default)]
struct DrawIn {
    connected: bool,
    /// `ctx` time of the last connect, while the draw-in runs.
    started: Option<f64>,
}

fn draw_in_id() -> egui::Id {
    egui::Id::new("kontrollerpad_draw_in")
}

/// Starts the draw-in on every connect and ends it once complete.
fn track_draw_in(ctx: &egui::Context, connected: bool) {
    let now = ctx.input(|i| i.time);
    let mut state: DrawIn = ctx.data(|d| d.get_temp(draw_in_id())).unwrap_or_default();
    if connected && !state.connected {
        state.started = Some(now);
    }
    state.connected = connected;
    if state.started.is_some_and(|t| now - t >= DRAW_IN_TOTAL_SECS) || !connected {
        state.started = None;
    }
    if state.started.is_some() {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(draw_in_id(), state));
}

/// Seconds since the controller connected while the line art is still drawing itself;
/// `None` once it is complete.
pub fn draw_in(ctx: &egui::Context) -> Option<f32> {
    let state: DrawIn = ctx.data(|d| d.get_temp(draw_in_id()))?;
    let started = state.started?;
    Some((ctx.input(|i| i.time) - started) as f32)
}

fn show_header(ctx: &egui::Context, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    egui::TopBottomPanel::top("header")
        .exact_height(HEADER_HEIGHT)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(theme::NIGHT)
                .inner_margin(Margin::symmetric(24, 0)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                // Wordmark
                ui.label(
                    RichText::new("Cyclone 2")
                        .font(theme::chakra(26.0))
                        .color(theme::INK),
                );
                ui.add_space(22.0);

                // Connection status dot + label
                paint_connection_dot(ui, model.connected());
                ui.add_space(9.0);
                ui.label(
                    RichText::new(model.connection_label())
                        .font(theme::plex(15.0))
                        .color(theme::DIM),
                );
                if !model.connected()
                    && let Some(err) = model.connect_error()
                {
                    ui.add_space(14.0);
                    // Leave room for the right-aligned profile control.
                    let max_w = (ui.available_width() - 360.0).max(80.0);
                    ui.scope(|ui| {
                        ui.set_max_width(max_w);
                        let label = egui::Label::new(
                            RichText::new(err)
                                .font(theme::plex(14.0))
                                .color(theme::SIGNAL),
                        )
                        .truncate();
                        // The header clips the message; the full text stays reachable here.
                        ui.add(label).on_hover_text(err);
                    });
                }

                // Battery indicator when live KeyState is available
                if let Some(ks) = model.key_state() {
                    ui.add_space(20.0);
                    let charging = ks.charge_state != 0;
                    paint_battery_icon(ui, ks.battery, charging);
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("{}%", ks.battery))
                            .font(theme::chakra_medium(14.0))
                            .color(if charging { theme::OK } else { theme::DIM }),
                    );
                    if charging {
                        ui.add_space(6.0);
                        paint_charging_bolt(ui);
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Charging")
                                .font(theme::plex(13.0))
                                .color(theme::OK),
                        );
                    }
                }

                // Right-aligned profile segmented control
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;

                    let can_switch = model.connected() && !model.is_saving();
                    show_profile_segmented(ui, model.active_bank(), can_switch, msgs);

                    ui.label(
                        RichText::new("Profile")
                            .font(theme::plex(15.0))
                            .color(theme::DIM),
                    );
                });
            });
        });
}

fn show_banners(ctx: &egui::Context, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    if model.active_bank() == Bank::Shift {
        egui::TopBottomPanel::top("shift_banner")
            .exact_height(38.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::DECK)
                    .stroke(Stroke::new(1.0_f32, theme::SEAM))
                    .inner_margin(Margin::symmetric(24, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("Editing Shift layer")
                            .font(theme::plex(14.0))
                            .color(theme::BRASS),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let can_switch = model.connected() && !model.is_saving();
                        let text_color = if can_switch {
                            theme::INK
                        } else {
                            Color32::from_rgba_unmultiplied(
                                theme::DIM.r(),
                                theme::DIM.g(),
                                theme::DIM.b(),
                                140,
                            )
                        };
                        let btn = egui::Button::new(
                            RichText::new("Back to last")
                                .font(theme::plex(14.0))
                                .color(text_color),
                        )
                        .fill(theme::CAP)
                        .stroke(Stroke::new(1.0_f32, theme::SEAM))
                        .corner_radius(CornerRadius::same(6));
                        if ui.add_enabled(can_switch, btn).clicked() && can_switch {
                            msgs.push(UiMsg::BackToLast);
                        }
                    });
                });
            });
    }

    if !model.holders().is_empty() {
        egui::TopBottomPanel::top("holders_banner")
            .exact_height(34.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::CAP)
                    .stroke(Stroke::new(1.0_f32, theme::SEAM))
                    .inner_margin(Margin::symmetric(24, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let names: Vec<&str> = model
                        .holders()
                        .iter()
                        .map(|(_, name)| name.as_str())
                        .collect();
                    let text = format!(
                        "Another app is also using the controller ({})",
                        names.join(", ")
                    );
                    ui.label(
                        RichText::new(text)
                            .font(theme::plex(13.5))
                            .color(theme::BRASS),
                    );
                });
            });
    }
}

fn show_footer(ctx: &egui::Context, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    let staged_count = model.staged_count_for_save();
    let elsewhere_total: usize = model.staged_elsewhere().iter().map(|(_, c)| *c).sum();
    let has_changes = staged_count > 0 || elsewhere_total > 0;
    let is_saving = model.is_saving();
    let is_saved = matches!(model.save_phase(), Some((_, SavePhase::Saved)));

    egui::TopBottomPanel::bottom("footer")
        .exact_height(FOOTER_HEIGHT)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(theme::NIGHT)
                .inner_margin(Margin::symmetric(24, 0)),
        )
        .show(ctx, |ui| {
            // Paint crisp 1px top border matching `footer { border-top: 1px solid var(--seam); }`.
            let top_y = ui.max_rect().top();
            ui.painter().line_segment(
                [
                    Pos2::new(ui.max_rect().left() - 24.0, top_y),
                    Pos2::new(ui.max_rect().right() + 24.0, top_y),
                ],
                Stroke::new(1.0_f32, theme::SEAM),
            );

            let full = ui.max_rect();
            let revert_w = ghost_button_size(ui, "Revert").x;
            let actions_w = SAVE_BUTTON_SIZE.x + 10.0 + revert_w;
            let actions_left = (full.right() - actions_w).max(full.left());
            let actions_rect = Rect::from_min_max(Pos2::new(actions_left, full.top()), full.max);
            let left_right = (actions_left - 16.0).max(full.left());
            let left_rect = Rect::from_min_max(full.min, Pos2::new(left_right, full.bottom()));

            ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                ui.set_clip_rect(left_rect);
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;

                    // Staged change count, naming the banks the edits sit on.
                    let (count_text, count_color) = if has_changes {
                        (model.staged_summary(), theme::SIGNAL)
                    } else if is_saved {
                        ("Saved".to_owned(), theme::OK)
                    } else {
                        ("No unsaved changes".to_owned(), theme::DIM)
                    };

                    ui.label(
                        RichText::new(count_text)
                            .font(theme::chakra(16.0))
                            .color(count_color),
                    );

                    // Middle area: constrained strictly to `left_rect` so actions are never crowded.
                    if let Some(err) = model.save_error() {
                        const STAGED_NOTICE: &str = "Your changes are still staged.";
                        let notice_font = theme::plex(14.0);
                        let notice_w = ui.fonts(|f| {
                            f.layout_no_wrap(
                                STAGED_NOTICE.to_owned(),
                                notice_font.clone(),
                                theme::DIM,
                            )
                            .size()
                            .x
                        });
                        let err_font = theme::plex(14.0);
                        let err_natural_w = ui.fonts(|f| {
                            f.layout_no_wrap(err.to_owned(), err_font.clone(), theme::SIGNAL)
                                .size()
                                .x
                        });
                        let err_max_w = (ui.available_width() - notice_w - 14.0).max(40.0);
                        let err_w = err_natural_w.min(err_max_w);
                        ui.add_sized(
                            Vec2::new(err_w, ui.available_height()),
                            egui::Label::new(
                                RichText::new(err).font(err_font).color(theme::SIGNAL),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(STAGED_NOTICE)
                                    .font(notice_font)
                                    .color(theme::DIM),
                            )
                            .truncate(),
                        );
                    } else if staged_count == 0 && elsewhere_total == 0 && is_saved {
                        ui.add(
                            egui::Label::new(
                                RichText::new(saved_note(
                                    model.last_saved_count(),
                                    model.last_save_was_restore(),
                                ))
                                .font(theme::plex(14.0))
                                .color(theme::DIM),
                            )
                            .truncate(),
                        );
                    } else if staged_count > 0 {
                        let active = model.active_bank();
                        let active_staged: Vec<_> = model
                            .staged()
                            .iter()
                            .filter(|(sf, _)| match sf {
                                StagedField::Profile(b, _) => *b == active,
                                StagedField::Light(_) => true,
                            })
                            .collect();
                        let more_reserve = 70.0_f32;
                        let mut shown = 0usize;
                        for (idx, (sf, sv)) in active_staged.iter().take(MAX_TRAY_CHIPS).enumerate()
                        {
                            let chip_w = staged_chip_width(ui, sf, sv);
                            let remaining_after = active_staged.len().saturating_sub(idx + 1);
                            let needed = if remaining_after > 0 {
                                chip_w + 12.0 + more_reserve
                            } else {
                                chip_w
                            };
                            if needed > ui.available_width() {
                                break;
                            }
                            staged_chip(ui, sf, sv);
                            shown += 1;
                        }
                        if active_staged.len() > shown {
                            let extra = active_staged.len() - shown;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("+{extra} more"))
                                        .font(theme::plex(13.5))
                                        .color(theme::DIM),
                                )
                                .truncate(),
                            );
                        }
                    }
                });
            });

            // Right actions: Revert + primary Save button, reserved unconditionally.
            ui.scope_builder(egui::UiBuilder::new().max_rect(actions_rect), |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;

                    // Save is offered only when every bank it would write has a freshly
                    // loaded image; otherwise the save would be based on a stale image.
                    let can_save = model.save_ready() && model.connected() && !is_saving;
                    if save_action_button(ui, model, can_save).clicked() && can_save {
                        msgs.push(UiMsg::Save);
                    }

                    // Revert only touches the staged edits, but it is meaningless without a
                    // controller: the staged edits would have to be re-entered anyway.
                    let can_revert = has_changes && model.connected() && !is_saving;
                    if ghost_button(ui, "Revert", can_revert).clicked() && can_revert {
                        msgs.push(UiMsg::Revert);
                    }
                });
            });
        });
}

fn show_inspector_panel(
    ctx: &egui::Context,
    model: &AppModel,
    msgs: &mut Vec<UiMsg>,
    draw_inspector: impl FnOnce(&mut Ui, &AppModel, &mut Vec<UiMsg>),
) {
    egui::SidePanel::right("inspector")
        .exact_width(INSPECTOR_WIDTH)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(theme::NIGHT).inner_margin(Margin::ZERO))
        .show(ctx, |ui| {
            let full = ui.max_rect();
            ui.painter().rect_filled(
                full,
                CornerRadius {
                    nw: 14,
                    ne: 0,
                    sw: 0,
                    se: 0,
                },
                theme::DECK,
            );
            let inner = full.shrink(26.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                // Nothing can be written while disconnected, so nothing can be edited either.
                ui.add_enabled_ui(model.connected(), |ui| draw_inspector(ui, model, msgs));
            });
        });
}

fn show_stage_panel(
    ctx: &egui::Context,
    model: &AppModel,
    msgs: &mut Vec<UiMsg>,
    draw_stage: impl FnOnce(&mut Ui, &AppModel, &mut Vec<UiMsg>),
) {
    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::NIGHT).inner_margin(Margin::ZERO))
        .show(ctx, |ui| {
            let stage_rect = ui.max_rect();

            if model.connected() && draw_in(ctx).is_none() {
                paint_ambient_glow(ui, stage_rect, model.light_rgb());
            }

            let canvas_height = (stage_rect.height() - TAB_BAR_HEIGHT).max(0.0);
            let canvas_rect =
                Rect::from_min_size(stage_rect.min, Vec2::new(stage_rect.width(), canvas_height));
            let tabs_rect = Rect::from_min_max(
                Pos2::new(stage_rect.left(), canvas_rect.bottom()),
                stage_rect.max,
            );

            ui.scope_builder(egui::UiBuilder::new().max_rect(canvas_rect), |ui| {
                ui.add_enabled_ui(model.connected(), |ui| draw_stage(ui, model, msgs));
            });

            ui.scope_builder(egui::UiBuilder::new().max_rect(tabs_rect), |ui| {
                show_page_tabs(ui, model.current_page(), msgs);
            });
        });
}

fn show_page_tabs(ui: &mut Ui, active_page: Page, msgs: &mut Vec<UiMsg>) {
    let tab_labels: [(Page, &str); 9] = [
        (Page::Buttons, page_label(Page::Buttons)),
        (Page::Sticks, page_label(Page::Sticks)),
        (Page::Triggers, page_label(Page::Triggers)),
        (Page::Vibration, page_label(Page::Vibration)),
        (Page::Lights, page_label(Page::Lights)),
        (Page::Motion, page_label(Page::Motion)),
        (Page::Audio, page_label(Page::Audio)),
        (Page::Test, page_label(Page::Test)),
        (Page::Settings, page_label(Page::Settings)),
    ];

    let font = theme::plex(15.0);
    let widths: Vec<f32> = tab_labels
        .iter()
        .map(|(_, label)| {
            ui.fonts(|f| {
                f.layout_no_wrap((*label).to_owned(), font.clone(), theme::INK)
                    .size()
                    .x
            })
        })
        .collect();
    let rect = ui.max_rect();
    let labels_width: f32 = widths.iter().sum();
    let gap_count = tab_labels.len().saturating_sub(1) as f32;
    let avail_width = (rect.width() - 32.0).max(0.0);
    let gap = if gap_count > 0.0 {
        ((avail_width - labels_width) / gap_count).clamp(8.0, 28.0)
    } else {
        0.0
    };
    let total_width = labels_width + gap * gap_count;
    let start_x = rect.left() + ((rect.width() - total_width) * 0.5).max(8.0);
    let tab_height = 34.0;
    let top_y = rect.center().y - tab_height * 0.5;

    let mut x = start_x;
    for ((page, label), width) in tab_labels.into_iter().zip(widths) {
        let tab_rect = Rect::from_min_size(Pos2::new(x, top_y), Vec2::new(width, tab_height));
        let response = ui.allocate_rect(tab_rect, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));

        let is_active = page == active_page;
        let text_color = if is_active || response.hovered() {
            theme::INK
        } else {
            theme::DIM
        };

        let painter = ui.painter();
        painter.text(
            tab_rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            font.clone(),
            text_color,
        );

        if is_active {
            let underline = Rect::from_min_max(
                Pos2::new(tab_rect.left(), tab_rect.bottom() - 2.0),
                Pos2::new(tab_rect.right(), tab_rect.bottom()),
            );
            painter.rect_filled(underline, CornerRadius::same(1), theme::BRASS);
        }

        if response.clicked() {
            msgs.push(UiMsg::SelectPage(page));
        }

        x += width + gap;
    }
}

/// Paints a smooth radial gradient mesh (`600×420` at `50%`/`38%` of `stage_rect`,
/// peak alpha 26% fading to transparent at 72% radius) in the controller's grip-light colour.
pub fn paint_ambient_glow(ui: &Ui, stage_rect: Rect, rgb: [u8; 3]) {
    if rgb == [0, 0, 0] || stage_rect.width() <= 1.0 || stage_rect.height() <= 1.0 {
        return;
    }

    let center = Pos2::new(
        stage_rect.left() + stage_rect.width() * 0.50,
        stage_rect.top() + stage_rect.height() * 0.38,
    );
    let scale = (stage_rect.width() / STAGE_REF_W)
        .min(stage_rect.height() / STAGE_REF_H)
        .min(1.0);
    let max_rx = GLOW_RX * GLOW_CUTOFF * scale;
    let max_ry = GLOW_RY * GLOW_CUTOFF * scale;

    let mut mesh = Mesh::default();
    let center_color = srgb_premultiplied(rgb, GLOW_PEAK_ALPHA);
    mesh.vertices.push(Vertex {
        pos: center,
        uv: egui::epaint::WHITE_UV,
        color: center_color,
    });

    for ring in 1..=GLOW_RINGS {
        let t = ring as f32 / GLOW_RINGS as f32;
        let rx = max_rx * t;
        let ry = max_ry * t;
        // Smooth radial falloff matching CSS sRGB `radial-gradient` fading to 0 at 72%.
        let falloff = (1.0 - t).powf(1.25);
        let alpha = GLOW_PEAK_ALPHA * falloff;
        let color = if alpha <= 0.001 {
            Color32::TRANSPARENT
        } else {
            srgb_premultiplied(rgb, alpha)
        };

        for seg in 0..GLOW_SEGMENTS {
            let angle = (seg as f32 / GLOW_SEGMENTS as f32) * TAU;
            let pos = Pos2::new(center.x + angle.cos() * rx, center.y + angle.sin() * ry);
            mesh.vertices.push(Vertex {
                pos,
                uv: egui::epaint::WHITE_UV,
                color,
            });
        }
    }

    // Inner fan connecting center vertex (0) to ring 1 (1..=GLOW_SEGMENTS).
    for seg in 0..GLOW_SEGMENTS {
        let next = (seg + 1) % GLOW_SEGMENTS;
        mesh.indices.push(0);
        mesh.indices.push((1 + seg) as u32);
        mesh.indices.push((1 + next) as u32);
    }

    // Quad strips between concentric rings.
    for ring in 1..GLOW_RINGS {
        let inner_base = 1 + (ring - 1) * GLOW_SEGMENTS;
        let outer_base = 1 + ring * GLOW_SEGMENTS;
        for seg in 0..GLOW_SEGMENTS {
            let next = (seg + 1) % GLOW_SEGMENTS;
            let i0 = (inner_base + seg) as u32;
            let i1 = (inner_base + next) as u32;
            let o0 = (outer_base + seg) as u32;
            let o1 = (outer_base + next) as u32;
            mesh.indices.extend_from_slice(&[i0, o0, o1, i0, o1, i1]);
        }
    }

    ui.painter()
        .with_clip_rect(stage_rect)
        .add(Shape::mesh(mesh));
}

fn show_profile_segmented(ui: &mut Ui, active_bank: Bank, enabled: bool, msgs: &mut Vec<UiMsg>) {
    let font = theme::plex(15.0);
    let items: [(&str, SwitchTarget); 5] = [
        ("1", SwitchTarget::Profile(Slot::new(1).expect("slot 1"))),
        ("2", SwitchTarget::Profile(Slot::new(2).expect("slot 2"))),
        ("3", SwitchTarget::Profile(Slot::new(3).expect("slot 3"))),
        ("4", SwitchTarget::Profile(Slot::new(4).expect("slot 4"))),
        ("Shift", SwitchTarget::Shift),
    ];

    let widths: [f32; 5] = items.map(|(label, _)| {
        let text_w = ui.fonts(|f| {
            f.layout_no_wrap(label.to_owned(), font.clone(), theme::INK)
                .size()
                .x
        });
        text_w + 28.0
    });

    const PAD: f32 = 3.0;
    const GAP: f32 = 2.0;
    const BTN_HEIGHT: f32 = 30.0;
    let total_w = widths.iter().sum::<f32>() + GAP * 4.0 + PAD * 2.0;
    let total_h = BTN_HEIGHT + PAD * 2.0;

    let (seg_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
    ui.painter()
        .rect_filled(seg_rect, CornerRadius::same(9), theme::DECK);

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut x = seg_rect.left() + PAD;
    let y = seg_rect.top() + PAD;
    for ((label, target), w) in items.into_iter().zip(widths) {
        let btn_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, BTN_HEIGHT));
        let response = ui.interact(btn_rect, ui.id().with(("profile_seg", label)), sense);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));

        let active = active_bank == target.bank();
        let fill = if active {
            theme::SEAM
        } else if enabled && response.hovered() {
            theme::CAP
        } else {
            Color32::TRANSPARENT
        };
        let text_color = if !enabled {
            if active {
                theme::DIM
            } else {
                Color32::from_rgba_unmultiplied(theme::DIM.r(), theme::DIM.g(), theme::DIM.b(), 140)
            }
        } else if active || response.hovered() {
            theme::INK
        } else {
            theme::DIM
        };

        let painter = ui.painter();
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(btn_rect, CornerRadius::same(6), fill);
        }
        painter.text(
            btn_rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            font.clone(),
            text_color,
        );

        if enabled && response.clicked() {
            msgs.push(UiMsg::SwitchProfile(target));
        }
        x += w + GAP;
    }
}

fn ghost_button_size(ui: &Ui, label: &str) -> Vec2 {
    let font = theme::plex(15.0);
    let galley = ui.fonts(|f| f.layout_no_wrap(label.to_owned(), font, theme::DIM));
    galley.size() + Vec2::new(36.0, 20.0)
}

fn ghost_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let font = theme::plex(15.0);
    let desired = ghost_button_size(ui, label);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(desired, sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));

    let text_color = if !enabled {
        Color32::from_rgba_unmultiplied(theme::DIM.r(), theme::DIM.g(), theme::DIM.b(), 140)
    } else if response.hovered() {
        theme::INK
    } else {
        theme::DIM
    };

    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(9), theme::DECK);
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        text_color,
    );
    response
}

fn save_action_button(ui: &mut Ui, model: &AppModel, enabled: bool) -> egui::Response {
    let label = model.save_label();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(SAVE_BUTTON_SIZE, sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label.as_str()));

    let (base_fill, progress) = match model.save_phase().map(|(_, phase)| phase) {
        Some(SavePhase::BackingUp) => (theme::BRASS, Some(0.12)),
        Some(SavePhase::Writing(p)) => (theme::BRASS, Some(p.clamp(0.0, 1.0))),
        Some(SavePhase::Checking) => (theme::BRASS, Some(1.0)),
        Some(SavePhase::Saved) => (theme::OK, None),
        Some(SavePhase::Failed(_)) => (theme::SIGNAL, None),
        None => (
            if enabled {
                theme::BRASS
            } else {
                theme::BRASS_MUTED
            },
            None,
        ),
    };

    let painter = ui.painter();
    let radius = CornerRadius::same(9);
    painter.rect_filled(rect, radius, base_fill);

    if let Some(frac) = progress {
        let bar_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width() * frac, rect.height()));
        painter
            .with_clip_rect(bar_rect)
            .rect_filled(rect, radius, theme::BRASS_PROGRESS);
    }

    if enabled && response.hovered() {
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, theme::INK),
            StrokeKind::Inside,
        );
    }

    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        &label,
        theme::chakra(16.0),
        theme::NIGHT,
    );
    response
}

fn paint_connection_dot(ui: &mut Ui, connected: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    let center = rect.center();
    let painter = ui.painter();
    if connected {
        painter.circle_filled(
            center,
            7.0,
            Color32::from_rgba_unmultiplied(theme::OK.r(), theme::OK.g(), theme::OK.b(), 58),
        );
        painter.circle_filled(center, 4.5, theme::OK);
    } else {
        painter.circle_filled(center, 4.5, theme::SEAM);
    }
}

fn paint_battery_icon(ui: &mut Ui, percent: u8, charging: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(22.0, 12.0), Sense::hover());
    let painter = ui.painter();
    let body = Rect::from_min_max(
        Pos2::new(rect.left(), rect.top() + 1.0),
        Pos2::new(rect.right() - 3.0, rect.bottom() - 1.0),
    );
    let cap = Rect::from_min_max(
        Pos2::new(body.right() + 1.0, rect.center().y - 2.5),
        Pos2::new(rect.right(), rect.center().y + 2.5),
    );
    let stroke_color = if charging { theme::OK } else { theme::DIM };
    painter.rect_stroke(
        body,
        CornerRadius::same(2),
        Stroke::new(1.2_f32, stroke_color),
        StrokeKind::Inside,
    );
    painter.rect_filled(cap, CornerRadius::same(1), stroke_color);

    let inner = body.shrink(2.0);
    let fill_frac = f32::from(percent.min(100)) / 100.0;
    if fill_frac > 0.0 {
        let fill_rect = Rect::from_min_size(
            inner.min,
            Vec2::new(inner.width() * fill_frac, inner.height()),
        );
        let fill_color = if charging {
            theme::OK
        } else if percent <= 15 {
            theme::SIGNAL
        } else {
            theme::DIM
        };
        painter.rect_filled(fill_rect, CornerRadius::same(1), fill_color);
    }
}

fn paint_charging_bolt(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(9.0, 13.0), Sense::hover());
    let p = |x: f32, y: f32| {
        Pos2::new(
            rect.left() + x * rect.width(),
            rect.top() + y * rect.height(),
        )
    };
    let upper = vec![p(0.64, 0.0), p(0.10, 0.56), p(0.56, 0.56)];
    let lower = vec![p(0.36, 1.0), p(0.90, 0.44), p(0.44, 0.44)];
    let painter = ui.painter();
    painter.add(Shape::convex_polygon(upper, theme::OK, Stroke::NONE));
    painter.add(Shape::convex_polygon(lower, theme::OK, Stroke::NONE));
}

fn staged_chip_width(ui: &Ui, field: &StagedField, value: &StagedValue) -> f32 {
    let (k, v) = describe_staged(field, value);
    let font = theme::plex(14.0);
    let kw = ui.fonts(|f| f.layout_no_wrap(k, font.clone(), theme::DIM).size().x);
    let vw = if v.is_empty() {
        0.0
    } else {
        6.0 + ui.fonts(|f| f.layout_no_wrap(v, font, theme::INK).size().x)
    };
    kw + vw + 24.0
}

fn staged_chip(ui: &mut Ui, field: &StagedField, value: &StagedValue) {
    let (k, v) = describe_staged(field, value);
    Frame::new()
        .fill(theme::DECK)
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(12, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(k).font(theme::plex(14.0)).color(theme::DIM));
                if !v.is_empty() {
                    ui.label(RichText::new(v).font(theme::plex(14.0)).color(theme::INK));
                }
            });
        });
}

fn describe_staged(field: &StagedField, value: &StagedValue) -> (String, String) {
    match (field, value) {
        (
            StagedField::Profile(_, FieldId::Name),
            StagedValue::Profile(gamesir_proto::profile::Value::Name(n)),
        ) => ("Name".to_owned(), n.clone()),
        (StagedField::Profile(_, FieldId::KeyMap(btn)), _) => {
            (button_label(*btn).to_owned(), "remapped".to_owned())
        }
        (
            StagedField::Profile(_, FieldId::KeyTurbo(btn)),
            StagedValue::Profile(gamesir_proto::profile::Value::Turbo(hz)),
        ) => (
            format!("{} turbo", button_label(*btn)),
            if *hz == 0 {
                "off".to_owned()
            } else {
                format!("{hz} Hz")
            },
        ),
        (
            StagedField::Profile(_, FieldId::KeyToggle(btn)),
            StagedValue::Profile(gamesir_proto::profile::Value::Bool(on)),
        ) => (
            format!("{} toggle", button_label(*btn)),
            if *on { "on" } else { "off" }.to_owned(),
        ),
        (StagedField::Profile(_, FieldId::Macro(paddle)), _) => {
            (format!("{paddle:?} macro"), "edited".to_owned())
        }
        (
            StagedField::Profile(_, FieldId::Deadzone(analog)),
            StagedValue::Profile(gamesir_proto::profile::Value::Deadzone(dz)),
        ) => (
            format!("{} deadzone", analog_label(*analog)),
            format!("{}%", dz.begin),
        ),
        (StagedField::Profile(_, FieldId::Curve(analog)), _) => (
            format!("{} curve", analog_label(*analog)),
            "edited".to_owned(),
        ),
        (
            StagedField::Profile(_, FieldId::StickRaw(stick)),
            StagedValue::Profile(gamesir_proto::profile::Value::Bool(on)),
        ) => (
            format!("{} raw", stick_label(*stick)),
            if *on { "on" } else { "off" }.to_owned(),
        ),
        (StagedField::Profile(_, FieldId::StickOutput(stick)), _) => (
            format!("{} output", stick_label(*stick)),
            "edited".to_owned(),
        ),
        (
            StagedField::Profile(_, FieldId::HairTrigger(trigger)),
            StagedValue::Profile(gamesir_proto::profile::Value::HairTrigger(ht)),
        ) => (
            format!("{} hair trigger", trigger_label(*trigger)),
            if ht.enabled { "on" } else { "off" }.to_owned(),
        ),
        (
            StagedField::Profile(_, FieldId::Motor(motor)),
            StagedValue::Profile(gamesir_proto::profile::Value::Motor(v)),
        ) => (format!("{} motor", motor_label(*motor)), format!("{v}%")),
        (StagedField::Profile(_, FieldId::Audio(audio)), _) => {
            (audio_label(*audio).to_owned(), "edited".to_owned())
        }
        (StagedField::Profile(_, FieldId::Extend(ext)), _) => {
            (extend_label(*ext).to_owned(), "edited".to_owned())
        }
        (
            StagedField::Profile(
                _,
                FieldId::MotionOutput(kind)
                | FieldId::MotionActivation(kind)
                | FieldId::MotionKey(kind)
                | FieldId::MotionOrientation(kind),
            ),
            _,
        ) => (
            format!("Motion {}", motion_label(*kind)),
            "edited".to_owned(),
        ),
        (StagedField::Light(lf), _) => (light_field_label(*lf).to_owned(), "edited".to_owned()),
        _ => ("Setting".to_owned(), "edited".to_owned()),
    }
}

fn default_stage(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    msgs.extend(pages::stage(ui, model));
}

fn default_inspector(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    msgs.extend(match model.current_page() {
        Page::Buttons => pages::buttons::show(ui, model),
        Page::Sticks => pages::sticks::show(ui, model),
        Page::Triggers => pages::triggers::show(ui, model),
        Page::Vibration => pages::vibration::show(ui, model),
        Page::Lights => pages::lights::show(ui, model),
        Page::Motion => pages::motion::show(ui, model),
        Page::Audio => pages::audio::show(ui, model),
        Page::Test => pages::test::show(ui, model),
        Page::Settings => pages::settings::show(ui, model),
    });
}

/// Sentence-case tab and heading label for a [`Page`].
pub fn page_label(page: Page) -> &'static str {
    match page {
        Page::Buttons => "Buttons",
        Page::Sticks => "Sticks",
        Page::Triggers => "Triggers",
        Page::Vibration => "Vibration",
        Page::Lights => "Lights",
        Page::Motion => "Motion",
        Page::Audio => "Audio",
        Page::Test => "Test",
        Page::Settings => "Settings",
    }
}

fn button_label(button: Button) -> &'static str {
    match button {
        Button::Up => "Up",
        Button::Down => "Down",
        Button::Left => "Left",
        Button::Right => "Right",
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
        Button::Select => "Select",
        Button::Start => "Start",
        Button::Capture => "Capture",
        Button::L4 => "L4",
        Button::R4 => "R4",
    }
}

fn stick_label(stick: Stick) -> &'static str {
    match stick {
        Stick::Left => "Left stick",
        Stick::Right => "Right stick",
    }
}

fn trigger_label(trigger: Trigger) -> &'static str {
    match trigger {
        Trigger::Left => "Left trigger",
        Trigger::Right => "Right trigger",
    }
}

fn motion_label(kind: MotionKind) -> &'static str {
    match kind {
        MotionKind::Aim => "aim",
        MotionKind::Tilt => "tilt",
    }
}

fn analog_label(analog: Analog) -> &'static str {
    match analog {
        Analog::Stick(s) => stick_label(s),
        Analog::Trigger(t) => trigger_label(t),
        Analog::Motion(m) => match m {
            MotionKind::Aim => "Motion aim",
            MotionKind::Tilt => "Motion tilt",
        },
    }
}

fn motor_label(motor: Motor) -> &'static str {
    match motor {
        Motor::Left => "Left",
        Motor::Right => "Right",
        Motor::LeftTrigger => "Left trigger",
        Motor::RightTrigger => "Right trigger",
    }
}

fn audio_label(audio: Audio) -> &'static str {
    match audio {
        Audio::Enable => "Profile audio",
        Audio::MicMute => "Microphone mute",
        Audio::Volume => "Headset volume",
        Audio::MicSensitivity => "Microphone sensitivity",
        Audio::Mixer => "Audio mixer",
    }
}

fn extend_label(ext: Extend) -> &'static str {
    match ext {
        Extend::XinputAbxySwap => "XInput ABXY layout",
        Extend::SwitchAbxySwap => "Switch ABXY layout",
        Extend::DpadDiagonalLock => "D-pad diagonal lock",
        Extend::ShiftEnable => "Shift layer",
        Extend::ShiftValue => "Shift button",
        Extend::ReportRate => "Report rate",
    }
}

fn light_field_label(field: LightField) -> &'static str {
    match field {
        LightField::ActiveSlot => "Light slot",
        LightField::Kind(_) => "Light mode",
        LightField::EffectCount(_) => "Light frames",
        LightField::Speed(_) => "Light speed",
        LightField::Brightness(_) => "Brightness",
        LightField::Frame { .. } => "Lights",
        LightField::AudioReactive => "Audio reactive lights",
        LightField::UserEffectIndex => "Light preset",
        LightField::ProfileLed => "Profile LED",
        LightField::RaiseWakeUp => "Raise to wake",
        LightField::StandbyTime => "Standby time",
    }
}
