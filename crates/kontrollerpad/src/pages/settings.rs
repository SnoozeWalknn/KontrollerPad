//! Settings page: profile name, layout options, report rate, firmware, presets, resets,
//! backups, and the holder warning.

use std::path::{Path, PathBuf};

use egui::{
    Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType,
};
use gamesir_hid::bank_from_backup_path;
use gamesir_proto::bank::Bank;
use gamesir_proto::light::{LightField, LightValue};
use gamesir_proto::profile::{Extend, FieldId, Value};

use super::{ghost_button, heading, local, para, section_label, segmented, set_local, switch};
use crate::model::{AppModel, ResetScope, UiMsg, bank_label};
use crate::profiles::{
    PresetKind, SavedPreset, copy_gamesir_profiles_to_dir, default_gamesir_vuex_path,
    default_profiles_dir, delete_preset, export_light_with, export_profile_with, list_presets,
    parse_light_json, parse_profile_json, save_preset_json,
};
use crate::theme;

/// `reportRate` gears of the C2 `MainInfo` (renderer module 1700 `reportRateList`).
const RATES: [(&str, u8); 3] = [("250 Hz", 0), ("500 Hz", 1), ("1000 Hz", 2)];
/// How often the backups and presets lists are re-read from disk, in seconds.
const RESCAN_SECS: f64 = 2.0;
/// The official profile-name limit (`ProfileNameLength`, 32 bytes).
const NAME_LIMIT: usize = 32;
/// The only `shiftValue` the official app writes besides off (renderer module 1726: the left
/// stick and the D-pad swap), and the value its `swapLS2DPad` check compares against.
const SHIFT_SWAP: u8 = 1;

/// One backup session directory: its unix timestamp and the bank files in it.
#[derive(Clone, Default)]
struct Session {
    stamp: Option<u64>,
    files: Vec<(Bank, PathBuf)>,
}

/// The inspector for the Settings page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            heading(ui, "Settings");
            para(ui, "Profile, layout, presets and backups.");
            if let Some(err) = model.connect_error() {
                ui.add_space(12.0);
                ui.label(
                    RichText::new(err)
                        .font(theme::plex(15.0))
                        .color(theme::SIGNAL),
                );
            }
            for (_, name) in model.holders() {
                ui.add_space(12.0);
                ui.label(
                    RichText::new(format!(
                        "{name} is also using the controller. Close it before saving lights."
                    ))
                    .font(theme::plex(15.0))
                    .color(theme::SIGNAL),
                );
            }
            profile(ui, model, &mut msgs);
            layout(ui, model, &mut msgs);
            firmware(ui, model);
            presets(ui, model, &mut msgs);
            resets(ui, model, &mut msgs);
            backups(ui, model, &mut msgs);
        });
    msgs
}

/// A full-width row of equal-width, cleanly framed action buttons (never wraps raggedly).
fn uniform_row(
    ui: &mut Ui,
    id: &str,
    items: &[(&str, bool)],
    accent_idx: Option<usize>,
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    const GAP: f32 = 8.0;
    const H: f32 = 36.0;
    let width = ui.available_width();
    let cols = items.len();
    let cell_w = ((width - GAP * (cols - 1) as f32) / cols as f32).max(24.0);
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, H), Sense::hover());
    let mut clicked = None;
    for (i, &(label, enabled)) in items.iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(row.left() + i as f32 * (cell_w + GAP), row.top()),
            Vec2::new(cell_w, H),
        );
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(cell, ui.id().with((id, i)), sense);
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
        let accent = accent_idx == Some(i);
        let border = if accent {
            theme::SIGNAL
        } else if enabled && resp.hovered() {
            theme::DIM
        } else {
            theme::SEAM
        };
        let fill = if enabled && resp.hovered() {
            theme::CAP
        } else {
            Color32::TRANSPARENT
        };
        let ink = if !enabled {
            theme::DIM
        } else if accent {
            theme::SIGNAL
        } else {
            theme::INK
        };
        let p = ui.painter();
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
            theme::plex(14.0),
            ink,
        );
        if enabled && resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// The profile's own name (`ProfileName`, the first 32 bytes of the profile image) and quick
