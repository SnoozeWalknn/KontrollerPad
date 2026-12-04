//! Cyclone 2 controller line-art widget (`PadArt`), parsed once from `assets/c2.svg`.
//!
//! Shapes are collected in SVG document order matching `GROUPS` in `mockup/index.html`
//! (100 elements total: index 0 is the `<defs><clipPath>` path, indices 1..=99 are the
//! visible line-art paths, polylines, polygons, lines, and rects). Fills and grip-light
//! glow strokes are tessellated once with `lyon_tessellation`; outlines are pre-flattened
//! into polylines and transformed cheaply into screen-space `egui` shapes every frame.
use std::fmt;
use std::sync::OnceLock;

use egui::{
    Color32, CursorIcon, Mesh, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2,
    epaint::{PathShape, Vertex},
};
use gamesir_proto::key_state::KeyState;
use gamesir_proto::profile::{Button, Stick};
use lyon_tessellation::geom::point;
use lyon_tessellation::path::{Path as LyonPath, iterator::PathIterator};
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, LineCap, LineJoin,
    StrokeOptions, StrokeTessellator, StrokeVertex, VertexBuffers,
};
use usvg::tiny_skia_path::{PathSegment, Transform};

use crate::model::{AppModel, Page};
use crate::theme;
use crate::theme::srgb_premultiplied;

const C2_SVG: &[u8] = include_bytes!("../assets/c2.svg");

/// Default SVG stroke width from `mockup/index.html` (`.pad svg .p { stroke-width: .62 }`).
const BASE_STROKE_SVG: f32 = 0.62;
/// Selected part stroke width from `mockup/index.html` (`.pad svg .sel { stroke-width: 1.3 }`).
const SELECTED_STROKE_SVG: f32 = 1.3;
/// Maximum left-stick cap displacement in SVG units (`translate(x * 7px, y * 7px)`).
const STICK_TRAVEL_SVG: f32 = 7.0;
/// Curve flattening / tessellation tolerance in SVG units.
const TESSELLATION_TOLERANCE: f32 = 0.15;

/// Grip-light glow passes: smoothly stepped Gaussian-weighted widening alpha strokes
/// approximating CSS `stroke-width: 16; filter: blur(7px); opacity: .8` plus the 7 px core
/// stroke from `mockup/index.html` (`L`/`R`).
const GRIP_LAYERS: &[(f32, f32)] = &[
    (40.0, 0.025),
    (35.0, 0.035),
    (30.0, 0.050),
    (25.5, 0.070),
    (21.5, 0.095),
    (18.0, 0.120),
    (15.0, 0.150),
    (12.5, 0.180),
    (10.0, 0.220),
    (8.2, 0.300),
    (7.0, 0.950),
];

/// Semantic parts of the Cyclone 2 artwork, matching `GROUPS` in `mockup/index.html`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Part {
    Shell = 0,
    Lt = 1,
    Rt = 2,
    Lb = 3,
    Rb = 4,
    Ls = 5,
    LsCap = 6,
    Rs = 7,
    RsCap = 8,
    Dpad = 9,
    Y = 10,
    X = 11,
    B = 12,
    A = 13,
    Home = 14,
    Capture = 15,
    M = 16,
    Select = 17,
    Start = 18,
}

impl Part {
    /// All 19 semantic controller parts.
    pub const ALL: [Part; 19] = [
        Part::Shell,
        Part::Lt,
        Part::Rt,
        Part::Lb,
        Part::Rb,
        Part::Ls,
        Part::LsCap,
        Part::Rs,
        Part::RsCap,
        Part::Dpad,
        Part::Y,
        Part::X,
        Part::B,
        Part::A,
        Part::Home,
        Part::Capture,
        Part::M,
        Part::Select,
        Part::Start,
    ];

    /// Hit-test priority order: smaller/foreground controls first, rings next, shell last.
    const HIT_ORDER: [Part; 19] = [
        Part::A,
        Part::B,
        Part::X,
        Part::Y,
        Part::Dpad,
        Part::LsCap,
        Part::RsCap,
        Part::Ls,
        Part::Rs,
        Part::Home,
        Part::Capture,
        Part::M,
        Part::Select,
        Part::Start,
        Part::Lb,
        Part::Rb,
        Part::Lt,
        Part::Rt,
        Part::Shell,
    ];

    /// Maps a configurable [`Button`] to its visual controller [`Part`], if shown on the front face.
    pub const fn from_button(button: Button) -> Option<Part> {
        match button {
            Button::A => Some(Part::A),
            Button::B => Some(Part::B),
            Button::X => Some(Part::X),
            Button::Y => Some(Part::Y),
            Button::L1 => Some(Part::Lb),
            Button::R1 => Some(Part::Rb),
            Button::L2 => Some(Part::Lt),
            Button::R2 => Some(Part::Rt),
            Button::L3 => Some(Part::LsCap),
            Button::R3 => Some(Part::RsCap),
            Button::Up | Button::Down | Button::Left | Button::Right => Some(Part::Dpad),
            Button::Select => Some(Part::Select),
            Button::Start => Some(Part::Start),
            Button::Capture => Some(Part::Capture),
            Button::L4 | Button::R4 => None,
        }
    }

