//! Live `0x12` gamepad key/RGB state parser parity tests
//! (`fixtures/keystate.json` from `tools/parity/gen-keystate.mjs` and `fixtures/pad/keys.bin`).
use gamesir_proto::commands::Paddle;
use gamesir_proto::consts::{REPORT_LEN, REPORT_STATE};
use gamesir_proto::profile::Button;
use gamesir_proto::{ButtonSet, KeyState};
use serde_json::Value as Json;

fn unhex(s: &str) -> Vec<u8> {
    assert_eq!(s.len() % 2, 0);
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn button_key(b: Button) -> &'static str {
    match b {
        Button::A => "A",
        Button::B => "B",
        Button::X => "X",
        Button::Y => "Y",
        Button::L1 => "L1",
        Button::L2 => "L2",
        Button::L3 => "L3",
        Button::R1 => "R1",
        Button::R2 => "R2",
        Button::R3 => "R3",
        Button::Up => "Up",
        Button::Down => "Down",
        Button::Left => "Left",
        Button::Right => "Right",
        Button::L4 => "L4",
        Button::R4 => "R4",
        Button::Select => "Select",
        Button::Start => "Start",
        Button::Capture => "Capture",
    }
}

#[test]
fn key_state_matches_renderer() {
    let cases: Vec<Json> = serde_json::from_str(include_str!("fixtures/keystate.json")).unwrap();
    assert!(cases.len() >= 265 + 64);

    // Verify the first 265 fixture cases correspond 1:1 with the committed pad capture `keys.bin`.
    let pad_raw = include_bytes!("fixtures/pad/keys.bin");
    assert_eq!(pad_raw.len(), 265 * REPORT_LEN);
    let (chunks, rem) = pad_raw.as_chunks::<REPORT_LEN>();
    assert!(rem.is_empty());
    for (i, chunk) in chunks.iter().enumerate() {
        assert_eq!(
            unhex(cases[i]["report"].as_str().unwrap()),
            chunk.as_slice(),
            "fixture case {i} diverged from pad/keys.bin"
        );
    }

    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let raw = unhex(case["report"].as_str().unwrap());
        let js = &case["js"];
        assert_eq!(raw.len(), REPORT_LEN, "{name}");
        let ks = KeyState::parse(&raw)
            .unwrap_or_else(|| panic!("{name}: KeyState::parse returned None"));

        // Every configurable button matches `ie` + `Ba.push`.
        let buttons = js["buttons"].as_object().unwrap();
        let mut expected_set = ButtonSet::EMPTY;
        for b in Button::ALL {
            let want = buttons[button_key(b)].as_bool().unwrap();
            assert_eq!(ks.pressed.contains(b), want, "{name}: button {b:?}");
            if want {
                expected_set.insert(b);
            }
        }
        assert_eq!(ks.pressed, expected_set, "{name}");
        assert_eq!(ks.home, buttons["Home"].as_bool().unwrap(), "{name}: Home");
        assert_eq!(ks.m_button, buttons["M"].as_bool().unwrap(), "{name}: M");

        // Stick raw centered offsets and JS-normalized floats both match.
        assert_eq!(
            ks.left_stick,
            (i16::from(raw[1]) - 128, i16::from(raw[2]) - 128),
            "{name}: left_stick raw"
        );
        assert_eq!(
            ks.right_stick,
            (i16::from(raw[3]) - 128, i16::from(raw[4]) - 128),
            "{name}: right_stick raw"
        );
        let js_ls = [js["ls"][0].as_f64().unwrap(), js["ls"][1].as_f64().unwrap()];
        let js_rs = [js["rs"][0].as_f64().unwrap(), js["rs"][1].as_f64().unwrap()];
        assert_eq!(
            [
                KeyState::normalize_axis(ks.left_stick.0),
                KeyState::normalize_axis(ks.left_stick.1),
            ],
            js_ls,
            "{name}: left_stick normalized"
        );
        assert_eq!(
            [
                KeyState::normalize_axis(ks.right_stick.0),
                KeyState::normalize_axis(ks.right_stick.1),
            ],
            js_rs,
            "{name}: right_stick normalized"
        );

        assert_eq!(ks.lt, js["lt"].as_u64().unwrap() as u8, "{name}: lt");
        assert_eq!(ks.rt, js["rt"].as_u64().unwrap() as u8, "{name}: rt");
        assert_eq!(
            ks.charge_state,
            js["charge_state"].as_u64().unwrap() as u8,
            "{name}: charge_state"
        );
        assert_eq!(
            ks.battery,
            js["battery"].as_u64().unwrap() as u8,
            "{name}: battery"
        );
        assert_eq!(
            ks.macro_recording,
            js["macro_recording"].as_bool().unwrap(),
            "{name}: macro_recording"
        );
        let want_paddle = match js["recording_paddle"].as_str().unwrap() {
            "FL1" => Some(Paddle::L4),
            "FR1" => Some(Paddle::R4),
            "" => None,
            other => panic!("unexpected recording_paddle {other:?}"),
        };
        assert_eq!(ks.recording_paddle, want_paddle, "{name}: recording_paddle");
        assert_eq!(
            ks.config_index,
            js["config_index"].as_u64().unwrap() as u8,
            "{name}: config_index"
        );
        let js_rgb: [[u8; 3]; 5] = std::array::from_fn(|i| {
            [
                js["rgb"][i][0].as_u64().unwrap() as u8,
                js["rgb"][i][1].as_u64().unwrap() as u8,
                js["rgb"][i][2].as_u64().unwrap() as u8,
            ]
        });
        assert_eq!(ks.rgb, js_rgb, "{name}: rgb");
    }
}

