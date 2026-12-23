use crate::barcode::{base_module_dots, encode_barcode};
use crate::config::LabelConfig;
use crate::error::Result;
use crate::font::TextFont;
use crate::model::{LabelItem, Product, validate_batch};
use crate::raster::Bitmap;
use crate::require;

/// Etiqueta ya rasterizada con la cantidad de copias que le corresponden.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedLabel {
    pub bitmap: Bitmap,
    pub copies: u32,
}

/// Geometría resuelta de una etiqueta (puntos) para una configuración dada.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelGeometry {
    pub dpi: u32,
    pub width_dots: u32,
    pub height_dots: u32,
    pub usable_width: i64,
    pub usable_height: i64,
    pub module_dots: i64,
    pub row_height: i64,
    pub baseline_offset: i64,
    pub font_px: f32,
}

/// Calcula la geometría en puntos replicando las reglas de SEDA a la
/// resolución configurada (203 DPI por defecto).
pub fn label_geometry(config: &LabelConfig) -> LabelGeometry {
    let dpi = config.dpi;
    let dots_per_mm = f64::from(dpi) / 25.4;
    let scale = f64::from(dpi) / 203.0;
    let usable_height = |offset: f64, height: f64| -> i64 {
        ((height - 2.0 * config.margin_mm - 2.0 * offset.abs()) * dots_per_mm).floor() as i64
    };
    LabelGeometry {
        dpi,
        width_dots: (config.width_mm * dots_per_mm).round() as u32,
        height_dots: (config.height_mm * dots_per_mm).round() as u32,
        usable_width: usable_height(config.offset_x_mm, config.width_mm),
        usable_height: usable_height(config.offset_y_mm, config.height_mm),
        module_dots: ((f64::from(base_module_dots(config.barcode)) * scale).round() as i64).max(1),
        row_height: (28.0 * scale).round() as i64,
        baseline_offset: (21.0 * scale).round() as i64,
        font_px: (24.0 * scale) as f32,
    }
}

/// Rasteriza una etiqueta para el producto indicado.
pub fn render_label(font: &TextFont, product: &Product, config: &LabelConfig) -> Result<Bitmap> {
    config.validate()?;
    product.validate()?;
    let encoded = encode_barcode(&product.code, config.barcode)?;
    let geometry = label_geometry(config);
    let scale = f64::from(geometry.dpi) / 203.0;
    let dots_per_mm = f64::from(geometry.dpi) / 25.4;
    let modules = encoded.bits.chars().count();
    let bar_width = modules as i64 * geometry.module_dots;
    let text_rows =
        i64::from(config.show_name) + i64::from(config.show_price) + i64::from(config.show_code);
    // Mismo cálculo que SEDA: separación fija de 8 puntos a 203 DPI.
    let gap = (8.0 * scale).round() as i64;
    let bar_padding = (4.0 * scale).round() as i64;
    let bar_height = geometry.usable_height - text_rows * geometry.row_height - gap;
    let minimum = config.minimum_bar_height(config.barcode, geometry.module_dots as u32, modules);
    require!(
        bar_width <= geometry.usable_width && bar_height >= minimum,
        "El código {} no cabe a {} DPI; aumenta las dimensiones o reduce el contenido.",
        product.code,
        geometry.dpi
    );
    let mut bitmap = Bitmap::new(geometry.width_dots, geometry.height_dots);
    let horizontal_offset = config.offset_x_mm * dots_per_mm;
    let x = ((f64::from(geometry.width_dots) - bar_width as f64) / 2.0 + horizontal_offset).round()
        as i64;
    let top = ((f64::from(geometry.height_dots) - geometry.usable_height as f64) / 2.0
        + config.offset_y_mm * dots_per_mm)
        .round() as i64;
    let center = f64::from(geometry.width_dots) / 2.0 + horizontal_offset;
    let mut y = top;
    let draw_row = |bitmap: &mut Bitmap, text: &str, row_y: i64| {
        draw_text_row(
            bitmap,
            font,
            text,
            center,
            row_y,
            geometry.baseline_offset,
            geometry.font_px,
            geometry.usable_width,
        );
    };
    if config.show_name {
        draw_row(&mut bitmap, &product.name, y);
        y += geometry.row_height;
    }
    if config.show_price {
        draw_row(&mut bitmap, &product.price_text(), y);
        y += geometry.row_height;
    }
    for (index, bit) in encoded.bits.chars().enumerate() {
        if bit == '1' {
            bitmap.fill_rect(
                x + index as i64 * geometry.module_dots,
                y + bar_padding,
                geometry.module_dots as u32,
                bar_height.max(0) as u32,
            );
        }
    }
    y += bar_height + gap;
    if config.show_code {
        draw_row(&mut bitmap, &product.code, y);
    }
    Ok(bitmap)
}

