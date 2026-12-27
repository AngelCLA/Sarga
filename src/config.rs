use crate::require;
use serde::{Deserialize, Serialize};

use crate::barcode::BarcodeType;
use crate::error::Result;

/// Tipo de soporte del rollo de etiquetas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaType {
    /// Etiquetas troqueladas con separación (gap).
    #[default]
    Gap,
    /// Marca negra detrás de cada etiqueta.
    BlackMark,
    /// Papel continuo sin marcas.
    Continuous,
}

/// Vía de impresión: driver del sistema operativo o TSPL directo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrinterMode {
    /// Renderiza la etiqueta y la entrega al driver del sistema (cola de impresión).
    Driver,
    /// Envía el trabajo TSPL al puerto de la impresora (TCP, dispositivo o cola raw).
    #[default]
    Tspl,
}

/// Destino de impresión configurado.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PrinterConfig {
    pub mode: PrinterMode,
    /// Cola de impresión, dispositivo (`/dev/usb/lp0`) o `host[:puerto]`.
    pub target: String,
}

/// Preferencias locales de etiquetas (equivalentes a las de SEDA más los
/// ajustes propios del motor TSPL y de la fuente).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LabelConfig {
    pub width_mm: f64,
    pub height_mm: f64,
    pub margin_mm: f64,
    pub offset_x_mm: f64,
    pub offset_y_mm: f64,
    pub barcode: BarcodeType,
    pub show_name: bool,
    pub show_price: bool,
    pub show_code: bool,
    pub copies: u32,
    pub dpi: u32,
    pub media: MediaType,
    pub gap_mm: f64,
    pub density: u8,
    pub speed: u8,
    pub font_path: Option<String>,
    pub printer: PrinterConfig,
}

impl Default for LabelConfig {
    fn default() -> Self {
        Self {
            width_mm: 50.0,
            height_mm: 30.0,
            margin_mm: 2.0,
            offset_x_mm: 0.0,
            offset_y_mm: 0.0,
            barcode: BarcodeType::Code128,
            show_name: true,
            show_price: true,
            show_code: true,
            copies: 1,
            dpi: 203,
            media: MediaType::Gap,
            gap_mm: 2.0,
            density: 10,
            speed: 3,
            font_path: None,
            printer: PrinterConfig::default(),
        }
    }
}

impl LabelConfig {
    pub fn validate(&self) -> Result<()> {
        for key in [
            self.width_mm,
            self.height_mm,
            self.margin_mm,
            self.offset_x_mm,
            self.offset_y_mm,
            self.gap_mm,
        ] {
            require!(key.is_finite(), "Dimensiones de etiqueta inválidas.");
        }
        require!(
            (10.0..=150.0).contains(&self.width_mm) && (10.0..=200.0).contains(&self.height_mm),
            "Dimensiones: usa ancho de 10–150 mm y alto de 10–200 mm."
        );
        require!(
            (0.0..=20.0).contains(&self.margin_mm)
                && self.offset_x_mm.abs() <= 20.0
                && self.offset_y_mm.abs() <= 20.0,
            "Márgenes o calibración fuera de rango."
        );
        require!(
            self.margin_mm * 2.0 + self.offset_x_mm.abs() * 2.0 < self.width_mm
                && self.margin_mm * 2.0 + self.offset_y_mm.abs() * 2.0 < self.height_mm,
            "La calibración o los márgenes no caben en la etiqueta."
        );
        require!(
            (1..=500).contains(&self.copies),
            "Copias: usa un entero de 1 a 500."
        );
        require!(
            (100..=600).contains(&self.dpi),
            "Resolución: usa de 100 a 600 DPI."
        );
        require!(
            (0.0..=20.0).contains(&self.gap_mm),
            "Separación (gap) fuera de rango."
        );
        require!(self.density <= 15, "Densidad: usa de 0 a 15.");
        require!(
            (1..=10).contains(&self.speed),
            "Velocidad: usa de 1 a 10 ips."
        );
        require!(
            self.show_name || self.show_price || self.show_code,
            "Selecciona contenido para la etiqueta."
        );
        require!(
            self.printer.target.len() <= 256
                && !self.printer.target.chars().any(|c| c.is_control()),
            "Impresora de etiquetas inválida."
        );
        if let Some(path) = &self.font_path {
            require!(
                path.len() <= 256 && !path.chars().any(|c| c.is_control()),
                "Ruta de fuente inválida."
            );
        }
        Ok(())
    }

    /// Menor altura de barras aceptable en puntos para el código indicado.
    pub fn minimum_bar_height(&self, kind: BarcodeType, module_dots: u32, modules: usize) -> i64 {
        match kind {
            // EAN-13: 22.85 mm nominales con X = 0.33 mm, proporcional al módulo real.
            BarcodeType::Ean13 => (f64::from(module_dots) * 22.85 / 0.33).ceil() as i64,
            // CODE128: al menos 10 mm de alto y 15% del ancho simbólico.
            BarcodeType::Code128 => {
                let dots_per_mm = f64::from(self.dpi) / 25.4;
                let height_by_symbol =
                    ((modules.saturating_sub(20)) * module_dots as usize) as f64 * 0.15;
                (10.0 * dots_per_mm).ceil().max(height_by_symbol.ceil()) as i64
            }
        }
    }
}

/// Lee una configuración desde JSON aplicando defaults y validación.
pub fn parse_config(json: &str) -> Result<LabelConfig> {
    let config: LabelConfig = serde_json::from_str(json).map_err(|error| {
        crate::error::Error::new(format!(
            "Configuración de etiquetas inválida: {}",
            serde_reason(&error)
        ))
    })?;
    config.validate()?;
    Ok(config)
}