/// slot-copy row.
fn profile(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    let Some(Value::Name(current)) = model.effective_value(bank, FieldId::Name) else {
        return;
    };
    section_label(ui, "Profile");
    let mut text = current;
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id_salt(("profile.name", bank))
            .char_limit(NAME_LIMIT)
            .hint_text("Profile name")
            .margin(egui::Margin::symmetric(10, 8))
            .desired_width(f32::INFINITY),
    );
    if response.changed() {
        let mut end = text.len().min(NAME_LIMIT);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        msgs.push(UiMsg::Edit(FieldId::Name, Value::Name(text)));
    }

    // Compact 1-row "Copy from" bar (always 4 equal-width buttons: the other 4 slots).
    let sources: Vec<Bank> = [1_u8, 2, 3, 4, 5]
        .into_iter()
        .filter_map(Bank::from_id)
        .filter(|&b| b != bank)
        .collect();
    if !sources.is_empty() {
        ui.add_space(10.0);
        ui.label(
            RichText::new(format!("Copy another slot into {}", bank_label(bank)))
                .font(theme::plex(13.0))
                .color(theme::DIM),
        );
        ui.add_space(6.0);
        let labels: Vec<String> = sources
            .iter()
            .map(|&b| match b {
                Bank::Profile(s) => format!("P{}", s.get()),
                Bank::Shift => "Shift".to_owned(),
                Bank::Light => "Light".to_owned(),
            })
            .collect();
        let items: Vec<(&str, bool)> = sources
            .iter()
            .zip(labels.iter())
            .map(|(&s, l)| (l.as_str(), model.connected() && model.profile(s).is_some()))
            .collect();
        if let Some(i) = uniform_row(ui, "settings.copy_slot", &items, None) {
            let source = sources[i];
            msgs.push(UiMsg::CopyProfileFrom(source));
            set_local(
                ui,
                "settings.profiles.status",
                format!(
                    "Staged {} into {}. Click Save to write.",
                    bank_label(source),
                    bank_label(bank)
                ),
            );
        }
    }
}

fn layout(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    section_label(ui, "Layout");
    let bank = model.active_bank();
    let flags = [
        (Extend::DpadDiagonalLock, "Lock D-pad diagonals"),
        (Extend::XinputAbxySwap, "Swap A/B and X/Y in XInput mode"),
        (Extend::SwitchAbxySwap, "Swap A/B and X/Y in Switch mode"),
    ];
    for (flag, name) in flags {
        let field = FieldId::Extend(flag);
        if let Some(Value::Bool(on)) = model.effective_value(bank, field)
            && switch(ui, name, on)
        {
            msgs.push(UiMsg::Edit(field, Value::Bool(!on)));
        }
    }
    shift(ui, model, msgs);
    section_label(ui, "Report rate");
    let field = FieldId::Extend(Extend::ReportRate);
    if let Some(Value::Byte(rate)) = model.effective_value(bank, field) {
        let names: Vec<&str> = RATES.iter().map(|(n, _)| *n).collect();
        let at = RATES.iter().position(|(_, v)| *v == rate);
        if let Some(i) = segmented(ui, "settings.rate", &names, at) {
            msgs.push(UiMsg::Edit(field, Value::Byte(RATES[i].1)));
        }
    }
}

/// The Shift feature of the C2 `MainInfo`: `shiftEnable` is a flag, `shiftValue` the byte the
/// official app pairs it with. The official app only ever writes the pair together, and treats
/// the feature as on when the flag is set and the value is `1` (renderer module 1726,
/// `swapLS2DPad = shiftEnable && 1 == shiftValue`).
fn shift(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    let enable = match model.effective_value(bank, FieldId::Extend(Extend::ShiftEnable)) {
        Some(Value::Bool(on)) => on,
        _ => false,
    };
    let value = match model.effective_value(bank, FieldId::Extend(Extend::ShiftValue)) {
        Some(Value::Byte(v)) => v,
        _ => 0,
    };
    let on = enable && value == SHIFT_SWAP;
    if switch(ui, "Swap left stick and D-pad", on) {
        stage_shift(msgs, !on);
    }
    para(
        ui,
        "Active while holding a button mapped to Shift on the Buttons page.",
    );
}

