//! Profile export/import, local preset library, GameSir Connect `vuex.json` importer,
//! and saved custom RGB color swatches.
//!
//! Uses the exact official Cyclone 2 JSON schema (`BasicInfo`, `KeyProfiles`, `Sticks`,
//! `Motion`, `Light`) so one parser handles both KontrollerPad presets/clipboard JSON and
//! GameSir Connect's `~/.config/gamesir_connect/vuex.json`.

use std::fs;
use std::path::{Path, PathBuf};

use gamesir_proto::commands::Paddle;
use gamesir_proto::light::{FRAMES, LightField, LightProfile, LightValue, SLOTS, Zone};
use gamesir_proto::profile::{
    Analog, Audio, Button, Curve, CurvePoint, Deadzone, Extend, FieldId, HairTrigger, KeyCode,
    MAX_MAP_KEYS, MAX_STEPS, Macro, MacroStep, MotionKind, Motor, Output, Profile, Stick, Trigger,
    Value, Wheel,
};
use serde_json::{Map, Value as Json, json};

/// Number of custom color swatches (matches GameSir Connect `customizeColors`).
pub const SWATCH_COUNT: usize = 7;

/// Kind of saved preset or GameSir Connect entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetKind {
    Profile,
    Light,
}

/// One profile or lighting preset discovered on disk or in GameSir Connect's `vuex.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPreset {
    pub name: String,
    pub kind: PresetKind,
    pub path: PathBuf,
    pub summary: String,
}

/// One profile entry extracted from GameSir Connect's `vuex.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameSirProfileEntry {
    pub label: String,
    pub key: String,
    pub edits: Vec<(FieldId, Value)>,
}

/// Decoded contents of a GameSir Connect `vuex.json` Cyclone 2 device entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameSirImport {
    pub source_path: PathBuf,
    /// Decoded `profile1..4` and `profileShift` entries.
    pub profiles: Vec<GameSirProfileEntry>,
    /// `profileLight` edits if present.
    pub light: Option<Vec<(LightField, LightValue)>>,
    /// Any non-transparent `customizeColors` hex entries.
    pub swatches: Vec<[u8; 3]>,
}

/// Default local profile preset directory (`$XDG_DATA_HOME/kontrollerpad/profiles`).
pub fn default_profiles_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("profiles"))
}

/// Default custom color swatches file (`$XDG_DATA_HOME/kontrollerpad/swatches.json`).
pub fn default_swatches_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("swatches.json"))
}

/// Default GameSir Connect `vuex.json` path (`$XDG_CONFIG_HOME/gamesir_connect/vuex.json`).
pub fn default_gamesir_vuex_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return Some(PathBuf::from(xdg).join("gamesir_connect").join("vuex.json"));
    }
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".config/gamesir_connect/vuex.json"))
}

fn data_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.is_empty()
    {
        return Some(PathBuf::from(xdg).join("kontrollerpad"));
    }
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".local/share/kontrollerpad"))
}