    /// Maps a clicked [`Part`] to its configurable [`Button`], if any.
    pub const fn to_button(self) -> Option<Button> {
        match self {
            Part::A => Some(Button::A),
            Part::B => Some(Button::B),
            Part::X => Some(Button::X),
            Part::Y => Some(Button::Y),
            Part::Lb => Some(Button::L1),
            Part::Rb => Some(Button::R1),
            Part::Lt => Some(Button::L2),
            Part::Rt => Some(Button::R2),
            Part::Ls | Part::LsCap => Some(Button::L3),
            Part::Rs | Part::RsCap => Some(Button::R3),
            Part::Dpad => Some(Button::Up),
            Part::Select => Some(Button::Select),
            Part::Start => Some(Button::Start),
            Part::Capture => Some(Button::Capture),
            Part::Shell | Part::Home | Part::M => None,
        }
    }
}

const _: () = {
    assert!(Part::ALL.len() <= 32);
};

/// Compact bitset of [`Part`]s (e.g. currently pressed controller parts).
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct PartSet(u32);

impl PartSet {
    pub const EMPTY: PartSet = PartSet(0);

    const fn mask(part: Part) -> u32 {
        1u32 << (part as u8)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    pub const fn contains(self, part: Part) -> bool {
        self.0 & Self::mask(part) != 0
    }

    pub fn insert(&mut self, part: Part) {
        self.0 |= Self::mask(part);
    }

    pub fn remove(&mut self, part: Part) {
        self.0 &= !Self::mask(part);
    }

    pub fn iter(self) -> impl Iterator<Item = Part> {
        Part::ALL.into_iter().filter(move |&p| self.contains(p))
    }
}

impl FromIterator<Part> for PartSet {
    fn from_iter<T: IntoIterator<Item = Part>>(iter: T) -> Self {
        let mut set = PartSet::EMPTY;
        for p in iter {
            set.insert(p);
        }
        set
    }
}

impl fmt::Debug for PartSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PartSet(")?;
        f.debug_list().entries(self.iter()).finish()?;
        f.write_str(")")
    }
}

/// Per-frame visual state rendered onto [`PadArt`].
#[derive(Clone, Debug, PartialEq)]
pub struct PadVisual {
    /// Currently pressed parts (filled in brass; their glyphs invert to night).
    pub pressed: PartSet,
    /// Currently selected part (highlighted with a 1.3 SVG-unit signal-red stroke).
    pub selected: Option<Part>,
    /// Normalized left-stick deflection in `[-1.0, 1.0]` per axis (+X right, +Y down).
    pub ls_offset: Vec2,
    /// Normalized right-stick deflection in `[-1.0, 1.0]` per axis (+X right, +Y down).
    pub rs_offset: Vec2,
    /// Active grip-light color driving the glowing grip arcs and shell tint.
    pub light: Color32,
    /// Whether the grip lights are illuminated.
    pub grips_on: bool,
    /// Seconds since connect while the outline strokes draw themselves in; `None` once drawn.
    /// The grip lights stay off until the draw-in completes.
    pub draw_in: Option<f32>,
}

/// How long one stroke takes to draw in (the mockup's 1100 ms `stroke-dashoffset` transition).
pub const DRAW_IN_SECS: f32 = 1.1;
/// Stroke `i` starts `(i % 24) × 22 ms` after connect, as in the mockup.
const DRAW_IN_STAGGER_SECS: f32 = 0.022;
const DRAW_IN_STAGGER_SLOTS: usize = 24;
/// From connect until the last stroke is fully drawn.
pub const DRAW_IN_TOTAL_SECS: f32 =
    DRAW_IN_SECS + DRAW_IN_STAGGER_SECS * (DRAW_IN_STAGGER_SLOTS - 1) as f32;

/// Drawn fraction of shape `index`'s strokes `elapsed` seconds after connect, eased like the
/// mockup's `cubic-bezier(0.22, 1, 0.36, 1)` (ease-out quint).
fn draw_in_fraction(index: usize, elapsed: f32) -> f32 {
    let delay = (index % DRAW_IN_STAGGER_SLOTS) as f32 * DRAW_IN_STAGGER_SECS;
    let t = ((elapsed - delay) / DRAW_IN_SECS).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(5)
}

/// The leading `fraction` of a polyline's length (closing segment included when `closed`).
fn partial_polyline(mut pts: Vec<Pos2>, closed: bool, fraction: f32) -> Vec<Pos2> {
    if closed && let Some(&first) = pts.first() {
        pts.push(first);
    }
    let total: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = total * fraction;
    let mut out = Vec::with_capacity(pts.len());
    out.push(pts[0]);
    for w in pts.windows(2) {
        let len = w[0].distance(w[1]);
        if len >= left {
            if len > 0.0 {
                out.push(w[0].lerp(w[1], left / len));
            }
            break;
        }
        left -= len;
        out.push(w[1]);
    }
    out
}