/// Stages the official pair: the flag and the byte that goes with it.
fn stage_shift(msgs: &mut Vec<UiMsg>, on: bool) {
    msgs.push(UiMsg::Edit(
        FieldId::Extend(Extend::ShiftEnable),
        Value::Bool(on),
    ));
    msgs.push(UiMsg::Edit(
        FieldId::Extend(Extend::ShiftValue),
        Value::Byte(if on { SHIFT_SWAP } else { 0 }),
    ));
}

fn firmware(ui: &mut Ui, model: &AppModel) {
    section_label(ui, "Firmware");
    let (device, dongle) = model.firmware().unwrap_or(("Reading", "Reading"));
    for (name, version) in [("Controller", device), ("Dongle", dongle)] {
        let width = ui.available_width();
        let (row, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, version));
        ui.painter().text(
            Pos2::new(row.left(), row.center().y),
            Align2::LEFT_CENTER,
            name,
            theme::plex(15.0),
            theme::DIM,
        );
        ui.painter().text(
            Pos2::new(row.right(), row.center().y),
            Align2::RIGHT_CENTER,
            version,
            theme::chakra(16.0),
            theme::INK,
        );
    }
}

/// Saved local presets, JSON clipboard export/import, and one-click GameSir Connect sync.
fn presets(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    let presets_dir = default_profiles_dir();
    let status_id = "settings.profiles.status";
    let mut status: String = local(ui, status_id);

    section_label(ui, "Presets & JSON");
    let mut show_save: bool = local(ui, "settings.presets.save_open");
    let mut show_json: bool = local(ui, "settings.json.open");

    let save_lbl = if show_save { "Cancel" } else { "Save preset" };
    let json_lbl = if show_json {
        "Hide JSON"
    } else {
        "Import JSON"
    };
    let can_export = model.connected() && model.profile(bank).is_some();
    let active_idx = if show_save {
        Some(0)
    } else if show_json {
        Some(2)
    } else {
        None
    };
    if let Some(i) = uniform_row(
        ui,
        "settings.presets.actions",
        &[
            (save_lbl, model.connected()),
            ("Copy JSON", can_export),
            (json_lbl, model.connected()),
        ],
        active_idx,
    ) {
        match i {
            0 => {
                show_save = !show_save;
                if show_save {
                    show_json = false;
                }
                set_local(ui, "settings.presets.save_open", show_save);
                set_local(ui, "settings.json.open", show_json);
            }
            1 => {
                let json = export_profile_with(|f| {
                    model
                        .effective_value(bank, f)
                        .unwrap_or_else(|| Value::Name(String::new()))
                });
                if let Ok(text) = serde_json::to_string_pretty(&json) {
                    ui.ctx().copy_text(text);
                    status = format!("Copied {} JSON to clipboard.", bank_label(bank));
                }
            }
            2 => {
                show_json = !show_json;
                if show_json {
                    show_save = false;
                }
                set_local(ui, "settings.presets.save_open", show_save);
                set_local(ui, "settings.json.open", show_json);
            }
            _ => {}
        }
    }

    if show_save {
        ui.add_space(8.0);
        let mut preset_name: String = local(ui, "settings.presets.name");
        ui.add(
            egui::TextEdit::singleline(&mut preset_name)
                .id_salt("settings.presets.name.edit")
                .hint_text("Preset name")
                .margin(egui::Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);
        let can_save_prof = model.connected() && model.profile(bank).is_some();
        let can_save_light =
            model.connected() && model.effective_light(LightField::ActiveSlot).is_some();
        if let Some(i) = uniform_row(
            ui,
            "settings.presets.save_btns",
            &[
                ("Save profile", can_save_prof),
                ("Save lights", can_save_light),
            ],
            None,
        ) && let Some(dir) = &presets_dir
        {
            let (name, json, kind_lbl) = if i == 0 {
                let name = if preset_name.trim().is_empty() {
                    bank_label(bank)
                } else {
                    preset_name.trim().to_owned()
                };
                let json = export_profile_with(|f| {
                    model
                        .effective_value(bank, f)
                        .unwrap_or_else(|| Value::Name(String::new()))
                });
                (name, json, "preset")
            } else {
                let name = if preset_name.trim().is_empty() {
                    "Lights preset".to_owned()
                } else {
                    preset_name.trim().to_owned()
                };
                let json =
                    export_light_with(|f| model.effective_light(f).unwrap_or(LightValue::Byte(0)));
                (name, json, "lighting preset")
            };
            match save_preset_json(dir, &name, &json) {
                Ok(_) => {
                    status = format!("Saved {kind_lbl} \"{name}\".");
                    preset_name.clear();
                    set_local(ui, "settings.presets.save_open", false);
                    set_local(ui, "settings.presets.at", 0.0_f64);
                }
                Err(e) => status = e,
            }
        }
        set_local(ui, "settings.presets.name", preset_name);
    }

    if show_json {
        ui.add_space(8.0);
        let mut buf: String = local(ui, "settings.json.buf");
        ui.add(
            egui::TextEdit::multiline(&mut buf)
                .id_salt("settings.json.edit")
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text("Paste exported KontrollerPad or GameSir profile/light JSON…"),
        );
        ui.add_space(6.0);
        if uniform_row(
            ui,
            "settings.json.stage",
            &[("Stage JSON", model.connected() && !buf.trim().is_empty())],
            None,
        )
        .is_some()
        {
            match serde_json::from_str::<serde_json::Value>(&buf) {
                Ok(val) => {
                    if let Ok(edits) = parse_light_json(&val) {
                        msgs.push(UiMsg::ApplyLightEdits(edits));
                        status = "Staged lighting JSON. Click Save to write.".to_owned();
                    } else if let Ok(edits) = parse_profile_json(&val) {
                        msgs.push(UiMsg::ApplyProfileEdits(edits));
                        status = format!(
                            "Staged profile JSON into {}. Click Save to write.",
                            bank_label(bank)
                        );
                    } else {
                        status =
                            "JSON is not a valid Cyclone 2 profile or lighting object.".to_owned();
                    }
                }
                Err(e) => status = format!("Invalid JSON: {e}"),
            }
        }
        set_local(ui, "settings.json.buf", buf);
    }

    // List saved local presets in crisp, seam-separated cards.
    if let Some(dir) = &presets_dir {
        let now = ui.input(|i| i.time);
        let scanned: f64 = local(ui, "settings.presets.at");
        let list: Vec<SavedPreset> = if scanned == 0.0 || now - scanned >= RESCAN_SECS {
            let found = list_presets(dir);
            set_local(ui, "settings.presets.list", found.clone());
            set_local(ui, "settings.presets.at", now.max(0.001));
            found
        } else {
            local(ui, "settings.presets.list")
        };
        if !list.is_empty() {
            ui.add_space(10.0);
            for (idx, preset) in list.iter().enumerate() {
                ui.push_id(("preset_row", idx), |ui| {
                    preset_row(ui, preset, bank, model.connected(), &mut status, msgs);
                });
                ui.add_space(6.0);
            }
        }
    }

    // Single compact GameSir Connect sync row (no duplicate slot buttons).
    if let Some(vuex_path) = default_gamesir_vuex_path().filter(|p| p.is_file())
        && let Some(dir) = &presets_dir
    {
        ui.add_space(4.0);
        let width = ui.available_width();
        let (row, _) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::hover());
        ui.painter()
            .hline(row.x_range(), row.top(), Stroke::new(1.0_f32, theme::SEAM));
        ui.painter().text(
            Pos2::new(row.left(), row.center().y + 3.0),
            Align2::LEFT_CENTER,
            "GameSir Connect profiles",
            theme::plex(14.0),
            theme::DIM,
        );
        let btn_rect = Rect::from_min_max(
            Pos2::new(row.right() - 122.0, row.top() + 8.0),
            Pos2::new(row.right(), row.bottom()),
        );
        let resp = ui.interact(btn_rect, ui.id().with("gamesir.sync"), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Sync library"));
        let p = ui.painter();
        p.rect_filled(
            btn_rect,
            CornerRadius::same(7),
            if resp.hovered() {
                theme::CAP
            } else {
                Color32::TRANSPARENT
            },
        );
        p.rect_stroke(
            btn_rect,
            CornerRadius::same(7),
            Stroke::new(
                1.0_f32,
                if resp.hovered() {
                    theme::DIM
                } else {
                    theme::SEAM
                },
            ),
            egui::StrokeKind::Inside,
        );
        p.text(
            btn_rect.center(),
            Align2::CENTER_CENTER,
            "Sync library",
            theme::plex(13.5),
            theme::INK,
        );
        if resp.clicked() {
            match copy_gamesir_profiles_to_dir(&vuex_path, dir) {
                Ok(n) => {
                    status = format!("Synced {n} GameSir Connect profiles into library.");
                    set_local(ui, "settings.presets.at", 0.0_f64);
                }
                Err(e) => status = e,
            }
        }
    }

    if !status.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new(&status)
                .font(theme::plex(13.0))
                .color(theme::SIGNAL),
        );
        set_local(ui, status_id, status);
    }
}