/// Parses a `#RRGGBB` string into `[r, g, b]`.
pub fn parse_hex_rgb(s: &str) -> Option<[u8; 3]> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Formats `[r, g, b]` as lowercase `#rrggbb` (matching GameSir Connect's `vuex.json`).
pub fn format_hex_rgb([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Serializes a Cyclone 2 [`Profile`] into the official GameSir Connect JSON schema.
pub fn export_profile_json(profile: &Profile) -> Json {
    export_profile_with(|f| profile.get(f))
}

/// Serializes any profile getter (e.g. effective base + staged state) to JSON.
pub fn export_profile_with(get: impl Fn(FieldId) -> Value) -> Json {
    let name = match get(FieldId::Name) {
        Value::Name(s) => s,
        _ => String::new(),
    };

    let motor_level = |m: Motor| match get(FieldId::Motor(m)) {
        Value::Motor(pct) => (pct.min(100) / 25) as u64,
        _ => 3,
    };
    let audio_bool = |a: Audio| matches!(get(FieldId::Audio(a)), Value::Bool(true));
    let audio_byte = |a: Audio| match get(FieldId::Audio(a)) {
        Value::Byte(v) => v as u64,
        _ => 0,
    };
    let ext_bool = |e: Extend| matches!(get(FieldId::Extend(e)), Value::Bool(true));
    let ext_byte = |e: Extend| match get(FieldId::Extend(e)) {
        Value::Byte(v) => v as u64,
        _ => 0,
    };

    let mut key_profiles = Map::new();
    for button in Button::ALL {
        let map_keys: Vec<String> = match get(FieldId::KeyMap(button)) {
            Value::KeyMap(codes) => codes
                .into_iter()
                .filter_map(|c| c.name().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        };
        let turbo = match get(FieldId::KeyTurbo(button)) {
            Value::Turbo(v) => v,
            _ => 0,
        };
        let toggle = matches!(get(FieldId::KeyToggle(button)), Value::Bool(true));
        let mut obj = Map::new();
        obj.insert(
            "key".to_owned(),
            json!({
                "turbo": turbo,
                "mapKeys": map_keys,
                "toggleOnPress": toggle,
            }),
        );
        if let Some(paddle) = match button {
            Button::L4 => Some(Paddle::L4),
            Button::R4 => Some(Paddle::R4),
            _ => None,
        } && let Value::Macro(mac) = get(FieldId::Macro(paddle))
        {
            let steps: Vec<Json> = mac
                .steps
                .iter()
                .map(|s| {
                    json!({
                        "key": s.key.name().unwrap_or("NC"),
                        "hold": s.hold,
                        "delay": s.delay,
                    })
                })
                .collect();
            obj.insert(
                "macro".to_owned(),
                json!({
                    "isPressToTrigger": mac.press_to_trigger,
                    "cycle": mac.cycle,
                    "cycleTime": mac.cycle_time,
                    "steps": steps,
                }),
            );
        }
        if let Some(trig) = match button {
            Button::L2 => Some(Trigger::Left),
            Button::R2 => Some(Trigger::Right),
            _ => None,
        } {
            let analog = Analog::Trigger(trig);
            let dz = match get(FieldId::Deadzone(analog)) {
                Value::Deadzone(d) => d,
                _ => default_trigger_dz(),
            };
            let curve = match get(FieldId::Curve(analog)) {
                Value::Curve(c) => c,
                _ => default_curve(),
            };
            let hair = match get(FieldId::HairTrigger(trig)) {
                Value::HairTrigger(h) => h,
                _ => HairTrigger {
                    enabled: false,
                    mode: 1,
                    begin: 10,
                    end: 90,
                },
            };
            obj.insert("deadzone".to_owned(), encode_deadzone(&dz));
            obj.insert("curve".to_owned(), encode_curve(&curve, &dz));
            obj.insert(
                "hairTrigger".to_owned(),
                json!({
                    "enabled": hair.enabled,
                    "mode": hair.mode,
                    "beginRange": hair.begin,
                    "endRange": hair.end,
                }),
            );
        }
        key_profiles.insert(button.js_name().to_owned(), Json::Object(obj));
    }

    let mut sticks = Map::new();
    for stick in Stick::ALL {
        let analog = Analog::Stick(stick);
        let raw = matches!(get(FieldId::StickRaw(stick)), Value::Bool(true));
        let dz = match get(FieldId::Deadzone(analog)) {
            Value::Deadzone(d) => d,
            _ => default_stick_dz(),
        };
        let curve = match get(FieldId::Curve(analog)) {
            Value::Curve(c) => c,
            _ => default_curve(),
        };
        let out = match get(FieldId::StickOutput(stick)) {
            Value::Output(o) => o,
            _ => default_output_for(if stick == Stick::Left { 1 } else { 2 }),
        };
        let key = match stick {
            Stick::Left => "Left",
            Stick::Right => "Right",
        };
        sticks.insert(
            key.to_owned(),
            json!({
                "rawEnabled": raw,
                "deadzone": encode_deadzone(&dz),
                "curve": encode_curve(&curve, &dz),
                "advanceMap": encode_output(&out),
            }),
        );
    }

    let mut motion = Map::new();
    for kind in MotionKind::ALL {
        let analog = Analog::Motion(kind);
        let act = match get(FieldId::MotionActivation(kind)) {
            Value::Byte(v) => v,
            _ => 0,
        };
        let ori = match get(FieldId::MotionOrientation(kind)) {
            Value::Byte(v) => v,
            _ => 0,
        };
        let trig_key = match get(FieldId::MotionKey(kind)) {
            Value::Key(k) => k.name().unwrap_or("NC"),
            _ => "NC",
        };
        let dz = match get(FieldId::Deadzone(analog)) {
            Value::Deadzone(d) => d,
            _ => default_stick_dz(),
        };
        let curve = match get(FieldId::Curve(analog)) {
            Value::Curve(c) => c,
            _ => default_curve(),
        };
        let out = match get(FieldId::MotionOutput(kind)) {
            Value::Output(o) => o,
            _ => default_output_for(if kind == MotionKind::Aim { 1 } else { 2 }),
        };
        let key = match kind {
            MotionKind::Aim => "Aim",
            MotionKind::Tilt => "Tilt",
        };
        motion.insert(
            key.to_owned(),
            json!({
                "activateBehavior": act,
                "orientation": ori,
                "triggerKey": trig_key,
                "deadzone": encode_deadzone(&dz),
                "curve": encode_curve(&curve, &dz),
                "advanceMap": encode_output(&out),
            }),
        );
    }

    json!({
        "ProfileName": name,
        "BasicInfo": {
            "motor": {
                "leftMotor": motor_level(Motor::Left),
                "rightMotor": motor_level(Motor::Right),
                "ltMotor": motor_level(Motor::LeftTrigger),
                "rtMotor": motor_level(Motor::RightTrigger),
            },
            "audio": {
                "audioEnable": audio_bool(Audio::Enable),
                "audioVolume": audio_byte(Audio::Volume),
                "audioMixer": audio_byte(Audio::Mixer),
                "micMute": audio_byte(Audio::MicMute),
                "micSensitivity": audio_byte(Audio::MicSensitivity),
            },
            "extend": {
                "shiftEnable": ext_bool(Extend::ShiftEnable),
                "shiftValue": ext_byte(Extend::ShiftValue),
                "dpadDiagonalLockEnable": ext_bool(Extend::DpadDiagonalLock),
                "xinputAbxyChange": ext_bool(Extend::XinputAbxySwap),
                "switchAbxyChange": ext_bool(Extend::SwitchAbxySwap),
                "reportRate": ext_byte(Extend::ReportRate),
            },
        },
        "KeyProfiles": Json::Object(key_profiles),
        "Sticks": Json::Object(sticks),
        "Motion": Json::Object(motion),
    })
}

/// Serializes a Cyclone 2 [`LightProfile`] into the official GameSir Connect `profileLight` JSON.
pub fn export_light_json(light: &LightProfile) -> Json {
    export_light_with(|f| light.get(f))
}

/// Serializes any light getter (e.g. effective base + staged light state) to JSON.
pub fn export_light_with(get: impl Fn(LightField) -> LightValue) -> Json {
    let byte = |f| match get(f) {
        LightValue::Byte(v) => v,
        _ => 0,
    };
    let flag = |f| matches!(get(f), LightValue::Bool(true));
    let rgb = |f| match get(f) {
        LightValue::Rgb(c) => format_hex_rgb(c),
        _ => "#000000".to_owned(),
    };

    let mut light_obj = Map::new();
    light_obj.insert(
        "ConfigIndex".to_owned(),
        json!(byte(LightField::ActiveSlot)),
    );
    for slot in 0..SLOTS as u8 {
        let mut anim = Map::new();
        anim.insert(
            "KeyFrameCount".to_owned(),
            json!(byte(LightField::Kind(slot))),
        );
        anim.insert(
            "EffectCount".to_owned(),
            json!(byte(LightField::EffectCount(slot))),
        );
        anim.insert("Speed".to_owned(), json!(byte(LightField::Speed(slot))));
        anim.insert(
            "Brightness".to_owned(),
            json!(byte(LightField::Brightness(slot))),
        );
        for frame in 0..FRAMES as u8 {
            let mut fr = Map::new();
            for zone in Zone::ALL {
                fr.insert(
                    format!("RGB{}", zone.index()),
                    json!(rgb(LightField::Frame { slot, frame, zone })),
                );
            }
            anim.insert(format!("Frame{frame}"), Json::Object(fr));
        }
        light_obj.insert(format!("Animation{slot}"), Json::Object(anim));
    }
    light_obj.insert(
        "AudioReactiveMode".to_owned(),
        json!(flag(LightField::AudioReactive)),
    );
    light_obj.insert(
        "UserEffectIndex".to_owned(),
        json!(byte(LightField::UserEffectIndex)),
    );
    light_obj.insert("ProfileLed".to_owned(), json!(rgb(LightField::ProfileLed)));
    light_obj.insert(
        "RaiseWakeUp".to_owned(),
        json!(flag(LightField::RaiseWakeUp)),
    );
    light_obj.insert(
        "StandbyTime".to_owned(),
        json!(byte(LightField::StandbyTime)),
    );
    json!({ "Light": Json::Object(light_obj) })
}

/// Parses a Cyclone 2 profile JSON object (from GameSir Connect `vuex.json` or KontrollerPad
/// export) into `gamesir-proto` edits.
pub fn parse_profile_json(val: &Json) -> Result<Vec<(FieldId, Value)>, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| "Profile JSON must be an object".to_owned())?;
    if !obj.contains_key("KeyProfiles")
        && !obj.contains_key("BasicInfo")
        && !obj.contains_key("Sticks")
        && !obj.contains_key("Motion")
    {
        return Err("JSON does not contain Cyclone 2 profile sections".to_owned());
    }

    let mut edits = Vec::new();
    if let Some(name) = obj.get("ProfileName").and_then(Json::as_str) {
        edits.push((FieldId::Name, Value::Name(name.to_owned())));
    }

    if let Some(basic) = obj.get("BasicInfo").and_then(Json::as_object) {
        if let Some(motor) = basic.get("motor").and_then(Json::as_object) {
            for (m, key) in [
                (Motor::Left, "leftMotor"),
                (Motor::Right, "rightMotor"),
                (Motor::LeftTrigger, "ltMotor"),
                (Motor::RightTrigger, "rtMotor"),
            ] {
                if let Some(raw) = motor.get(key).and_then(Json::as_u64) {
                    // GameSir `BasicInfo.motor.*` stores 0..=4 level (25% steps); accept 0..=100 too.
                    let pct = if raw <= 4 {
                        (raw as u8) * 25
                    } else {
                        (raw.min(100) as u8) / 25 * 25
                    };
                    edits.push((FieldId::Motor(m), Value::Motor(pct)));
                }
            }
        }
        if let Some(audio) = basic.get("audio").and_then(Json::as_object) {
            if let Some(b) = audio.get("audioEnable").and_then(Json::as_bool) {
                edits.push((FieldId::Audio(Audio::Enable), Value::Bool(b)));
            }
            for (a, key) in [
                (Audio::Volume, "audioVolume"),
                (Audio::Mixer, "audioMixer"),
                (Audio::MicMute, "micMute"),
                (Audio::MicSensitivity, "micSensitivity"),
            ] {
                if let Some(v) = audio.get(key).and_then(Json::as_u64) {
                    edits.push((FieldId::Audio(a), Value::Byte(v.min(255) as u8)));
                }
            }
        }
        if let Some(ext) = basic.get("extend").and_then(Json::as_object) {
            for (e, key) in [
                (Extend::ShiftEnable, "shiftEnable"),
                (Extend::DpadDiagonalLock, "dpadDiagonalLockEnable"),
                (Extend::XinputAbxySwap, "xinputAbxyChange"),
                (Extend::SwitchAbxySwap, "switchAbxyChange"),
            ] {
                if let Some(b) = ext.get(key).and_then(Json::as_bool) {
                    edits.push((FieldId::Extend(e), Value::Bool(b)));
                }
            }
            for (e, key) in [
                (Extend::ShiftValue, "shiftValue"),
                (Extend::ReportRate, "reportRate"),
            ] {
                if let Some(v) = ext.get(key).and_then(Json::as_u64) {
                    edits.push((FieldId::Extend(e), Value::Byte(v.min(255) as u8)));
                }
            }
        }
    }

    if let Some(keys) = obj.get("KeyProfiles").and_then(Json::as_object) {
        for button in Button::ALL {
            let Some(entry) = keys.get(button.js_name()).and_then(Json::as_object) else {
                continue;
            };
            if let Some(kobj) = entry.get("key").and_then(Json::as_object) {
                if let Some(arr) = kobj.get("mapKeys").and_then(Json::as_array) {
                    let mapped: Vec<KeyCode> = arr
                        .iter()
                        .filter_map(Json::as_str)
                        .filter_map(KeyCode::from_name)
                        .take(MAX_MAP_KEYS)
                        .collect();
                    edits.push((FieldId::KeyMap(button), Value::KeyMap(mapped)));
                }
                if let Some(t) = kobj.get("turbo").and_then(Json::as_u64) {
                    edits.push((FieldId::KeyTurbo(button), Value::Turbo(t.min(30) as u8)));
                }
                if let Some(tog) = kobj.get("toggleOnPress").and_then(Json::as_bool) {
                    edits.push((FieldId::KeyToggle(button), Value::Bool(tog)));
                }
            }
            if let Some(paddle) = match button {
                Button::L4 => Some(Paddle::L4),
                Button::R4 => Some(Paddle::R4),
                _ => None,
            } && let Some(mobj) = entry.get("macro").and_then(Json::as_object)
            {
                let steps: Vec<MacroStep> = mobj
                    .get("steps")
                    .and_then(Json::as_array)
                    .map(|arr| {
                        arr.iter()
                            .take(MAX_STEPS)
                            .filter_map(|s| {
                                let so = s.as_object()?;
                                let key = so
                                    .get("key")
                                    .and_then(Json::as_str)
                                    .and_then(KeyCode::from_name)
                                    .unwrap_or(KeyCode::NC);
                                let hold = so
                                    .get("hold")
                                    .and_then(Json::as_u64)
                                    .unwrap_or(100)
                                    .min(u16::MAX as u64)
                                    as u16;
                                let delay = so
                                    .get("delay")
                                    .and_then(Json::as_u64)
                                    .unwrap_or(0)
                                    .min(u16::MAX as u64)
                                    as u16;
                                Some(MacroStep { key, hold, delay })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let mac = Macro {
                    press_to_trigger: mobj
                        .get("isPressToTrigger")
                        .and_then(Json::as_bool)
                        .unwrap_or(false),
                    cycle: mobj.get("cycle").and_then(Json::as_bool).unwrap_or(false),
                    cycle_time: mobj
                        .get("cycleTime")
                        .and_then(Json::as_u64)
                        .unwrap_or(0)
                        .min(u16::MAX as u64) as u16,
                    steps,
                };
                edits.push((FieldId::Macro(paddle), Value::Macro(mac)));
            }
            if let Some(trig) = match button {
                Button::L2 => Some(Trigger::Left),
                Button::R2 => Some(Trigger::Right),
                _ => None,
            } {
                let analog = Analog::Trigger(trig);
                let dz = entry
                    .get("deadzone")
                    .and_then(decode_deadzone)
                    .unwrap_or_else(default_trigger_dz);
                if entry.contains_key("deadzone") {
                    edits.push((FieldId::Deadzone(analog), Value::Deadzone(dz)));
                }
                if let Some(curve) = entry.get("curve").and_then(|c| decode_curve(c, &dz)) {
                    edits.push((FieldId::Curve(analog), Value::Curve(curve)));
                }
                if let Some(hobj) = entry.get("hairTrigger").and_then(Json::as_object) {
                    let hair = HairTrigger {
                        enabled: hobj.get("enabled").and_then(Json::as_bool).unwrap_or(false),
                        mode: hobj
                            .get("mode")
                            .and_then(Json::as_u64)
                            .unwrap_or(1)
                            .min(255) as u8,
                        begin: hobj
                            .get("beginRange")
                            .and_then(Json::as_u64)
                            .unwrap_or(10)
                            .min(100) as u8,
                        end: hobj
                            .get("endRange")
                            .and_then(Json::as_u64)
                            .unwrap_or(90)
                            .min(100) as u8,
                    };
                    edits.push((FieldId::HairTrigger(trig), Value::HairTrigger(hair)));
                }
            }
        }
    }

    if let Some(sticks) = obj.get("Sticks").and_then(Json::as_object) {
        for (stick, key) in [(Stick::Left, "Left"), (Stick::Right, "Right")] {
            let Some(sobj) = sticks.get(key).and_then(Json::as_object) else {
                continue;
            };
            let analog = Analog::Stick(stick);
            if let Some(raw) = sobj.get("rawEnabled").and_then(Json::as_bool) {
                edits.push((FieldId::StickRaw(stick), Value::Bool(raw)));
            }
            let dz = sobj
                .get("deadzone")
                .and_then(decode_deadzone)
                .unwrap_or_else(default_stick_dz);
            if sobj.contains_key("deadzone") {
                edits.push((FieldId::Deadzone(analog), Value::Deadzone(dz)));
            }
            if let Some(curve) = sobj.get("curve").and_then(|c| decode_curve(c, &dz)) {
                edits.push((FieldId::Curve(analog), Value::Curve(curve)));
            }
            let def_kind = if stick == Stick::Left { 1 } else { 2 };
            if let Some(out) = sobj
                .get("advanceMap")
                .and_then(|o| decode_output(o, def_kind))
            {
                edits.push((FieldId::StickOutput(stick), Value::Output(out)));
            }
        }
    }

    if let Some(motion) = obj.get("Motion").and_then(Json::as_object) {
        for (kind, key) in [(MotionKind::Aim, "Aim"), (MotionKind::Tilt, "Tilt")] {
            let Some(mobj) = motion.get(key).and_then(Json::as_object) else {
                continue;
            };
            let analog = Analog::Motion(kind);
            if let Some(act) = mobj.get("activateBehavior").and_then(Json::as_u64) {
                edits.push((
                    FieldId::MotionActivation(kind),
                    Value::Byte(act.min(255) as u8),
                ));
            }
            if let Some(ori) = mobj.get("orientation").and_then(Json::as_u64) {
                edits.push((
                    FieldId::MotionOrientation(kind),
                    Value::Byte(ori.min(255) as u8),
                ));
            }
            if let Some(tk) = mobj
                .get("triggerKey")
                .and_then(Json::as_str)
                .and_then(KeyCode::from_name)
            {
                edits.push((FieldId::MotionKey(kind), Value::Key(tk)));
            }
            let dz = mobj
                .get("deadzone")
                .and_then(decode_deadzone)
                .unwrap_or_else(default_stick_dz);
            if mobj.contains_key("deadzone") {
                edits.push((FieldId::Deadzone(analog), Value::Deadzone(dz)));
            }
            if let Some(curve) = mobj.get("curve").and_then(|c| decode_curve(c, &dz)) {
                edits.push((FieldId::Curve(analog), Value::Curve(curve)));
            }
            let def_kind = if kind == MotionKind::Aim { 1 } else { 2 };
            if let Some(out) = mobj
                .get("advanceMap")
                .and_then(|o| decode_output(o, def_kind))
            {
                edits.push((FieldId::MotionOutput(kind), Value::Output(out)));
            }
        }
    }

    Ok(edits)
}

/// Parses a Cyclone 2 `profileLight` JSON object (`{ "Light": { ... } }` or inner `{ ... }`)
/// into `gamesir-proto` light edits.
pub fn parse_light_json(val: &Json) -> Result<Vec<(LightField, LightValue)>, String> {
    let root = val
        .as_object()
        .ok_or_else(|| "Light JSON must be an object".to_owned())?;
    let light = root.get("Light").and_then(Json::as_object).unwrap_or(root);
    if !light.contains_key("ConfigIndex") && !light.contains_key("Animation0") {
        return Err("JSON does not contain Cyclone 2 Light data".to_owned());
    }

    let mut edits = Vec::new();
    if let Some(idx) = light.get("ConfigIndex").and_then(Json::as_u64) {
        let clamped = if idx > 3 { 0 } else { idx as u8 };
        edits.push((LightField::ActiveSlot, LightValue::Byte(clamped)));
    }
    for slot in 0..SLOTS as u8 {
        let Some(anim) = light
            .get(&format!("Animation{slot}"))
            .and_then(Json::as_object)
        else {
            continue;
        };
        if let Some(v) = anim.get("KeyFrameCount").and_then(Json::as_u64) {
            edits.push((
                LightField::Kind(slot),
                LightValue::Byte((v as u8).clamp(1, FRAMES as u8)),
            ));
        }
        if let Some(v) = anim.get("EffectCount").and_then(Json::as_u64) {
            edits.push((
                LightField::EffectCount(slot),
                LightValue::Byte(v.min(255) as u8),
            ));
        }
        if let Some(v) = anim.get("Speed").and_then(Json::as_u64) {
            edits.push((
                LightField::Speed(slot),
                LightValue::Byte((v as u8).clamp(1, 20)),
            ));
        }
        if let Some(v) = anim.get("Brightness").and_then(Json::as_u64) {
            edits.push((
                LightField::Brightness(slot),
                LightValue::Byte(v.min(100) as u8),
            ));
        }
        for frame in 0..FRAMES as u8 {
            let Some(fr) = anim.get(&format!("Frame{frame}")).and_then(Json::as_object) else {
                continue;
            };
            for zone in Zone::ALL {
                if let Some(rgb) = fr
                    .get(&format!("RGB{}", zone.index()))
                    .and_then(Json::as_str)
                    .and_then(parse_hex_rgb)
                {
                    edits.push((
                        LightField::Frame { slot, frame, zone },
                        LightValue::Rgb(rgb),
                    ));
                }
            }
        }
    }
    if let Some(b) = light.get("AudioReactiveMode").and_then(Json::as_bool) {
        edits.push((LightField::AudioReactive, LightValue::Bool(b)));
    }
    if let Some(v) = light.get("UserEffectIndex").and_then(Json::as_u64) {
        edits.push((
            LightField::UserEffectIndex,
            LightValue::Byte(v.min(255) as u8),
        ));
    }
    if let Some(rgb) = light
        .get("ProfileLed")
        .and_then(Json::as_str)
        .and_then(parse_hex_rgb)
    {
        edits.push((LightField::ProfileLed, LightValue::Rgb(rgb)));
    }
    if let Some(b) = light.get("RaiseWakeUp").and_then(Json::as_bool) {
        edits.push((LightField::RaiseWakeUp, LightValue::Bool(b)));
    }
    if let Some(v) = light.get("StandbyTime").and_then(Json::as_u64) {
        edits.push((LightField::StandbyTime, LightValue::Byte(v.min(255) as u8)));
    }

    Ok(edits)
}

/// Reads a GameSir Connect `vuex.json` file and extracts all Cyclone 2 profiles, lighting, and
/// saved custom color swatches.
pub fn load_gamesir_vuex(path: &Path) -> Result<GameSirImport, String> {
    let raw =
        fs::read_to_string(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let root: Json = serde_json::from_str(&raw).map_err(|e| format!("Invalid vuex.json: {e}"))?;
    let app = root
        .get("state")
        .and_then(|s| s.get("AppModel"))
        .ok_or_else(|| "vuex.json missing state.AppModel".to_owned())?;
    let devices = app
        .get("Devices")
        .and_then(Json::as_array)
        .ok_or_else(|| "vuex.json missing Devices list".to_owned())?;
    let dev = devices
        .iter()
        .find(|d| {
            d.get("productType").and_then(Json::as_str) == Some("C2")
                || d.get("model").and_then(Json::as_str) == Some("C2")
        })
        .ok_or_else(|| "No Cyclone 2 (C2) device found in vuex.json".to_owned())?;

    let mut profiles = Vec::new();
    for (label, key) in [
        ("GameSir Profile 1", "profile1"),
        ("GameSir Profile 2", "profile2"),
        ("GameSir Profile 3", "profile3"),
        ("GameSir Profile 4", "profile4"),
        ("GameSir Shift", "profileShift"),
    ] {
        if let Some(pjson) = dev.get(key)
            && let Ok(edits) = parse_profile_json(pjson)
        {
            profiles.push(GameSirProfileEntry {
                label: label.to_owned(),
                key: key.to_owned(),
                edits,
            });
        }
    }

    let light = dev
        .get("profileLight")
        .and_then(|l| parse_light_json(l).ok());

    let swatches = app
        .get("customizeColors")
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Json::as_str)
                .filter_map(parse_hex_rgb)
                .take(SWATCH_COUNT)
                .collect()
        })
        .unwrap_or_default();

    Ok(GameSirImport {
        source_path: path.to_path_buf(),
        profiles,
        light,
        swatches,
    })
}

/// Copies all Cyclone 2 profiles and lights from `vuex_path` into `profiles_dir` as named
/// KontrollerPad JSON presets. Returns how many files were written.
pub fn copy_gamesir_profiles_to_dir(
    vuex_path: &Path,
    profiles_dir: &Path,
) -> Result<usize, String> {
    let raw = fs::read_to_string(vuex_path)
        .map_err(|e| format!("Failed to read {}: {e}", vuex_path.display()))?;
    let root: Json = serde_json::from_str(&raw).map_err(|e| format!("Invalid vuex.json: {e}"))?;
    let dev = root
        .get("state")
        .and_then(|s| s.get("AppModel"))
        .and_then(|a| a.get("Devices"))
        .and_then(Json::as_array)
        .and_then(|ds| {
            ds.iter().find(|d| {
                d.get("productType").and_then(Json::as_str) == Some("C2")
                    || d.get("model").and_then(Json::as_str) == Some("C2")
            })
        })
        .ok_or_else(|| "No Cyclone 2 (C2) device found in vuex.json".to_owned())?;

    fs::create_dir_all(profiles_dir)
        .map_err(|e| format!("Could not create {}: {e}", profiles_dir.display()))?;

    let mut written = 0;
    for (name, key) in [
        ("GameSir Profile 1", "profile1"),
        ("GameSir Profile 2", "profile2"),
        ("GameSir Profile 3", "profile3"),
        ("GameSir Profile 4", "profile4"),
        ("GameSir Shift", "profileShift"),
    ] {
        if let Some(pjson) = dev.get(key)
            && parse_profile_json(pjson).is_ok()
        {
            // Strip `_RawProfile` bloat while preserving the exact official profile schema.
            let mut clean = pjson.clone();
            if let Some(map) = clean.as_object_mut() {
                map.remove("_RawProfile");
            }
            save_preset_json(profiles_dir, name, &clean)?;
            written += 1;
        }
    }
    if let Some(ljson) = dev.get("profileLight")
        && parse_light_json(ljson).is_ok()
    {
        save_preset_json(profiles_dir, "GameSir Lights", ljson)?;
        written += 1;
    }
    Ok(written)
}

/// Saves a JSON preset under `dir/<safe-name>.json`.
pub fn save_preset_json(dir: &Path, name: &str, json: &Json) -> Result<PathBuf, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Preset name cannot be empty".to_owned());
    }
    fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let slug = sanitize_filename(trimmed);
    let path = dir.join(format!("{slug}.json"));
    let body = serde_json::to_string_pretty(json)
        .map_err(|e| format!("Failed to serialize preset: {e}"))?;
    fs::write(&path, body).map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    Ok(path)
}

/// Lists all saved presets in `dir`, sorted by name.
pub fn list_presets(dir: &Path) -> Vec<SavedPreset> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Json>(&raw) else {
            continue;
        };
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Preset")
            .replace('_', " ");
        if let Ok(edits) = parse_light_json(&json) {
            let slot = edits
                .iter()
                .find_map(|(f, v)| match (f, v) {
                    (LightField::ActiveSlot, LightValue::Byte(s)) => Some(*s + 1),
                    _ => None,
                })
                .unwrap_or(1);
            out.push(SavedPreset {
                name,
                kind: PresetKind::Light,
                path,
                summary: format!("Lights · Slot {slot}"),
            });
        } else if let Ok(edits) = parse_profile_json(&json) {
            let remaps = edits
                .iter()
                .filter(|(f, v)| match (f, v) {
                    (FieldId::KeyMap(btn), Value::KeyMap(k)) if !k.is_empty() => {
                        let own = KeyCode::from_name(btn.js_name());
                        !(k.len() == 1 && Some(k[0]) == own)
                    }
                    _ => false,
                })
                .count();
            let summary = if remaps == 0 {
                "Profile · Default bindings".to_owned()
            } else if remaps == 1 {
                "Profile · 1 remapped button".to_owned()
            } else {
                format!("Profile · {remaps} remapped buttons")
            };
            out.push(SavedPreset {
                name,
                kind: PresetKind::Profile,
                path,
                summary,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Deletes a preset file.
pub fn delete_preset(path: &Path) -> Result<(), String> {
    fs::remove_file(path).map_err(|e| format!("Failed to delete {}: {e}", path.display()))
}

/// Loads saved custom RGB swatches (up to [`SWATCH_COUNT`]).
pub fn load_swatches(path: &Path) -> Vec<[u8; 3]> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(Json::Array(arr)) = serde_json::from_str::<Json>(&raw) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(Json::as_str)
        .filter_map(parse_hex_rgb)
        .take(SWATCH_COUNT)
        .collect()
}

/// Persists custom RGB swatches (up to [`SWATCH_COUNT`]) as `#rrggbb` JSON array.
pub fn save_swatches(path: &Path, swatches: &[[u8; 3]]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
    }
    let list: Vec<String> = swatches
        .iter()
        .take(SWATCH_COUNT)
        .map(|&rgb| format_hex_rgb(rgb))
        .collect();
    let body = serde_json::to_string_pretty(&list)
        .map_err(|e| format!("Failed to serialize swatches: {e}"))?;
    fs::write(path, body).map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

fn sanitize_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == ' ' {
            out.push(if ch == ' ' { '_' } else { ch });
        }
    }
    if out.is_empty() {
        "preset".to_owned()
    } else {
        out
    }
}

fn default_stick_dz() -> Deadzone {
    Deadzone {
        begin: 10,
        end: 100,
        anti_begin: 0,
        anti_end: 100,
    }
}

fn default_trigger_dz() -> Deadzone {
    Deadzone {
        begin: 5,
        end: 95,
        anti_begin: 0,
        anti_end: 100,
    }
}

fn default_curve() -> Curve {
    Curve {
        kind: 0,
        curvature: 100,
        points: [
            CurvePoint { x: 64, y: 64 },
            CurvePoint { x: 128, y: 128 },
            CurvePoint { x: 191, y: 191 },
        ],
    }
}

fn default_output_for(kind: u8) -> Output {
    Output {
        kind,
        invert_x: false,
        invert_y: false,
        cross: 0,
        axis_ratio: 50,
        mouse_dpi: 50,
        wheel: Wheel {
            center: KeyCode::NC,
            up: KeyCode::NC,
            down: KeyCode::NC,
            left: KeyCode::NC,
            right: KeyCode::NC,
        },
    }
}

fn encode_deadzone(dz: &Deadzone) -> Json {
    json!({
        "beginDeadzone": dz.begin,
        "endDeadzone": dz.end,
        "beginAntiDeadzone": dz.anti_begin,
        "endAntiDeadzone": dz.anti_end,
    })
}

fn decode_deadzone(val: &Json) -> Option<Deadzone> {
    let o = val.as_object()?;
    Some(Deadzone {
        begin: o.get("beginDeadzone")?.as_u64()?.min(100) as u8,
        end: o.get("endDeadzone")?.as_u64()?.min(100) as u8,
        anti_begin: o
            .get("beginAntiDeadzone")
            .and_then(Json::as_u64)
            .unwrap_or(0)
            .min(100) as u8,
        anti_end: o
            .get("endAntiDeadzone")
            .and_then(Json::as_u64)
            .unwrap_or(100)
            .min(100) as u8,
    })
}

fn encode_curve(curve: &Curve, dz: &Deadzone) -> Json {
    let pts: Vec<Json> = curve
        .points
        .iter()
        .map(|p| {
            let (x, y) = p.percent(dz);
            json!({ "x": x, "y": y })
        })
        .collect();
    json!({
        "type": curve.kind,
        "curvature": curve.curvature,
        "points": pts,
    })
}

fn decode_curve(val: &Json, dz: &Deadzone) -> Option<Curve> {
    let o = val.as_object()?;
    let kind = o.get("type")?.as_u64()?.min(3) as u8;
    let curvature = o
        .get("curvature")
        .and_then(Json::as_u64)
        .unwrap_or(100)
        .min(100) as u8;
    let arr = o.get("points").and_then(Json::as_array);
    let mut points = [
        CurvePoint::from_percent(25, 25, dz),
        CurvePoint::from_percent(50, 50, dz),
        CurvePoint::from_percent(75, 75, dz),
    ];
    if let Some(arr) = arr {
        for (i, p) in arr.iter().take(3).enumerate() {
            if let (Some(x), Some(y)) = (
                p.get("x").and_then(Json::as_u64),
                p.get("y").and_then(Json::as_u64),
            ) {
                points[i] = CurvePoint::from_percent(x.min(100) as u8, y.min(100) as u8, dz);
            }
        }
    }
    Some(Curve {
        kind,
        curvature,
        points,
    })
}

fn encode_output(out: &Output) -> Json {
    let key_str = |k: KeyCode| {
        if k == KeyCode::NC {
            ""
        } else {
            k.name().unwrap_or("")
        }
    };
    json!({
        "outputType": out.kind,
        "reverseHorizontal": out.invert_x,
        "reverseVertical": out.invert_y,
        "cross": out.cross,
        "axisRatio": out.axis_ratio,
        "mouseDpi": out.mouse_dpi,
        "wheelMapping": {
            "outline": key_str(out.wheel.center),
            "up": key_str(out.wheel.up),
            "under": key_str(out.wheel.down),
            "left": key_str(out.wheel.left),
            "right": key_str(out.wheel.right),
        },
    })
}

fn decode_output(val: &Json, default_kind: u8) -> Option<Output> {
    let o = val.as_object()?;
    let wm = o.get("wheelMapping").and_then(Json::as_object);
    let wheel_key = |field: &str| {
        wm.and_then(|m| m.get(field))
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .and_then(KeyCode::from_name)
            .unwrap_or(KeyCode::NC)
    };
    Some(Output {
        kind: o
            .get("outputType")
            .and_then(Json::as_u64)
            .unwrap_or(u64::from(default_kind))
            .min(255) as u8,
        invert_x: o
            .get("reverseHorizontal")
            .and_then(Json::as_bool)
            .unwrap_or(false),
        invert_y: o
            .get("reverseVertical")
            .and_then(Json::as_bool)
            .unwrap_or(false),
        cross: o.get("cross").and_then(Json::as_u64).unwrap_or(0).min(100) as u8,
        axis_ratio: o
            .get("axisRatio")
            .and_then(Json::as_u64)
            .unwrap_or(50)
            .min(100) as u8,
        mouse_dpi: o
            .get("mouseDpi")
            .and_then(Json::as_u64)
            .unwrap_or(50)
            .min(100) as u8,
        wheel: Wheel {
            center: wheel_key("outline"),
            up: wheel_key("up"),
            down: wheel_key("under"),
            left: wheel_key("left"),
            right: wheel_key("right"),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamesir_proto::bank::{Bank, Slot};
    use gamesir_proto::image::Image;

    #[test]
    fn profile_json_round_trips_all_edited_fields() {
        let bank = Bank::Profile(Slot::new(1).unwrap());
        let base = Image::new(bank, vec![0; bank.image_len()]).unwrap();
        let edited = Profile::apply(
            &base,
            &[
                (FieldId::Name, Value::Name("FPS".to_owned())),
                (FieldId::KeyMap(Button::L4), Value::KeyMap(vec![KeyCode(9)])),
                (FieldId::KeyTurbo(Button::A), Value::Turbo(15)),
                (FieldId::KeyToggle(Button::B), Value::Bool(true)),
                (FieldId::Motor(Motor::LeftTrigger), Value::Motor(75)),
                (FieldId::StickRaw(Stick::Left), Value::Bool(true)),
                (
                    FieldId::HairTrigger(Trigger::Right),
                    Value::HairTrigger(HairTrigger {
                        enabled: true,
                        mode: 1,
                        begin: 1,
                        end: 25,
                    }),
                ),
                (
                    FieldId::Macro(Paddle::R4),
                    Value::Macro(Macro {
                        press_to_trigger: true,
                        cycle: true,
                        cycle_time: 250,
                        steps: vec![MacroStep {
                            key: KeyCode(10),
                            hold: 80,
                            delay: 40,
                        }],
                    }),
                ),
            ],
        );
        let prof = Profile::decode(&edited);
        let json = export_profile_json(&prof);
        let parsed = parse_profile_json(&json).expect("valid exported json");
        let reapplied = Profile::decode(&Profile::apply(&base, &parsed));

        assert_eq!(reapplied.get(FieldId::Name), Value::Name("FPS".to_owned()));
        assert_eq!(
            reapplied.get(FieldId::KeyMap(Button::L4)),
            Value::KeyMap(vec![KeyCode(9)])
        );
        assert_eq!(
            reapplied.get(FieldId::KeyTurbo(Button::A)),
            Value::Turbo(15)
        );
        assert_eq!(
            reapplied.get(FieldId::KeyToggle(Button::B)),
            Value::Bool(true)
        );
        assert_eq!(
            reapplied.get(FieldId::Motor(Motor::LeftTrigger)),
            Value::Motor(75)
        );
        assert_eq!(
            reapplied.get(FieldId::StickRaw(Stick::Left)),
            Value::Bool(true)
        );
        assert_eq!(
            reapplied.get(FieldId::HairTrigger(Trigger::Right)),
            Value::HairTrigger(HairTrigger {
                enabled: true,
                mode: 1,
                begin: 1,
                end: 25,
            })
        );
        assert_eq!(
            reapplied.get(FieldId::Macro(Paddle::R4)),
            prof.get(FieldId::Macro(Paddle::R4))
        );
    }

    #[test]
    fn light_json_round_trips_slots_and_options() {
        let base = Image::new(Bank::Light, vec![0; Bank::Light.image_len()]).unwrap();
        let edited = LightProfile::apply(
            &base,
            &[
                (LightField::ActiveSlot, LightValue::Byte(3)),
                (LightField::Kind(3), LightValue::Byte(1)),
                (LightField::Brightness(3), LightValue::Byte(85)),
                (LightField::Speed(3), LightValue::Byte(12)),
                (
                    LightField::Frame {
                        slot: 3,
                        frame: 0,
                        zone: Zone::LeftGrip,
                    },
                    LightValue::Rgb([0x03, 0x04, 0x0B]),
                ),
                (LightField::StandbyTime, LightValue::Byte(10)),
                (LightField::RaiseWakeUp, LightValue::Bool(true)),
            ],
        );
        let lp = LightProfile::decode(&edited);
        let json = export_light_json(&lp);
        let parsed = parse_light_json(&json).expect("valid exported light json");
        let reapplied = LightProfile::decode(&LightProfile::apply(&base, &parsed));

        assert_eq!(reapplied.get(LightField::ActiveSlot), LightValue::Byte(3));
        assert_eq!(reapplied.get(LightField::Kind(3)), LightValue::Byte(1));
        assert_eq!(
            reapplied.get(LightField::Brightness(3)),
            LightValue::Byte(85)
        );
        assert_eq!(reapplied.get(LightField::Speed(3)), LightValue::Byte(12));
        assert_eq!(
            reapplied.get(LightField::Frame {
                slot: 3,
                frame: 0,
                zone: Zone::LeftGrip,
            }),
            LightValue::Rgb([0x03, 0x04, 0x0B])
        );
        assert_eq!(reapplied.get(LightField::StandbyTime), LightValue::Byte(10));
        assert_eq!(
            reapplied.get(LightField::RaiseWakeUp),
            LightValue::Bool(true)
        );
    }

    #[test]
    fn gamesir_vuex_importer_parses_profiles_lights_and_swatches() {
        let dir = std::env::temp_dir().join(format!("kp-vuex-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let vuex = dir.join("vuex.json");
        let sample = json!({
            "state": {
                "AppModel": {
                    "customizeColors": ["#ff0055", "transparent", "#00aaff"],
                    "Devices": [{
                        "productType": "C2",
                        "profile1": {
                            "ProfileName": "Apex",
                            "BasicInfo": {
                                "motor": { "leftMotor": 0, "rightMotor": 0, "ltMotor": 3, "rtMotor": 3 },
                                "extend": { "reportRate": 2 }
                            },
                            "KeyProfiles": {
                                "FL1": { "key": { "turbo": 0, "mapKeys": ["CRO"], "toggleOnPress": false } }
                            },
                            "Sticks": {
                                "Left": {
                                    "rawEnabled": true,
                                    "deadzone": { "beginDeadzone": 7, "endDeadzone": 100, "beginAntiDeadzone": 0, "endAntiDeadzone": 100 }
                                }
                            }
                        },
                        "profileLight": {
                            "Light": {
                                "ConfigIndex": 3,
                                "StandbyTime": 10,
                                "Animation3": {
                                    "KeyFrameCount": 1,
                                    "Speed": 5,
                                    "Brightness": 100,
                                    "Frame0": { "RGB0": "#03040b" }
                                }
                            }
                        }
                    }]
                }
            }
        });
        fs::write(&vuex, serde_json::to_string(&sample).unwrap()).unwrap();

        let imported = load_gamesir_vuex(&vuex).expect("load vuex");
        assert_eq!(imported.profiles.len(), 1);
        assert_eq!(imported.profiles[0].label, "GameSir Profile 1");
        assert!(
            imported.profiles[0]
                .edits
                .contains(&(FieldId::KeyMap(Button::L4), Value::KeyMap(vec![KeyCode(9)])))
        );
        assert!(
            imported.profiles[0]
                .edits
                .contains(&(FieldId::Motor(Motor::LeftTrigger), Value::Motor(75)))
        );
        assert!(
            imported
                .light
                .as_ref()
                .unwrap()
                .contains(&(LightField::ActiveSlot, LightValue::Byte(3)))
        );
        assert_eq!(
            imported.swatches,
            vec![[0xFF, 0x00, 0x55], [0x00, 0xAA, 0xFF]]
        );

        let presets_dir = dir.join("profiles");
        let n = copy_gamesir_profiles_to_dir(&vuex, &presets_dir).expect("copy presets");
        assert_eq!(n, 2);
        let listed = list_presets(&presets_dir);
        assert_eq!(listed.len(), 2);

        let sw_path = dir.join("swatches.json");
        save_swatches(&sw_path, &imported.swatches).expect("save swatches");
        assert_eq!(load_swatches(&sw_path), imported.swatches);

        let _ = fs::remove_dir_all(&dir);
    }
}
