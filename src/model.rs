use crate::error::{Error, Result};
use crate::require;

/// Máximo de productos distintos en un envío de etiquetas.
pub const MAX_PRODUCTS_PER_BATCH: usize = 200;
/// Máximo de etiquetas (copias incluidas) en un envío.
pub const MAX_LABELS_PER_BATCH: u32 = 500;

/// Producto a etiquetar: nombre visible, código de barras y precio en centavos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Product {
    pub name: String,
    pub code: String,
    pub price_cents: i64,
}

impl Product {
    pub fn new(name: impl Into<String>, code: impl Into<String>, price_cents: i64) -> Self {
        Self {
            name: name.into(),
            code: code.into(),
            price_cents,
        }
    }

    pub fn validate(&self) -> Result<()> {
        require!(
            !self.name.trim().is_empty()
                && self.name.len() <= 120
                && !self.name.chars().any(|c| c.is_control()),
            "Nombre de producto inválido: usa de 1 a 120 caracteres sin caracteres de control."
        );
        require!(
            !self.code.is_empty()
                && self.code.len() <= 60
                && self.code.chars().all(|c| (' '..='~').contains(&c)),
            "Código de producto inválido: usa de 1 a 60 caracteres ASCII imprimibles."
        );
        require!(
            (0..=9_999_999_999).contains(&self.price_cents),
            "Precio de producto inválido."
        );
        Ok(())
    }

    /// Precio con formato es-MX: `$1,234.50`.
    pub fn price_text(&self) -> String {
        format_money(self.price_cents)
    }
}

/// Producto con la cantidad de copias que se imprimirán en este envío.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelItem {
    pub product: Product,
    pub copies: u32,
}

/// Valida el lote completo: 1..=200 productos y 1..=500 etiquetas en total.
pub fn validate_batch(items: &[LabelItem]) -> Result<()> {
    require!(
        !items.is_empty(),
        "Agrega al menos un producto para etiquetar."
    );
    require!(
        items.len() <= MAX_PRODUCTS_PER_BATCH,
        "Lote: máximo {} productos por envío.",
        MAX_PRODUCTS_PER_BATCH
    );
    let mut total: u32 = 0;
    for item in items {
        item.product.validate()?;
        require!(
            (1..=MAX_LABELS_PER_BATCH).contains(&item.copies),
            "Copias: usa un entero de 1 a {}.",
            MAX_LABELS_PER_BATCH
        );
        total += item.copies;
        require!(
            total <= MAX_LABELS_PER_BATCH,
            "Lote: máximo {} etiquetas por envío.",
            MAX_LABELS_PER_BATCH
        );
    }
    Ok(())
}

/// Formatea centavos como moneda es-MX sin decimales negativos: `$1,234.50`.
pub fn format_money(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    let units = (abs / 100).to_string();
    let mut grouped = String::new();
    for (index, digit) in units.chars().enumerate() {
        if index > 0 && (units.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{sign}${grouped}.{:02}", abs % 100)
}

/// Convierte un precio en unidades monetarias (``"12.34"`` o ``12.34``) a centavos.
pub fn parse_price_cents(text: &str) -> Result<i64> {
    let trimmed = text.trim();
    let cleaned = trimmed.strip_prefix('$').unwrap_or(trimmed).trim();
    let cleaned: String = cleaned.chars().filter(|c| *c != ',').collect();
    require!(
        !cleaned.is_empty() && cleaned.len() <= 16,
        "Precio inválido: usa un número como 12.34."
    );
    let mut parts = cleaned.split('.');
    let units = parts.next().unwrap_or_default();
    let frac = parts.next().unwrap_or("0");
    require!(
        parts.next().is_none()
            && !units.is_empty()
            && units.chars().all(|c| c.is_ascii_digit())
            && !frac.is_empty()
            && frac.chars().all(|c| c.is_ascii_digit())
            && frac.len() <= 2,
        "Precio inválido: usa un número como 12.34."
    );
    let units: i64 = units
        .parse()
        .map_err(|_| Error::new("Precio inválido: usa un número como 12.34."))?;
    let frac_value: i64 = if frac.len() == 1 {
        frac.parse::<i64>()
            .map_err(|_| Error::new("Precio inválido: usa un número como 12.34."))?
            * 10
    } else {
        frac.parse()
            .map_err(|_| Error::new("Precio inválido: usa un número como 12.34."))?
    };
    let cents = units
        .checked_mul(100)
        .and_then(|value| value.checked_add(frac_value))
        .ok_or_else(|| Error::new("Precio inválido: usa un número como 12.34."))?;
    require!(
        cents <= 9_999_999_999,
        "Precio inválido: usa un número como 12.34."
    );
    Ok(cents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn productos_invalidos_se_rechazan() {
        for product in [
            Product::new("", "AB", 100),
            Product::new("Cafe\n", "AB", 100),
            Product::new("Café", "", 100),
            Product::new("Café", "Añejo", 100),
            Product::new("Café", "AB", -1),
            Product::new("Café", "A".repeat(61), 100),
            Product::new("a".repeat(121), "AB", 100),
        ] {
            assert!(product.validate().is_err(), "{product:?}");
        }
        Product::new("Café <&>", "AB", 1234).validate().unwrap();
    }

    #[test]
    fn precio_con_formato_es_mx() {
        assert_eq!(format_money(1234), "$12.34");
        assert_eq!(format_money(0), "$0.00");
        assert_eq!(format_money(5), "$0.05");
        assert_eq!(format_money(123_456), "$1,234.56");
        assert_eq!(format_money(100_000_000), "$1,000,000.00");
    }

    #[test]
    fn precio_se_interpreta_en_unidades_monetarias() {
        assert_eq!(parse_price_cents("12.34").unwrap(), 1234);
        assert_eq!(parse_price_cents("$ 1,234.5").unwrap(), 123450);
        assert_eq!(parse_price_cents("7").unwrap(), 700);
        for bad in ["", "12.345", "-3", "abc", "1.2.3", "1e3"] {
            assert!(parse_price_cents(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn lote_se_limita_a_200_productos_y_500_etiquetas() {
        let item = |copies| LabelItem {
            product: Product::new("Café", "AB", 100),
            copies,
        };
        assert!(validate_batch(&[]).is_err());
        assert!(validate_batch(&[item(0)]).is_err());
        assert!(validate_batch(&[item(501)]).is_err());
        assert!(validate_batch(&[item(500)]).is_ok());
        let ok = vec![item(1); MAX_PRODUCTS_PER_BATCH];
        assert!(validate_batch(&ok).is_ok());
        let too_many = vec![item(1); MAX_PRODUCTS_PER_BATCH + 1];
        assert_eq!(
            validate_batch(&too_many).unwrap_err().message(),
            "Lote: máximo 200 productos por envío."
        );
        let over_total = vec![item(251), item(250)];
        assert_eq!(
            validate_batch(&over_total).unwrap_err().message(),
            "Lote: máximo 500 etiquetas por envío."
        );
    }
}