fn preset_row(
    ui: &mut Ui,
    preset: &SavedPreset,
    bank: Bank,
    connected: bool,
    status: &mut String,
    msgs: &mut Vec<UiMsg>,
) {
    let width = ui.available_width();
    let (card, _) = ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(card, CornerRadius::same(8), theme::CAP);
    p.rect_stroke(
        card,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, theme::SEAM),
        egui::StrokeKind::Inside,
    );

    let del_w = 28.0;
    let load_w = 56.0;
    let pad = 10.0;
    let del_rect = Rect::from_center_size(
        Pos2::new(card.right() - pad - del_w * 0.5, card.center().y),
        Vec2::new(del_w, 28.0),
    );
    let load_rect = Rect::from_center_size(
        Pos2::new(del_rect.left() - 6.0 - load_w * 0.5, card.center().y),
        Vec2::new(load_w, 28.0),
    );

    p.text(
        Pos2::new(card.left() + 12.0, card.top() + 17.0),
        Align2::LEFT_CENTER,
        &preset.name,
        theme::chakra(14.0),
        theme::INK,
    );
    p.text(
        Pos2::new(card.left() + 12.0, card.top() + 36.0),
        Align2::LEFT_CENTER,
        &preset.summary,
        theme::plex(12.0),
        theme::DIM,
    );

    let load_sense = if connected {
        Sense::click()
    } else {
        Sense::hover()
    };
    let load_resp = ui.interact(load_rect, ui.id().with("load"), load_sense);
    load_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, connected, "Load"));
    let p = ui.painter();
    p.rect_filled(
        load_rect,
        CornerRadius::same(6),
        if connected && load_resp.hovered() {
            theme::DECK
        } else {
            Color32::TRANSPARENT
        },
    );
    p.rect_stroke(
        load_rect,
        CornerRadius::same(6),
        Stroke::new(
            1.0_f32,
            if connected && load_resp.hovered() {
                theme::BRASS
            } else {
                theme::SEAM
            },
        ),
        egui::StrokeKind::Inside,
    );
    p.text(
        load_rect.center(),
        Align2::CENTER_CENTER,
        "Load",
        theme::plex(13.0),
        if connected { theme::INK } else { theme::DIM },
    );

    let del_resp = ui.interact(del_rect, ui.id().with("del"), Sense::click());
    del_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Delete"));
    let p = ui.painter();
    p.rect_stroke(
        del_rect,
        CornerRadius::same(6),
        Stroke::new(
            1.0_f32,
            if del_resp.hovered() {
                theme::SIGNAL
            } else {
                theme::SEAM
            },
        ),
        egui::StrokeKind::Inside,
    );
    p.text(
        del_rect.center(),
        Align2::CENTER_CENTER,
        "×",
        theme::plex(15.0),
        if del_resp.hovered() {
            theme::SIGNAL
        } else {
            theme::DIM
        },
    );

    if connected && load_resp.clicked() {
        match std::fs::read_to_string(&preset.path)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).map_err(|e| e.to_string()))
        {
            Ok(val) => match preset.kind {
                PresetKind::Light => match parse_light_json(&val) {
                    Ok(edits) => {
                        msgs.push(UiMsg::ApplyLightEdits(edits));
                        *status = format!("Staged \"{}\". Click Save to write.", preset.name);
                    }
                    Err(e) => *status = e,
                },
                PresetKind::Profile => match parse_profile_json(&val) {
                    Ok(edits) => {
                        msgs.push(UiMsg::ApplyProfileEdits(edits));
                        *status = format!(
                            "Staged \"{}\" into {}. Click Save to write.",
                            preset.name,
                            bank_label(bank)
                        );
                    }
                    Err(e) => *status = e,
                },
            },
            Err(e) => *status = format!("Could not read preset: {e}"),
        }
    }
    if del_resp.clicked() {
        match delete_preset(&preset.path) {
            Ok(()) => {
                *status = format!("Deleted \"{}\".", preset.name);
                set_local(ui, "settings.presets.at", 0.0_f64);
            }
            Err(e) => *status = e,
        }
    }
}

