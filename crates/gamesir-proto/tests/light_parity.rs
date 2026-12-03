//! Light bank (bank 32, 635 bytes) parity, fidelity and lumen layout agreement tests
//! (`fixtures/light/*.json`, from `tools/parity/gen-light.mjs` against official `va`).
use std::collections::{BTreeMap, BTreeSet};

use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::consts::LIGHT_LEN;
use gamesir_proto::image::Image;
use gamesir_proto::light::{FRAMES, SLOT_STRIDE, SLOTS, SOLID_KIND, ZONES};
use gamesir_proto::{LightField, LightProfile, LightValue, Zone};
use serde_json::Value as Json;

const READ_ONLY: &[&str] = &["Light.ReservedData"];

struct Base {
    name: String,
    img: Image,
    js_noop: Vec<u8>,
    js_values: BTreeMap<String, Json>,
}

struct Record {
    base: usize,
    field: LightField,
    js_set: Json,
    js_bytes: Vec<u8>,
    touched: Vec<usize>,
    js_value: Json,
}

impl Record {
    fn label(&self, bases: &[Base]) -> String {
        format!(
            "{} {} = {}",
            bases[self.base].name,
            self.field.js_path(),
            self.js_set
        )
    }
}

fn unhex(s: &str) -> Vec<u8> {
    assert_eq!(s.len() % 2, 0);
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn bases() -> Vec<Base> {
    let raw: Vec<Json> = serde_json::from_str(include_str!("fixtures/light/bases.json")).unwrap();
    raw.into_iter()
        .map(|b| {
            let js_values = b["js_values"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            Base {
                name: b["name"].as_str().unwrap().to_owned(),
                img: Image::new(Bank::Light, unhex(b["img"].as_str().unwrap())).unwrap(),
                js_noop: unhex(b["js_noop"].as_str().unwrap()),
                js_values,
            }
        })
        .collect()
}

fn field_by_path(path: &str) -> LightField {
    LightField::all()
        .into_iter()
        .find(|f| f.js_path() == path)
        .unwrap_or_else(|| panic!("no LightField for {path}"))
}

fn records(bases: &[Base]) -> Vec<Record> {
    let raw: Vec<Json> = serde_json::from_str(include_str!("fixtures/light/records.json")).unwrap();
    raw.into_iter()
        .map(|r| {
            let base = r["base"].as_u64().unwrap() as usize;
            let mut js_bytes = bases[base].js_noop.clone();
            let diff = r["diff"].as_array().unwrap();
            let mut touched = Vec::with_capacity(diff.len());
            for entry in diff {
                let i = entry[0].as_u64().unwrap() as usize;
                let b = entry[1].as_u64().unwrap() as u8;
                js_bytes[i] = b;
                touched.push(i);
            }
            Record {
                base,
                field: field_by_path(r["path"].as_str().unwrap()),
                js_set: r["value"].clone(),
                js_bytes,
                touched,
                js_value: r["js_value"].clone(),
            }
        })
        .collect()
}

fn parse_hex_rgb(s: &str) -> [u8; 3] {
    let h = s.strip_prefix('#').expect("hex color starts with #");
    assert_eq!(h.len(), 6);
    [
        u8::from_str_radix(&h[0..2], 16).unwrap(),
        u8::from_str_radix(&h[2..4], 16).unwrap(),
        u8::from_str_radix(&h[4..6], 16).unwrap(),
    ]
}

fn format_hex_rgb([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn to_light_value(field: LightField, v: &Json) -> LightValue {
    match field {
        LightField::ActiveSlot
        | LightField::Kind(_)
        | LightField::EffectCount(_)
        | LightField::Speed(_)
        | LightField::Brightness(_)
        | LightField::UserEffectIndex
        | LightField::StandbyTime => LightValue::Byte(v.as_u64().unwrap() as u8),
        LightField::Frame { .. } | LightField::ProfileLed => {
            LightValue::Rgb(parse_hex_rgb(v.as_str().unwrap()))
        }
        LightField::AudioReactive | LightField::RaiseWakeUp => {
            LightValue::Bool(v.as_bool().unwrap())
        }
    }
}

fn js_get(light: &LightProfile, field: LightField) -> Json {
    match light.get(field) {
        LightValue::Byte(n) => Json::from(n),
        LightValue::Rgb(rgb) => Json::from(format_hex_rgb(rgb)),
        LightValue::Bool(b) => Json::from(b),
    }
}

fn pad_bank_32() -> Image {
    let bytes = include_bytes!("fixtures/pad/bank-32.bin").to_vec();
    Image::new(Bank::Light, bytes).unwrap()
}

fn with(img: &Image, patch: &[(usize, u8)]) -> Image {
    let mut bytes = img.bytes().to_vec();
    for &(i, b) in patch {
        bytes[i] = b;
    }
    Image::new(img.bank(), bytes).unwrap()
}

fn changed(a: &Image, b: &Image) -> Vec<usize> {
    (0..a.bytes().len())
        .filter(|&i| a.bytes()[i] != b.bytes()[i])
        .collect()
}

fn covers(pattern: &str, path: &str) -> bool {
    let mut segments = path.split('.');
    pattern
        .split('.')
        .all(|p| segments.next().is_some_and(|s| p == "*" || p == s))
}

#[test]
fn every_js_leaf_has_a_light_field() {
    let paths: Vec<String> =
        serde_json::from_str(include_str!("fixtures/light/paths.json")).unwrap();
    let fields: Vec<String> = LightField::all().iter().map(LightField::js_path).collect();
    let uncovered: Vec<&String> = paths
        .iter()
        .filter(|p| {
            !fields
                .iter()
                .map(String::as_str)
                .chain(READ_ONLY.iter().copied())
                .any(|pattern| covers(pattern, p))
        })
        .collect();
    assert!(
        uncovered.is_empty(),
        "light leaves without a field: {uncovered:#?}"
    );

    let phantom: Vec<&String> = fields
        .iter()
        .filter(|f| !paths.iter().any(|p| covers(f, p)))
        .collect();
    assert!(
        phantom.is_empty(),
        "light fields not in official va: {phantom:#?}"
    );
}

#[test]
fn decode_matches_js() {
    let bases = bases();
    for r in records(&bases) {
        let img = Image::new(Bank::Light, r.js_bytes.clone()).unwrap();
        let got = js_get(&LightProfile::decode(&img), r.field);
        assert_eq!(got, r.js_value, "{}", r.label(&bases));
    }
    for b in &bases {
        let light = LightProfile::decode(&b.img);
        for (path, want) in &b.js_values {
            assert_eq!(
                &js_get(&light, field_by_path(path)),
                want,
                "{path} on {}",
                b.name
            );
        }
    }
}

#[test]
fn apply_matches_js_within_field_ranges() {
    let bases = bases();
    let records = records(&bases);
    assert_eq!(records.len(), 2516);
    for r in &records {
        let label = r.label(&bases);
        let base = &bases[r.base].img;
        let value = to_light_value(r.field, &r.js_set);
        let ours = LightProfile::apply(base, &[(r.field, value)]);
        for i in r.field.byte_range() {
            assert_eq!(
                ours.bytes()[i],
                r.js_bytes[i],
                "{label}: byte {i} is {}, official {}",
                ours.bytes()[i],
                r.js_bytes[i]
            );
        }
        assert_eq!(
            js_get(&LightProfile::decode(&ours), r.field),
            r.js_value,
            "{label}"
        );
    }
}

#[test]
fn byte_ranges_are_the_bytes_js_writes() {
    let bases = bases();
    let records = records(&bases);
    let mut touched: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for r in &records {
        touched
            .entry(r.field.js_path())
            .or_default()
            .extend(r.touched.iter().copied());
    }
    for f in LightField::all() {
        let js = touched.remove(&f.js_path()).unwrap_or_default();
        let ours: BTreeSet<usize> = f
            .byte_ranges()
            .into_iter()
            .flat_map(IntoIterator::into_iter)
            .collect();
        assert_eq!(
            ours, js,
            "{f:?}: byte_ranges() differs from bytes JS writes"
        );
    }
    assert!(
        touched.is_empty(),
        "fixtures for unknown light fields: {:?}",
        touched.keys()
    );
}

#[test]
fn apply_touches_only_field_ranges() {
    let bases = bases();
    for r in records(&bases) {
        let base = &bases[r.base].img;
        let ours = LightProfile::apply(base, &[(r.field, to_light_value(r.field, &r.js_set))]);
        let owned = r.field.byte_range();
        let outside: Vec<usize> = changed(base, &ours)
            .into_iter()
            .filter(|i| !owned.contains(i))
            .collect();
        assert!(
            outside.is_empty(),
            "{}: wrote bytes {outside:?}",
            r.label(&bases)
        );
    }
}

#[test]
fn lumen_layout_agrees() {
    assert_eq!(SLOTS, 5);
    assert_eq!(FRAMES, 8);
    assert_eq!(ZONES, 5);
    assert_eq!(SLOT_STRIDE, 0x7C);
    assert_eq!(SLOT_STRIDE, 124);
    assert_eq!(SOLID_KIND, 0x01);
    assert_eq!(LIGHT_LEN, 1 + SLOTS * SLOT_STRIDE + 14);

    assert_eq!(LightField::ActiveSlot.byte_range(), 0..1);
    for slot in 0..SLOTS as u8 {
        let start = 1 + usize::from(slot) * 0x7C;
        assert_eq!(LightField::Kind(slot).byte_range(), start..start + 1);
        assert_eq!(
            LightField::EffectCount(slot).byte_range(),
            start + 1..start + 2
        );
        assert_eq!(LightField::Speed(slot).byte_range(), start + 2..start + 3);
        assert_eq!(
            LightField::Brightness(slot).byte_range(),
            start + 3..start + 4
        );
        for frame in 0..FRAMES as u8 {
            for (z_idx, zone) in Zone::ALL.into_iter().enumerate() {
                let off = start + 4 + usize::from(frame) * 15 + z_idx * 3;
                assert_eq!(
                    LightField::Frame { slot, frame, zone }.byte_range(),
                    off..off + 3
                );
            }
        }
        // End of slot record is exactly `start + 124`.
        assert_eq!(
            LightField::Frame {
                slot,
                frame: 7,
                zone: Zone::Home
            }
            .byte_range()
            .end,
            start + 124
        );
    }

    // Reproducing lumen's `set_solid` record `[0x01, 0x05, 0x0F, 0x64]` + tiled 5-zone color
    // produces the exact same 124 bytes at `1 + slot * 0x7C`.
    let base = Image::new(Bank::Light, vec![0u8; LIGHT_LEN]).unwrap();
    let palette = [
        [10, 20, 30],
        [40, 50, 60],
        [70, 80, 90],
        [100, 110, 120],
        [130, 140, 150],
    ];
    let slot = 3u8;
    let mut edits = vec![
        (LightField::Kind(slot), LightValue::Byte(SOLID_KIND)),
        (LightField::EffectCount(slot), LightValue::Byte(5)),
        // Wire 0x0F (15) == Speed 5 (20 - 5 = 15).
        (LightField::Speed(slot), LightValue::Byte(5)),
        (LightField::Brightness(slot), LightValue::Byte(100)),
    ];
    for frame in 0..FRAMES as u8 {
        for (i, zone) in Zone::ALL.into_iter().enumerate() {
            edits.push((
                LightField::Frame { slot, frame, zone },
                LightValue::Rgb(palette[i]),
            ));
        }
    }
    let img = LightProfile::apply(&base, &edits);
    let rec = &img.bytes()[1 + 3 * 0x7C..1 + 4 * 0x7C];
    assert_eq!(&rec[0..4], &[0x01, 0x05, 0x0F, 0x64]);
    for frame in 0..FRAMES {
        for (z, want) in palette.iter().enumerate() {
            let off = 4 + frame * 15 + z * 3;
            assert_eq!(&rec[off..off + 3], want);
        }
    }

    // Real pad bank-32 slot 3 (written by lumen) decodes cleanly as solid, 5 zones, speed 5, 100%.
    let pad = LightProfile::decode(&pad_bank_32());
    assert_eq!(pad.get(LightField::ActiveSlot), LightValue::Byte(3));
    assert_eq!(pad.get(LightField::Kind(3)), LightValue::Byte(SOLID_KIND));
    assert_eq!(pad.get(LightField::EffectCount(3)), LightValue::Byte(5));
    assert_eq!(pad.get(LightField::Speed(3)), LightValue::Byte(5));
    assert_eq!(pad.get(LightField::Brightness(3)), LightValue::Byte(100));
    assert_eq!(
        pad.get(LightField::Frame {
            slot: 3,
            frame: 0,
            zone: Zone::LeftGrip
        }),
        LightValue::Rgb([0, 2, 4])
    );
    assert_eq!(
        pad.get(LightField::Frame {
            slot: 3,
            frame: 0,
            zone: Zone::RightGrip
        }),
        LightValue::Rgb([5, 5, 13])
    );
}

// Fidelity: `va.fromModel(va.fromBytes(img))` clamps ConfigIndex > 3 to 0, wire speed > 20 to 20,
// brightness > 100 to 100, and normalizes AudioReactiveMode / RaiseWakeUp flag upper bits on every save.
#[test]
fn untouched_lossy_light_bytes_survive_other_edits() {
    let slot0_speed = 1 + 2;
    let slot0_bright = 1 + 3;
    let base = with(
        &pad_bank_32(),
        &[
            (0, 4),              // ConfigIndex > 3
            (slot0_speed, 250),  // wire speed > 20
            (slot0_bright, 180), // brightness > 100
            (621, 0xfe),         // AudioReactiveMode false with upper bits set
            (626, 0x81),         // RaiseWakeUp true with upper bits set
            (628, 0xaa),         // ReservedData[0]
            (634, 0x55),         // ReservedData[6]
        ],
    );
    let decoded = LightProfile::decode(&base);
    assert_eq!(decoded.get(LightField::ActiveSlot), LightValue::Byte(0));
    assert_eq!(decoded.get(LightField::Speed(0)), LightValue::Byte(0));
    assert_eq!(
        decoded.get(LightField::Brightness(0)),
        LightValue::Byte(100)
    );
    assert_eq!(
        decoded.get(LightField::AudioReactive),
        LightValue::Bool(false)
    );
    assert_eq!(decoded.get(LightField::RaiseWakeUp), LightValue::Bool(true));

    let img = LightProfile::apply(&base, &[(LightField::StandbyTime, LightValue::Byte(15))]);
    assert_eq!(img.bytes()[0], 4);
    assert_eq!(img.bytes()[slot0_speed], 250);
    assert_eq!(img.bytes()[slot0_bright], 180);
    assert_eq!(img.bytes()[621], 0xfe);
    assert_eq!(img.bytes()[626], 0x81);
    assert_eq!(img.bytes()[627], 15);
    assert_eq!(img.bytes()[628..635], base.bytes()[628..635]);
}

#[test]
#[should_panic]
fn decode_on_profile_bank_panics() {
    let img = Image::new(Bank::Profile(Slot::new(1).unwrap()), vec![0u8; 680]).unwrap();
    let _ = LightProfile::decode(&img);
}

#[test]
#[should_panic]
fn apply_on_profile_bank_panics() {
    let img = Image::new(Bank::Profile(Slot::new(1).unwrap()), vec![0u8; 680]).unwrap();
    let _ = LightProfile::apply(&img, &[]);
}

#[test]
#[should_panic]
fn out_of_range_slot_panics() {
    let _ = LightField::Kind(5).byte_range();
}

#[test]
#[should_panic]
fn out_of_range_frame_panics() {
    let _ = LightField::Frame {
        slot: 0,
        frame: 8,
        zone: Zone::LeftGrip,
    }
    .byte_range();
}

#[test]
#[should_panic]
fn wrong_light_value_variant_panics() {
    let base = pad_bank_32();
    let _ = LightProfile::apply(&base, &[(LightField::ActiveSlot, LightValue::Bool(true))]);
}

#[test]
fn zone_indices_and_multi_edit_order() {
    for (i, z) in Zone::ALL.into_iter().enumerate() {
        assert_eq!(z.index(), i);
        assert_eq!(Zone::from_index(i), Some(z));
    }
    assert_eq!(Zone::from_index(5), None);

    let base = pad_bank_32();
    let img = LightProfile::apply(
        &base,
        &[
            (LightField::ActiveSlot, LightValue::Byte(1)),
            (LightField::ActiveSlot, LightValue::Byte(2)),
            (LightField::Brightness(2), LightValue::Byte(42)),
        ],
    );
    let lp = LightProfile::decode(&img);
    assert_eq!(lp.get(LightField::ActiveSlot), LightValue::Byte(2));
    assert_eq!(lp.get(LightField::Brightness(2)), LightValue::Byte(42));
}
