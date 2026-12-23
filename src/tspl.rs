use crate::config::{LabelConfig, MediaType};
use crate::error::Result;
use crate::layout::RenderedLabel;
use crate::require;

/// Codifica un trabajo TSPL2 completo: cabecera del soporte y, por cada
/// etiqueta, `CLS` + `BITMAP` con su ráster de 1 bit por punto + `PRINT`.
///
/// El ráster usa la polaridad del protocolo (bit 0 = punto impreso) según el
/// manual TSC; las líneas terminan en CRLF.
pub fn encode_job(labels: &[RenderedLabel], config: &LabelConfig) -> Result<Vec<u8>> {
    config.validate()?;
    require!(
        !labels.is_empty(),
        "Agrega al menos un producto para etiquetar."
    );
    let mut job: Vec<u8> = Vec::new();
    directive(
        &mut job,
        &format!("SIZE {:.1} mm,{:.1} mm", config.width_mm, config.height_mm),
    );
    match config.media {
        MediaType::Gap => directive(&mut job, &format!("GAP {:.1} mm,0.0 mm", config.gap_mm)),
        MediaType::BlackMark => {
            directive(&mut job, &format!("BLINE {:.1} mm,0.0 mm", config.gap_mm))
        }
        // Pitch cero = avance continuo según el manual.
        MediaType::Continuous => directive(&mut job, "GAP 0.0 mm,0.0 mm"),
    }
    directive(&mut job, "DIRECTION 0,0");
    directive(&mut job, &format!("DENSITY {}", config.density));
    directive(&mut job, &format!("SPEED {}", config.speed));
    for label in labels {
        require!(
            (1..=500).contains(&label.copies),
            "Copias: usa un entero de 1 a 500."
        );
        let bitmap = &label.bitmap;
        require!(
            bitmap.width() > 0 && bitmap.height() > 0,
            "Etiqueta vacía: no hay nada que imprimir."
        );
        directive(&mut job, "CLS");
        job.extend_from_slice(
            format!("BITMAP 0,0,{},{},0,", bitmap.row_bytes(), bitmap.height()).as_bytes(),
        );
        job.extend_from_slice(&bitmap.tspl_raster());
        job.extend_from_slice(b"\r\n");
        directive(&mut job, &format!("PRINT 1,{}", label.copies));
    }
    Ok(job)
}

fn directive(job: &mut Vec<u8>, line: &str) {
    job.extend_from_slice(line.as_bytes());
    job.extend_from_slice(b"\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::Bitmap;

    fn config() -> LabelConfig {
        LabelConfig::default()
    }

    fn label(width: u32, height: u32, ink: &[(i64, i64)], copies: u32) -> RenderedLabel {
        let mut bitmap = Bitmap::new(width, height);
        for (x, y) in ink {
            bitmap.set_ink(*x, *y);
        }
        RenderedLabel { bitmap, copies }
    }

    fn contains_bytes(haystack: &[u8], needle: &str) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    }

    fn count_bytes(haystack: &[u8], needle: &str) -> usize {
        haystack
            .windows(needle.len())
            .filter(|window| *window == needle.as_bytes())
            .count()
    }

    fn find_bytes(haystack: &[u8], needle: &str) -> usize {
        haystack
            .windows(needle.len())
            .position(|window| window == needle.as_bytes())
            .unwrap_or_else(|| panic!("no se encontró {needle:?}"))
    }

    #[test]
    fn trabajo_incluye_cabecera_del_soporte_y_bitmap_por_etiqueta() {
        let labels = vec![label(8, 2, &[(0, 0), (7, 1)], 2)];
        let job = encode_job(&labels, &config()).unwrap();
        for expected in [
            "SIZE 50.0 mm,30.0 mm\r\n",
            "GAP 2.0 mm,0.0 mm\r\n",
            "DIRECTION 0,0\r\n",
            "DENSITY 10\r\n",
            "SPEED 3\r\n",
            "CLS\r\n",
            "BITMAP 0,0,1,2,0,",
            "\r\nPRINT 1,2\r\n",
        ] {
            assert!(contains_bytes(&job, expected), "falta {expected:?}");
        }
        // Ráster: polaridad invertida (bit 0 = tinta), MSB primero.
        let header = "BITMAP 0,0,1,2,0,";
        let start = find_bytes(&job, header) + header.len();
        assert_eq!(&job[start..start + 2], &[0b0111_1111, 0b1111_1110]);
        assert_eq!(&job[start + 2..start + 4], b"\r\n");
    }

    #[test]
    fn tamano_de_payload_corresponde_al_ancho_en_bytes_y_alto() {
        let labels = vec![label(400, 240, &[], 1)];
        let job = encode_job(&labels, &config()).unwrap();
        let header = "BITMAP 0,0,50,240,0,";
        let start = find_bytes(&job, header) + header.len();
        assert_eq!(
            &job[start..start + 50 * 240],
            vec![0xffu8; 50 * 240].as_slice()
        );
        assert_eq!(&job[start + 50 * 240..start + 50 * 240 + 2], b"\r\n");
    }

    #[test]
    fn ancho_no_multiplo_de_ocho_rellena_con_blanco() {
        // 10 puntos => 2 bytes por fila; los 6 bits sobrantes no deben imprimir.
        let labels = vec![label(10, 1, &[], 1)];
        let job = encode_job(&labels, &config()).unwrap();
        assert!(contains_bytes(&job, "BITMAP 0,0,2,1,0,"));
        let header = "BITMAP 0,0,2,1,0,";
        let start = find_bytes(&job, header) + header.len();
        assert_eq!(&job[start..start + 2], &[0xff, 0xff]);
    }

    #[test]
    fn soporte_black_mark_y_continuo_cambian_la_cabecera() {
        let labels = vec![label(8, 8, &[], 1)];
        let black = encode_job(
            &labels,
            &LabelConfig {
                media: MediaType::BlackMark,
                gap_mm: 3.5,
                ..config()
            },
        )
        .unwrap();
        assert!(contains_bytes(&black, "BLINE 3.5 mm,0.0 mm\r\n"));
        let continuous = encode_job(
            &labels,
            &LabelConfig {
                media: MediaType::Continuous,
                ..config()
            },
        )
        .unwrap();
        assert!(contains_bytes(&continuous, "GAP 0.0 mm,0.0 mm\r\n"));
    }

    #[test]
    fn varias_etiquetas_con_copias_distintas() {
        let labels = vec![
            label(8, 8, &[], 1),
            label(8, 8, &[], 3),
            label(8, 8, &[], 2),
        ];
        let job = encode_job(&labels, &config()).unwrap();
        assert_eq!(count_bytes(&job, "BITMAP "), 3);
        assert_eq!(count_bytes(&job, "CLS\r\n"), 3);
        assert_eq!(count_bytes(&job, "PRINT 1,"), 3);
        assert!(contains_bytes(&job, "PRINT 1,1\r\n"));
        assert!(contains_bytes(&job, "PRINT 1,3\r\n"));
        assert!(contains_bytes(&job, "PRINT 1,2\r\n"));
    }

    #[test]
    fn lote_vacio_o_copias_invalidas_se_rechazan() {
        assert!(encode_job(&[], &config()).is_err());
        assert!(
            encode_job(&[label(8, 8, &[], 0)], &config())
                .unwrap_err()
                .message()
                .contains("Copias")
        );
        assert!(encode_job(&[label(8, 8, &[], 501)], &config()).is_err());
        assert!(
            encode_job(
                &[label(8, 8, &[], 1)],
                &LabelConfig {
                    density: 16,
                    ..config()
                }
            )
            .is_err()
        );
    }
}
