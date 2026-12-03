//! Settings page: firmware, layout options, report rate, backups and the holder warning.

use std::path::{Path, PathBuf};

use egui::{Align2, Pos2, RichText, Sense, Ui, Vec2};
use gamesir_hid::bank_from_backup_path;
use gamesir_proto::bank::Bank;
use gamesir_proto::profile::{Extend, FieldId, Value};

use super::{ghost_button, heading, local, para, section_label, segmented, set_local, switch};
use crate::model::{AppModel, UiMsg, bank_label};
use crate::theme;

/// `reportRate` gears (renderer `reportRateList`).
const RATES: [(&str, u8); 4] = [
    ("250 Hz", 0),
    ("1000 Hz", 2),
    ("4000 Hz", 4),
    ("8000 Hz", 5),
];
/// How often the backups list is re-read from disk, in seconds.
const RESCAN_SECS: f64 = 2.0;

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
            firmware(ui, model);
            layout(ui, model, &mut msgs);
            backups(ui, model, &mut msgs);
        });
    msgs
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
