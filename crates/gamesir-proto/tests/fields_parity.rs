//! Profile fields match the official codec (`Tn`/`vn`) on the bytes each field owns
//! (`fixtures/fields/*.json`, `fixtures/app_paths.json`, from `tools/parity/gen-fields.mjs`).
mod support;

use std::collections::{BTreeMap, BTreeSet};

use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::image::Image;
use gamesir_proto::profile::{FieldId, KeyCode, Profile, Value};
use support::{bases, field_by_path, js_view, range_bytes, records, to_value};

/// App-profile paths that no field edits. A pattern covers the path itself and everything below it;
/// `*` matches one segment.
const READ_ONLY: &[&str] = &[
    // The raw mirror `vn` keeps so `fromModel` can re-encode the parts the app view leaves out.
    "_RawProfile",
    // Display labels derived from `mapKeys` and the macro (prettified 5418-5455); `fromModel` ignores them.
    "KeyProfiles.*.key.keyType",
    "KeyProfiles.*.key.keyName",
    // Home is in the image but not in the C2 `CanMappingKeys` (prettified 29689), so the official UI
    // never edits it.
    "KeyProfiles.PS",
];

/// R11: stick, trigger and motion leaves belong to Task 8, which removes this list.
const TASK_8: &[&str] = &[
    "Sticks",
    "Motion",
    "KeyProfiles.*.deadzone",
    "KeyProfiles.*.hairTrigger",
    "KeyProfiles.*.curve",
];

fn covers(pattern: &str, path: &str) -> bool {
    let mut segments = path.split('.');
    pattern
        .split('.')
        .all(|p| segments.next().is_some_and(|s| p == "*" || p == s))
}

#[test]
fn every_js_leaf_has_a_field() {
    let paths: Vec<String> = serde_json::from_str(include_str!("fixtures/app_paths.json")).unwrap();
    let fields: Vec<String> = FieldId::all().iter().map(FieldId::js_path).collect();
    let uncovered: Vec<&String> = paths
        .iter()
        .filter(|p| {
            !fields
                .iter()
                .map(String::as_str)
                .chain(READ_ONLY.iter().copied())
                .chain(TASK_8.iter().copied())
                .any(|pattern| covers(pattern, p))
        })
        .collect();
    assert!(
        uncovered.is_empty(),
        "leaves without a field: {uncovered:#?}"
    );

    let phantom: Vec<&String> = fields
        .iter()
        .filter(|f| !paths.iter().any(|p| covers(f, p)))
        .collect();
    assert!(
        phantom.is_empty(),
        "fields the official profile does not have: {phantom:#?}"
    );
}

#[test]
fn apply_matches_js_within_field_ranges() {
    let bases = bases();
    let records = records(&bases);
    assert_eq!(records.len(), 3196);
    for r in &records {
        let label = r.label(&bases);
        let base = &bases[r.base].img;
        let value = to_value(r.field, &r.js_set);
        let ours = Profile::apply(base, &[(r.field, value)]);
        for range in r.field.byte_ranges() {
            assert_eq!(
                ours.bytes()[range.clone()],
                r.js_bytes[range.clone()],
                "{label}: bytes {range:?}"
            );
        }
        // The field reads back as the official app reads its own write.
        assert_eq!(
            js_view(&Profile::decode(&ours).get(r.field)),
            r.js_value,
            "{label}"
        );
    }
}

#[test]
fn decode_matches_js() {
    let bases = bases();
    for r in records(&bases) {
        let img = Image::new(bases[r.base].img.bank(), r.js_bytes.clone()).unwrap();
        let got = js_view(&Profile::decode(&img).get(r.field));
        assert_eq!(got, r.js_value, "{}", r.label(&bases));
    }
    for b in &bases {
        let profile = Profile::decode(&b.img);
        for (path, want) in &b.js_values {
            assert_eq!(
                &js_view(&profile.get(field_by_path(path))),
                want,
                "{path} on {}",
                b.name
            );
        }
    }

    let names: Vec<(String, String)> =
        serde_json::from_str(include_str!("fixtures/fields/name_decode.json")).unwrap();
    let bank = Bank::Profile(Slot::new(1).unwrap());
    for (hex, want) in names {
        let mut bytes = vec![0u8; 680];
        for (i, b) in bytes.iter_mut().take(32).enumerate() {
            *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
        }
        let got = Profile::decode(&Image::new(bank, bytes).unwrap()).get(FieldId::Name);
        assert_eq!(got, Value::Name(want), "name bytes {hex}");
    }
}

/// Each field's ranges are exactly the bytes the official codec rewrites when only that field changes.
#[test]
fn byte_ranges_are_the_bytes_js_writes() {
    let bases = bases();
    let mut touched: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for r in records(&bases) {
        touched
            .entry(r.field.js_path())
            .or_default()
            .extend(r.touched);
    }
    for f in FieldId::all() {
        let js = touched.remove(&f.js_path()).unwrap_or_default();
        let ours: BTreeSet<usize> = range_bytes(f).into_iter().collect();
        assert_eq!(ours, js, "{f:?}");
    }
    assert!(
        touched.is_empty(),
        "fixtures for unknown fields: {:?}",
        touched.keys()
    );
}

#[test]
fn key_codes_match_js() {
    let table: Vec<(u8, String)> =
        serde_json::from_str(include_str!("fixtures/fields/keycodes.json")).unwrap();
    for code in 0..=255u8 {
        let want = table
            .iter()
            .find(|(c, _)| *c == code)
            .map(|(_, n)| n.as_str());
        assert_eq!(KeyCode(code).name(), want, "code {code}");
        if let Some(name) = want {
            assert_eq!(KeyCode::from_name(name), Some(KeyCode(code)), "{name}");
        }
    }
    assert_eq!(KeyCode::from_name("Fake"), None);
}