fn serde_reason(error: &serde_json::Error) -> String {
    match error.classify() {
        serde_json::error::Category::Syntax => "el texto no es JSON válido".to_string(),
        serde_json::error::Category::Data => {
            "falta un campo o tiene un tipo incorrecto".to_string()
        }
        serde_json::error::Category::Eof => "el texto JSON está incompleto".to_string(),
        serde_json::error::Category::Io => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::barcode::BarcodeType;

    #[test]
    fn configuracion_por_defecto_correcta() {
        let config = LabelConfig::default();
        assert_eq!(config.width_mm, 50.0);
        assert_eq!(config.height_mm, 30.0);
        assert_eq!(config.barcode, BarcodeType::Code128);
        assert_eq!(config.copies, 1);
        assert_eq!(config.dpi, 203);
        assert_eq!(config.media, MediaType::Gap);
        assert_eq!(config.printer.mode, PrinterMode::Tspl);
        config.validate().unwrap();
        // json con defaults ausentes
        let parsed = crate::config::parse_config("{}").unwrap();
        assert_eq!(parsed, LabelConfig::default());
        assert_eq!(parsed.printer.mode, PrinterMode::Tspl);
    }

    #[test]
    fn rechaza_dimensiones_copias_offsets_y_contenido_invalidos() {
        let base = LabelConfig::default();
        for change in [
            LabelConfig {
                width_mm: 0.0,
                ..base.clone()
            },
            LabelConfig {
                height_mm: f64::NAN,
                ..base.clone()
            },
            LabelConfig {
                margin_mm: -1.0,
                ..base.clone()
            },
            LabelConfig {
                margin_mm: 16.0,
                ..base.clone()
            },
            LabelConfig {
                offset_x_mm: 48.0,
                ..base.clone()
            },
            LabelConfig {
                offset_y_mm: -30.0,
                ..base.clone()
            },
            LabelConfig {
                copies: 0,
                ..base.clone()
            },
            LabelConfig {
                copies: 501,
                ..base.clone()
            },
            LabelConfig {
                dpi: 99,
                ..base.clone()
            },
            LabelConfig {
                density: 16,
                ..base.clone()
            },
            LabelConfig {
                speed: 0,
                ..base.clone()
            },
            LabelConfig {
                gap_mm: 21.0,
                ..base.clone()
            },
            LabelConfig {
                show_name: false,
                show_price: false,
                show_code: false,
                ..base.clone()
            },
            LabelConfig {
                printer: PrinterConfig {
                    mode: PrinterMode::Driver,
                    target: "x\n".into(),
                },
                ..base.clone()
            },
        ] {
            assert!(change.validate().is_err(), "{change:?}");
        }
    }

    #[test]
    fn json_usa_claves_camel_case_compatibles_con_seda() {
        let json = r#"{
            "widthMm": 50, "heightMm": 45, "marginMm": 2,
            "offsetXMm": 1, "offsetYMm": -1, "barcode": "EAN13",
            "showName": true, "showPrice": false, "showCode": true,
            "copies": 2, "dpi": 203, "media": "blackMark", "gapMm": 3,
            "density": 12, "speed": 2, "fontPath": "/tmp/f.ttf",
            "printer": {"mode": "tspl", "target": "192.168.1.50:9100"}
        }"#;
        let config = parse_config(json).unwrap();
        assert_eq!(config.barcode, BarcodeType::Ean13);
        assert_eq!(config.media, MediaType::BlackMark);
        assert_eq!(config.printer.mode, PrinterMode::Tspl);
        assert_eq!(config.printer.target, "192.168.1.50:9100");
        let round_trip = parse_config(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(round_trip, config);
    }

    #[test]
    fn json_invalido_o_con_valores_fuera_de_rango_se_rechaza() {
        for bad in [
            "{broken",
            r#"{"widthMm": 0}"#,
            r#"{"barcode": "QR"}"#,
            r#"{"showName": true, "showPrice": true, "showCode": true, "copies": 0}"#,
            r#"{"copies": 1.5}"#,
            r#"{"media": "otro"}"#,
            r#"{"printer": {"mode": "usb", "target": "x"}}"#,
        ] {
            assert!(parse_config(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ean13_no_cabe_en_50x30_mm_por_altura_de_barras() {
        let config = LabelConfig {
            height_mm: 30.0,
            ..LabelConfig::default()
        };
        // usable 26mm = 207.8 puntos; menos 3 filas de 28 y 8 => 115 puntos < 208 mínimos.
        let module_dots = 3;
        let min = config.minimum_bar_height(BarcodeType::Ean13, module_dots, 113);
        assert_eq!(min, 208);
        let usable_height = ((config.height_mm - 4.0) * 203.0 / 25.4).floor() as i64;
        assert!(usable_height - 3 * 28 - 8 < min);
        let tall = LabelConfig {
            height_mm: 45.0,
            ..LabelConfig::default()
        };
        let usable_height = ((tall.height_mm - 4.0) * 203.0 / 25.4).floor() as i64;
        assert!(usable_height - 3 * 28 - 8 >= min);
    }

    #[test]
    fn parse_de_config_acepta_json_serializado() {
        let config = LabelConfig {
            printer: PrinterConfig {
                mode: PrinterMode::Tspl,
                target: "10.0.0.2".into(),
            },
            ..LabelConfig::default()
        };
        let text = serde_json::to_string(&config).unwrap();
        assert_eq!(parse_config(&text).unwrap(), config);
    }
}
