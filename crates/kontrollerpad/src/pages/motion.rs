//! Motion page: Aim and Tilt gyro modes with activation, trigger key, axis, curve, deadzone and
//! output.

use egui::Ui;
use gamesir_proto::profile::{Analog, FieldId, KeyCode, MotionKind, Value};

use super::buttons::TARGETS;
use super::sticks::{curve_editor, output};
use super::{heading, is_staged, local, para, pct_slider, section_label, segmented, set_local};
use crate::model::{AppModel, UiMsg};

/// `activateBehavior` values (C2 renderer module 1742 `activateBehaviorOptions`: Off, by button,
/// by toggle, always).
const ACTIVATION: [&str; 4] = ["Off", "Hold", "Toggle", "Always"];
const ACTIVATE_ALWAYS: u8 = 3;
/// `orientation` values (module 1742 `orientationOptions`: Yaw, Roll, Combine). Tilt uses
/// `orientationOptionsWithoutCombine`, the first two.
const AXIS: [&str; 3] = ["Yaw", "Roll", "Both"];
/// Module 1742 `activateKeys` (19 keys, default `CIR`), as (label, official name). A stored key
/// outside this list shows as a read-only extra segment.
const KEYS: [(&str, &str); 19] = [
    ("Up", "Up"),
    ("Left", "Left"),
    ("Down", "Under"),
    ("Right", "Right"),
    ("LB", "L1"),
    ("LT", "L2"),
    ("L3", "L3"),
    ("L4", "FL1"),
    ("RB", "R1"),
    ("RT", "R2"),
    ("R3", "R3"),
    ("R4", "FR1"),
    ("A", "CRO"),
    ("B", "CIR"),
    ("X", "SQU"),
    ("Y", "TRI"),
    ("Select", "Sel"),
    ("Start", "Sta"),
    ("Nothing", "NC"),
];
const KEYS_PER_ROW: usize = 5;

/// The inspector for the Motion page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    let tilt: bool = local(ui, "motion.tilt");
    let kind = if tilt {
        MotionKind::Tilt
    } else {
        MotionKind::Aim
    };
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            heading(ui, "Motion");
            para(
                ui,
                "Steer with the gyro: aim moves a stick or the mouse, tilt steers.",
            );
            ui.add_space(12.0);
            if let Some(i) = segmented(ui, "motion.kind", &["Aim", "Tilt"], Some(usize::from(tilt)))
            {
                set_local(ui, "motion.tilt", i == 1);
            }
            body(ui, model, kind, &mut msgs);
        });
    msgs
}

fn key_code(js: &str) -> KeyCode {
    KeyCode::from_name(js).unwrap_or(KeyCode::NC)
}