#[test]
fn pad_capture_contains_expected_presses() {
    let pad_raw = include_bytes!("fixtures/pad/keys.bin");
    let (frames, rem) = pad_raw.as_chunks::<REPORT_LEN>();
    assert!(rem.is_empty());
    let states: Vec<KeyState> = frames
        .iter()
        .map(|frame| KeyState::parse(frame).expect("every pad frame is a valid 0x12 report"))
        .collect();
    assert_eq!(states.len(), 265);

    assert!(states.iter().any(|s| s.pressed.contains(Button::A)));
    assert!(states.iter().any(|s| s.pressed.contains(Button::B)));
    assert!(states.iter().any(|s| s.pressed.contains(Button::X)));
    assert!(states.iter().any(|s| s.pressed.contains(Button::Y)));
    assert!(states.iter().any(|s| s.pressed.contains(Button::L4)));
    assert!(states.iter().any(|s| s.pressed.contains(Button::R4)));
    assert!(
        states
            .iter()
            .any(|s| s.pressed.contains(Button::L2) && s.lt == 255)
    );
    assert!(states.iter().any(|s| s.pressed.contains(Button::Up)));
    assert!(states.iter().any(|s| s.pressed.contains(Button::Down)));
    assert!(states.iter().any(|s| s.pressed.contains(Button::Left)));
    assert!(states.iter().any(|s| s.pressed.contains(Button::Right)));
    assert!(states.iter().any(|s| s.left_stick.1 == -128));
    assert!(states.iter().any(|s| s.left_stick.1 == 127));
    assert!(states.iter().any(|s| s.left_stick.0 == -128));
    assert!(states.iter().any(|s| s.left_stick.0 == 127));
    assert!(
        states
            .iter()
            .all(|s| s.battery == 47 && s.config_index == 3)
    );
}

#[test]
fn rejects_non_state_or_short_reports() {
    assert_eq!(KeyState::parse(&[]), None);
    assert_eq!(KeyState::parse(&[REPORT_STATE; REPORT_LEN - 1]), None);

    let mut wrong_id = [0u8; REPORT_LEN];
    wrong_id[0] = 0x10;
    assert_eq!(KeyState::parse(&wrong_id), None);
    wrong_id[0] = 0x0F;
    assert_eq!(KeyState::parse(&wrong_id), None);
    wrong_id[0] = 0x00;
    assert_eq!(KeyState::parse(&wrong_id), None);
}

#[test]
fn button_set_operations() {
    let mut set = ButtonSet::EMPTY;
    assert!(set.is_empty());
    assert_eq!(set.len(), 0);
    assert_eq!(set.iter().count(), 0);

    set.insert(Button::L4);
    set.insert(Button::A);
    set.insert(Button::A); // idempotent
    assert!(!set.is_empty());
    assert_eq!(set.len(), 2);
    assert!(set.contains(Button::A));
    assert!(set.contains(Button::L4));
    assert!(!set.contains(Button::R4));
    assert_eq!(set.iter().collect::<Vec<_>>(), vec![Button::A, Button::L4]);
    assert_eq!(format!("{set:?}"), "ButtonSet([A, L4])");

    let collected: ButtonSet = [Button::L4, Button::A].into_iter().collect();
    assert_eq!(collected, set);

    set.remove(Button::A);
    assert_eq!(set.len(), 1);
    assert!(!set.contains(Button::A));
    assert!(set.contains(Button::L4));
}
