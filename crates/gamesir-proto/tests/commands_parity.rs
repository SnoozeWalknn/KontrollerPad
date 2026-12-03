//! Every official command builder output recorded in `fixtures/commands.json` matches ours.
use gamesir_proto::bank::{Bank, SwitchTarget};
use gamesir_proto::commands::{self, Paddle};
use gamesir_proto::report::OutReport;
use serde_json::Value;

fn bank(v: &Value) -> Bank {
    Bank::from_id(v.as_u64().unwrap() as u8).expect("fixture bank id")
}

fn u8_of(v: &Value) -> u8 {
    u8::try_from(v.as_u64().unwrap()).unwrap()
}

fn build(builder: &str, a: &[Value]) -> Vec<OutReport> {
    match builder {
        "heartbeat" => vec![commands::heartbeat(u8_of(&a[0]))],
        "read_image" => commands::read_image(bank(&a[0])),
        "write_range" => {
            let data: Vec<u8> = a[2].as_array().unwrap().iter().map(u8_of).collect();
            commands::write_range(bank(&a[0]), a[1].as_u64().unwrap() as u16, &data)
        }
        "refresh_range" => commands::refresh_range(
            bank(&a[0]),
            a[1].as_u64().unwrap() as u16,
            a[2].as_u64().unwrap() as u16,
        ),
        "switch_profile" => {
            let target = match &a[0] {
                Value::String(s) if s == "Shift" => SwitchTarget::Shift,
                v => match bank(v) {
                    Bank::Profile(slot) => SwitchTarget::Profile(slot),
                    other => panic!("unexpected switch bank {other:?}"),
                },
            };
            vec![commands::switch_profile(target)]
        }
        "read_fw_version" => vec![commands::read_fw_version()],
        "read_current_profile" => vec![commands::read_current_profile()],
        "set_light_status" => vec![commands::set_light_status(
            a[0].as_bool().unwrap(),
            u8_of(&a[1]),
        )],
        "vibrate" => vec![commands::vibrate(u8_of(&a[0]), u8_of(&a[1]))],
        "set_macro_record" => {
            let paddle = match a[0].as_str().unwrap() {
                "L4" => Paddle::L4,
                "R4" => Paddle::R4,
                p => panic!("unknown paddle {p}"),
            };
            vec![commands::set_macro_record(paddle, u8_of(&a[1]))]
        }
        other => panic!("fixture builder without a Rust port: {other}"),
    }
}

#[test]
fn commands_match_official_builders() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/commands.json")).unwrap();
    assert!(cases.len() > 100);
    for case in &cases {
        let builder = case["builder"].as_str().unwrap();
        let args = case["args"].as_array().unwrap();
        let want: Vec<Vec<u8>> = case["reports"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_array().unwrap().iter().map(u8_of).collect())
            .collect();
        let got: Vec<Vec<u8>> = build(builder, args)
            .iter()
            .map(|r| r.as_bytes().to_vec())
            .collect();
        assert_eq!(got, want, "{builder} {args:?}");
    }
}
