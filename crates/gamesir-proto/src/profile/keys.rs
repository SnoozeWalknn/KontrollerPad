//! Key packets: remapping, turbo and toggle of every configurable button, and the paddle macros.
//!
//! Layout from `Tn.fromBytes`/`fromModel` (prettified 10727-10750, 10811-10827) and its helpers `N`/`K`
//! (paddles, 5678-5753) and `k`/`M` (triggers, 5754-5831); app view from `p`/`R` (5400-5481, 5566-5622).
use std::ops::Range;

use super::flag;
use crate::commands::Paddle;

/// The buttons the official C2 UI can configure (`CanMappingKeys`, prettified 29689), named as on
/// the pad. Home (`PS`) has a key packet but is not configurable there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Button {
    A,
    B,
    X,
    Y,
    L1,
    L2,
    L3,
    R1,
    R2,
    R3,
    Up,
    Down,
    Left,
    Right,
    L4,
    R4,
    Select,
    Start,
    Capture,
}

impl Button {
    /// In `CanMappingKeys` order; `ALL[b as usize] == b`.
    pub const ALL: [Button; 19] = [
        Button::A,
        Button::B,
        Button::X,
        Button::Y,
        Button::L1,
        Button::L2,
        Button::L3,
        Button::R1,
        Button::R2,
        Button::R3,
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::L4,
        Button::R4,
        Button::Select,
        Button::Start,
        Button::Capture,
    ];

    /// The official `hn.Button` name.
    pub fn js_name(self) -> &'static str {
        match self {
            Button::A => "CRO",
            Button::B => "CIR",
            Button::X => "SQU",
            Button::Y => "TRI",
            Button::L1 => "L1",
            Button::L2 => "L2",
            Button::L3 => "L3",
            Button::R1 => "R1",
            Button::R2 => "R2",
            Button::R3 => "R3",
            Button::Up => "Up",
            Button::Down => "Under",
            Button::Left => "Left",
            Button::Right => "Right",
            Button::L4 => "FL1",
            Button::R4 => "FR1",
            Button::Select => "Sel",
            Button::Start => "Sta",
            Button::Capture => "Camera",
        }
    }

    /// Where this button's key packet starts. The 7-byte packets follow the 32-byte name and the
    /// 32-byte `Fun_Data` in `An` order (prettified 10665-10682; `PS` is the 13th), then the two
    /// 159-byte paddle packets, then the two 28-byte trigger packets.
    const fn packet(self) -> usize {
        const fn key(i: usize) -> usize {
            KEYS_START + i * KEY_LEN
        }
        match self {
            Button::Up => key(0),
            Button::Down => key(1),
            Button::Left => key(2),
            Button::Right => key(3),
            Button::L1 => key(4),
            Button::R1 => key(5),
            Button::L3 => key(6),
            Button::R3 => key(7),
            Button::A => key(8),
            Button::B => key(9),
            Button::X => key(10),
            Button::Y => key(11),
            Button::Select => key(13),
            Button::Start => key(14),
            Button::Capture => key(15),
            Button::L4 => PADDLES_START,
            Button::R4 => PADDLES_START + PADDLE_LEN,
            Button::L2 => TRIGGERS_START,
            Button::R2 => TRIGGERS_START + TRIGGER_LEN,
        }
    }

    /// Byte ranges of one part of this button's packet. Key and paddle packets start
    /// `turbo_en, turbo_speed, map_en, map_value1..3, toggle_en`; trigger packets put the five
    /// `dead_module` bytes between turbo and map.
    const fn part(self, part: Part) -> Range<usize> {
        let start = self.packet();
        let map = match self {
            Button::L2 | Button::R2 => start + 7,
            _ => start + 2,
        };
        match part {
            Part::Turbo => start..start + 2,
            Part::Map => map..map + 4,
            Part::Toggle => map + 4..map + 5,
        }
    }
}