impl Default for PadVisual {
    fn default() -> Self {
        Self {
            pressed: PartSet::EMPTY,
            selected: None,
            ls_offset: Vec2::ZERO,
            rs_offset: Vec2::ZERO,
            light: Color32::TRANSPARENT,
            grips_on: false,
            draw_in: None,
        }
    }
}

impl PadVisual {
    /// Builds live [`PadVisual`] state from the current [`AppModel`].
    pub fn from_model(model: &AppModel) -> Self {
        let mut pressed = PartSet::EMPTY;
        let mut ls_offset = Vec2::ZERO;
        let mut rs_offset = Vec2::ZERO;

        if let Some(ks) = model.key_state() {
            for btn in ks.pressed.iter() {
                if let Some(part) = Part::from_button(btn) {
                    pressed.insert(part);
                }
            }
            if ks.lt >= 20 {
                pressed.insert(Part::Lt);
            }
            if ks.rt >= 20 {
                pressed.insert(Part::Rt);
            }
            if ks.home {
                pressed.insert(Part::Home);
            }
            if ks.m_button {
                pressed.insert(Part::M);
            }
            ls_offset = Vec2::new(
                KeyState::normalize_axis(ks.left_stick.0) as f32,
                KeyState::normalize_axis(ks.left_stick.1) as f32,
            );
            rs_offset = Vec2::new(
                KeyState::normalize_axis(ks.right_stick.0) as f32,
                KeyState::normalize_axis(ks.right_stick.1) as f32,
            );
        }

        let selected = match model.current_page() {
            Page::Buttons => model.selected_button().and_then(Part::from_button),
            Page::Sticks => Some(match model.selected_stick() {
                Stick::Left => Part::Ls,
                Stick::Right => Part::Rs,
            }),
            _ => None,
        };

        let rgb = model.light_rgb();
        let grips_on = model.connected() && rgb != [0, 0, 0];
        let light = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);

