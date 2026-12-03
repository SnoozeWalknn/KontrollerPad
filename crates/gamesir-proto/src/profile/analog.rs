//! The modules sticks, triggers and motion share: deadzone (`dead_module`), response curve
//! (`linear_module`) and output mapping (`map_module`).
//!
//! Packet layout from `k`/`M` (triggers), `C`/`F` (sticks) and `b`/`U` (motion), prettified 5754-5990;
//! app view from `s`, `u`, `l`/`d`/`c` and `_` (5314-5398); app write from `m`, `h`, `y`/`S`/`P` and `E`
//! (5508-5565).
use std::ops::Range;

use super::keys::KeyCode;
use super::motion::MotionKind;
use super::sticks::Stick;
use super::triggers::Trigger;

/// An analog input with a deadzone and a response curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Analog {
    Stick(Stick),
    Trigger(Trigger),
    Motion(MotionKind),
}

impl Analog {
    pub const ALL: [Analog; 6] = [
        Analog::Stick(Stick::Left),
        Analog::Stick(Stick::Right),
        Analog::Trigger(Trigger::Left),
        Analog::Trigger(Trigger::Right),
        Analog::Motion(MotionKind::Aim),
        Analog::Motion(MotionKind::Tilt),
    ];

    /// Position in `ALL`.
    const fn index(self) -> usize {
        match self {
            Analog::Stick(s) => s as usize,
            Analog::Trigger(t) => 2 + t as usize,
            Analog::Motion(m) => 4 + m as usize,
        }
    }

    /// The input's object in the official app profile.
    pub(super) fn js_prefix(self) -> String {
        match self {
            Analog::Stick(s) => format!("Sticks.{}", s.js_name()),
            Analog::Trigger(t) => format!("KeyProfiles.{}", t.js_name()),
            Analog::Motion(m) => format!("Motion.{}", m.js_name()),
        }
    }

    /// Offset of `dead_en`, the first byte of the 5-byte `dead_module`.
    const fn dead(self) -> usize {
        match self {
            Analog::Stick(s) => s.packet() + 2,
            Analog::Trigger(t) => t.packet() + 2,
            Analog::Motion(m) => m.packet() + 3,
        }
    }

    /// Offset of `linear_module_en`, the first byte of the 13-byte `linear_module`.
    const fn linear(self) -> usize {
        match self {
            Analog::Stick(s) => s.packet() + 7,
            Analog::Trigger(t) => t.packet() + 15,
            Analog::Motion(m) => m.packet() + 8,
        }
    }
}

/// `dead_module` after `dead_en`: `front_dead, back_dead, anti_front_dead, anti_back_dead`.
/// Curve points sit between `begin..end` (x) and `anti_begin..anti_end` (y).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadzone {
    pub begin: u8,
    pub end: u8,
    pub anti_begin: u8,
    pub anti_end: u8,
}

impl Deadzone {
    /// What the official app shows while `dead_en` is clear (`s`, prettified 5317-5322).
    const OFF: Deadzone = Deadzone {
        begin: 5,
        end: 100,
        anti_begin: 0,
        anti_end: 100,
    };
}

/// One curve point as stored: `original_data` (x) and `target_data` (y), in 255ths of the deadzone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurvePoint {
    pub x: u8,
    pub y: u8,
}

impl CurvePoint {
    /// The point in percent, as the official app shows it against `dz` (`l`/`d`, prettified 5354-5364).
    pub fn percent(self, dz: &Deadzone) -> (u8, u8) {
        (
            to_percent(self.x, dz.begin, dz.end),
            to_percent(self.y, dz.anti_begin, dz.anti_end),
        )
    }

    /// The point the official app stores for percent `(x, y)` against `dz` (`y`/`S`, prettified
    /// 5536-5547). A percent outside the deadzone is clamped to 0 or 255; an empty range stores 0.
    pub fn from_percent(x: u8, y: u8, dz: &Deadzone) -> CurvePoint {
        CurvePoint {
            x: from_percent(x, dz.begin, dz.end),
            y: from_percent(y, dz.anti_begin, dz.anti_end),
        }
    }
}

/// `Math.round`.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// `c` (prettified 5360): always between `lo` and `hi`.
fn to_percent(raw: u8, lo: u8, hi: u8) -> u8 {
    let (lo, hi) = (f64::from(lo), f64::from(hi));
    js_round(f64::from(raw) / 255.0 * (hi - lo) + lo) as u8
}