const KEYS_START: usize = 64;
const KEY_LEN: usize = 7;
const PADDLES_START: usize = KEYS_START + 16 * KEY_LEN;
const PADDLE_LEN: usize = 159;
pub(super) const TRIGGERS_START: usize = PADDLES_START + 2 * PADDLE_LEN;
pub(super) const TRIGGER_LEN: usize = 28;
/// The macro block of a paddle packet: everything after its first 7 bytes.
const MACRO_OFFSET: usize = 7;

const _: () = {
    let mut i = 0;
    while i < Button::ALL.len() {
        assert!(Button::ALL[i] as usize == i);
        i += 1;
    }
};

#[derive(Clone, Copy)]
enum Part {
    Turbo,
    Map,
    Toggle,
}

const fn table(part: Part) -> [Range<usize>; 19] {
    let mut out = [const { 0..0 }; 19];
    let mut i = 0;
    while i < out.len() {
        out[i] = Button::ALL[i].part(part);
        i += 1;
    }
    out
}

pub(super) static TURBO: [Range<usize>; 19] = table(Part::Turbo);
pub(super) static MAP: [Range<usize>; 19] = table(Part::Map);
pub(super) static TOGGLE: [Range<usize>; 19] = table(Part::Toggle);
pub(super) static MACRO: [Range<usize>; 2] = [
    PADDLES_START + MACRO_OFFSET..PADDLES_START + PADDLE_LEN,
    PADDLES_START + PADDLE_LEN + MACRO_OFFSET..PADDLES_START + 2 * PADDLE_LEN,
];

pub(super) fn paddle_index(p: Paddle) -> usize {
    match p {
        Paddle::L4 => 0,
        Paddle::R4 => 1,
    }
}

pub(super) fn paddle_button(p: Paddle) -> Button {
    match p {
        Paddle::L4 => Button::L4,
        Paddle::R4 => Button::R4,
    }
}

/// A mapping or macro target (`yn` codes, named by `Sn`, prettified 10147-10495).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyCode(pub u8);

impl KeyCode {
    /// No key: what the official app writes for an empty slot or a name it does not know.
    pub const NONE: KeyCode = KeyCode(0);
    /// Explicitly suppress the output (`NC`), unlike an empty/default mapping.
    pub const NC: KeyCode = KeyCode(255);

    /// The official `hn.Button` name, or `None` for a code the official app does not know.
    pub fn name(self) -> Option<&'static str> {
        KEY_NAMES
            .iter()
            .find(|(c, _)| *c == self.0)
            .map(|(_, n)| *n)
    }

    pub fn from_name(name: &str) -> Option<KeyCode> {
        KEY_NAMES
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(c, _)| KeyCode(*c))
    }
}