        Self {
            pressed,
            selected,
            ls_offset,
            rs_offset,
            light,
            grips_on,
            draw_in: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShapeStyle {
    /// Non-rendered element (e.g. `<defs><clipPath>` at index 0).
    Hidden,
    /// Outer controller body (`index 5`).
    Shell,
    /// Filled button/stick cap (`theme::CAP` fill + `theme::INK` stroke).
    Cap,
    /// Unfilled outline-only part (`ls`, `rs` rings/arcs).
    Outline,
    /// Filled glyph/icon (`theme::INK` fill, no stroke; inverts to `theme::NIGHT` when `owner` is pressed).
    Glyph { owner: Option<Part> },
    /// Subtle moulding seam / crosshatch detail (`theme::SEAM` stroke, no fill).
    Faint,
    /// Subtle GAMESIR wordmark (`theme::DIM` at 50% opacity, no stroke).
    Logo,
}

#[derive(Clone, Debug)]
struct Subpath {
    points: Vec<[f32; 2]>,
    closed: bool,
}

#[derive(Clone, Debug)]
struct UnitMesh {
    vertices: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

#[derive(Clone, Debug)]
struct ArtShape {
    part: Option<Part>,
    style: ShapeStyle,
    fill: UnitMesh,
    strokes: Vec<Subpath>,
    bounds: Option<Rect>,
}

#[derive(Clone, Debug)]
struct GripLayer {
    mesh: UnitMesh,
    alpha: f32,
}

/// Pre-parsed and pre-tessellated Cyclone 2 vector art.
#[derive(Clone, Debug)]
pub struct PadArt {
    view_size: Vec2,
    shapes: Vec<ArtShape>,
    part_bounds: [Option<Rect>; Part::ALL.len()],
    grip_layers: Vec<GripLayer>,
}

/// Returns the process-wide cached [`PadArt`] instance (parsed once on first access).
pub fn shared() -> &'static PadArt {
    static ART: OnceLock<PadArt> = OnceLock::new();
    ART.get_or_init(PadArt::load)
}

impl PadArt {
    /// Parses `assets/c2.svg` once with `usvg`, tessellates fills and grip-light strokes
    /// with `lyon_tessellation`, and flattens outlines into polylines.
    pub fn load() -> PadArt {
        let styled_svg = normalize_svg_styles(C2_SVG);
        let options = usvg::Options::default();
        let tree = usvg::Tree::from_data(styled_svg.as_bytes(), &options)
            .expect("embedded assets/c2.svg must be valid SVG");
        let size = tree.size();
        let view_size = Vec2::new(size.width(), size.height());

        let mut raw_paths: Vec<(LyonPath, bool)> = Vec::with_capacity(100);
        // Index 0 in DOM `querySelectorAll('path,polygon,polyline,rect,line,circle,ellipse')`
        // is `<defs><clipPath id="clippath"><path .../></clipPath></defs>`. Collect any
        // clip-path paths first so document order indices 0..100 match `mockup/index.html` verbatim.
        collect_clip_paths(tree.root(), &mut raw_paths);
        collect_body_paths(tree.root(), &mut raw_paths);

        debug_assert_eq!(
            raw_paths.len(),
            100,
            "c2.svg must yield exactly 100 shape elements in document order"
        );

        let mut fill_tess = FillTessellator::new();
        let fill_opts = FillOptions::default()
            .with_tolerance(TESSELLATION_TOLERANCE)
            .with_fill_rule(FillRule::NonZero);

        let mut shapes = Vec::with_capacity(raw_paths.len());
        let mut part_bounds: [Option<Rect>; Part::ALL.len()] = [None; Part::ALL.len()];

        for (index, (lyon_path, is_clip_def)) in raw_paths.into_iter().enumerate() {
            let part = Self::part_of(index);
            let style = if is_clip_def {
                ShapeStyle::Hidden
            } else {
                style_of(index)
            };

            let (fill, strokes, bounds) = if style == ShapeStyle::Hidden {
                (
                    UnitMesh {
                        vertices: Vec::new(),
                        indices: Vec::new(),
                    },
                    Vec::new(),
                    None,
                )
            } else {
                let needs_fill = matches!(
                    style,
                    ShapeStyle::Shell
                        | ShapeStyle::Cap
                        | ShapeStyle::Outline
                        | ShapeStyle::Glyph { .. }
                        | ShapeStyle::Logo
                );
                let fill = if needs_fill {
                    tessellate_fill(&mut fill_tess, &fill_opts, &lyon_path)
                } else {
                    UnitMesh {
                        vertices: Vec::new(),
                        indices: Vec::new(),
                    }
                };
                let strokes = flatten_subpaths(&lyon_path);
                let bounds = compute_bounds(&fill.vertices, &strokes);
                (fill, strokes, bounds)
            };

            if let (Some(p), Some(b)) = (part, bounds) {
                let slot = &mut part_bounds[p as usize];
                *slot = Some(match *slot {
                    Some(existing) => existing.union(b),
                    None => b,
                });
            }

            shapes.push(ArtShape {
                part,
                style,
                fill,
                strokes,
                bounds,
            });
        }

        let grip_layers = build_grip_layers();

        PadArt {
            view_size,
            shapes,
            part_bounds,
            grip_layers,
        }
    }

    /// Number of collected SVG shape elements (100 for `c2.svg`).
    pub fn shape_count(&self) -> usize {
        self.shapes.len()
    }

    /// SVG viewBox size (`441.75 × 291.82`).
    pub fn view_size(&self) -> Vec2 {
        self.view_size
    }

    /// Maps an SVG document-order shape index (`0..100`) to its semantic [`Part`], matching
    /// `GROUPS` in `mockup/index.html`.
    pub fn part_of(index: usize) -> Option<Part> {
        match index {
            1 => Some(Part::Lt),
            2 => Some(Part::Rt),
            3 => Some(Part::Lb),
            4 => Some(Part::Rb),
            5 => Some(Part::Shell),
            12 => Some(Part::Dpad),
            16 => Some(Part::Home),
            17 | 18 | 56 => Some(Part::Ls),
            19 | 68 => Some(Part::Capture),
            20 | 64 => Some(Part::M),
            21 | 69 => Some(Part::Select),
            22 | 57 => Some(Part::Y),
            23 | 58 => Some(Part::X),
            24 | 59 => Some(Part::B),
            25 | 60 => Some(Part::A),
            28 | 30 => Some(Part::Rs),
            29 | 70 => Some(Part::Start),
            61..=63 => Some(Part::LsCap),
            65..=67 => Some(Part::RsCap),
            _ => None,
        }
    }

    /// Returns the union bounding box of `part` in SVG coordinates.
    pub fn part_bounds(&self, part: Part) -> Option<Rect> {
        self.part_bounds[part as usize]
    }

    /// Computes the screen-space destination rectangle for the SVG viewBox inside `available`.
    pub fn pad_screen_rect(&self, available: Rect) -> Rect {
        if available.width() <= 1.0 || available.height() <= 1.0 {
            return Rect::from_min_size(available.min, Vec2::ZERO);
        }
        // Matches mockup/index.html (.stage 900×610 above tabs, .pad 720×476 at left:90, top:34).
        let pad_x = available.width() * 0.10;
        let pad_top = available.height() * 0.056;
        let pad_bottom = available.height() * 0.164;
        let max_w = (available.width() - pad_x * 2.0).max(1.0);
        let max_h = (available.height() - pad_top - pad_bottom).max(1.0);
        let scale = (max_w / self.view_size.x).min(max_h / self.view_size.y);
        let fit = self.view_size * scale;
        let left = available.left() + (available.width() - fit.x) * 0.5;
        let top = available.top() + pad_top + (max_h - fit.y) * 0.5;
        Rect::from_min_size(Pos2::new(left, top), fit)
    }

    /// Returns the screen-space bounding rectangle of `part` when rendered into `available`.
    pub fn part_screen_bounds(&self, available: Rect, part: Part) -> Option<Rect> {
        let svg_rect = self.part_bounds(part)?;
        let dst = self.pad_screen_rect(available);
        let scale = dst.width() / self.view_size.x;
        Some(Rect::from_min_max(
            Pos2::new(
                dst.left() + svg_rect.left() * scale,
                dst.top() + svg_rect.top() * scale,
            ),
            Pos2::new(
                dst.left() + svg_rect.right() * scale,
                dst.top() + svg_rect.bottom() * scale,
            ),
        ))
    }

    /// Renders the controller line art into `ui`'s available rect and returns any clicked [`Part`].
    pub fn show(&self, ui: &mut Ui, state: &PadVisual) -> Option<Part> {
        let available = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(available, Sense::click());
        let dst = self.pad_screen_rect(available);
        if dst.width() <= 1.0 || dst.height() <= 1.0 {
            return None;
        }

        let scale = dst.width() / self.view_size.x;
        let origin = dst.min;
        let ls_offset_svg = Vec2::new(
            state.ls_offset.x.clamp(-1.0, 1.0) * STICK_TRAVEL_SVG,
            state.ls_offset.y.clamp(-1.0, 1.0) * STICK_TRAVEL_SVG,
        );
        let rs_offset_svg = Vec2::new(
            state.rs_offset.x.clamp(-1.0, 1.0) * STICK_TRAVEL_SVG,
            state.rs_offset.y.clamp(-1.0, 1.0) * STICK_TRAVEL_SVG,
        );

        let painter = ui.painter_at(available);
        let base_stroke_w = (BASE_STROKE_SVG * scale).max(0.85);
        let sel_stroke_w = (SELECTED_STROKE_SVG * scale).max(1.5);
        let shell_color = shell_fill_color(state.light, state.grips_on);
        let logo_color = srgb_premultiplied([theme::DIM.r(), theme::DIM.g(), theme::DIM.b()], 0.5);

        for (index, shape) in self.shapes.iter().enumerate() {
            if shape.style == ShapeStyle::Hidden {
                continue;
            }

            let part = shape.part;
            let is_pressed = part.is_some_and(|p| state.pressed.contains(p));
            let is_selected = part.is_some() && state.selected == part;
            let offset_svg = match part {
                Some(Part::LsCap) => ls_offset_svg,
                Some(Part::RsCap) => rs_offset_svg,
                _ => Vec2::ZERO,
            };

            let (fill_color, stroke_color, stroke_w) = match shape.style {
                ShapeStyle::Hidden => continue,
                ShapeStyle::Shell => {
                    let fill = if is_pressed {
                        theme::BRASS
                    } else {
                        shell_color
                    };
                    let (sc, sw) = if is_selected {
                        (theme::SIGNAL, sel_stroke_w)
                    } else if is_pressed {
                        (theme::BRASS, base_stroke_w)
                    } else {
                        (theme::INK, base_stroke_w)
                    };
                    (Some(fill), Some(sc), sw)
                }
                ShapeStyle::Cap => {
                    let fill = if is_pressed { theme::BRASS } else { theme::CAP };
                    let (sc, sw) = if is_selected {
                        (theme::SIGNAL, sel_stroke_w)
                    } else if is_pressed {
                        (theme::BRASS, base_stroke_w)
                    } else {
                        (theme::INK, base_stroke_w)
                    };
                    (Some(fill), Some(sc), sw)
                }
                ShapeStyle::Outline => {
                    let fill = is_pressed.then_some(theme::BRASS);
                    let (sc, sw) = if is_selected {
                        (theme::SIGNAL, sel_stroke_w)
                    } else if is_pressed {
                        (theme::BRASS, base_stroke_w)
                    } else {
                        (theme::INK, base_stroke_w)
                    };
                    (fill, Some(sc), sw)
                }
                ShapeStyle::Glyph { owner } => {
                    let owner_pressed = owner.is_some_and(|p| state.pressed.contains(p));
                    let fill = if owner_pressed {
                        theme::NIGHT
                    } else {
                        theme::INK
                    };
                    (Some(fill), None, 0.0)
                }
                ShapeStyle::Faint => (None, Some(theme::SEAM), base_stroke_w),
                ShapeStyle::Logo => (Some(logo_color), None, 0.0),
            };

            if let Some(color) = fill_color
                && !shape.fill.indices.is_empty()
            {
                painter.add(Shape::mesh(transform_mesh(
                    &shape.fill,
                    origin,
                    scale,
                    offset_svg,
                    color,
                )));
            }

            // Glyphs and the logo have no strokes; every outline draws itself in on connect.
            let drawn = state
                .draw_in
                .map_or(1.0, |elapsed| draw_in_fraction(index, elapsed));
            if let Some(color) = stroke_color
                && stroke_w > 0.0
                && drawn > 0.0
            {
                let stroke = Stroke::new(stroke_w, color);
                for subpath in &shape.strokes {
                    if subpath.points.len() < 2 {
                        continue;
                    }
                    let pts: Vec<Pos2> = subpath
                        .points
                        .iter()
                        .map(|&[x, y]| {
                            Pos2::new(
                                origin.x + (x + offset_svg.x) * scale,
                                origin.y + (y + offset_svg.y) * scale,
                            )
                        })
                        .collect();
                    let path_shape = if drawn < 1.0 {
                        PathShape::line(partial_polyline(pts, subpath.closed, drawn), stroke)
                    } else if subpath.closed {
                        PathShape::closed_line(pts, stroke)
                    } else {
                        PathShape::line(pts, stroke)
                    };
                    painter.add(Shape::Path(path_shape));
                }
            }
        }

        // Grip lights drawn last over the shell in the art's own SVG coordinates.
        let light_rgb = [state.light.r(), state.light.g(), state.light.b()];
        if state.grips_on && state.draw_in.is_none() && light_rgb != [0, 0, 0] {
            for layer in &self.grip_layers {
                let color = srgb_premultiplied(light_rgb, layer.alpha);
                painter.add(Shape::mesh(transform_mesh(
                    &layer.mesh,
                    origin,
                    scale,
                    Vec2::ZERO,
                    color,
                )));
            }
        }

        // Pointer hover cursor for interactive button parts.
        if let Some(hover_pos) = response.hover_pos() {
            let svg_pos = screen_to_svg(hover_pos, origin, scale);
            if let Some(hovered) = self.hit_test_svg(svg_pos, ls_offset_svg, rs_offset_svg)
                && hovered.to_button().is_some()
            {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }

        if response.clicked()
            && let Some(click_pos) = response.interact_pointer_pos()
        {
            let svg_pos = screen_to_svg(click_pos, origin, scale);
            return self.hit_test_svg(svg_pos, ls_offset_svg, rs_offset_svg);
        }

        None
    }

    fn hit_test_svg(
        &self,
        svg_pos: Pos2,
        ls_offset_svg: Vec2,
        rs_offset_svg: Vec2,
    ) -> Option<Part> {
        for &candidate in &Part::HIT_ORDER {
            let test_pos = match candidate {
                Part::LsCap => Pos2::new(svg_pos.x - ls_offset_svg.x, svg_pos.y - ls_offset_svg.y),
                Part::RsCap => Pos2::new(svg_pos.x - rs_offset_svg.x, svg_pos.y - rs_offset_svg.y),
                _ => svg_pos,
            };

            let Some(bounds) = self.part_bounds(candidate) else {
                continue;
            };
            if !bounds.expand(1.5).contains(test_pos) {
                continue;
            }

            if self.part_contains_svg_point(candidate, test_pos) {
                return Some(candidate);
            }
        }
        None
    }

    fn part_contains_svg_point(&self, part: Part, p: Pos2) -> bool {
        for shape in &self.shapes {
            if shape.part != Some(part) {
                continue;
            }
            if let Some(b) = shape.bounds
                && !b.expand(1.5).contains(p)
            {
                continue;
            }
            if point_in_mesh(&shape.fill, p) {
                return true;
            }
        }
        false
    }
}

fn screen_to_svg(screen_pos: Pos2, origin: Pos2, scale: f32) -> Pos2 {
    Pos2::new(
        (screen_pos.x - origin.x) / scale,
        (screen_pos.y - origin.y) / scale,
    )
}

fn style_of(index: usize) -> ShapeStyle {
    match index {
        0 => ShapeStyle::Hidden,
        5 => ShapeStyle::Shell,
        1..=4 | 12 | 16 | 19..=25 | 29 | 57..=70 => ShapeStyle::Cap,
        17 | 18 | 28 | 30 | 56 => ShapeStyle::Outline,
        31 | 32 => ShapeStyle::Glyph {
            owner: Some(Part::Home),
        },
        74 => ShapeStyle::Glyph {
            owner: Some(Part::Y),
        },
        75 => ShapeStyle::Glyph {
            owner: Some(Part::X),
        },
        76 => ShapeStyle::Glyph {
            owner: Some(Part::B),
        },
        77 => ShapeStyle::Glyph {
            owner: Some(Part::A),
        },
        78 => ShapeStyle::Glyph {
            owner: Some(Part::M),
        },
        79 | 80 => ShapeStyle::Glyph {
            owner: Some(Part::Select),
        },
        81..=83 => ShapeStyle::Glyph {
            owner: Some(Part::Start),
        },
        71..=73 => ShapeStyle::Glyph { owner: None },
        88..=94 => ShapeStyle::Logo,
        _ => ShapeStyle::Faint,
    }
}

/// Replaces `<style>...</style>` in `c2.svg` with a uniform fill+stroke rule so `usvg`
/// preserves every SVG shape element (including `<line>`, `<polyline>`, `<rect class="cls-21">`,
/// and `<defs><clipPath id="clippath">`) in exact DOM document order.
fn normalize_svg_styles(svg_bytes: &[u8]) -> String {
    let raw = std::str::from_utf8(svg_bytes).expect("c2.svg must be valid UTF-8");
    let replacement = "<style>path,polygon,polyline,rect,line,circle,ellipse{fill:#000;stroke:#000;stroke-width:1px;}.cls-26{clip-path:url(#clippath);}</style>";
    if let (Some(start), Some(end)) = (raw.find("<style>"), raw.find("</style>")) {
        let end_full = end + "</style>".len();
        let mut out = String::with_capacity(raw.len());
        out.push_str(&raw[..start]);
        out.push_str(replacement);
        out.push_str(&raw[end_full..]);
        out
    } else {
        raw.to_owned()
    }
}

fn collect_clip_paths(group: &usvg::Group, out: &mut Vec<(LyonPath, bool)>) {
    if let Some(clip) = group.clip_path() {
        collect_paths_from_group(clip.root(), true, out);
    }
    for child in group.children() {
        if let usvg::Node::Group(g) = child {
            collect_clip_paths(g, out);
        }
    }
}

fn collect_body_paths(group: &usvg::Group, out: &mut Vec<(LyonPath, bool)>) {
    collect_paths_from_group(group, false, out);
}

fn collect_paths_from_group(
    group: &usvg::Group,
    is_clip_def: bool,
    out: &mut Vec<(LyonPath, bool)>,
) {
    for child in group.children() {
        match child {
            usvg::Node::Group(g) => collect_paths_from_group(g, is_clip_def, out),
            usvg::Node::Path(p) => {
                out.push((usvg_path_to_lyon(p.data(), p.abs_transform()), is_clip_def));
            }
            usvg::Node::Image(_) | usvg::Node::Text(_) => {}
        }
    }
}

fn usvg_path_to_lyon(path: &usvg::tiny_skia_path::Path, transform: Transform) -> LyonPath {
    let mut builder = LyonPath::builder();
    let mut in_subpath = false;

    let map = |pt: usvg::tiny_skia_path::Point| {
        let mut p = pt;
        transform.map_point(&mut p);
        point(p.x, p.y)
    };

    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                if in_subpath {
                    builder.end(false);
                }
                builder.begin(map(p));
                in_subpath = true;
            }
            PathSegment::LineTo(p) => {
                if in_subpath {
                    builder.line_to(map(p));
                }
            }
            PathSegment::QuadTo(c, p) => {
                if in_subpath {
                    builder.quadratic_bezier_to(map(c), map(p));
                }
            }
            PathSegment::CubicTo(c1, c2, p) => {
                if in_subpath {
                    builder.cubic_bezier_to(map(c1), map(c2), map(p));
                }
            }
            PathSegment::Close => {
                if in_subpath {
                    builder.end(true);
                    in_subpath = false;
                }
            }
        }
    }