/// `P` (prettified 5545), then `formatBytes` (`NaN` → 0) and a clamp to a byte.
fn from_percent(pct: u8, lo: u8, hi: u8) -> u8 {
    let (lo, hi) = (f64::from(lo), f64::from(hi));
    let v = js_round((f64::from(pct) - lo) / (hi - lo) * 255.0);
    // `as` saturates (±Infinity included) and maps NaN to 0.
    v.clamp(0.0, 255.0) as u8
}

/// `linear_module`: `linear_status`, `linear_data` and the three movable points. The official app fixes
/// the first point at (0, 0) and the last at (255, 255).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Curve {
    /// `type` (`linear_status`).
    pub kind: u8,
    /// `curvature` (`linear_data`).
    pub curvature: u8,
    pub points: [CurvePoint; 3],
}

/// `map_module`: what the input drives (`advanceMap`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    /// `outputType` (`map_index`).
    pub kind: u8,
    /// `reverseHorizontal` (`x_flip`).
    pub invert_x: bool,
    /// `reverseVertical` (`y_flip`).
    pub invert_y: bool,
    /// `cross` (`map_cross`).
    pub cross: u8,
    pub axis_ratio: u8,
    pub mouse_dpi: u8,
    pub wheel: Wheel,
}

/// `wheelMapping`: keys for the centre and the four directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wheel {
    /// `outline` (`map_dead_value`).
    pub center: KeyCode,
    pub up: KeyCode,
    pub down: KeyCode,
    pub left: KeyCode,
    pub right: KeyCode,
}

/// `map_module` byte order after `map_en` (prettified 5862-5874).
const X_FLIP: usize = 1;
const Y_FLIP: usize = 2;
const RATIO: usize = 3;
const DPI: usize = 4;
const INDEX: usize = 5;
const CROSS: usize = 6;
const UP: usize = 7;
const DOWN: usize = 8;
const LEFT: usize = 9;
const RIGHT: usize = 10;
const CENTER: usize = 11;
pub(super) const MAP_LEN: usize = 12;

/// `linear_module` byte order after `linear_module_en`: status, data, then (x, y) for points 1..=5.
const LINEAR_LEN: usize = 13;
const STATUS: usize = 1;
const DATA: usize = 2;
const POINT_1: usize = 3;
/// Points 2..=4, the editable ones.
const POINTS: Range<usize> = 5..11;
const POINT_5: usize = 11;

/// The bytes a deadzone edit writes: `dead_module`, and the editable curve points it re-encodes.
pub(super) static DEADZONE: [[Range<usize>; 2]; 6] = {
    let mut out = [const { [0..0, 0..0] }; 6];
    let mut i = 0;
    while i < 6 {
        let a = Analog::ALL[i];
        assert!(a.index() == i);
        out[i] = [
            a.dead()..a.dead() + 5,
            a.linear() + POINTS.start..a.linear() + POINTS.end,
        ];
        i += 1;
    }
    out
};

pub(super) static CURVE: [Range<usize>; 6] = {
    let mut out = [const { 0..0 }; 6];
    let mut i = 0;
    while i < 6 {
        let l = Analog::ALL[i].linear();
        out[i] = l..l + LINEAR_LEN;
        i += 1;
    }
    out
};

pub(super) fn deadzone_ranges(a: Analog) -> &'static [Range<usize>] {
    &DEADZONE[a.index()]
}

pub(super) fn curve_range(a: Analog) -> &'static Range<usize> {
    &CURVE[a.index()]
}

/// The deadzone as the official app shows it.
pub(super) fn decode_deadzone(img: &[u8], a: Analog) -> Deadzone {
    let d = a.dead();
    if img[d] == 0 {
        return Deadzone::OFF;
    }
    Deadzone {
        begin: img[d + 1],
        end: img[d + 2],
        anti_begin: img[d + 3],
        anti_end: img[d + 4],
    }
}

