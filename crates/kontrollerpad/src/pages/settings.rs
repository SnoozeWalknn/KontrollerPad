//! Settings page: profile name, layout options, report rate, resets, backups and the holder warning.

use std::path::{Path, PathBuf};

use egui::{Align2, Pos2, RichText, Sense, Ui, Vec2};
use gamesir_hid::bank_from_backup_path;
use gamesir_proto::bank::Bank;
use gamesir_proto::light::{LightField, LightValue};
use gamesir_proto::profile::{Extend, FieldId, Value};

use super::{ghost_button, heading, local, para, section_label, segmented, set_local, switch};
use crate::model::{AppModel, ResetScope, UiMsg, bank_label};
use crate::profiles::{
    self, PresetKind, SavedPreset, copy_gamesir_profiles_to_dir, default_gamesir_vuex_path,
    default_profiles_dir, delete_preset, export_light_with, export_profile_with, list_presets,
    load_gamesir_vuex, parse_light_json, parse_profile_json, save_preset_json,
};
use crate::theme;

/// `reportRate` gears of the C2 `MainInfo` (renderer module 1700 `reportRateList`).
const RATES: [(&str, u8); 3] = [("250 Hz", 0), ("500 Hz", 1), ("1000 Hz", 2)];
/// How often the backups list is re-read from disk, in seconds.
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
            para(ui, "Layout options, firmware and backups.");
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
            profile_tools(ui, model, &mut msgs);
            firmware(ui, model);
            layout(ui, model, &mut msgs);
            resets(ui, model, &mut msgs);
            backups(ui, model, &mut msgs);
        });
    msgs
}

/// The profile's own name (`ProfileName`, the first 32 bytes of the profile image).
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
}