static KEY_NAMES: [(u8, &str); 144] = [
    (1, "Up"),
    (2, "Under"),
    (3, "Left"),
    (4, "Right"),
    (5, "L1"),
    (6, "R1"),
    (7, "L3"),
    (8, "R3"),
    (9, "CRO"),
    (10, "CIR"),
    (11, "SQU"),
    (12, "TRI"),
    (13, "PS"),
    (14, "Sel"),
    (15, "Sta"),
    (16, "Camera"),
    (17, "FL1"),
    (18, "FR1"),
    (19, "L2"),
    (20, "R2"),
    (21, "LSUp"),
    (22, "LSUnder"),
    (23, "LSLeft"),
    (24, "LSRight"),
    (25, "RSUp"),
    (26, "RSUnder"),
    (27, "RSLeft"),
    (28, "RSRight"),
    (50, "KB_ESC"),
    (51, "KB_F1"),
    (52, "KB_F2"),
    (53, "KB_F3"),
    (54, "KB_F4"),
    (55, "KB_F5"),
    (56, "KB_F6"),
    (57, "KB_F7"),
    (58, "KB_F8"),
    (59, "KB_F9"),
    (60, "KB_F10"),
    (61, "KB_F11"),
    (62, "KB_F12"),
    (63, "KB_BACKQUOTE"),
    (64, "KB_1"),
    (65, "KB_2"),
    (66, "KB_3"),
    (67, "KB_4"),
    (68, "KB_5"),
    (69, "KB_6"),
    (70, "KB_7"),
    (71, "KB_8"),
    (72, "KB_9"),
    (73, "KB_0"),
    (74, "KB_DEC"),
    (75, "KB_ADD"),
    (76, "KB_BACKSPACE"),
    (77, "KB_TAB"),
    (78, "KB_Q"),
    (79, "KB_W"),
    (80, "KB_E"),
    (81, "KB_R"),
    (82, "KB_T"),
    (83, "KB_Y"),
    (84, "KB_U"),
    (85, "KB_I"),
    (86, "KB_O"),
    (87, "KB_P"),
    (88, "KB_LBRACKETS"),
    (89, "KB_RBRACKETS"),
    (90, "KB_BACKSLASH"),
    (91, "KB_CAPSLOCK"),
    (92, "KB_A"),
    (93, "KB_S"),
    (94, "KB_D"),
    (95, "KB_F"),
    (96, "KB_G"),
    (97, "KB_H"),
    (98, "KB_J"),
    (99, "KB_K"),
    (100, "KB_L"),
    (101, "KB_SEMI"),
    (102, "KB_QUOTE"),
    (103, "KB_ENTER"),
    (104, "KB_LSHIFT"),
    (105, "KB_Z"),
    (106, "KB_X"),
    (107, "KB_C"),
    (108, "KB_V"),
    (109, "KB_B"),
    (110, "KB_N"),
    (111, "KB_M"),
    (112, "KB_COMMA"),
    (113, "KB_DOT"),
    (114, "KB_SLASH"),
    (115, "KB_RSHIFT"),
    (116, "KB_LCTRL"),
    (117, "KB_WIN"),
    (118, "KB_LALT"),
    (119, "KB_SPACE"),
    (120, "KB_RALT"),
    (121, "KB_RCTRL"),
    (122, "KB_NUM_INSERT"),
    (123, "KB_NUM_HOME"),
    (124, "KB_NUM_PGUP"),
    (125, "KB_NUM_DELETE"),
    (126, "KB_NUM_END"),
    (127, "KB_NUM_PGDN"),
    (128, "KB_NUM_UP"),
    (129, "KB_NUM_DOWN"),
    (130, "KB_NUM_LEFT"),
    (131, "KB_NUM_RIGHT"),
    (132, "KB_NUM_LOCK"),
    (133, "KB_NUM_DIV"),
    (134, "KB_NUM_MUL"),
    (135, "KB_NUM_DEC"),
    (136, "KB_NUM_ADD"),
    (137, "KB_NUM_DOT"),
    (138, "KB_NUM_ENTER"),
    (139, "KB_NUM_0"),
    (140, "KB_NUM_1"),
    (141, "KB_NUM_2"),
    (142, "KB_NUM_3"),
    (143, "KB_NUM_4"),
    (144, "KB_NUM_5"),
    (145, "KB_NUM_6"),
    (146, "KB_NUM_7"),
    (147, "KB_NUM_8"),
    (148, "KB_NUM_9"),
    (149, "KB_NUM_PLAY"),
    (150, "KB_NUM_STOP"),
    (151, "KB_NUM_NEXT"),
    (152, "KB_NUM_PREV"),
    (153, "KB_NUM_VOL_UP"),
    (154, "KB_NUM_VOL_DOWN"),
    (155, "KB_NUM_MUTE"),
    (200, "MS_LEFT_CLICK"),
    (201, "MS_MID_CLICK"),
    (202, "MS_RIGHT_CLICK"),
    (203, "MS_BUTTON5"),
    (204, "MS_BUTTON4"),
    (205, "MS_WHEEL_UP"),
    (206, "MS_WHEEL_DOWN"),
    (230, "Mute"),
    (231, "Shift"),
    (255, "NC"),
];

/// Mapping targets: up to three (`map_module`).
pub const MAX_MAP_KEYS: usize = 3;

