use std::path::Path;

use crate::error::{Error, Result};
use crate::model::{LabelItem, Product, parse_price_cents};
use crate::require;

/// Formato de archivo de productos aceptado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputFormat {
    Csv,
    Json,
}

impl InputFormat {
    /// Detecta el formato por la extensión del archivo.
    pub fn from_path(path: &Path) -> Result<Self> {
        match path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref()
        {
            Some("csv") => Ok(InputFormat::Csv),
            Some("json") => Ok(InputFormat::Json),
            _ => Err(Error::new(
                "Formato no compatible: usa un archivo .csv o .json.",
            )),
        }
    }
}

/// Producto importado, con las copias opcionales del archivo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedProduct {
    pub name: String,
    pub code: String,
    pub price_cents: i64,
    pub copies: Option<u32>,
}

impl ImportedProduct {
    pub fn into_item(self, default_copies: u32) -> LabelItem {
        LabelItem {
            product: Product::new(self.name, self.code, self.price_cents),
            copies: self.copies.unwrap_or(default_copies),
        }
    }
}

/// Importa productos desde CSV o JSON según la extensión del archivo.
pub fn import_file(path: &Path, default_copies: u32) -> Result<Vec<LabelItem>> {
    let format = InputFormat::from_path(path)?;
    let text = std::fs::read_to_string(path)
        .map_err(|error| Error::new(format!("No se pudo leer {}: {error}", path.display())))?;
    let imported = match format {
        InputFormat::Csv => parse_csv(&text)?,
        InputFormat::Json => parse_json(&text)?,
    };
    Ok(imported
        .into_iter()
        .map(|product| product.into_item(default_copies))
        .collect())
}

/// Parsea un archivo CSV con encabezado. Columnas aceptadas (sin distinguir
/// mayúsculas): `name`/`nombre`, `code`/`codigo`/`código`, `price`/`precio`
/// (unidades monetarias: `12.34`) y `copies`/`copias` (opcional).
pub fn parse_csv(text: &str) -> Result<Vec<ImportedProduct>> {
    let mut records = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        records.push((index + 1, split_csv_record(line)?));
    }
    let (header_line, header) = records
        .first()
        .ok_or_else(|| Error::new("El archivo CSV está vacío."))?;
    let columns = resolve_columns(header).map_err(|error| {
        Error::new(format!(
            "Encabezado CSV inválido en la fila {header_line}: {}",
            error.message()
        ))
    })?;
    let mut products = Vec::new();
    for (line_number, record) in records.iter().skip(1) {
        let mut row = record.clone();
        require!(
            row.len() == header.len(),
            "Fila {line_number}: se esperaban {} columnas y hay {}.",
            header.len(),
            row.len()
        );
        let name = take_column(&mut row, columns.name).trim().to_string();
        let code = take_column(&mut row, columns.code).trim().to_string();
        let price_text = columns
            .price
            .map(|index| take_column(&mut row, index))
            .unwrap_or_default();
        let price_cents = if price_text.trim().is_empty() {
            0
        } else {
            parse_price_cents(&price_text)
                .map_err(|error| Error::new(format!("Fila {line_number}: {}", error.message())))?
        };
        let copies = match columns.copies {
            Some(index) => {
                let value = take_column(&mut row, index);
                let value = value.trim();
                if value.is_empty() {
                    None
                } else {
                    Some(value.parse::<u32>().map_err(|_| {
                        Error::new(format!(
                            "Fila {line_number}: copias inválidas (usa un entero de 1 a 500)."
                        ))
                    })?)
                }
            }
            None => None,
        };
        let product = ImportedProduct {
            name,
            code,
            price_cents,
            copies,
        };
        validate_imported(&product, *line_number)?;
        products.push(product);
    }
    require!(!products.is_empty(), "El archivo CSV no tiene productos.");
    Ok(products)
}

struct Columns {
    name: usize,
    code: usize,
    price: Option<usize>,
    copies: Option<usize>,
}

fn resolve_columns(header: &[String]) -> Result<Columns> {
    let mut name = None;
    let mut code = None;
    let mut price = None;
    let mut copies = None;
    for (index, column) in header.iter().enumerate() {
        let key = column.trim().to_ascii_lowercase();
        match key.as_str() {
            "name" | "nombre" | "producto" => name = Some(index),
            "code" | "codigo" | "código" => code = Some(index),
            "price" | "precio" => price = Some(index),
            "copies" | "copias" => copies = Some(index),
            "" => {}
            other => {
                return Err(Error::new(format!("columna desconocida «{other}»")));
            }
        }
    }
    let name = name.ok_or_else(|| Error::new("falta la columna name/nombre"))?;
    let code = code.ok_or_else(|| Error::new("falta la columna code/codigo"))?;
    Ok(Columns {
        name,
        code,
        price,
        copies,
    })
}

