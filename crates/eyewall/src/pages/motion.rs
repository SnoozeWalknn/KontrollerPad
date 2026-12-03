//! Motion page: Aim and Tilt gyro modes with activation, trigger key, axis, curve, deadzone and
//! output.

use egui::Ui;
use gamesir_proto::profile::{Analog, FieldId, KeyCode, MotionKind, Output, Value};

use super::buttons::TARGETS;
use super::sticks::curve_editor;
use super::{heading, is_staged, local, para, pct_slider, section_label, segmented, set_local};
use crate::model::{AppModel, UiMsg};

/// `activateBehavior` values (renderer `activateBehaviorOptions`).
const ACTIVATION: [&str; 3] = ["Off", "Hold", "Toggle"];
/// `orientation` values (renderer `orientationOptions`: Yaw, Roll, Combine).
const AXIS: [&str; 3] = ["Yaw", "Roll", "Both"];
/// Trigger keys offered here; any other stored key (including none) shows as a read-only extra
/// segment.
const KEYS: [&str; 6] = ["LB", "RB", "LT", "RT", "L3", "R3"];
/// `outputType` values (renderer `outputTypeOptions`); 3 (Wheel) is shown but not offered.
const OUTPUTS: [(&str, u8); 3] = [("Left stick", 1), ("Right stick", 2), ("Mouse", 4)];
const WHEEL: u8 = 3;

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

fn key_code(name: &str) -> KeyCode {
    TARGETS
        .iter()
        .find(|(n, _)| *n == name)
        .map_or(KeyCode(255), |(_, c)| *c)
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
    }

    if a != 0 {
        section_label(ui, "Held or toggled with");
        let key = FieldId::MotionKey(kind);
        if let Some(Value::Key(code)) = get(key) {
            let mut names: Vec<String> = KEYS.iter().map(|s| (*s).to_owned()).collect();
            let mut at = KEYS.iter().position(|n| key_code(n) == code);
            if at.is_none() {
                let other = TARGETS
                    .iter()
                    .find(|(_, c)| *c == code)
                    .map_or_else(|| format!("Key {}", code.0), |(n, _)| (*n).to_owned());
                names.push(other);
                at = Some(KEYS.len());
            }
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            if let Some(i) = segmented(ui, &id("key"), &names, at)
                && let Some(name) = KEYS.get(i)
            {
                msgs.push(UiMsg::Edit(key, Value::Key(key_code(name))));
            }
        }
    }

    section_label(ui, "Axis");
    let axis = FieldId::MotionOrientation(kind);
    if let Some(Value::Byte(o)) = get(axis) {
        let at = (usize::from(o) < AXIS.len()).then_some(usize::from(o));
        if let Some(i) = segmented(ui, &id("axis"), &AXIS, at) {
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
        section_label(ui, "Works as");
        let mut names: Vec<&str> = OUTPUTS.iter().map(|(n, _)| *n).collect();
        if out.kind == WHEEL {
            names.push("Keys");
        }
        let at = OUTPUTS
            .iter()
            .position(|(_, k)| *k == out.kind)
            .or((out.kind == WHEEL).then_some(OUTPUTS.len()));
        if let Some(i) = segmented(ui, &id("out"), &names, at)
            && let Some(&(_, k)) = OUTPUTS.get(i)
        {
            msgs.push(UiMsg::Edit(
                out_field,
                Value::Output(Output { kind: k, ..out }),
            ));
        }
    }
}
