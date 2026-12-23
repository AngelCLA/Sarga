use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// Variable de entorno que fija la fuente TTF a usar en todas las operaciones.
pub const FONT_ENV: &str = "LABEL_PRINTER_FONT";

/// Fuente TrueType para rasterizar el texto de la etiqueta.
pub struct TextFont {
    font: fontdue::Font,
}

impl TextFont {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
            .map_err(|error| Error::new(format!("No se pudo leer la fuente TTF: {error}")))?;
        Ok(Self { font })
    }

    /// Carga la fuente: ruta explícita, variable `LABEL_PRINTER_FONT` o una
    /// fuente del sistema de las candidatas.
    pub fn load(path: Option<&str>) -> Result<Self> {
        if let Some(path) = path
            .map(str::to_string)
            .or_else(|| std::env::var(FONT_ENV).ok())
        {
            let bytes = std::fs::read(&path).map_err(|error| {
                Error::new(format!("No se pudo leer la fuente {path}: {error}"))
            })?;
            return Self::from_bytes(bytes);
        }
        for candidate in candidate_paths() {
            if let Ok(bytes) = std::fs::read(&candidate)
                && let Ok(font) = Self::from_bytes(bytes)
            {
                return Ok(font);
            }
        }
        Err(Error::new(
            "No se encontró una fuente TTF del sistema; indica una con --font o la variable LABEL_PRINTER_FONT.",
        ))
    }

    /// Ancho de avance del texto en píxeles a `px` de altura nominal.
    pub fn measure(&self, text: &str, px: f32) -> f32 {
        text.chars()
            .map(|c| self.font.metrics(c, px).advance_width)
            .sum()
    }

    pub fn rasterize(&self, character: char, px: f32) -> (fontdue::Metrics, Vec<u8>) {
        self.font.rasterize(character, px)
    }
}

/// Rutas de fuentes candidatas para Windows, Linux y macOS.
pub fn candidate_paths() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(env) = std::env::var_os("WINDIR") {
        let fonts = Path::new(&env).join("Fonts");
        for name in ["arial.ttf", "segoeui.ttf", "consola.ttf", "verdana.ttf"] {
            candidates.push(fonts.join(name));
        }
    }
    candidates.push(PathBuf::from(r"C:\Windows\Fonts\arial.ttf"));
    candidates.push(PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf"));
    for name in [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
        "/usr/local/share/fonts/dejavu/DejaVuSans.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
    ] {
        candidates.push(PathBuf::from(name));
    }
    candidates
}

/// Indica si existe una fuente cargable sin abrir ventanas (para el diagnóstico).
pub fn system_font_available() -> bool {
    candidate_paths().iter().any(|path| path.is_file())
}