    if in_subpath {
        builder.end(false);
    }

    builder.build()
}

fn tessellate_fill(tess: &mut FillTessellator, options: &FillOptions, path: &LyonPath) -> UnitMesh {
    let mut buffers: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
    let _ = tess.tessellate_path(
        path,
        options,
        &mut BuffersBuilder::new(&mut buffers, |v: FillVertex<'_>| {
            let p = v.position();
            [p.x, p.y]
        }),
    );
    UnitMesh {
        vertices: buffers.vertices,
        indices: buffers.indices,
    }
}

fn flatten_subpaths(path: &LyonPath) -> Vec<Subpath> {
    let mut subpaths = Vec::new();
    let mut current: Vec<[f32; 2]> = Vec::new();

    for ev in path.iter().flattened(TESSELLATION_TOLERANCE) {
        match ev {
            lyon_tessellation::path::Event::Begin { at } => {
                if !current.is_empty() {
                    subpaths.push(Subpath {
                        points: std::mem::take(&mut current),
                        closed: false,
                    });
                }
                current.push([at.x, at.y]);
            }
            lyon_tessellation::path::Event::Line { to, .. } => {
                current.push([to.x, to.y]);
            }
            lyon_tessellation::path::Event::End { close, .. } => {
                if !current.is_empty() {
                    subpaths.push(Subpath {
                        points: std::mem::take(&mut current),
                        closed: close,
                    });
                }
            }
            lyon_tessellation::path::Event::Quadratic { .. }
            | lyon_tessellation::path::Event::Cubic { .. } => {}
        }
    }

    if !current.is_empty() {
        subpaths.push(Subpath {
            points: current,
            closed: false,
        });
    }

    subpaths
}