/// The reset buttons in a uniform 2×3 grid. A reset only stages the official defaults; nothing
/// reaches the controller until the changes are saved.
fn resets(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    section_label(ui, "Reset");
    para(
        ui,
        "Stages the official defaults for the active profile. Save to write them.",
    );
    ui.add_space(10.0);
    let enabled = model.connected();
    let rows = [
        (
            "reset.r0",
            [
                ("Reset mapping", ResetScope::Mapping),
                ("Reset sticks", ResetScope::Sticks),
            ],
        ),
        (
            "reset.r1",
            [
                ("Reset triggers", ResetScope::Triggers),
                ("Reset vibration", ResetScope::Vibration),
            ],
        ),
        (
            "reset.r2",
            [
                ("Reset motion", ResetScope::Motion),
                ("Reset everything", ResetScope::All),
            ],
        ),
    ];
    for (id, pair) in rows {
        let items = [(pair[0].0, enabled), (pair[1].0, enabled)];
        if let Some(i) = uniform_row(ui, id, &items, None) {
            msgs.push(UiMsg::Reset(pair[i].1));
        }
        ui.add_space(6.0);
    }
}

fn backups(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    section_label(ui, "Backups");
    para(
        ui,
        "Saved before every write. Restore writes a backup back to the controller.",
    );
    let Some(root) = model
        .backup_dir()
        .and_then(|d| d.path().parent().map(Path::to_path_buf))
    else {
        return;
    };
    let now = ui.input(|i| i.time);
    let scanned: f64 = local(ui, "settings.backups.at");
    let sessions: Vec<Session> = if scanned == 0.0 || now - scanned >= RESCAN_SECS {
        let found = scan(&root);
        set_local(ui, "settings.backups.list", found.clone());
        set_local(ui, "settings.backups.at", now.max(0.001));
        found
    } else {
        local(ui, "settings.backups.list")
    };
    if sessions.is_empty() {
        ui.add_space(10.0);
        para(ui, "No backups yet.");
        return;
    }
    let can = model.connected() && !model.is_saving();
    for session in &sessions {
        ui.add_space(14.0);
        let label = session
            .stamp
            .map(utc_label)
            .unwrap_or_else(|| "Backup".to_owned());
        ui.label(
            RichText::new(label)
                .font(theme::plex(14.0))
                .color(theme::DIM),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (bank, path) in &session.files {
                let text = format!("Restore {}", bank_label(*bank));
                if ghost_button(ui, &text, can, None).clicked() {
                    msgs.push(UiMsg::Restore(path.clone()));
                }
            }
        });
    }
}

