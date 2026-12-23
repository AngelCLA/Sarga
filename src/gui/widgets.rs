//! Widgets reutilizables del sistema visual SARGA. Dibujados con `egui::Painter`
//! y los tokens de `theme`, sin dependencias externas.

use eframe::egui;

use super::theme::{
    ACCENT, ACCENT_TINT, BORDER, INPUT_BG, INPUT_BORDER, INPUT_BORDER_HOVER, RADIUS_CARD,
    RADIUS_PILL, SEGMENT_BG, SURFACE_BG, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_SUBTLE,
    display_font_family,
};

/// Toggle switch de 40×22 px: pista magenta activa o gris inactiva, perilla blanca.
pub fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = egui::vec2(40.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let track = if *on {
            if response.is_pointer_button_down_on() {
                super::theme::ACCENT_ACTIVE
            } else if hovered {
                super::theme::ACCENT_HOVER
            } else {
                ACCENT
            }
        } else if hovered {
            INPUT_BORDER_HOVER
        } else {
            INPUT_BORDER
        };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(RADIUS_PILL), track);
        let knob_radius = 8.0;
        let knob_x = if *on {
            rect.right() - 11.0
        } else {
            rect.left() + 11.0
        };
        ui.painter().circle_filled(
            egui::pos2(knob_x, rect.center().y),
            knob_radius,
            egui::Color32::WHITE,
        );
    }
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.interact_egui_cursor()
}

trait ResponseExt {
    fn interact_egui_cursor(self) -> Self;
}

