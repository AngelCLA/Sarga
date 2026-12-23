use crate::require;

/// Mapa de bits monocromo 1 = tinta (negro), filas de arriba hacia abajo,
/// cada fila alineada a byte, bit más significativo primero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    width: u32,
    height: u32,
    row_bytes: u32,
    data: Vec<u8>,
}

impl Bitmap {
    pub fn new(width: u32, height: u32) -> Self {
        let row_bytes = width.div_ceil(8);
        Self {
            width,
            height,
            row_bytes,
            data: vec![0; (row_bytes * height) as usize],
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn row_bytes(&self) -> u32 {
        self.row_bytes
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn set_ink(&mut self, x: i64, y: i64) {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return;
        }
        let index = (y as u32 * self.row_bytes + (x as u32) / 8) as usize;
        self.data[index] |= 0x80 >> ((x as u32) % 8);
    }

    pub fn is_ink(&self, x: u32, y: u32) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let index = (y * self.row_bytes + x / 8) as usize;
        self.data[index] & (0x80 >> (x % 8)) != 0
    }

    /// Rectángulo relleno recortado a los límites del mapa de bits.
    pub fn fill_rect(&mut self, x: i64, y: i64, width: u32, height: u32) {
        for column in 0..width {
            for row in 0..height {
                self.set_ink(x + i64::from(column), y + i64::from(row));
            }
        }
    }

    /// Conteo de puntos con tinta (útil en pruebas).
    pub fn ink_count(&self) -> u64 {
        self.data
            .iter()
            .map(|byte| u64::from(byte.count_ones()))
            .sum()
    }

    /// Mapa de bits de 1 bit por píxel con paleta 0 = blanco, 1 = negro.
    /// La resolución en píxeles por metro se deriva de `dpi`.
    pub fn bmp(&self, dpi: u32) -> Vec<u8> {
        let pixels_per_meter = ((f64::from(dpi) / 0.0254).round()) as u32;
        let row_bytes_padded = self.row_bytes.div_ceil(4) * 4;
        let image_size = row_bytes_padded * self.height;
        let palette = 8u32;
        let mut out = Vec::with_capacity(62 + image_size as usize);
        // BITMAPFILEHEADER (14 bytes)
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(62 + image_size).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(14 + 40 + palette).to_le_bytes());
        // BITMAPINFOHEADER (40 bytes)
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(self.width as i32).to_le_bytes());
        out.extend_from_slice(&(self.height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&image_size.to_le_bytes());
        out.extend_from_slice(&pixels_per_meter.to_le_bytes());
        out.extend_from_slice(&pixels_per_meter.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        // Paleta: índice 0 blanco, índice 1 negro
        out.extend_from_slice(&[255, 255, 255, 0]);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&self.bmp_pixels_bottom_up());
        out
    }

    /// Cuerpo de píxeles de un DIB de 1 bit por píxel: filas de abajo hacia
    /// arriba y cada fila rellena a un múltiplo de 4 bytes, listo para BMP o
    /// para `SetDIBitsToDevice` en Windows.
    pub fn bmp_pixels_bottom_up(&self) -> Vec<u8> {
        let row_bytes_padded = self.row_bytes.div_ceil(4) * 4;
        let mut pixels = Vec::with_capacity((row_bytes_padded * self.height) as usize);
        for y in (0..self.height).rev() {
            let start = (y * self.row_bytes) as usize;
            pixels.extend_from_slice(&self.data[start..start + self.row_bytes as usize]);
            pixels.extend(std::iter::repeat_n(
                0u8,
                (row_bytes_padded - self.row_bytes) as usize,
            ));
        }
        pixels
    }

    /// Carga de píxeles para `BITMAP` de TSPL: mismo orden (MSB primero,
    /// filas alineadas a byte) pero con la polaridad del protocolo,
    /// donde el bit en 0 es el punto impreso (tinta).
    pub fn tspl_raster(&self) -> Vec<u8> {
        self.data.iter().map(|byte| !byte).collect()
    }
}

