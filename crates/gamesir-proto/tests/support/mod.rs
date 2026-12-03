//! Field fixtures from `tools/parity/gen-fields.mjs` and the bridge between official app-profile values
//! (JSON) and `profile::Value`.
// Each test crate that includes this module uses a different subset of it.
#![allow(dead_code)]
use std::collections::HashMap;

use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::image::Image;
use gamesir_proto::profile::{FieldId, KeyCode, Macro, MacroStep, Value};
use serde_json::{Value as Json, json};

const FAMILIES: [&str; 6] = [
    include_str!("../fixtures/fields/name.json"),
    include_str!("../fixtures/fields/motor.json"),
    include_str!("../fixtures/fields/audio.json"),
    include_str!("../fixtures/fields/extend.json"),
    include_str!("../fixtures/fields/keys.json"),
    include_str!("../fixtures/fields/macro.json"),
];

pub struct Base {
    pub name: String,
    pub img: Image,
    /// `Tn.fromModel(Tn.fromBytes(img))`: what the official app writes when nothing was edited.
    pub js_noop: Vec<u8>,
    /// `Tn.fromBytes(img)` at each field path.
    pub js_values: HashMap<String, Json>,
}

pub struct Record {
    pub base: usize,
    pub field: FieldId,
    /// The official app-profile value that was set.
    pub js_set: Json,
    /// `Tn.fromModel` after setting the field.
    pub js_bytes: Vec<u8>,
    /// Bytes where `js_bytes` differs from the base's `js_noop`.
    pub touched: Vec<usize>,
    /// The field read back through `Tn.fromBytes(js_bytes)`.
    pub js_value: Json,
}

impl Record {
    pub fn label(&self, bases: &[Base]) -> String {
        format!(
            "{} = {} on {}",
            self.field.js_path(),
            self.js_set,
            bases[self.base].name
        )
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

pub fn field_by_path(path: &str) -> FieldId {
    FieldId::all()
        .into_iter()
        .find(|f| f.js_path() == path)
        .unwrap_or_else(|| panic!("no FieldId has js_path {path}"))
}

pub fn bases() -> Vec<Base> {
    let raw: Vec<Json> =
        serde_json::from_str(include_str!("../fixtures/fields/bases.json")).unwrap();
    let bank = Bank::Profile(Slot::new(1).unwrap());
    raw.iter()
        .map(|b| Base {
            name: b["name"].as_str().unwrap().to_owned(),
            img: Image::new(bank, hex(b["img"].as_str().unwrap())).unwrap(),
            js_noop: hex(b["js_noop"].as_str().unwrap()),
            js_values: b["js_values"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        })
        .collect()
}

pub fn records(bases: &[Base]) -> Vec<Record> {
    let mut out = Vec::new();
    for family in FAMILIES {
        let raw: Vec<Json> = serde_json::from_str(family).unwrap();
        for r in raw {
            let base = r["base"].as_u64().unwrap() as usize;
            let mut js_bytes = bases[base].js_noop.clone();
            let mut touched = Vec::new();
            for d in r["diff"].as_array().unwrap() {
                let i = d[0].as_u64().unwrap() as usize;
                js_bytes[i] = u8::try_from(d[1].as_u64().unwrap()).unwrap();
                touched.push(i);
            }
            out.push(Record {
                base,
                field: field_by_path(r["path"].as_str().unwrap()),
                js_set: r["value"].clone(),
                js_bytes,
                touched,
                js_value: r["js_value"].clone(),
            });
        }
    }
    out
}

fn byte(j: &Json) -> u8 {
    u8::try_from(j.as_u64().unwrap()).unwrap()
}

fn u16_of(j: &Json) -> u16 {
    u16::try_from(j.as_u64().unwrap()).unwrap()
}

/// An official key name as `Pn.getKeyMapValue` encodes it: unknown names (and "") become code 0.
fn code(name: &Json) -> KeyCode {
    KeyCode::from_name(name.as_str().unwrap()).unwrap_or(KeyCode::NONE)
}

/// The `Value` that edits `field` the way setting `js` in the official app profile does.
pub fn to_value(field: FieldId, js: &Json) -> Value {
    match field {
        FieldId::Name => Value::Name(js.as_str().unwrap().to_owned()),
        // The app holds a level 0..=4; `D` (prettified 5649) writes 25 per level.
        FieldId::Motor(_) => Value::Motor(byte(js) * 25),
        FieldId::KeyMap(_) => Value::KeyMap(js.as_array().unwrap().iter().map(code).collect()),
        FieldId::KeyTurbo(_) => Value::Turbo(byte(js)),
        FieldId::Macro(_) => Value::Macro(Macro {
            press_to_trigger: js["isPressToTrigger"].as_bool().unwrap(),
            cycle: js["cycle"].as_bool().unwrap(),
            cycle_time: u16_of(&js["cycleTime"]),
            steps: js["steps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| MacroStep {
                    key: code(&s["key"]),
                    hold: u16_of(&s["hold"]),
                    delay: u16_of(&s["delay"]),
                })
                .collect(),
        }),
        _ => match js {
            Json::Bool(b) => Value::Bool(*b),
            n => Value::Byte(byte(n)),
        },
    }
}

/// How the official app displays `value` (its `vn.parseRawProfileToAppProfile` view).
pub fn js_view(value: &Value) -> Json {
    let name = |k: KeyCode| k.name().unwrap_or("");
    match value {
        Value::Name(s) => json!(s),
        // `L` (prettified 5652) shows the level, not the stored intensity.
        Value::Motor(raw) => json!(match raw {
            100.. => 4,
            75.. => 3,
            50.. => 2,
            25.. => 1,
            _ => 0,
        }),
        Value::Bool(b) => json!(b),
        Value::Byte(n) | Value::Turbo(n) => json!(n),
        // `Pn.getButtonKey` drops codes it does not know.
        Value::KeyMap(keys) => json!(keys.iter().filter_map(|k| k.name()).collect::<Vec<_>>()),
        Value::Macro(m) => json!({
            "isPressToTrigger": m.press_to_trigger,
            "cycle": m.cycle,
            "cycleTime": m.cycle_time,
            "steps": m.steps.iter().enumerate().map(|(i, s)| json!({
                "key": name(s.key),
                "hold": s.hold,
                // The 30th step has no delay bytes; the official decode yields NaN (JSON null).
                "delay": if i == 29 { Json::Null } else { json!(s.delay) },
            })).collect::<Vec<_>>(),
        }),
    }
}

/// Every byte index in `field.byte_ranges()`.
pub fn range_bytes(field: FieldId) -> Vec<usize> {
    field.byte_ranges().iter().flat_map(|r| r.clone()).collect()
}