fn body(ui: &mut Ui, model: &AppModel, kind: MotionKind, msgs: &mut Vec<UiMsg>) {
    let bank = model.active_bank();
    let get = |f| model.effective_value(bank, f);
    let id = |s: &str| format!("motion.{kind:?}.{s}");

    section_label(ui, "Turns on");
    let act = FieldId::MotionActivation(kind);
    let Some(Value::Byte(a)) = get(act) else {
        return;
    };
    let at = (usize::from(a) < ACTIVATION.len()).then_some(usize::from(a));
    if let Some(i) = segmented(ui, &id("act"), &ACTIVATION, at) {
        msgs.push(UiMsg::Edit(act, Value::Byte(i as u8)));
        // Official `specialProcess`: only one of Aim and Tilt may be active.
        let other = match kind {
            MotionKind::Aim => MotionKind::Tilt,
            MotionKind::Tilt => MotionKind::Aim,
        };
        let other_act = FieldId::MotionActivation(other);
        if i > 0 && !matches!(get(other_act), Some(Value::Byte(0))) {
            msgs.push(UiMsg::Edit(other_act, Value::Byte(0)));
        }
    }

    if a != 0 && a != ACTIVATE_ALWAYS {
        section_label(ui, "Held or toggled with");
        let key = FieldId::MotionKey(kind);
        if let Some(Value::Key(code)) = get(key)
            && let Some(code) = key_grid(ui, &id("key"), code)
        {
            msgs.push(UiMsg::Edit(key, Value::Key(code)));
        }
    }

    section_label(ui, "Axis");
    let axis = FieldId::MotionOrientation(kind);
    let axes = match kind {
        MotionKind::Aim => &AXIS[..],
        MotionKind::Tilt => &AXIS[..2],
    };
    if let Some(Value::Byte(o)) = get(axis) {
        if kind == MotionKind::Tilt && o == 2 {
            ui.add_enabled_ui(false, |ui| {
                segmented(ui, "motion.axis.stored", &["Both (stored)"], Some(0));
            });
        }
        let at = (usize::from(o) < axes.len()).then_some(usize::from(o));
        if let Some(i) = segmented(ui, &id("axis"), axes, at) {
            msgs.push(UiMsg::Edit(axis, Value::Byte(i as u8)));
        }
    }

    let analog = Analog::Motion(kind);
    let dz_field = FieldId::Deadzone(analog);
    if let Some(Value::Deadzone(dz)) = get(dz_field) {
        section_label(ui, "Deadzone");
        let edited = is_staged(model, dz_field);
        let mut next = dz;
        if let Some(v) = pct_slider(
            ui,
            "Inner deadzone",
            dz.begin,
            0..=dz.end.saturating_sub(1),
            edited,
        ) {
            next.begin = v;
        }
        if let Some(v) = pct_slider(
            ui,
            "Outer deadzone",
            dz.end,
            dz.begin.saturating_add(1).min(100)..=100,
            edited,
        ) {
            next.end = v;
        }
        if let Some(value) = pct_slider(
            ui,
            "Minimum output",
            dz.anti_begin,
            0..=dz.anti_end.saturating_sub(1).min(100),
            edited,
        ) {
            next.anti_begin = value;
        }
        if let Some(value) = pct_slider(
            ui,
            "Maximum output",
            dz.anti_end,
            dz.anti_begin.saturating_add(1).min(100)..=100,
            edited,
        ) {
            next.anti_end = value;
        }
        if next != dz {
            msgs.push(UiMsg::Edit(dz_field, Value::Deadzone(next)));
        }
        section_label(ui, "Response curve");
        if let Some(Value::Curve(curve)) = get(FieldId::Curve(analog))
            && let Some(edited) = curve_editor(ui, &id("curve"), &curve, &dz)
        {
            msgs.push(UiMsg::Edit(FieldId::Curve(analog), Value::Curve(edited)));
        }
    }

    let out_field = FieldId::MotionOutput(kind);
    if let Some(Value::Output(out)) = get(out_field) {
        output(
            ui,
            &id("output"),
            out_field,
            out,
            is_staged(model, out_field),
            msgs,
        );
    }
}

/// The official key list in rows of five; returns a newly picked key.
fn key_grid(ui: &mut Ui, id: &str, code: KeyCode) -> Option<KeyCode> {
    let at = KEYS.iter().position(|(_, js)| key_code(js) == code);
    let mut picked = None;
    for (row, chunk) in KEYS.chunks(KEYS_PER_ROW).enumerate() {
        let names: Vec<&str> = chunk.iter().map(|(n, _)| *n).collect();
        let base = row * KEYS_PER_ROW;
        let current = at
            .filter(|i| (base..base + chunk.len()).contains(i))
            .map(|i| i - base);
        if let Some(i) = segmented(ui, &format!("{id}.{row}"), &names, current) {
            picked = Some(key_code(chunk[i].1));
        }
        ui.add_space(6.0);
    }
    if at.is_none() {
        let other = TARGETS
            .iter()
            .find(|(_, c)| *c == code)
            .map_or_else(|| format!("Key {}", code.0), |(n, _)| (*n).to_owned());
        segmented(ui, &format!("{id}.other"), &[other.as_str()], Some(0));
    }
    picked
}