impl Bitmap {
    /// Comprueba coherencia interna de dimensiones (solo pruebas).
    pub fn check_dimensions(&self) -> bool {
        self.row_bytes == self.width.div_ceil(8)
            && self.data.len() == (self.row_bytes * self.height) as usize
    }
}

/// Redondea un valor en milímetros a puntos a la resolución dada.
pub fn mm_to_dots(mm: f64, dpi: u32) -> f64 {
    mm * f64::from(dpi) / 25.4
}

pub fn validate_bitmap_size(width: u32, height: u32) -> crate::error::Result<()> {
    require!(
        width > 0 && height > 0 && width <= 4096 && height <= 4096,
        "Dimensiones de mapa de bits fuera de rango."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapa_de_bits_guarda_y_lee_puntos() {
        let mut bitmap = Bitmap::new(400, 360);
        bitmap.set_ink(0, 0);
        bitmap.set_ink(399, 359);
        bitmap.set_ink(-1, 0);
        bitmap.set_ink(400, 0);
        assert!(bitmap.is_ink(0, 0));
        assert!(bitmap.is_ink(399, 359));
        assert!(!bitmap.is_ink(1, 0));
        assert!(!bitmap.is_ink(0, 1));
        assert_eq!(bitmap.ink_count(), 2);
        assert_eq!(bitmap.row_bytes(), 50);
        assert!(bitmap.check_dimensions());
        assert_eq!(bitmap.data().len(), 50 * 360);
    }

    #[test]
    fn rectangulo_se_recorta_a_los_limites() {
        let mut bitmap = Bitmap::new(16, 8);
        bitmap.fill_rect(-2, -2, 4, 4);
        assert!(bitmap.is_ink(0, 0));
        assert!(bitmap.is_ink(1, 1));
        assert!(!bitmap.is_ink(2, 2));
        assert_eq!(bitmap.ink_count(), 4);
    }

    #[test]
    fn tspl_invierte_la_polaridad_del_bit() {
        let mut bitmap = Bitmap::new(8, 1);
        bitmap.set_ink(0, 0);
        assert_eq!(bitmap.data()[0], 0b1000_0000);
        assert_eq!(bitmap.tspl_raster(), vec![0b0111_1111]);
        // Bit 0 = punto impreso según el manual TSC; el bit 1 es papel blanco.
        let tspl = bitmap.tspl_raster();
        assert_eq!(tspl[0] & 0b1000_0000, 0);
        assert_eq!(tspl[0] & 0b0100_0000, 0b0100_0000);
    }

    #[test]
    fn bmp_tiene_cabecera_paleta_y_resolucion() {
        let mut bitmap = Bitmap::new(400, 2);
        bitmap.set_ink(0, 0);
        bitmap.set_ink(399, 1);
        let bmp = bitmap.bmp(203);
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 62);
        assert_eq!(u32::from_le_bytes(bmp[14..18].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(bmp[18..22].try_into().unwrap()), 400);
        assert_eq!(i32::from_le_bytes(bmp[22..26].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(bmp[26..28].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(bmp[34..38].try_into().unwrap()), 52 * 2);
        assert_eq!(u32::from_le_bytes(bmp[38..42].try_into().unwrap()), 7992);
        assert_eq!(u32::from_le_bytes(bmp[42..46].try_into().unwrap()), 7992);
        // Paleta: blanco y negro
        assert_eq!(&bmp[54..58], &[255, 255, 255, 0]);
        assert_eq!(&bmp[58..62], &[0, 0, 0, 0]);
        // Fila inferior (y=1) primero: 399 => bit 7 del byte 49, relleno a 52
        let data = &bmp[62..];
        // BMP guarda de abajo hacia arriba: la fila y=1 va primero.
        assert_eq!(data[49], 0b0000_0001);
        assert_eq!(data[0], 0);
        assert_eq!(data[52], 0b1000_0000);
        assert_eq!(&data[50..52], &[0, 0]);
        assert_eq!(&data[102..104], &[0, 0]);
        assert_eq!(bmp.len(), 62 + 52 * 2);
    }

    #[test]
    fn milimetros_a_puntos() {
        assert!((mm_to_dots(50.0, 203) - 399.606).abs() < 0.01);
    }
}
