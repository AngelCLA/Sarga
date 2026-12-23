use crate::require;
use serde::{Deserialize, Serialize};

use crate::error::Result;

/// Simbología del código de barras impreso en la etiqueta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarcodeType {
    #[default]
    #[serde(rename = "CODE128")]
    Code128,
    #[serde(rename = "EAN13")]
    Ean13,
}

/// Código codificado como secuencia de módulos, con zonas de silencio incluidas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedBarcode {
    pub bits: String,
}

/// Anchos de los 107 símbolos CODE128 (ISO/IEC 15417), barra/espacio alternados,
/// incluido el stop de 13 módulos.
const CODE128_WIDTHS: [&str; 107] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212",
    "221213", "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221",
    "223211", "221132", "221231", "213212", "223112", "312131", "311222", "321122", "321221",
    "312212", "322112", "322211", "212123", "212321", "232121", "111323", "131123", "131321",
    "112313", "132113", "132311", "211313", "231113", "231311", "112133", "112331", "132131",
    "113123", "113321", "133121", "313121", "211331", "231131", "213113", "213311", "213131",
    "311123", "311321", "331121", "312113", "312311", "332111", "314111", "221411", "431111",
    "111224", "111422", "121124", "121421", "141122", "141221", "112214", "112412", "122114",
    "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111", "111242",
    "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141",
    "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311",
    "113141", "114131", "311141", "411131", "211412", "211214", "211232", "2331112",
];

const EAN_L: [&str; 10] = [
    "0001101", "0011001", "0010011", "0111101", "0100011", "0110001", "0101111", "0111011",
    "0110111", "0001011",
];
const EAN_G: [&str; 10] = [
    "0100111", "0110011", "0011011", "0100001", "0011101", "0111001", "0000101", "0010001",
    "0001001", "0010111",
];
const EAN_PARITY: [&str; 10] = [
    "LLLLLL", "LLGLGG", "LLGGLG", "LLGGGL", "LGLLGG", "LGGLLG", "LGGGLL", "LGLGLG", "LGLGGL",
    "LGGLGL",
];

/// Ancho de módulo en puntos a 203 DPI para cada simbología.
pub fn base_module_dots(kind: BarcodeType) -> u32 {
    match kind {
        BarcodeType::Ean13 => 3,
        BarcodeType::Code128 => 2,
    }
}

/// Codifica `value` en la simbología indicada. EAN-13 exige 13 dígitos con
/// verificador válido; CODE128 exige 1..=60 caracteres ASCII imprimibles.
pub fn encode_barcode(value: &str, kind: BarcodeType) -> Result<EncodedBarcode> {
    match kind {
        BarcodeType::Ean13 => encode_ean13(value),
        BarcodeType::Code128 => encode_code128(value),
    }
}

fn ean13_check_digit(digits12: &[u32]) -> u32 {
    let sum: u32 = digits12
        .iter()
        .enumerate()
        .map(|(index, digit)| digit * if index % 2 == 1 { 3 } else { 1 })
        .sum();
    (10 - sum % 10) % 10
}

/// Construye un EAN-13 interno válido con prefijo GS1 `20`, 10 dígitos del
/// sufijo y su dígito verificador.
pub fn format_internal_ean13(suffix: u64) -> String {
    let body = format!("20{:010}", suffix % 10_000_000_000);
    let digits: Vec<u32> = body.bytes().map(|byte| u32::from(byte - b'0')).collect();
    let check = ean13_check_digit(&digits);
    format!("{body}{check}")
}

/// Genera un código EAN-13 interno (`20...`) único respecto a `existing`.
pub fn generate_unique_internal_ean13<'a, I>(existing: I) -> Result<String>
where
    I: IntoIterator<Item = &'a str>,
{
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    generate_unique_internal_ean13_with(existing, || {
        use std::hash::{BuildHasher, Hasher};
        let seed = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0);
        let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut x = seed ^ nanos.rotate_left(17) ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ (x >> 31)
    })
}

fn generate_unique_internal_ean13_with<'a, I, F>(existing: I, mut next_u64: F) -> Result<String>
where
    I: IntoIterator<Item = &'a str>,
    F: FnMut() -> u64,
{
    let used: std::collections::HashSet<&str> = existing
        .into_iter()
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .collect();
    for _ in 0..512 {
        let candidate = format_internal_ean13(next_u64());
        if !used.contains(candidate.as_str()) {
            return Ok(candidate);
        }
    }
    Err(crate::error::Error::new(
        "No se pudo generar un código único; intenta de nuevo.",
    ))
}

fn encode_ean13(value: &str) -> Result<EncodedBarcode> {
    require!(
        value.len() == 13 && value.bytes().all(|byte| byte.is_ascii_digit()),
        "EAN-13: se requieren 13 dígitos con verificador válido."
    );
    let digits: Vec<u32> = value.bytes().map(|byte| u32::from(byte - b'0')).collect();
    require!(
        ean13_check_digit(&digits[..12]) == digits[12],
        "EAN-13: dígito verificador inválido."
    );
    let parity = EAN_PARITY[digits[0] as usize];
    let alphabet = |code: char| match code {
        'L' => EAN_L.as_slice(),
        _ => EAN_G.as_slice(),
    };
    let left: String = digits[1..7]
        .iter()
        .enumerate()
        .map(|(index, digit)| alphabet(parity.as_bytes()[index] as char)[*digit as usize])
        .collect();
    let right: String = digits[7..]
        .iter()
        .map(|digit| {
            EAN_L[*digit as usize]
                .chars()
                .map(|bit| if bit == '1' { '0' } else { '1' })
                .collect::<String>()
        })
        .collect();
    Ok(EncodedBarcode {
        bits: format!(
            "{}101{}01010{}101{}",
            "0".repeat(11),
            left,
            right,
            "0".repeat(7)
        ),
    })
}

