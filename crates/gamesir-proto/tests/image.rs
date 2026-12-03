//! Write planning matches the official `bytesDiff` + `getWriteProfileCommand` chain (`fixtures/write.json`).
use gamesir_proto::bank::{Bank, Slot};
use gamesir_proto::commands;
use gamesir_proto::image::{Image, ImageError};
use gamesir_proto::session::Request;
use serde_json::Value;

fn bytes(v: &Value) -> Vec<u8> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|b| u8::try_from(b.as_u64().unwrap()).unwrap())
        .collect()
}

#[test]
fn image_write_plan_matches_official() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/write.json")).unwrap();
    assert_eq!(cases.len(), 42);
    for c in &cases {
        let name = format!("{} / bank {}", c["name"], c["bank"]);
        let bank = Bank::from_id(c["bank"].as_u64().unwrap() as u8).unwrap();
        let old = Image::new(bank, bytes(&c["old"])).unwrap();
        let new = Image::new(bank, bytes(&c["new"])).unwrap();
        let (start, end) = (c["start"].as_i64().unwrap(), c["end"].as_i64().unwrap());

        let range = old.diff_range(&new);
        let expected_range = (start >= 0).then(|| start as usize..end as usize + 1);
        assert_eq!(range, expected_range, "{name}");

        let reports: Vec<Vec<u8>> = match old.write_plan(&new) {
            None => vec![],
            Some(Request::Write {
                bank: b,
                offset,
                data,
            }) => {
                assert_eq!(b, bank, "{name}");
                commands::write_range(b, offset, &data)
                    .iter()
                    .map(|r| r.as_bytes().to_vec())
                    .collect()
            }
            Some(other) => panic!("{name}: unexpected request {other:?}"),
        };
        let expected: Vec<Vec<u8>> = c["reports"].as_array().unwrap().iter().map(bytes).collect();
        assert_eq!(reports, expected, "{name}");
    }
}

#[test]
fn image_wrong_length_rejected() {
    let p1 = Bank::Profile(Slot::new(1).unwrap());
    for len in [679, 681] {
        assert_eq!(
            Image::new(p1, vec![0; len]),
            Err(ImageError::WrongLength {
                bank: p1,
                expected: 680,
                actual: len
            })
        );
    }
    assert!(Image::new(Bank::Light, vec![0; 680]).is_err());
    assert!(Image::new(Bank::Light, vec![0; 635]).is_ok());
}

#[test]
fn image_identical_images_plan_nothing() {
    let img = Image::new(
        Bank::Shift,
        include_bytes!("fixtures/pad/bank-5.bin").to_vec(),
    )
    .unwrap();
    assert_eq!(img.diff_range(&img.clone()), None);
    assert_eq!(img.write_plan(&img.clone()), None);
}

#[test]
#[should_panic(expected = "different banks")]
fn image_diff_across_banks_panics() {
    let a = Image::new(Bank::Shift, vec![0; 680]).unwrap();
    let b = Image::new(Bank::Profile(Slot::new(1).unwrap()), vec![0; 680]).unwrap();
    let _ = a.diff_range(&b);
}