/// Lists every backup session under `root`, newest first, with its valid `bank-*.bin` files.
fn scan(root: &Path) -> Vec<Session> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let stamp = entry.file_name().to_str().and_then(|s| s.parse().ok());
        let Ok(children) = std::fs::read_dir(&path) else {
            continue;
        };
        let mut files: Vec<(Bank, PathBuf)> = children
            .flatten()
            .map(|e| e.path())
            .filter_map(|p| bank_from_backup_path(&p).map(|b| (b, p)))
            .collect();
        if files.is_empty() {
            continue;
        }
        files.sort_by_key(|(b, _)| b.id());
        sessions.push(Session { stamp, files });
    }
    sessions.sort_by_key(|a| std::cmp::Reverse(a.stamp));
    sessions
}

/// Formats a unix timestamp in UTC as "4 May 2026, 14:30 UTC" (Howard Hinnant's civil-from-days).
fn utc_label(secs: u64) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    let hh = (secs % 86_400) / 3_600;
    let mm = (secs % 3_600) / 60;
    format!("{d} {} {y}, {hh:02}:{mm:02} UTC", MONTHS[(m - 1) as usize])
}

#[cfg(test)]
mod tests {
    use super::utc_label;

    #[test]
    fn utc_label_formats_hours_and_minutes() {
        assert_eq!(utc_label(1_777_905_000), "4 May 2026, 14:30 UTC");
        assert_eq!(utc_label(1_777_906_740), "4 May 2026, 14:59 UTC");
    }
}