/// Writes `dz` and enables the deadzone (`m`). An enabled curve keeps its points' percentages, as the
/// official app re-encodes them against the new range (`h`); an axis whose range is unchanged keeps
/// its stored bytes.
pub(super) fn encode_deadzone(img: &mut [u8], a: Analog, dz: &Deadzone) {
    let d = a.dead();
    let l = a.linear();
    // The official app reads point percentages against the stored range even while `dead_en` is clear
    // (`u`, prettified 5342-5347).
    let old = [img[d + 1], img[d + 2], img[d + 3], img[d + 4]];
    if img[l] != 0 {
        let axes = [
            (old[0], old[1], dz.begin, dz.end),
            (old[2], old[3], dz.anti_begin, dz.anti_end),
        ];
        for (axis, (lo, hi, new_lo, new_hi)) in axes.into_iter().enumerate() {
            if (lo, hi) == (new_lo, new_hi) {
                continue;
            }
            for p in POINTS.step_by(2) {
                let b = &mut img[l + p + axis];
                *b = from_percent(to_percent(*b, lo, hi), new_lo, new_hi);
            }
        }
    }
    enable(&mut img[d]);
    img[d + 1..d + 5].copy_from_slice(&[dz.begin, dz.end, dz.anti_begin, dz.anti_end]);
}

/// The curve as the official app shows it; a disabled curve shows the official default.
pub(super) fn decode_curve(img: &[u8], a: Analog) -> Curve {
    let l = a.linear();
    if img[l] == 0 {
        let dz = decode_deadzone(img, a);
        return Curve {
            kind: 0,
            curvature: 100,
            points: [25, 50, 75].map(|p| CurvePoint::from_percent(p, p, &dz)),
        };
    }
    let point = |p: usize| CurvePoint {
        x: img[l + p],
        y: img[l + p + 1],
    };
    Curve {
        kind: img[l + STATUS],
        curvature: img[l + DATA],
        points: [
            point(POINTS.start),
            point(POINTS.start + 2),
            point(POINTS.start + 4),
        ],
    }
}

/// Writes `c` and enables the curve (`h`); enabling also writes the fixed end points.
pub(super) fn encode_curve(img: &mut [u8], a: Analog, c: &Curve) {
    let l = a.linear();
    if img[l] == 0 {
        img[l] = 1;
        img[l + POINT_1..l + POINT_1 + 2].copy_from_slice(&[0, 0]);
        img[l + POINT_5..l + POINT_5 + 2].copy_from_slice(&[255, 255]);
    }
    img[l + STATUS] = c.kind;
    img[l + DATA] = c.curvature;
    for (i, p) in c.points.iter().enumerate() {
        img[l + POINTS.start + 2 * i] = p.x;
        img[l + POINTS.start + 2 * i + 1] = p.y;
    }
}

/// The output as the official app shows it; `map` is the `map_module` slice, `default_kind` the
/// `outputType` shown while `map_en` is clear (`In`, prettified 10564).
pub(super) fn decode_output(map: &[u8], default_kind: u8) -> Output {
    if map[0] == 0 {
        return Output {
            kind: default_kind,
            invert_x: false,
            invert_y: false,
            cross: 0,
            axis_ratio: 50,
            mouse_dpi: 50,
            wheel: Wheel {
                center: KeyCode::NONE,
                up: KeyCode::NONE,
                down: KeyCode::NONE,
                left: KeyCode::NONE,
                right: KeyCode::NONE,
            },
        };
    }
    Output {
        kind: map[INDEX],
        invert_x: map[X_FLIP] & 1 != 0,
        invert_y: map[Y_FLIP] & 1 != 0,
        cross: map[CROSS],
        axis_ratio: map[RATIO],
        mouse_dpi: map[DPI],
        wheel: Wheel {
            center: KeyCode(map[CENTER]),
            up: KeyCode(map[UP]),
            down: KeyCode(map[DOWN]),
            left: KeyCode(map[LEFT]),
            right: KeyCode(map[RIGHT]),
        },
    }
}

/// Writes `o` into the `map_module` slice and enables it (`E`).
pub(super) fn encode_output(map: &mut [u8], o: &Output) {
    enable(&mut map[0]);
    map[X_FLIP] = u8::from(o.invert_x);
    map[Y_FLIP] = u8::from(o.invert_y);
    map[RATIO] = o.axis_ratio;
    map[DPI] = o.mouse_dpi;
    map[INDEX] = o.kind;
    map[CROSS] = o.cross;
    map[UP] = o.wheel.up.0;
    map[DOWN] = o.wheel.down.0;
    map[LEFT] = o.wheel.left.0;
    map[RIGHT] = o.wheel.right.0;
    map[CENTER] = o.wheel.center.0;
}

/// Sets a module enable the official app tests for truth (`x && …`), keeping a set byte as stored.
pub(super) fn enable(b: &mut u8) {
    if *b == 0 {
        *b = 1;
    }
}