/// Copy between slots, local saved presets, JSON export/import, and GameSir Connect `vuex.json` import.
fn profile_tools(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    let presets_dir = default_profiles_dir();
    let status_id = "settings.profiles.status";
    let mut status: String = local(ui, status_id);

    section_label(ui, "Copy from slot");
    ui.horizontal_wrapped(|ui| {
        for source in [1_u8, 2, 3, 4, 5].into_iter().filter_map(Bank::from_id) {
            if source == bank {
                continue;
            }
            let enabled = model.connected() && model.profile(source).is_some();
            if ghost_button(ui, &bank_label(source), enabled, None).clicked() {
                msgs.push(UiMsg::CopyProfileFrom(source));
                status = format!(
                    "Staged {} into {}. Click Save to write.",
                    bank_label(source),
                    bank_label(bank)
                );
            }
        }
    });

    section_label(ui, "Profile library & JSON");
    let mut show_save_preset: bool = local(ui, "settings.presets.save_open");
    let mut show_json: bool = local(ui, "settings.json.open");
    ui.horizontal_wrapped(|ui| {
        if ghost_button(
            ui,
            if show_save_preset {
                "Cancel save"
            } else {
                "Save preset"
            },
            model.connected(),
            None,
        )
        .clicked()
        {
            show_save_preset = !show_save_preset;
            set_local(ui, "settings.presets.save_open", show_save_preset);
        }
        let can_export = model.connected() && model.profile(bank).is_some();
        if ghost_button(ui, "Copy JSON", can_export, None).clicked() {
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
        if ghost_button(
            ui,
            if show_json {
                "Hide JSON import"
            } else {
                "Import JSON"
            },
            model.connected(),
            None,
        )
        .clicked()
        {
            show_json = !show_json;
            set_local(ui, "settings.json.open", show_json);
        }
    });
    if show_save_preset {
        ui.add_space(6.0);
        let mut preset_name: String = local(ui, "settings.presets.name");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut preset_name)
                    .id_salt("settings.presets.name.edit")
                    .hint_text("Preset name")
                    .desired_width(160.0),
            );
            let can_save_prof = model.connected() && model.profile(bank).is_some();
            if ghost_button(ui, "Save profile", can_save_prof, None).clicked()
                && let Some(dir) = &presets_dir
            {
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
                match save_preset_json(dir, &name, &json) {
                    Ok(_) => {
                        status = format!("Saved preset \"{name}\".");
                        preset_name.clear();
                        set_local(ui, "settings.presets.save_open", false);
                        set_local(ui, "settings.presets.at", 0.0_f64);
                    }
                    Err(e) => status = e,
                }
            }
            let can_save_light =
                model.connected() && model.effective_light(LightField::ActiveSlot).is_some();
            if ghost_button(ui, "Save lights", can_save_light, None).clicked()
                && let Some(dir) = &presets_dir
            {
                let name = if preset_name.trim().is_empty() {
                    "Lights preset".to_owned()
                } else {
                    preset_name.trim().to_owned()
                };
                let json =
                    export_light_with(|f| model.effective_light(f).unwrap_or(LightValue::Byte(0)));
                match save_preset_json(dir, &name, &json) {
                    Ok(_) => {
                        status = format!("Saved lighting preset \"{name}\".");
                        preset_name.clear();
                        set_local(ui, "settings.presets.save_open", false);
                        set_local(ui, "settings.presets.at", 0.0_f64);
                    }
                    Err(e) => status = e,
                }
            }
        });
        set_local(ui, "settings.presets.name", preset_name);
    }
    if show_json {
        ui.add_space(6.0);
        let mut buf: String = local(ui, "settings.json.buf");
        ui.add(
            egui::TextEdit::multiline(&mut buf)
                .id_salt("settings.json.edit")
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text("Paste exported KontrollerPad or GameSir profile/light JSON…"),
        );
        ui.add_space(4.0);
        if ghost_button(
            ui,
            "Stage JSON",
            model.connected() && !buf.trim().is_empty(),
            None,
        )
        .clicked()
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

    // List saved local presets (cached every RESCAN_SECS)
    if let Some(dir) = &presets_dir {
        let now = ui.input(|i| i.time);
        let scanned: f64 = local(ui, "settings.presets.at");
        let presets: Vec<SavedPreset> = if scanned == 0.0 || now - scanned >= RESCAN_SECS {
            let found = list_presets(dir);
            set_local(ui, "settings.presets.list", found.clone());
            set_local(ui, "settings.presets.at", now.max(0.001));
            found
        } else {
            local(ui, "settings.presets.list")
        };
        if !presets.is_empty() {
            ui.add_space(8.0);
            for preset in &presets {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(&preset.name)
                                .font(theme::chakra(14.0))
                                .color(theme::INK),
                        );
                        ui.label(
                            RichText::new(&preset.summary)
                                .font(theme::plex(12.0))
                                .color(theme::DIM),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ghost_button(ui, "Delete", true, None).clicked() {
                            match delete_preset(&preset.path) {
                                Ok(()) => {
                                    status = format!("Deleted \"{}\".", preset.name);
                                    set_local(ui, "settings.presets.at", 0.0_f64);
                                }
                                Err(e) => status = e,
                            }
                        }
                        if ghost_button(ui, "Load", model.connected(), None).clicked() {
                            match std::fs::read_to_string(&preset.path)
                                .map_err(|e| e.to_string())
                                .and_then(|s| {
                                    serde_json::from_str::<serde_json::Value>(&s)
                                        .map_err(|e| e.to_string())
                                }) {
                                Ok(val) => match preset.kind {
                                    PresetKind::Light => match parse_light_json(&val) {
                                        Ok(edits) => {
                                            msgs.push(UiMsg::ApplyLightEdits(edits));
                                            status = format!(
                                                "Staged \"{}\". Click Save to write.",
                                                preset.name
                                            );
                                        }
                                        Err(e) => status = e,
                                    },
                                    PresetKind::Profile => match parse_profile_json(&val) {
                                        Ok(edits) => {
                                            msgs.push(UiMsg::ApplyProfileEdits(edits));
                                            status = format!(
                                                "Staged \"{}\" into {}. Click Save to write.",
                                                preset.name,
                                                bank_label(bank)
                                            );
                                        }
                                        Err(e) => status = e,
                                    },
                                },
                                Err(e) => status = format!("Could not read preset: {e}"),
                            }
                        }
                    });
                });
                ui.add_space(4.0);
            }
        }
    }

    // One-click GameSir Connect vuex.json import (when installed on this machine)
    if let Some(vuex_path) = default_gamesir_vuex_path().filter(|p| p.is_file()) {
        section_label(ui, "GameSir Connect import");
        para(
            ui,
            "Detected GameSir Connect profiles on this machine. Stage any slot into the active profile or save all as presets.",
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if let Some(dir) = &presets_dir
                && ghost_button(ui, "Copy all to library", true, None).clicked()
            {
                match copy_gamesir_profiles_to_dir(&vuex_path, dir) {
                    Ok(n) => {
                        status = format!("Copied {n} GameSir Connect profiles to library.");
                        set_local(ui, "settings.presets.at", 0.0_f64);
                    }
                    Err(e) => status = e,
                }
            }
            for (label, key) in [
                ("Import P1", "profile1"),
                ("Import P2", "profile2"),
                ("Import P3", "profile3"),
                ("Import P4", "profile4"),
                ("Import Shift", "profileShift"),
            ] {
                if ghost_button(ui, label, model.connected(), None).clicked() {
                    match load_gamesir_vuex(&vuex_path) {
                        Ok(imp) => {
                            if let Some(entry) = imp.profiles.into_iter().find(|e| e.key == key) {
                                msgs.push(UiMsg::ApplyProfileEdits(entry.edits));
                                status = format!(
                                    "Staged {} into {}. Click Save to write.",
                                    entry.label,
                                    bank_label(bank)
                                );
                            } else {
                                status = format!("GameSir {label} not found in vuex.json.");
                            }
                        }
                        Err(e) => status = e,
                    }
                }
            }
            if ghost_button(ui, "Import Lights", model.connected(), None).clicked() {
                match load_gamesir_vuex(&vuex_path) {
                    Ok(imp) => {
                        if let Some(edits) = imp.light {
                            msgs.push(UiMsg::ApplyLightEdits(edits));
                            status =
                                "Staged GameSir Connect Lights. Click Save to write.".to_owned();
                        } else {
                            status = "No Lights entry found in vuex.json.".to_owned();
                        }
                    }
                    Err(e) => status = e,
                }
            }
        });
        let _ = profiles::SWATCH_COUNT;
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