impl ResponseExt for egui::Response {
    fn interact_egui_cursor(self) -> Self {
        self.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

/// Control segmentado tipo pill. Devuelve `true` si el usuario cambió la selección.
pub fn segmented_tabs<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    egui::Frame::new()
        .fill(SEGMENT_BG)
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
                for (value, label) in options {
                    let active = *current == *value;
                    let text_color = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };
                    let scope = ui.scope(|ui| {
                        let widgets = &mut ui.style_mut().visuals.widgets;
                        if active {
                            for widget in [
                                &mut widgets.inactive,
                                &mut widgets.hovered,
                                &mut widgets.active,
                            ] {
                                widget.weak_bg_fill = SURFACE_BG;
                                widget.bg_fill = SURFACE_BG;
                                widget.bg_stroke = egui::Stroke::NONE;
                            }
                        } else {
                            widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
                            widgets.inactive.bg_fill = egui::Color32::TRANSPARENT;
                            widgets.inactive.bg_stroke = egui::Stroke::NONE;
                            widgets.hovered.weak_bg_fill = SURFACE_BG.gamma_multiply(0.55);
                            widgets.hovered.bg_fill = SURFACE_BG.gamma_multiply(0.55);
                            widgets.hovered.bg_stroke = egui::Stroke::NONE;
                            widgets.active.weak_bg_fill = SURFACE_BG;
                            widgets.active.bg_fill = SURFACE_BG;
                            widgets.active.bg_stroke = egui::Stroke::NONE;
                        }
                        ui.spacing_mut().button_padding = egui::vec2(12.0, 5.0);
                        let button = egui::Button::new(
                            egui::RichText::new(*label)
                                .size(13.0)
                                .color(text_color)
                                .strong(),
                        )
                        .min_size(egui::vec2(0.0, 28.0))
                        .corner_radius(egui::CornerRadius::same(6));
                        ui.add(button)
                    });
                    if scope.inner.clicked() && !active {
                        *current = *value;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Tipo de ícono de etiqueta para las tarjetas de tamaño.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelIcon {
    Standard,
    Large,
    Custom,
}

fn paint_label_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    color: egui::Color32,
    kind: LabelIcon,
) {
    let size = match kind {
        LabelIcon::Large => egui::vec2(26.0, 32.0),
        LabelIcon::Custom => egui::vec2(30.0, 28.0),
        LabelIcon::Standard => egui::vec2(34.0, 23.0),
    };
    let rect = egui::Rect::from_center_size(center, size);
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(RADIUS_CARD),
        egui::Stroke::new(1.5, color),
        egui::StrokeKind::Inside,
    );
    match kind {
        LabelIcon::Standard | LabelIcon::Large => {
            let inner = rect.shrink(4.0);
            painter.add(egui::Shape::dashed_line(
                &[
                    inner.left_top(),
                    inner.right_top(),
                    inner.right_bottom(),
                    inner.left_bottom(),
                    inner.left_top(),
                ],
                egui::Stroke::new(1.0, color.gamma_multiply(0.55)),
                3.0,
                2.5,
            ));
        }
        LabelIcon::Custom => {
            let start = egui::pos2(rect.left() + 5.0, rect.bottom() - 6.0);
            let end = egui::pos2(rect.right() - 6.0, rect.top() + 5.0);
            painter.line_segment([start, end], egui::Stroke::new(1.4, color));
            for step in 1..4 {
                let t = step as f32 / 4.0;
                let point = start + (end - start) * t;
                let perpendicular =
                    egui::vec2(-(end - start).y, (end - start).x).normalized() * 2.2;
                painter.line_segment(
                    [point - perpendicular, point + perpendicular],
                    egui::Stroke::new(1.2, color),
                );
            }
        }
    }
}

/// Tarjeta de preset de tamaño de etiqueta (icono `Painter` + título + subtítulo).
pub fn preset_card(
    ui: &mut egui::Ui,
    kind: LabelIcon,
    title: &str,
    subtitle: &str,
    active: bool,
    width: f32,
) -> egui::Response {
    let id = ui.make_persistent_id(("preset_card", title));
    let frame = egui::Frame::new()
        .fill(if active { ACCENT_TINT } else { INPUT_BG })
        .stroke(egui::Stroke::new(
            if active { 1.5 } else { 1.0 },
            if active { ACCENT } else { INPUT_BORDER },
        ))
        .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
        .inner_margin(egui::Margin::symmetric(8, 12))
        .show(ui, |ui| {
            ui.set_width((width - 16.0).max(48.0));
            ui.set_min_height(72.0);
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let icon_color = if active { ACCENT } else { TEXT_SUBTLE };
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(38.0, 34.0), egui::Sense::hover());
                paint_label_icon(ui.painter(), icon_rect.center(), icon_color, kind);
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(title)
                            .font(egui::FontId::new(11.0, egui::FontFamily::Proportional))
                            .color(if active { ACCENT } else { TEXT_PRIMARY })
                            .strong(),
                    )
                    .wrap(),
                );
                ui.add(
                    egui::Label::new(egui::RichText::new(subtitle).size(10.5).color(if active {
                        ACCENT
                    } else {
                        TEXT_SUBTLE
                    }))
                    .wrap(),
                );
            });
        });
    let rect = frame.response.rect;
    let response = ui.interact(rect, id, egui::Sense::click());
    let hovered = response.hovered();
    if hovered && !active {
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(RADIUS_CARD),
            egui::Stroke::new(1.0, INPUT_BORDER_HOVER),
            egui::StrokeKind::Inside,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Rectángulo con líneas punteadas (guías de margen/offset).
pub fn draw_dashed_rect(painter: &egui::Painter, rect: egui::Rect, stroke: egui::Stroke) {
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    for pair in corners.windows(2) {
        painter.add(egui::Shape::dashed_line(
            &[pair[0], pair[1]],
            stroke,
            4.0,
            3.0,
        ));
    }
}

/// Marco de sección con borde y radio de tarjeta.
pub fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    egui::Frame::new()
        .fill(SURFACE_BG)
        .stroke(egui::Stroke::new(1.0, BORDER))
        .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
        .inner_margin(egui::Margin::same(16))
        .show(ui, add)
        .response
}

/// Texto de sección en Montserrat semibold.
pub fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(egui::FontId::new(15.0, display_font_family()))
            .color(TEXT_PRIMARY),
    );
}
