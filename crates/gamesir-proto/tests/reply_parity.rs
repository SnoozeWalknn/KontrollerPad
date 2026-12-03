//! `classify` agrees with the official `ga` on every recorded reply.
use gamesir_proto::reply::{ReplyKind, classify, data_frame, fw_versions};
use serde_json::Value;

/// `ga` returns `undefined` for these: it reads `fa.Download`/`fa.DownloadAck`, which `fa`
/// lacks, and `t.ReadAudioAck` on a string. See docs/deviations.md.
fn js_undefined_intent(report: &[u8]) -> ReplyKind {
    match report[1] {
        240 => ReplyKind::Download,
        241 => ReplyKind::DownloadAck,
        5 if report[6..9] == [0, 40, 5] => ReplyKind::ReadAudioAck,
        _ => panic!("ga returned undefined for an unexpected report {report:?}"),
    }
}

#[test]
fn classify_matches_official_ga() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/classify.json")).unwrap();
    assert!(cases.len() > 256);
    for case in &cases {
        let report: Vec<u8> = case["report"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_u64().unwrap() as u8)
            .collect();
        let got = classify(&report);
        match case["js"].as_str() {
            Some(name) => assert_eq!(got.js_name(), name, "{report:?}"),
            None => assert_eq!(got, js_undefined_intent(&report), "{report:?}"),
        }
    }
}

#[test]
fn data_frame_reads_ops_5_and_17_only() {
    let mut r = [0u8; 64];
    r[..6].copy_from_slice(&[0x10, 5, 32, 2, 68, 55]);
    r[6] = 0xAA;
    let f = data_frame(&r).unwrap();
    assert_eq!(
        (f.bank, f.offset, f.data.len(), f.data[0]),
        (32, 580, 55, 0xAA)
    );
    r[1] = 17;
    assert!(data_frame(&r).is_some());
    r[1] = 6;
    assert!(data_frame(&r).is_none());
    // A length running past the report is rejected, not truncated.
    r[1] = 5;
    r[5] = 59;
    assert!(data_frame(&r).is_none());
    assert!(data_frame(&[0x10, 5]).is_none());
}

/// JS strings as UTF-16 units; a lone surrogate (half of a split astral char) becomes U+FFFD.
/// See docs/deviations.md.
fn js_units(v: &Value) -> Vec<u16> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|u| match u.as_u64().unwrap() as u16 {
            0xD800..=0xDFFF => 0xFFFD,
            u => u,
        })
        .collect()
}

#[test]
fn fw_versions_match_official_resolve_fw_version() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/fw_version.json")).unwrap();
    assert!(cases.len() >= 16);
    for case in &cases {
        let report: Vec<u8> = case["report"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_u64().unwrap() as u8)
            .collect();
        let (device, dongle) = fw_versions(&report);
        let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(units(&device), js_units(&case["device"]), "{report:?}");
        assert_eq!(units(&dongle), js_units(&case["dongle"]), "{report:?}");
    }
}