/// Rasteriza todas las etiquetas de un lote ya validado.
pub fn render_batch(
    font: &TextFont,
    items: &[LabelItem],
    config: &LabelConfig,
) -> Result<Vec<RenderedLabel>> {
    config.validate()?;
    validate_batch(items)?;
    items
        .iter()
        .map(|item| {
            Ok(RenderedLabel {
                bitmap: render_label(font, &item.product, config)?,
                copies: item.copies,
            })
        })
        .collect()
}

/// Dibuja una fila de texto centrada en `row_y`, recortando con puntos
/// suspensivos si excede el ancho útil.
#[allow(clippy::too_many_arguments)]
fn draw_text_row(
    bitmap: &mut Bitmap,
    font: &TextFont,
    text: &str,
    center_x: f64,
    row_y: i64,
    baseline_offset: i64,
    px: f32,
    max_width: i64,
) {
    if px < 1.0 {
        return;
    }
    let max_width = max_width as f32;
    let fits = |candidate: &str| font.measure(candidate, px) <= max_width;
    let mut display = text.to_string();
    if !fits(&display) {
        let mut base: Vec<char> = text.chars().collect();
        if base.len() > 1 {
            base.pop();
        }
        loop {
            let candidate: String = base.iter().collect::<String>() + "…";
            if fits(&candidate) || base.len() <= 1 {
                display = candidate;
                break;
            }
            base.pop();
        }
    }
    let width = font.measure(&display, px);
    let baseline = row_y + baseline_offset;
    let mut pen_x = center_x - f64::from(width) / 2.0;
    for character in display.chars() {
        let (metrics, glyph) = font.rasterize(character, px);
        if metrics.width > 0 && metrics.height > 0 {
            let left = pen_x.round() as i64 + i64::from(metrics.xmin);
            let top = baseline - metrics.height as i64 - i64::from(metrics.ymin);
            for row in 0..metrics.height {
                for column in 0..metrics.width {
                    if glyph[row * metrics.width + column] >= 128 {
                        bitmap.set_ink(left + column as i64, top + row as i64);
                    }
                }
            }
        }
        pen_x += f64::from(metrics.advance_width);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::barcode::BarcodeType;
    use crate::font::TextFont;

    fn font() -> TextFont {
        TextFont::load(None).expect("fuente TTF del sistema")
    }

    fn product() -> Product {
        Product::new("Café <&>", "AB", 1234)
    }

    fn ink_bounds(bitmap: &Bitmap) -> Option<(u32, u32, u32, u32)> {
        let mut bounds: Option<(u32, u32, u32, u32)> = None;
        for y in 0..bitmap.height() {
            for x in 0..bitmap.width() {
                if bitmap.is_ink(x, y) {
                    bounds = Some(match bounds {
                        None => (x, y, x, y),
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    });
                }
            }
        }
        bounds
    }

    #[test]
    fn etiqueta_50x30_usa_dimensiones_fisicas_y_margenes() {
        let config = LabelConfig::default();
        let bitmap = render_label(&font(), &product(), &config).unwrap();
        assert_eq!(bitmap.width(), 400);
        assert_eq!(bitmap.height(), 240);
        assert!(bitmap.ink_count() > 500);
        let (x0, y0, x1, y1) = ink_bounds(&bitmap).unwrap();
        let margin_x = (2.0_f64 * 203.0 / 25.4).floor() as u32;
        let margin_y = margin_x;
        assert!(x0 >= margin_x, "x0={x0} margen={margin_x}");
        assert!(y0 >= margin_y, "y0={y0} margen={margin_y}");
        assert!(x1 <= 400 - margin_x, "x1={x1}");
        assert!(y1 <= 240 - margin_y, "y1={y1}");
    }

    #[test]
    fn calibracion_positiva_y_negativa_cabe_en_el_margen() {
        let font = font();
        for offset in [-1.0, 0.0, 1.0] {
            let config = LabelConfig {
                offset_x_mm: offset,
                offset_y_mm: offset,
                ..LabelConfig::default()
            };
            let bitmap = render_label(&font, &product(), &config).unwrap();
            let (x0, y0, x1, y1) = ink_bounds(&bitmap).unwrap();
            let min = (2.0_f64 * 203.0 / 25.4).floor() as u32;
            assert!(x0 >= min && y0 >= min, "offset {offset}: ({x0},{y0})");
            assert!(
                x1 <= 400 - min && y1 <= 240 - min,
                "offset {offset}: ({x1},{y1})"
            );
        }
    }

    #[test]
    fn ean13_se_rechaza_en_50x30_y_cabe_en_50x45() {
        let font = font();
        let ean = Product::new("Café", "4006381333931", 100);
        let error = render_label(
            &font,
            &ean,
            &LabelConfig {
                barcode: BarcodeType::Ean13,
                ..LabelConfig::default()
            },
        )
        .unwrap_err();
        assert!(error.message().contains("no cabe"), "{}", error.message());
        let bitmap = render_label(
            &font,
            &ean,
            &LabelConfig {
                height_mm: 45.0,
                barcode: BarcodeType::Ean13,
                ..LabelConfig::default()
            },
        )
        .unwrap();
        assert!(bitmap.ink_count() > 1000);
    }

    #[test]
    fn code128_demasiado_largo_o_sin_altura_se_rechaza() {
        let font = font();
        // Paridad con SEDA: 60 caracteres no entran en 50x30 mm.
        let long = Product::new("Producto", "A".repeat(60), 100);
        let error = render_label(&font, &long, &LabelConfig::default()).unwrap_err();
        assert!(error.message().contains("cabe"), "{}", error.message());
        // Paridad con SEDA: una etiqueta de 10 mm de alto no tiene altura de barras.
        let short = LabelConfig {
            height_mm: 10.0,
            ..LabelConfig::default()
        };
        let error = render_label(&font, &product(), &short).unwrap_err();
        assert!(error.message().contains("cabe"), "{}", error.message());
        // Paridad con SEDA: 40 caracteres en 150x25 mm sin nombre ni precio exceden el 15%.
        let too_wide = LabelConfig {
            width_mm: 150.0,
            height_mm: 25.0,
            show_name: false,
            show_price: false,
            ..LabelConfig::default()
        };
        let long40 = Product::new("Producto", "A".repeat(40), 100);
        assert!(render_label(&font, &long40, &too_wide).is_err());
        // El mismo código corto sí cabe y pinta barras.
        let ok = render_label(
            &font,
            &Product::new("Producto", "A".repeat(12), 100),
            &too_wide,
        )
        .unwrap();
        assert!(ok.ink_count() > 0);
    }

    #[test]
    fn contenido_conmutable_cambia_la_imagen() {
        let font = font();
        let config = LabelConfig::default();
        let all = render_label(&font, &product(), &config).unwrap();
        let name_only = render_label(
            &font,
            &product(),
            &LabelConfig {
                show_price: false,
                show_code: false,
                ..config.clone()
            },
        )
        .unwrap();
        assert_ne!(all, name_only);
        // Sin nombre ni precio: las barras bajan y la altura no cambia.
        assert_eq!(name_only.height(), all.height());
    }

    #[test]
    fn nombre_largo_se_recorta_sin_desbordar() {
        let font = font();
        let long = Product::new(
            "Producto con nombre larguísimo de abarrotes varios",
            "AB",
            1234,
        );
        let bitmap = render_label(&font, &long, &LabelConfig::default()).unwrap();
        let (x0, _, x1, _) = ink_bounds(&bitmap).unwrap();
        let min = (2.0_f64 * 203.0 / 25.4).floor() as u32;
        assert!(x0 >= min && x1 <= 400 - min);
    }

    #[test]
    fn lote_rico_en_copias_respeta_limites() {
        let font = font();
        let config = LabelConfig::default();
        let items = vec![
            LabelItem {
                product: product(),
                copies: 2,
            },
            LabelItem {
                product: Product::new("Atún", "5", 1550),
                copies: 3,
            },
        ];
        let rendered = render_batch(&font, &items, &config).unwrap();
        assert_eq!(rendered.len(), 2);
        assert_eq!(rendered[0].copies, 2);
        assert!(rendered[1].bitmap.ink_count() > 0);
        assert!(render_batch(&font, &[], &config).is_err());
        let over = vec![
            LabelItem {
                product: product(),
                copies: 300,
            },
            LabelItem {
                product: product(),
                copies: 201,
            },
        ];
        assert!(render_batch(&font, &over, &config).is_err());
    }

    #[test]
    fn resolucion_distinta_escala_la_geometria() {
        let config = LabelConfig {
            dpi: 300,
            ..LabelConfig::default()
        };
        let geometry = label_geometry(&config);
        assert_eq!(geometry.width_dots, 591);
        assert_eq!(geometry.module_dots, 3); // 2 * (300/203) = 2.96 -> 3
        let bitmap = render_label(&font(), &product(), &config).unwrap();
        assert_eq!(bitmap.width(), 591);
        assert_eq!(bitmap.height(), 354);
    }
}