fn compute_bounds(vertices: &[[f32; 2]], strokes: &[Subpath]) -> Option<Rect> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    let mut include = |x: f32, y: f32| {
        if x < min_x {
            min_x = x;
        }
        if y < min_y {
            min_y = y;
        }
        if x > max_x {
            max_x = x;
        }
        if y > max_y {
            max_y = y;
        }
    };

    for &[x, y] in vertices {
        include(x, y);
    }
    for sp in strokes {
        for &[x, y] in &sp.points {
            include(x, y);
        }
    }

    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some(Rect::from_min_max(
            Pos2::new(min_x, min_y),
            Pos2::new(max_x, max_y),
        ))
    } else {
        None
    }
}

/// Builds the two cubic grip-light arcs from `mockup/index.html` (`L` and `R`) and tessellates
/// each width pass once with round end-caps and round joins.
fn build_grip_layers() -> Vec<GripLayer> {
    // L: M 48 120 C 30 146 33 162 50 176 C 64 187 80 196 101 204
    // R: M 393.75 120 C 411.75 146 408.75 162 391.75 176 C 377.75 187 361.75 196 340.75 204
    let mut builder = LyonPath::builder();
    builder.begin(point(48.0, 120.0));
    builder.cubic_bezier_to(point(30.0, 146.0), point(33.0, 162.0), point(50.0, 176.0));
    builder.cubic_bezier_to(point(64.0, 187.0), point(80.0, 196.0), point(101.0, 204.0));
    builder.end(false);

    builder.begin(point(393.75, 120.0));
    builder.cubic_bezier_to(
        point(411.75, 146.0),
        point(408.75, 162.0),
        point(391.75, 176.0),
    );
    builder.cubic_bezier_to(
        point(377.75, 187.0),
        point(361.75, 196.0),
        point(340.75, 204.0),
    );
    builder.end(false);
    let grips_path = builder.build();

    let mut stroke_tess = StrokeTessellator::new();
    GRIP_LAYERS
        .iter()
        .map(|&(width, alpha)| {
            let mut buffers: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
            let opts = StrokeOptions::default()
                .with_tolerance(TESSELLATION_TOLERANCE)
                .with_line_width(width)
                .with_line_cap(LineCap::Round)
                .with_line_join(LineJoin::Round);
            let _ = stroke_tess.tessellate_path(
                &grips_path,
                &opts,
                &mut BuffersBuilder::new(&mut buffers, |v: StrokeVertex<'_, '_>| {
                    let p = v.position();
                    [p.x, p.y]
                }),
            );
            GripLayer {
                mesh: UnitMesh {
                    vertices: buffers.vertices,
                    indices: buffers.indices,
                },
                alpha,
            }
        })
        .collect()
}