/// `map_en, map_value1..3`. The official app shows the known codes when bit 0 of `map_en` is set;
/// unknown nonzero codes are kept here so they survive display and are visible.
pub(super) fn decode_map(b: &[u8]) -> Vec<KeyCode> {
    if !flag(b[0]) {
        return Vec::new();
    }
    b[1..]
        .iter()
        .filter(|&&c| c != 0)
        .map(|&c| KeyCode(c))
        .collect()
}

/// As `R` writes `mapKeys`: `map_en` 1 if any, the codes in order, then zeros.
pub(super) fn encode_map(keys: &[KeyCode], out: &mut [u8]) {
    assert!(
        keys.len() <= MAX_MAP_KEYS,
        "{} mapping targets, at most {MAX_MAP_KEYS}",
        keys.len()
    );
    out.fill(0);
    out[0] = u8::from(!keys.is_empty());
    for (o, k) in out[1..].iter_mut().zip(keys) {
        *o = k.0;
    }
}

/// `turbo_en, turbo_speed`: the speed while bit 0 of `turbo_en` is set, else 0 (off).
pub(super) fn decode_turbo(b: &[u8]) -> u8 {
    if flag(b[0]) { b[1] } else { 0 }
}

pub(super) fn encode_turbo(speed: u8, out: &mut [u8]) {
    out[0] = u8::from(speed > 0);
    out[1] = speed;
}

/// Macro steps per paddle; the 30th has no delay bytes.
pub const MAX_STEPS: usize = 30;
const STEP_LEN: usize = 5;

/// A paddle macro as the official app edits it (`macro`, prettified 5435-5458).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Macro {
    pub press_to_trigger: bool,
    pub cycle: bool,
    pub cycle_time: u16,
    /// At most `MAX_STEPS`; a macro with no steps is off.
    pub steps: Vec<MacroStep>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacroStep {
    pub key: KeyCode,
    pub hold: u16,
    /// Ignored for the 30th step, which stores none (it reads back as 0).
    pub delay: u16,
}

/// The macro block: status bits (on, press to trigger, cycle), cycle time (big-endian), step count,
/// then the steps `key, hold_h, hold_l, delay_h, delay_l` (`N`, prettified 5678-5723).
pub(super) fn decode_macro(b: &[u8]) -> Macro {
    let status = b[0];
    let count = usize::from(b[3]).min(MAX_STEPS);
    let be = |i: usize| u16::from_be_bytes([b[i], b[i + 1]]);
    let steps = if flag(status) {
        (0..count)
            .map(|i| {
                let s = 4 + i * STEP_LEN;
                MacroStep {
                    key: KeyCode(b[s]),
                    hold: be(s + 1),
                    delay: if i + 1 < MAX_STEPS { be(s + 3) } else { 0 },
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    Macro {
        press_to_trigger: status & 2 != 0,
        cycle: status & 4 != 0,
        cycle_time: be(1),
        steps,
    }
}

/// As `R` and `K` write a macro (prettified 5582-5605, 5724-5753): steps past the count are zeroed.
pub(super) fn encode_macro(m: &Macro, out: &mut [u8]) {
    let n = m.steps.len();
    assert!(n <= MAX_STEPS, "{n} macro steps, at most {MAX_STEPS}");
    out.fill(0);
    out[0] = u8::from(n > 0) | u8::from(m.press_to_trigger) << 1 | u8::from(m.cycle) << 2;
    out[1..3].copy_from_slice(&m.cycle_time.to_be_bytes());
    out[3] = n as u8;
    for (i, step) in m.steps.iter().enumerate() {
        let s = 4 + i * STEP_LEN;
        out[s] = step.key.0;
        out[s + 1..s + 3].copy_from_slice(&step.hold.to_be_bytes());
        if i + 1 < MAX_STEPS {
            out[s + 3..s + 5].copy_from_slice(&step.delay.to_be_bytes());
        }
    }
}
