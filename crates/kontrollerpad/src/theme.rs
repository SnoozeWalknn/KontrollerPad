//! Design tokens, embedded OFL fonts, and egui theme installation for `kontrollerpad`.
use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke,
    TextStyle, Visuals,
};

/// Window background ("room with the lights off").
pub const NIGHT: Color32 = Color32::from_rgb(0x17, 0x12, 0x1C);
/// Panels, inspector surface, segmented control track, and tray chips.
pub const DECK: Color32 = Color32::from_rgb(0x20, 0x19, 0x29);
/// Moulding seams, dividers, and active segment pill fill.
pub const SEAM: Color32 = Color32::from_rgb(0x34, 0x2A, 0x3F);
/// Subtle raised surface for button caps and hover states.
pub const CAP: Color32 = Color32::from_rgb(0x2A, 0x22, 0x33);
/// Primary text and line art.
pub const INK: Color32 = Color32::from_rgb(0xD9, 0xD2, 0xE3);
/// Secondary text (5.6:1 contrast on [`DECK`]).
pub const DIM: Color32 = Color32::from_rgb(0x9A, 0x90, 0xA8);
/// Primary accent (D-pad / bumper brass, Save button, active tab underline).
pub const BRASS: Color32 = Color32::from_rgb(0xD8, 0xBF, 0x7E);
/// Darker brass used for the inline Save progress fill (`color-mix(NIGHT 22%, BRASS)`).
pub const BRASS_PROGRESS: Color32 = Color32::from_rgb(0xAD, 0x99, 0x68);
/// Slightly softened brass for the idle Save button (still warm and legible on [`NIGHT`]).
pub const BRASS_MUTED: Color32 = Color32::from_rgb(0xC8, 0xB1, 0x75);
/// Signal red for staged/edited indicators, active selection, and errors.
pub const SIGNAL: Color32 = Color32::from_rgb(0xFF, 0x5A, 0x4A);
/// Status green for connected indicator and saved confirmation.
pub const OK: Color32 = Color32::from_rgb(0x7F, 0xD4, 0x9B);

/// Named `FontFamily` for Chakra Petch SemiBold (wordmark, headings, numbers, primary actions).
pub const FONT_CHAKRA: &str = "Chakra";
/// Named `FontFamily` for Chakra Petch Medium.
pub const FONT_CHAKRA_MEDIUM: &str = "ChakraMedium";

const CHAKRA_SEMIBOLD_TTF: &[u8] = include_bytes!("../assets/fonts/ChakraPetch-SemiBold.ttf");
const CHAKRA_MEDIUM_TTF: &[u8] = include_bytes!("../assets/fonts/ChakraPetch-Medium.ttf");
const PLEX_SANS_TTF: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-Variable.ttf");

/// Returns a [`FontId`] in the embedded Chakra Petch SemiBold family.
pub fn chakra(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_CHAKRA.into()))
}

/// Returns a [`FontId`] in the embedded Chakra Petch Medium family.
pub fn chakra_medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_CHAKRA_MEDIUM.into()))
}

/// Returns a [`FontId`] in the embedded IBM Plex Sans proportional UI family.
pub fn plex(size: f32) -> FontId {
    FontId::proportional(size)
}

pub(crate) fn srgb_premultiplied(rgb: [u8; 3], alpha: f32) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    Color32::from_rgba_premultiplied(
        (f32::from(rgb[0]) * a).round() as u8,
        (f32::from(rgb[1]) * a).round() as u8,
        (f32::from(rgb[2]) * a).round() as u8,
        (255.0 * a).round() as u8,
    )
}

/// Installs the embedded OFL fonts, dark [`Visuals`], typography scale, and spacing tokens.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert(
        "chakra-semibold".to_owned(),
        Arc::new(FontData::from_static(CHAKRA_SEMIBOLD_TTF)),
    );
    fonts.font_data.insert(
        "chakra-medium".to_owned(),
        Arc::new(FontData::from_static(CHAKRA_MEDIUM_TTF)),
    );
    fonts.font_data.insert(
        "plex".to_owned(),
        Arc::new(FontData::from_static(PLEX_SANS_TTF)),
    );

    fonts.families.insert(
        FontFamily::Proportional,
        vec!["plex".to_owned(), "chakra-medium".to_owned()],
    );
    fonts.families.insert(
        FontFamily::Monospace,
        vec!["chakra-medium".to_owned(), "plex".to_owned()],
    );
    fonts.families.insert(
        FontFamily::Name(FONT_CHAKRA.into()),
        vec![
            "chakra-semibold".to_owned(),
            "chakra-medium".to_owned(),
            "plex".to_owned(),
        ],
    );
    fonts.families.insert(
        FontFamily::Name(FONT_CHAKRA_MEDIUM.into()),
        vec![
            "chakra-medium".to_owned(),
            "chakra-semibold".to_owned(),
            "plex".to_owned(),
        ],
    );
    ctx.set_fonts(fonts);

    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.override_text_color = Some(INK);
    visuals.panel_fill = NIGHT;
    visuals.window_fill = DECK;
    visuals.faint_bg_color = DECK;
    visuals.extreme_bg_color = NIGHT;
    visuals.code_bg_color = CAP;
    visuals.warn_fg_color = BRASS;
    visuals.error_fg_color = SIGNAL;
    visuals.hyperlink_color = BRASS;
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.window_stroke = Stroke::new(1.0_f32, SEAM);
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;

    visuals.selection.bg_fill = SEAM;
    visuals.selection.stroke = Stroke::new(1.0_f32, BRASS);

    visuals.widgets.noninteractive.bg_fill = DECK;
    visuals.widgets.noninteractive.weak_bg_fill = DECK;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, SEAM);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, INK);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(9);

    visuals.widgets.inactive.bg_fill = CAP;
    visuals.widgets.inactive.weak_bg_fill = DECK;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, SEAM);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, INK);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(9);

    visuals.widgets.hovered.bg_fill = SEAM;
    visuals.widgets.hovered.weak_bg_fill = CAP;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BRASS);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, INK);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(9);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = BRASS;
    visuals.widgets.active.weak_bg_fill = SEAM;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, BRASS);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, NIGHT);
    visuals.widgets.active.corner_radius = CornerRadius::same(9);
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = SEAM;
    visuals.widgets.open.weak_bg_fill = SEAM;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, BRASS);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, INK);
    visuals.widgets.open.corner_radius = CornerRadius::same(9);

    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        style.text_styles = BTreeMap::from([
            (TextStyle::Small, plex(13.0)),
            (TextStyle::Body, plex(15.0)),
            (TextStyle::Button, plex(15.0)),
            (TextStyle::Heading, chakra(24.0)),
            (TextStyle::Monospace, chakra_medium(14.0)),
        ]);
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.window_margin = egui::Margin::same(16);
        style.interaction.selectable_labels = false;
    });
}
