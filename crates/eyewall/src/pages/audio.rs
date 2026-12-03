//! Audio page: headset volume, game and chat mix, and the microphone.

use egui::Ui;
use gamesir_proto::profile::{Audio, FieldId, Value};

use super::{heading, is_staged, para, pct_slider, section_label, switch};
use crate::model::{AppModel, UiMsg};

/// The inspector for the Audio page.
pub fn show(ui: &mut Ui, model: &AppModel) -> Vec<UiMsg> {
    let mut msgs = Vec::new();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            heading(ui, "Audio");
            para(ui, "The headset jack on the controller.");
            ui.add_space(12.0);
            let bank = model.active_bank();
            let get = |a| model.effective_value(bank, FieldId::Audio(a));
            if let Some(Value::Bool(on)) = get(Audio::Enable)
                && switch(ui, "Use these settings in this profile", on)
            {
                msgs.push(UiMsg::Edit(FieldId::Audio(Audio::Enable), Value::Bool(!on)));
            }
            section_label(ui, "Headset");
            for (audio, name) in [
                (Audio::Volume, "Volume"),
                (Audio::Mixer, "Game and chat mix"),
            ] {
                byte_slider(ui, model, audio, name, &mut msgs);
            }
            section_label(ui, "Microphone");
            if let Some(Value::Byte(muted)) = get(Audio::MicMute)
                && switch(ui, "Mute microphone", muted != 0)
            {
                msgs.push(UiMsg::Edit(
                    FieldId::Audio(Audio::MicMute),
                    Value::Byte(u8::from(muted == 0)),
                ));
            }
            byte_slider(ui, model, Audio::MicSensitivity, "Sensitivity", &mut msgs);
        });
    msgs
}

fn byte_slider(ui: &mut Ui, model: &AppModel, audio: Audio, name: &str, msgs: &mut Vec<UiMsg>) {
    let field = FieldId::Audio(audio);
    if let Some(Value::Byte(v)) = model.effective_value(model.active_bank(), field)
        && let Some(next) = pct_slider(ui, name, v, 0..=100, is_staged(model, field))
    {
        msgs.push(UiMsg::Edit(field, Value::Byte(next)));
    }
}