fn encode_code128(value: &str) -> Result<EncodedBarcode> {
    require!(
        (1..=60).contains(&value.len()) && value.chars().all(|c| (' '..='~').contains(&c)),
        "CODE128: usa entre 1 y 60 caracteres ASCII imprimibles."
    );
    let data: Vec<u32> = value.chars().map(|c| c as u32 - 32).collect();
    let checksum: u32 = (104
        + data
            .iter()
            .enumerate()
            .map(|(index, value)| value * (index as u32 + 1))
            .sum::<u32>())
        % 103;
    let mut symbols: Vec<usize> = vec![104];
    symbols.extend(data.iter().map(|value| *value as usize));
    symbols.push(checksum as usize);
    symbols.push(106);
    let mut bits = String::with_capacity(symbols.len() * 11 + 20);
    bits.push_str(&"0".repeat(10));
    for symbol in symbols {
        let widths = CODE128_WIDTHS[symbol];
        for (index, width) in widths.chars().enumerate() {
            let bit = if index % 2 == 0 { '1' } else { '0' };
            bits.push_str(&bit.to_string().repeat(width as usize - '0' as usize));
        }
    }
    bits.push_str(&"0".repeat(10));
    Ok(EncodedBarcode { bits })
}

impl EncodedBarcode {
    /// Variante SEDA/JS del codificador: `{bits}` como cadena de `0`/`1`,
    /// sin símbolos. Se usa para comparar contra la implementación de SEDA.
    pub fn bits_str(&self) -> &str {
        &self.bits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ean13_valida_longitud_digitos_y_verificador() {
        assert!(encode_ean13("4006381333931").is_ok());
        assert!(encode_ean13("4006381333932").is_err());
        assert!(encode_ean13("400638133393").is_err());
        assert!(encode_ean13("40063813339A1").is_err());
        assert_eq!(
            encode_ean13("4006381333932").unwrap_err().message(),
            "EAN-13: dígito verificador inválido."
        );
        // No completa códigos de 12 dígitos.
        assert!(encode_ean13("400638133393").is_err());
    }

    #[test]
    fn ean13_coincide_con_la_implementacion_de_seda() {
        // Golden de referencia: encodeBarcode('4006381333931','EAN13').bits
        let expected = "00000000000101000110101001110101111011110100010010110011010101000010100001010000101110100100001011001101010000000";
        let encoded = encode_ean13("4006381333931").unwrap();
        assert_eq!(encoded.bits.chars().count(), 113);
        assert_eq!(encoded.bits, expected);
    }

    #[test]
    fn code128_coincide_con_la_implementacion_de_seda() {
        // Goldens de referencia: encodeBarcode(v,'CODE128').bits
        assert_eq!(
            encode_code128("AB").unwrap().bits,
            "00000000001101001000010100011000100010110001111010111011000111010110000000000"
        );
        assert_eq!(
            encode_code128("KUUL").unwrap().bits,
            "000000000011010010000101100011101101110111011011101110100011011101000011010011000111010110000000000"
        );
    }

    #[test]
    fn code128_valida_ascii_y_longitud() {
        assert!(encode_code128("AB").is_ok());
        assert!(encode_code128("").is_err());
        assert!(encode_code128(&"A".repeat(61)).is_err());
        assert!(encode_code128("Café").is_err());
        assert!(encode_code128("AB\n").is_err());
        assert_eq!(
            encode_code128("").unwrap_err().message(),
            "CODE128: usa entre 1 y 60 caracteres ASCII imprimibles."
        );
        let encoded = encode_code128("AB").unwrap();
        assert!(encoded.bits.starts_with("0000000000"));
        assert!(encoded.bits.ends_with("0000000000"));
        assert_eq!(encoded.bits.len(), 77);
    }

    #[test]
    fn simbologia_desconocida_se_rechaza() {
        let decoded: std::result::Result<BarcodeType, _> = serde_json::from_str("\"QR\"");
        assert!(decoded.is_err());
        assert_eq!(
            serde_json::to_string(&BarcodeType::Ean13).unwrap(),
            "\"EAN13\""
        );
    }

    #[test]
    fn anchura_de_modulo_por_simbologia() {
        assert_eq!(base_module_dots(BarcodeType::Code128), 2);
        assert_eq!(base_module_dots(BarcodeType::Ean13), 3);
    }

    #[test]
    fn ean13_interno_aleatorio_es_valido_y_compatible_con_ambas_simbologias() {
        let code = generate_unique_internal_ean13(std::iter::empty()).unwrap();
        assert_eq!(code.len(), 13);
        assert!(code.starts_with("20"), "{code}");
        assert!(code.bytes().all(|b| b.is_ascii_digit()));
        assert!(encode_barcode(&code, BarcodeType::Ean13).is_ok());
        assert!(encode_barcode(&code, BarcodeType::Code128).is_ok());
    }

    #[test]
    fn ean13_interno_evita_colisiones_con_existentes() {
        let first = format_internal_ean13(42);
        let second = format_internal_ean13(43);
        let mut seq = [42_u64, 42, 43].into_iter();
        let chosen =
            generate_unique_internal_ean13_with([first.as_str()], || seq.next().unwrap()).unwrap();
        assert_eq!(chosen, second);
        assert_ne!(chosen, first);
    }
}