fn transform_mesh(
    unit: &UnitMesh,
    origin: Pos2,
    scale: f32,
    offset_svg: Vec2,
    color: Color32,
) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(unit.vertices.len());
    for &[x, y] in &unit.vertices {
        mesh.vertices.push(Vertex {
            pos: Pos2::new(
                origin.x + (x + offset_svg.x) * scale,
                origin.y + (y + offset_svg.y) * scale,
            ),
            uv: egui::epaint::WHITE_UV,
            color,
        });
    }
    mesh.indices.extend_from_slice(&unit.indices);
    mesh
}

/// Matches CSS `color-mix(in srgb, var(--deck) 85%, var(--light) 4%)`: normalized RGB mix
/// at 89% sRGB-premultiplied opacity so the stage ambient glow subtly tints the shell.
fn shell_fill_color(light: Color32, grips_on: bool) -> Color32 {
    let deck = [
        f32::from(theme::DECK.r()),
        f32::from(theme::DECK.g()),
        f32::from(theme::DECK.b()),
    ];
    if !grips_on || [light.r(), light.g(), light.b()] == [0, 0, 0] {
        return srgb_premultiplied([theme::DECK.r(), theme::DECK.g(), theme::DECK.b()], 0.85);
    }
    let l = [
        f32::from(light.r()),
        f32::from(light.g()),
        f32::from(light.b()),
    ];
    // Premultiplied sRGB sum directly equals `0.85 * DECK + 0.04 * LIGHT` with alpha `0.89`.
    Color32::from_rgba_premultiplied(
        (deck[0] * 0.85 + l[0] * 0.04).round().clamp(0.0, 255.0) as u8,
        (deck[1] * 0.85 + l[1] * 0.04).round().clamp(0.0, 255.0) as u8,
        (deck[2] * 0.85 + l[2] * 0.04).round().clamp(0.0, 255.0) as u8,
        (255.0 * 0.89_f32).round() as u8,
    )
}

fn point_in_mesh(mesh: &UnitMesh, p: Pos2) -> bool {
    for &[i0, i1, i2] in mesh.indices.as_chunks::<3>().0 {
        let a = mesh.vertices[i0 as usize];
        let b = mesh.vertices[i1 as usize];
        let c = mesh.vertices[i2 as usize];
        if point_in_triangle(p, a, b, c) {
            return true;
        }
    }
    false
}

fn point_in_triangle(p: Pos2, a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let sign = |p1: [f32; 2], p2: [f32; 2]| -> f32 {
        (p.x - p2[0]) * (p1[1] - p2[1]) - (p1[0] - p2[0]) * (p.y - p2[1])
    };
    let d1 = sign(a, b);
    let d2 = sign(b, c);
    let d3 = sign(c, a);
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}
