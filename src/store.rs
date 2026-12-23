use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{LabelConfig, parse_config};
use crate::error::{Error, Result};
use crate::model::{LabelItem, Product};

pub const CONFIG_DIR_NAME: &str = "label-printer";
pub const CONFIG_ENV: &str = "LABEL_PRINTER_CONFIG";
const CORRUPT_CONFIG: &str = "No se pudieron leer las preferencias de etiquetas. Guarda una configuración válida para repararlas.";

/// Carpeta de configuración del usuario (`%APPDATA%`, `$XDG_CONFIG_HOME` o `~/.config`).
pub fn config_dir() -> PathBuf {
    if let Some(path) = std::env::var_os(CONFIG_ENV) {
        let path = PathBuf::from(path);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            return parent.to_path_buf();
        }
    }
    if let Some(app_data) = std::env::var_os("APPDATA") {
        return PathBuf::from(app_data).join(CONFIG_DIR_NAME);
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join(CONFIG_DIR_NAME);
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join(".config").join(CONFIG_DIR_NAME);
    }
    PathBuf::from(".config").join(CONFIG_DIR_NAME)
}

/// Ruta del archivo de preferencias (o la ruta de `LABEL_PRINTER_CONFIG`).
pub fn config_file_path() -> PathBuf {
    if let Some(path) = std::env::var_os(CONFIG_ENV) {
        return PathBuf::from(path);
    }
    config_dir().join("config.json")
}

/// Ruta de la lista de productos guardada por la interfaz gráfica.
pub fn products_file_path() -> PathBuf {
    config_dir().join("products.json")
}

/// Lee la configuración; si no existe devuelve la predeterminada. Un archivo
/// ilegible o inválido no se modifica y produce un error accionable.
pub fn load_config(path: &Path) -> Result<LabelConfig> {
    match fs::read_to_string(path) {
        Ok(text) => parse_config(&text).map_err(|_| Error::new(CORRUPT_CONFIG)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(LabelConfig::default()),
        Err(_) => Err(Error::new(CORRUPT_CONFIG)),
    }
}

/// Valida y guarda la configuración de forma atómica (temporal + renombrado).
pub fn save_config(path: &Path, config: &LabelConfig) -> Result<LabelConfig> {
    config.validate()?;
    let text = serde_json::to_string_pretty(config)
        .map_err(|error| Error::new(format!("No se pudo serializar la configuración: {error}")))?;
    write_atomic(path, &text).map_err(|error| {
        Error::new(format!(
            "No se pudo guardar la configuración de etiquetas: {error}"
        ))
    })?;
    Ok(config.clone())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedItem {
    name: String,
    #[serde(default)]
    price_cents: i64,
    code: String,
    #[serde(default = "default_copies")]
    copies: u32,
}

fn default_copies() -> u32 {
    1
}

/// Lee la lista de productos guardada; si no existe devuelve una lista vacía.
pub fn load_items(path: &Path) -> Result<Vec<LabelItem>> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let saved: Vec<SavedItem> = serde_json::from_str(&text).map_err(|_| {
                Error::new(
                    "No se pudo leer la lista de productos guardada: el archivo está dañado.",
                )
            })?;
            Ok(saved
                .into_iter()
                .map(|item| LabelItem {
                    product: Product::new(item.name, item.code, item.price_cents),
                    copies: item.copies,
                })
                .filter(|item| item.product.validate().is_ok())
                .collect())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(Error::new(format!(
            "No se pudo leer la lista de productos guardada: {error}"
        ))),
    }
}

/// Guarda la lista de productos de forma atómica.
pub fn save_items(path: &Path, items: &[LabelItem]) -> Result<()> {
    let saved: Vec<SavedItem> = items
        .iter()
        .map(|item| SavedItem {
            name: item.product.name.clone(),
            price_cents: item.product.price_cents,
            code: item.product.code.clone(),
            copies: item.copies,
        })
        .collect();
    let text = serde_json::to_string_pretty(&saved).map_err(|error| {
        Error::new(format!(
            "No se pudo serializar la lista de productos: {error}"
        ))
    })?;
    write_atomic(path, &text)
        .map_err(|error| Error::new(format!("No se pudo guardar la lista de productos: {error}")))
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let filename = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.json".to_string());
    let temp = path.with_file_name(format!(".{filename}.{}.tmp", std::process::id()));
    let write_result = (|| -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    write_result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PrinterConfig;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "label-printer-test-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn configuracion_ida_y_vuelta_atomica() {
        let dir = scratch("config");
        let path = dir.join("config.json");
        assert_eq!(load_config(&path).unwrap(), LabelConfig::default());
        let config = LabelConfig {
            offset_x_mm: 1.0,
            printer: PrinterConfig {
                mode: crate::config::PrinterMode::Tspl,
                target: "labels".into(),
            },
            ..LabelConfig::default()
        };
        assert_eq!(save_config(&path, &config).unwrap(), config);
        assert_eq!(load_config(&path).unwrap(), config);
        // Sin temporales residuales
        let mut entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        entries.sort();
        assert_eq!(entries, vec!["config.json".to_string()]);
        // Guardar algo inválido falla y no toca el archivo
        let before = fs::read_to_string(&path).unwrap();
        assert!(
            save_config(
                &path,
                &LabelConfig {
                    copies: 0,
                    ..config.clone()
                }
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn archivo_danado_no_se_modifica_y_el_error_lo_explica() {
        let dir = scratch("corrupt");
        let path = dir.join("config.json");
        fs::write(&path, "{broken").unwrap();
        let error = load_config(&path).unwrap_err();
        assert_eq!(error.message(), CORRUPT_CONFIG);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{broken");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lista_de_productos_ida_y_vuelta() {
        let dir = scratch("items");
        let path = dir.join("products.json");
        assert!(load_items(&path).unwrap().is_empty());
        let items = vec![LabelItem {
            product: Product::new("Café", "AB", 1234),
            copies: 3,
        }];
        save_items(&path, &items).unwrap();
        assert_eq!(load_items(&path).unwrap(), items);
        fs::write(&path, "nope").unwrap();
        assert!(load_items(&path).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
