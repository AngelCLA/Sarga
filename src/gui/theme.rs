//! Sistema de diseño SARGA. by CLA Tech: tokens de color, métricas, tipografía
//! y visuales claros de egui. Todo el resto de la GUI consume estos tokens.

use std::sync::Arc;

use eframe::egui;

const fn rgb(hex: u32) -> egui::Color32 {
    egui::Color32::from_rgb(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    )
}

// Superficies
pub const HEADER_BG: egui::Color32 = rgb(0xFFFFFF);
pub const SIDEBAR_BG: egui::Color32 = rgb(0xF7F7F5);
pub const SURFACE_BG: egui::Color32 = rgb(0xFFFFFF);
pub const PREVIEW_BG: egui::Color32 = rgb(0xEFEFF2);
pub const SEGMENT_BG: egui::Color32 = rgb(0xF1F1F3);
pub const BORDER: egui::Color32 = rgb(0xE4E4E7);
pub const DOCK_CARD_BORDER: egui::Color32 = rgb(0xDCDCE0);
pub const INPUT_BG: egui::Color32 = rgb(0xFFFFFF);
pub const INPUT_BORDER: egui::Color32 = rgb(0xD4D4D8);
pub const INPUT_BORDER_HOVER: egui::Color32 = rgb(0xA1A1AA);
pub const DISABLED_BG: egui::Color32 = rgb(0xF4F4F5);

// Texto
pub const TEXT_PRIMARY: egui::Color32 = rgb(0x161618);
pub const TEXT_SECONDARY: egui::Color32 = rgb(0x52525B);
pub const TEXT_SUBTLE: egui::Color32 = rgb(0x71717A);

// Acento CLA Tech (uso quirúrgico)
pub const ACCENT: egui::Color32 = rgb(0xA800C8);
pub const ACCENT_HOVER: egui::Color32 = rgb(0x9000AD);
pub const ACCENT_ACTIVE: egui::Color32 = rgb(0x7A0094);
pub const ACCENT_TINT: egui::Color32 = rgb(0xFAF0FC);
pub const ACCENT_BORDER: egui::Color32 = rgb(0xC026D3);
pub const SARGA_BRIGHT: egui::Color32 = rgb(0xD400FF);

// Estados semánticos suaves
pub const OK_TEXT: egui::Color32 = rgb(0x15803D);
pub const OK_BG: egui::Color32 = rgb(0xDCFCE7);
pub const OK_BORDER: egui::Color32 = rgb(0xBBF7D0);
pub const OK_DOT: egui::Color32 = rgb(0x22C55E);
pub const WARN_TEXT: egui::Color32 = rgb(0xB45309);
pub const WARN_BG: egui::Color32 = rgb(0xFEF3C7);
pub const WARN_BORDER: egui::Color32 = rgb(0xFDE68A);
pub const WARN_DOT: egui::Color32 = rgb(0xD97706);
pub const ERR_TEXT: egui::Color32 = rgb(0xB91C1C);
pub const ERR_BG: egui::Color32 = rgb(0xFEE2E2);
pub const ERR_BORDER: egui::Color32 = rgb(0xFECACA);
pub const ERR_DOT: egui::Color32 = rgb(0xDC2626);

// Geometría
pub const RADIUS_CARD: u8 = 8;
pub const RADIUS_BUTTON: u8 = 6;
pub const RADIUS_PILL: u8 = 255;
pub const HEADER_HEIGHT: f32 = 56.0;
pub const SIDEBAR_DEFAULT_WIDTH: f32 = 288.0;
pub const DOCK_DEFAULT_WIDTH: f32 = 380.0;
pub const CONTENT_PADDING: i8 = 24;

/// Familia tipográfica para encabezados (Montserrat semibold).
pub fn display_font_family() -> egui::FontFamily {
    egui::FontFamily::Name("display".into())
}

/// Visuals claros de egui con la paleta de la marca.
pub fn theme_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::light();
    visuals.dark_mode = false;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.panel_fill = SURFACE_BG;
    visuals.window_fill = SURFACE_BG;
    visuals.window_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.faint_bg_color = SIDEBAR_BG;
    visuals.extreme_bg_color = INPUT_BG;
    visuals.weak_text_color = Some(TEXT_SUBTLE);
    visuals.hyperlink_color = ACCENT;
    visuals.warn_fg_color = WARN_TEXT;
    visuals.error_fg_color = ERR_TEXT;
    visuals.selection.bg_fill = ACCENT_TINT;
    visuals.selection.stroke = egui::Stroke::new(1.0, ACCENT);
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals.window_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: egui::Color32::from_black_alpha(28),
    };
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: egui::Color32::from_black_alpha(24),
    };

    let button_radius = egui::CornerRadius::same(RADIUS_BUTTON);
    visuals.widgets.noninteractive.weak_bg_fill = SURFACE_BG;
    visuals.widgets.noninteractive.bg_fill = SURFACE_BG;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(RADIUS_CARD);

    visuals.widgets.inactive.weak_bg_fill = INPUT_BG;
    visuals.widgets.inactive.bg_fill = INPUT_BG;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, INPUT_BORDER);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = button_radius;

    visuals.widgets.hovered.weak_bg_fill = DISABLED_BG;
    visuals.widgets.hovered.bg_fill = INPUT_BG;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, INPUT_BORDER_HOVER);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = button_radius;

    visuals.widgets.active.weak_bg_fill = ACCENT_TINT;
    visuals.widgets.active.bg_fill = ACCENT_TINT;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT_BORDER);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, ACCENT);
    visuals.widgets.active.corner_radius = button_radius;

    visuals.widgets.open.weak_bg_fill = ACCENT_TINT;
    visuals.widgets.open.bg_fill = INPUT_BG;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, ACCENT_BORDER);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = button_radius;

    visuals
}

/// Fuentes tipográficas embebidas: Inter para texto y Montserrat para display.
pub fn theme_fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "inter".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "montserrat".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/fonts/Montserrat-SemiBold.ttf"
        ))),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "inter".to_owned());

    let proportional_fallbacks: Vec<String> = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let display_family: Vec<String> = std::iter::once("montserrat".to_owned())
        .chain(std::iter::once("inter".to_owned()))
        .chain(
            proportional_fallbacks
                .into_iter()
                .filter(|name| name != "inter"),
        )
        .collect();
    fonts.families.insert(display_font_family(), display_family);
    fonts
}

/// Aplica la paleta y las fuentes al contexto de egui.
pub fn apply_theme(ctx: &egui::Context) {
    ctx.set_visuals(theme_visuals());
    ctx.set_fonts(theme_fonts());
    ctx.style_mut_of(ctx.theme(), |style| {
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::new(19.0, display_font_family()),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::new(14.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::new(13.5, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::new(12.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::new(12.5, egui::FontFamily::Monospace),
        );

        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.interact_size = egui::vec2(44.0, 30.0);
        style.spacing.window_margin = egui::Margin::same(16);
        style.spacing.menu_margin = egui::Margin::same(8);
        style.spacing.indent = 16.0;
        style.spacing.combo_width = 160.0;
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.bar_inner_margin = 3.0;
        style.spacing.scroll.bar_outer_margin = 3.0;

        style.visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(RADIUS_CARD);
        style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(RADIUS_BUTTON);
        style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(RADIUS_BUTTON);
        style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(RADIUS_BUTTON);
        style.visuals.widgets.open.corner_radius = egui::CornerRadius::same(RADIUS_BUTTON);
    });
}
