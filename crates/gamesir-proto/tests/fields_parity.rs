//! Profile fields match the official codec (`Tn`/`vn`) on the bytes each field owns
//! (`fixtures/fields/*.json`, `fixtures/app_paths.json`, from `tools/parity/gen-fields.mjs`).
mod support;

use std::collections::{BTreeMap, BTreeSet};

use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::image::Image;
use gamesir_proto::profile::{FieldId, KeyCode, Profile, Value};
use support::{bases, field_by_path, js_get, range_bytes, records, to_value};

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
    // The raw `active_axis` byte (prettified 5498); `fromModel` writes it from `orientation` alone.
    "Motion.*.activeAxis",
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
    assert_eq!(records.len(), 4627);
    for r in &records {
        let label = r.label(&bases);
        let base = &bases[r.base].img;
        let noop = &bases[r.base].js_noop;
        let value = to_value(r.field, &r.js_set, base);
        let ours = Profile::apply(base, &[(r.field, value)]);
        for i in range_bytes(r.field) {
            // A byte the official app writes the same with or without this edit is its lossy re-encode
            // (`docs/deviations.md`): we keep the stored byte there.
            let kept = r.js_bytes[i] == noop[i] && ours.bytes()[i] == base.bytes()[i];
            assert!(
                ours.bytes()[i] == r.js_bytes[i] || kept,
                "{label}: byte {i} is {}, official {}",
                ours.bytes()[i],
                r.js_bytes[i]
            );
        }
        // The field reads back as the official app reads its own write.
        assert_eq!(
            js_get(&Profile::decode(&ours), r.field),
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
        let got = js_get(&Profile::decode(&img), r.field);
        assert_eq!(got, r.js_value, "{}", r.label(&bases));
    }
    for b in &bases {
        let profile = Profile::decode(&b.img);
        for (path, want) in &b.js_values {
            assert_eq!(
                &js_get(&profile, field_by_path(path)),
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

/// Each field's ranges are exactly the bytes the official codec rewrites when only that field changes,
/// plus the bytes it writes as a constant on every save (module enables such as `dead_en`, and the
/// curve's fixed end points). Those never show up as a change, but an edit must write them when the
/// stored byte disables the module.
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
    let first = &bases[0].js_noop;
    let constant: BTreeSet<usize> = (0..first.len())
        .filter(|&i| {
            bases.iter().all(|b| b.js_noop[i] == first[i])
                && records.iter().all(|r| r.js_bytes[i] == first[i])
        })
        .collect();
    for f in FieldId::all() {
        let js = touched.remove(&f.js_path()).unwrap_or_default();
        let ours: BTreeSet<usize> = range_bytes(f).into_iter().collect();
        assert!(ours.is_superset(&js), "{f:?}: misses {:?}", &js - &ours);
        let extra = &ours - &js;
        assert!(
            extra.is_subset(&constant),
            "{f:?}: owns bytes the official codec never writes: {:?}",
            &extra - &constant
        );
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
