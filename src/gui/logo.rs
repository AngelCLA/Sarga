//! Logotipo real de SARGA. by CLA Tech, rasterizado desde
//! `SARGA-transparente.svg` (geometría y trazos originales) y adaptado a la
//! paleta clara. Se embebe como RGBA sin dependencias externas de SVG/imagen.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

pub const ISOTIPO_SIZE: [u32; 2] = [120, 120];
pub const WORDMARK_SIZE: [u32; 2] = [424, 92];

const ISOTIPO_RGBA: &[u8] = include_bytes!("../../assets/sarga-isotipo.rgba");
const WORDMARK_RGBA: &[u8] = include_bytes!("../../assets/sarga-wordmark.rgba");

fn rgba_image(bytes: &'static [u8], [width, height]: [u32; 2]) -> ColorImage {
    debug_assert_eq!(bytes.len(), (width * height * 4) as usize);
    ColorImage::from_rgba_unmultiplied([width as usize, height as usize], bytes)
}

/// Isotipo real (cuadrado redondeado con la banda diagonal) recoloreado al acento.
pub fn isotipo_image() -> ColorImage {
    rgba_image(ISOTIPO_RGBA, ISOTIPO_SIZE)
}

/// Logotipo real «SARGA.» en tinta oscura con punto de acento.
pub fn wordmark_image() -> ColorImage {
    rgba_image(WORDMARK_RGBA, WORDMARK_SIZE)
}

/// Texturas cargadas una sola vez por la ventana.
pub struct LogoTextures {
    pub isotipo: TextureHandle,
    pub wordmark: TextureHandle,
}

impl LogoTextures {
    pub fn load(ctx: &egui::Context) -> Self {
        Self {
            isotipo: ctx.load_texture("sarga-isotipo", isotipo_image(), TextureOptions::LINEAR),
            wordmark: ctx.load_texture("sarga-wordmark", wordmark_image(), TextureOptions::LINEAR),
        }
    }
}