fn firmware(ui: &mut Ui, model: &AppModel) {
    section_label(ui, "Firmware");
    let (device, dongle) = model.firmware().unwrap_or(("Reading", "Reading"));
    for (name, version) in [("Controller", device), ("Dongle", dongle)] {
        let width = ui.available_width();
        let (row, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
        ui.painter().text(
            Pos2::new(row.left(), row.center().y),
            Align2::LEFT_CENTER,
            name,
            theme::plex(15.0),
            theme::DIM,
        );
        let text = RichText::new(version)
            .font(theme::chakra(16.0))
            .color(theme::INK);
        let rect = egui::Rect::from_min_max(Pos2::new(row.center().x, row.top()), row.max);
        ui.put(
            rect,
            egui::Label::new(text)
                .selectable(false)
                .halign(egui::Align::Max),
        );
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
    section_label(ui, "Shift layer");
    para(
        ui,
        "To choose a Shift button, map a button to Shift on the Buttons page.",
    );
    if switch(ui, "Swap left stick and D-pad", on) {
        stage_shift(msgs, !on);
    }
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

/// The reset buttons. A reset only stages the official defaults; nothing reaches the
/// controller until the changes are saved.
fn resets(ui: &mut Ui, model: &AppModel, msgs: &mut Vec<UiMsg>) {
    section_label(ui, "Reset");
    para(
        ui,
        "Stages the official defaults for the active profile. Save to write them.",
    );
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        for (label, scope) in [
            ("Reset mapping", ResetScope::Mapping),
            ("Reset sticks", ResetScope::Sticks),
            ("Reset triggers", ResetScope::Triggers),
            ("Reset vibration", ResetScope::Vibration),
            ("Reset motion", ResetScope::Motion),
            ("Reset everything", ResetScope::All),
        ] {
            if ghost_button(ui, label, model.connected(), None).clicked() {
                msgs.push(UiMsg::Reset(scope));
            }
        }
    });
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
    let cached: Option<(f64, PathBuf, Vec<Session>)> = local(ui, "settings.backups");
    let sessions = match cached {
        Some((at, dir, s)) if dir == root && now - at < RESCAN_SECS => s,
        _ => {
            let s = scan(&root);
            set_local(ui, "settings.backups", Some((now, root, s.clone())));
            s
        }
    };
    if sessions.is_empty() {
        ui.add_space(8.0);
        para(ui, "No backups yet.");
        return;
    }
    let busy = model.is_saving();
    for session in sessions {
        ui.add_space(14.0);
        let when = session
            .stamp
            .map_or_else(|| "Unknown time".to_owned(), utc_label);
        ui.label(
            RichText::new(when)
                .font(theme::plex(14.0))
                .color(theme::DIM),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (bank, path) in session.files {
                let label = format!("Restore {}", bank_label(bank));
                if ghost_button(ui, &label, !busy && model.connected(), None).clicked() {
                    msgs.push(UiMsg::Restore(path));
                }
            }
        });
    }
}

/// Lists `<root>/<stamp>/bank-<id>.bin`, newest session first.
fn scan(root: &Path) -> Vec<Session> {
    let Ok(dirs) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<Session> = dirs
        .flatten()
        .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|d| {
            let mut files: Vec<(Bank, PathBuf)> = std::fs::read_dir(d.path())
                .ok()?
                .flatten()
                .map(|f| f.path())
                .filter_map(|p| bank_from_backup_path(&p).map(|b| (b, p)))
                .collect();
            files.sort_by_key(|(b, _)| b.id());
            (!files.is_empty()).then(|| Session {
                stamp: d.file_name().to_str().and_then(|s| s.parse().ok()),
                files,
            })
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.stamp));
    out
}

/// "3 December 2026, 14:05 UTC" from unix seconds.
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
    let days = (secs / 86_400) as i64;
    let (hh, mm) = ((secs % 86_400) / 3600, (secs % 3600) / 60);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{d} {} {y}, {hh:02}:{mm:02} UTC", MONTHS[(m - 1) as usize])
}

#[cfg(test)]
mod tests {
    use super::utc_label;

    #[test]
    fn utc_label_formats_hours_and_minutes() {
        // 2026-12-03 14:05:30 UTC
        assert_eq!(utc_label(1_796_306_730), "3 December 2026, 14:05 UTC");
        // 2026-12-03 19:27:12 UTC
        assert_eq!(utc_label(1_796_326_032), "3 December 2026, 19:27 UTC");
    }
}