fn take_column(row: &mut [String], index: usize) -> String {
    std::mem::take(&mut row[index])
}

fn validate_imported(product: &ImportedProduct, line_number: usize) -> Result<()> {
    Product::new(&product.name, &product.code, product.price_cents)
        .validate()
        .map_err(|error| Error::new(format!("Fila {line_number}: {}", error.message())))?;
    if let Some(copies) = product.copies {
        require!(
            (1..=500).contains(&copies),
            "Fila {}: copias inválidas (usa un entero de 1 a 500).",
            line_number
        );
    }
    Ok(())
}

/// Divide un registro CSV respetando comillas dobles y `""` como escape.
fn split_csv_record(line: &str) -> Result<Vec<String>> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    quoted = false;
                }
            }
            '"' if current.is_empty() && !quoted => quoted = true,
            ',' if !quoted => {
                fields.push(std::mem::take(&mut current));
            }
            other => current.push(other),
        }
    }
    require!(!quoted, "Comillas sin cerrar en el archivo CSV.");
    fields.push(current);
    Ok(fields)
}

/// Parsea un JSON con una lista de productos o un objeto `{ "products": [...] }`.
/// Campos por producto: `name` (obligatorio), `code` (obligatorio),
/// `price` en unidades monetarias (número o texto, opcional) o `priceCents`
/// (entero, opcional), y `copies` (entero opcional).
pub fn parse_json(text: &str) -> Result<Vec<ImportedProduct>> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| Error::new(format!("JSON inválido: {error}")))?;
    let entries = match &value {
        serde_json::Value::Array(entries) => entries,
        serde_json::Value::Object(map) => match map.get("products") {
            Some(serde_json::Value::Array(entries)) => entries,
            _ => {
                return Err(Error::new(
                    "JSON inválido: se esperaba una lista de productos o un objeto con «products».",
                ));
            }
        },
        _ => {
            return Err(Error::new(
                "JSON inválido: se esperaba una lista de productos o un objeto con «products».",
            ));
        }
    };
    require!(!entries.is_empty(), "El archivo JSON no tiene productos.");
    let mut products = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let position = index + 1;
        let object = entry.as_object().ok_or_else(|| {
            Error::new(format!("Producto {position}: se esperaba un objeto JSON."))
        })?;
        let text_field = |key: &str| -> Option<String> {
            match object.get(key) {
                Some(serde_json::Value::String(text)) => Some(text.clone()),
                Some(serde_json::Value::Number(number)) => Some(number.to_string()),
                _ => None,
            }
        };
        let name = text_field("name")
            .ok_or_else(|| Error::new(format!("Producto {position}: falta «name».")))?
            .trim()
            .to_string();
        let code = text_field("code")
            .ok_or_else(|| Error::new(format!("Producto {position}: falta «code».")))?
            .trim()
            .to_string();
        let price_cents = if let Some(value) = object.get("priceCents") {
            value
                .as_i64()
                .filter(|cents| (0..=9_999_999_999).contains(cents))
                .ok_or_else(|| {
                    Error::new(format!(
                        "Producto {position}: «priceCents» debe ser un entero de centavos."
                    ))
                })?
        } else if let Some(value) = object.get("price") {
            match value {
                serde_json::Value::Number(number) => parse_price_cents(&number.to_string())
                    .map_err(|error| {
                        Error::new(format!("Producto {position}: {}", error.message()))
                    })?,
                serde_json::Value::String(text) => parse_price_cents(text).map_err(|error| {
                    Error::new(format!("Producto {position}: {}", error.message()))
                })?,
                _ => {
                    return Err(Error::new(format!(
                        "Producto {position}: «price» debe ser un número o texto como 12.34."
                    )));
                }
            }
        } else {
            0
        };
        let copies = match object.get("copies") {
            None | Some(serde_json::Value::Null) => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .filter(|copies| (1..=500).contains(copies))
                    .ok_or_else(|| {
                        Error::new(format!(
                            "Producto {position}: «copies» debe ser un entero de 1 a 500."
                        ))
                    })? as u32,
            ),
        };
        let product = ImportedProduct {
            name,
            code,
            price_cents,
            copies,
        };
        Product::new(&product.name, &product.code, product.price_cents)
            .validate()
            .map_err(|error| Error::new(format!("Producto {position}: {}", error.message())))?;
        products.push(product);
    }
    Ok(products)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_con_encabezado_en_ingles_y_espanol() {
        let text = "name,price,code,copies\n\"Café, molido\",12.34,AB,2\nAtún,15.5,KUUL,\n";
        let products = parse_csv(text).unwrap();
        assert_eq!(products.len(), 2);
        assert_eq!(products[0].name, "Café, molido");
        assert_eq!(products[0].price_cents, 1234);
        assert_eq!(products[0].copies, Some(2));
        assert_eq!(products[1].code, "KUUL");
        assert_eq!(products[1].price_cents, 1550);
        assert_eq!(products[1].copies, None);

        let spanish = "nombre;codigo"; // separador incorrecto
        assert!(parse_csv(spanish).is_err());
        let spanish = "nombre,codigo,precio,copias\nArroz,7,25.00,3\n";
        let products = parse_csv(spanish).unwrap();
        assert_eq!(products[0].name, "Arroz");
        assert_eq!(products[0].code, "7");
        assert_eq!(products[0].price_cents, 2500);
        assert_eq!(products[0].copies, Some(3));
    }

    #[test]
    fn csv_con_comillas_escapadas_y_errores_con_fila() {
        let quoted = "name,code\n\"Café \"\"especial\"\"\",AB\n";
        let products = parse_csv(quoted).unwrap();
        assert_eq!(products[0].name, "Café \"especial\"");
        assert_eq!(
            parse_csv("name,code\nCafé\n").unwrap_err().message(),
            "Fila 2: se esperaban 2 columnas y hay 1."
        );
        assert!(
            parse_csv("name,code\nCafé,\n")
                .unwrap_err()
                .message()
                .starts_with("Fila 2: Código de producto inválido")
        );
        assert!(parse_csv("").is_err());
        assert!(parse_csv("name,code\n").is_err());
        assert!(
            parse_csv("name,otra\nA,B\n")
                .unwrap_err()
                .message()
                .contains("columna desconocida")
        );
        assert_eq!(
            parse_csv("code\nAB\n").unwrap_err().message(),
            "Encabezado CSV inválido en la fila 1: falta la columna name/nombre"
        );
        let bad_copies = "name,code,copies\nAB,AB,0\n";
        assert!(parse_csv(bad_copies).is_err());
    }

    #[test]
    fn json_acepta_lista_y_objeto_con_products() {
        let list = r#"[
            {"name":"Café","code":"AB","price":"12.34","copies":2},
            {"name":"Atún","code":"KUUL","price":15.5}
        ]"#;
        let products = parse_json(list).unwrap();
        assert_eq!(products.len(), 2);
        assert_eq!(products[0].price_cents, 1234);
        assert_eq!(products[0].copies, Some(2));
        assert_eq!(products[1].price_cents, 1550);
        assert_eq!(products[1].copies, None);

        let object = r#"{"products":[{"name":"Arroz","code":"7","priceCents":2500}]}"#;
        let products = parse_json(object).unwrap();
        assert_eq!(products[0].price_cents, 2500);
        assert_eq!(products[0].copies, None);

        let sin_precio = r#"[{"name":"Agua","code":"AGUA"}]"#;
        assert_eq!(parse_json(sin_precio).unwrap()[0].price_cents, 0);
    }

    #[test]
    fn json_invalido_se_rechaza_con_mensaje_claro() {
        for (text, expected) in [
            ("nope", "JSON inválido:"),
            ("[]", "El archivo JSON no tiene productos."),
            ("[1]", "Producto 1: se esperaba un objeto JSON."),
            (r#"[{"code":"AB"}]"#, "Producto 1: falta «name»."),
            (r#"[{"name":"Café"}]"#, "Producto 1: falta «code»."),
            (
                r#"[{"name":"Café","code":"AB","price":-1}]"#,
                "Producto 1: Precio inválido: usa un número como 12.34.",
            ),
            (
                r#"[{"name":"Café","code":"AB","priceCents":12.5}]"#,
                "Producto 1: «priceCents» debe ser un entero de centavos.",
            ),
            (
                r#"[{"name":"Café","code":"AB","copies":0}]"#,
                "Producto 1: «copies» debe ser un entero de 1 a 500.",
            ),
            (
                r#"{"items":[]}"#,
                "JSON inválido: se esperaba una lista de productos o un objeto con «products».",
            ),
        ] {
            let error = parse_json(text).unwrap_err();
            assert!(
                error.message().starts_with(expected),
                "{text}: {}",
                error.message()
            );
        }
    }
}
