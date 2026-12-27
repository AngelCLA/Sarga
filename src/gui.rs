pub mod logo;
pub mod theme;
pub mod widgets;

use theme::{
    ACCENT, ACCENT_ACTIVE, ACCENT_BORDER, ACCENT_HOVER, ACCENT_TINT, BORDER, CONTENT_PADDING,
    DISABLED_BG, DOCK_CARD_BORDER, DOCK_DEFAULT_WIDTH, ERR_BG, ERR_BORDER, ERR_DOT, ERR_TEXT,
    HEADER_BG, INPUT_BG, INPUT_BORDER, INPUT_BORDER_HOVER, OK_BG, OK_BORDER, OK_DOT, OK_TEXT,
    PREVIEW_BG, RADIUS_BUTTON, RADIUS_CARD, RADIUS_PILL, SEGMENT_BG, SIDEBAR_BG,
    SIDEBAR_DEFAULT_WIDTH, SURFACE_BG, TEXT_PRIMARY, TEXT_SECONDARY, TEXT_SUBTLE, WARN_BG,
    WARN_BORDER, WARN_TEXT,
};
pub use theme::{apply_theme, display_font_family, theme_fonts, theme_visuals};

use std::path::{Path, PathBuf};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::barcode::BarcodeType;
use crate::config::{LabelConfig, MediaType, PrinterMode};
use crate::error::{Error, Result};
use crate::font::TextFont;
use crate::layout::{RenderedLabel, render_batch, render_label};
use crate::model::{LabelItem, Product, format_money, parse_price_cents, validate_batch};
use crate::raster::Bitmap;
use crate::{import, output, store};
/// Abre la ventana de SARGA. `config_path` por omisión es la configuración
/// del usuario; `font_path` sustituye a la fuente configurada.
pub fn run(config_path: Option<PathBuf>, font_path: Option<String>) -> Result<()> {
    let config_path = config_path.unwrap_or_else(store::config_file_path);
    let products_path = config_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.join("products.json"))
        .unwrap_or_else(store::products_file_path);
    let state = AppState::load(config_path, products_path, font_path);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([520.0, 500.0]),
        ..eframe::NativeOptions::default()
    };
    eframe::run_native(
        "SARGA.",
        options,
        Box::new(move |cc| {
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(LabelApp::new(state)))
        }),
    )
    .map_err(|error| Error::new(format!("No se pudo abrir la ventana: {error}")))
}

/// Tamaños de etiqueta ofrecidos como tarjetas en Configuración.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SizePreset {
    #[default]
    Standard50x30,
    Large50x45,
    Custom,
}

impl SizePreset {
    pub fn dimensions(self) -> Option<(f64, f64)> {
        match self {
            SizePreset::Standard50x30 => Some((50.0, 30.0)),
            SizePreset::Large50x45 => Some((50.0, 45.0)),
            SizePreset::Custom => None,
        }
    }

    pub fn from_dimensions(width_mm: f64, height_mm: f64) -> Self {
        if (width_mm - 50.0).abs() < 0.01 && (height_mm - 30.0).abs() < 0.01 {
            SizePreset::Standard50x30
        } else if (width_mm - 50.0).abs() < 0.01 && (height_mm - 45.0).abs() < 0.01 {
            SizePreset::Large50x45
        } else {
            SizePreset::Custom
        }
    }
}

/// Formatea milímetros sin decimales innecesarios: `50`, `30.5`.
pub fn format_mm(value: f64) -> String {
    if (value - value.round()).abs() < 0.005 {
        format!("{}", value.round() as i64)
    } else {
        let text = format!("{value:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Medidas legibles de una etiqueta: `50 × 30 mm`.
pub fn label_size_text(width_mm: f64, height_mm: f64) -> String {
    format!("{} × {} mm", format_mm(width_mm), format_mm(height_mm))
}

/// Fila editable de la lista de productos (precio como texto en unidades).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductRow {
    pub name: String,
    pub price: String,
    pub code: String,
    pub copies: u32,
}

/// Vista activa de la ventana: modo cajera (Imprimir) o Configuración.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppView {
    #[default]
    Print,
    Settings,
}

impl ProductRow {
    fn from_item(item: LabelItem) -> Self {
        let cents = item.product.price_cents;
        Self {
            name: item.product.name,
            price: format!("{}.{:02}", cents / 100, cents % 100),
            code: item.product.code,
            copies: item.copies,
        }
    }

    fn empty_draft(copies: u32) -> Self {
        Self {
            name: String::new(),
            price: String::new(),
            code: String::new(),
            copies: copies.max(1),
        }
    }
}

/// Mensaje de estado mostrado al pie (error o confirmación).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub message: String,
    pub is_error: bool,
}

/// Estado lógico de la ventana, separado de egui para poder probarlo sin
/// abrir ventana.
pub struct AppState {
    pub config: LabelConfig,
    pub rows: Vec<ProductRow>,
    pub draft: ProductRow,
    pub selected_row: Option<usize>,
    pub search: String,
    pub view: AppView,
    pub show_new_form: bool,
    pub show_safe_guides: bool,
    pub confirm_remove: Option<usize>,
    pub confirm_print_all: bool,
    pub code_unlocked_row: Option<usize>,
    pub products_dirty: bool,
    pub config_dirty: bool,
    pub import_path: String,
    pub config_path: PathBuf,
    pub products_path: PathBuf,
    pub status: Status,
    pub status_seq: u64,
    pub preview: Option<Bitmap>,
    pub preview_generation: u64,
    pub live_preview_error: Option<String>,
    pub size_preset: SizePreset,
    pub advanced_open: bool,
    pub printers: Vec<String>,
    pub printer_list_error: Option<String>,
    pub config_damaged: bool,
}

impl AppState {
    /// Carga configuración y productos guardados; un archivo dañado no se
    /// modifica y el error queda visible para que el usuario guarde uno válido.
    pub fn load(config_path: PathBuf, products_path: PathBuf, font_path: Option<String>) -> Self {
        let mut state = Self {
            config: LabelConfig::default(),
            rows: Vec::new(),
            draft: ProductRow::empty_draft(1),
            selected_row: None,
            search: String::new(),
            view: AppView::Print,
            show_new_form: false,
            show_safe_guides: false,
            confirm_remove: None,
            confirm_print_all: false,
            code_unlocked_row: None,
            products_dirty: false,
            config_dirty: false,
            import_path: String::new(),
            config_path,
            products_path,
            status: Status::default(),
            status_seq: 0,
            preview: None,
            preview_generation: 0,
            live_preview_error: None,
            size_preset: SizePreset::Standard50x30,
            advanced_open: false,
            printers: Vec::new(),
            printer_list_error: None,
            config_damaged: false,
        };
        match store::load_config(&state.config_path) {
            Ok(config) => state.config = config,
            Err(error) => {
                state.config_damaged = true;
                state.set_error(format!(
                    "{} Se muestran valores válidos; guarda para reemplazar el archivo dañado.",
                    error.message()
                ))
            }
        }
        state.size_preset =
            SizePreset::from_dimensions(state.config.width_mm, state.config.height_mm);
        match store::load_items(&state.products_path) {
            Ok(items) => state.rows = items.into_iter().map(ProductRow::from_item).collect(),
            Err(error) => state.set_error(error.message().to_string()),
        }
        if let Some(font) = font_path {
            state.config.font_path = Some(font);
        }
        state.draft.copies = state.config.copies.max(1);
        if !state.rows.is_empty() {
            state.selected_row = Some(0);
            state.render_initial_preview_silent();
        }
        state
    }

    fn set_ok(&mut self, message: impl Into<String>) {
        self.status = Status {
            message: message.into(),
            is_error: false,
        };
        self.status_seq = self.status_seq.wrapping_add(1);
    }

    fn set_error(&mut self, message: impl Into<String>) {
        self.status = Status {
            message: message.into(),
            is_error: true,
        };
        self.status_seq = self.status_seq.wrapping_add(1);
    }

    pub fn open_new_form(&mut self) {
        self.show_new_form = true;
    }

    pub fn close_new_form(&mut self) {
        self.show_new_form = false;
    }

    pub fn toggle_safe_guides(&mut self) {
        self.show_safe_guides = !self.show_safe_guides;
    }

    pub fn toggle_advanced(&mut self) {
        self.advanced_open = !self.advanced_open;
    }

    /// Aplica una tarjeta de tamaño de etiqueta y refresca la vista previa.
    pub fn apply_size_preset(&mut self, preset: SizePreset) {
        self.size_preset = preset;
        if let Some((width_mm, height_mm)) = preset.dimensions()
            && (self.config.width_mm != width_mm || self.config.height_mm != height_mm)
        {
            self.config.width_mm = width_mm;
            self.config.height_mm = height_mm;
            self.config_dirty = true;
            self.confirm_print_all = false;
            self.refresh_live_preview();
        }
    }

    /// Accesos rápidos de copias del producto seleccionado (1, 2, 5, 10).
    pub fn set_selected_copies(&mut self, copies: u32) {
        let copies = copies.clamp(1, 500);
        let Some(index) = self.selected_row.filter(|&i| i < self.rows.len()) else {
            self.set_draft_copies(copies);
            return;
        };
        if self.rows[index].copies != copies {
            self.rows[index].copies = copies;
            self.products_dirty = true;
            self.confirm_print_all = false;
            self.refresh_live_preview();
        }
    }

    /// Accesos rápidos de copias en el formulario de alta.
    pub fn set_draft_copies(&mut self, copies: u32) {
        self.draft.copies = copies.clamp(1, 500);
    }

    /// Descubre impresoras del sistema para el selector de Configuración.
    pub fn refresh_printers(&mut self) {
        match output::list_printers() {
            Ok(printers) => {
                let count = printers.len();
                self.printers = printers;
                self.printer_list_error = None;
                if count == 0 {
                    self.set_ok(
                        "No se detectaron impresoras instaladas; escribe el destino en Ajustes avanzados.",
                    );
                } else {
                    self.set_ok(format!("{count} impresoras detectadas."));
                }
            }
            Err(error) => {
                self.printer_list_error = Some(error.message().to_string());
                self.set_error(error.message().to_string());
            }
        }
    }

    /// Envía 1 copia de prueba del producto seleccionado o de una etiqueta de muestra.
    pub fn print_test(&mut self) {
        let mut config = self.config.clone();
        config.copies = 1;
        let product = match self.selected_row.filter(|&i| i < self.rows.len()) {
            Some(index) => match Self::row_to_item(&self.rows[index], Some(index + 1)) {
                Ok(item) => item.product,
                Err(error) => {
                    self.set_error(error.message().to_string());
                    return;
                }
            },
            None => {
                let code = match config.barcode {
                    BarcodeType::Code128 => "PRUEBA-001",
                    BarcodeType::Ean13 => "7501000000012",
                };
                Product::new("Etiqueta de prueba", code, 1234)
            }
        };
        let rendered = match TextFont::load(config.font_path.as_deref())
            .and_then(|font| render_label(&font, &product, &config))
        {
            Ok(bitmap) => RenderedLabel { bitmap, copies: 1 },
            Err(error) => {
                self.set_error(error.message().to_string());
                return;
            }
        };
        match output::print_labels(&config, &[rendered]) {
            Ok(()) => {
                self.set_ok(format!(
                    "Etiqueta de prueba de «{}» enviada a {}.",
                    product.name,
                    config.printer.target.trim()
                ));
            }
            Err(error) => self.set_error(error.message().to_string()),
        }
    }

    /// Traduce el último error de vista previa a lenguaje de mostrador.
    pub fn human_preview_error(&self) -> Option<String> {
        let error = self.live_preview_error.as_deref()?;
        if error.contains("no cabe") {
            let size = label_size_text(self.config.width_mm, self.config.height_mm);
            Some(match self.config.barcode {
                BarcodeType::Ean13 => format!(
                    "El código no cabe en {size}. Prueba con una etiqueta de 50 × 45 mm u oculta un campo del contenido."
                ),
                BarcodeType::Code128 => format!(
                    "El código no cabe en {size}. Prueba con una etiqueta más ancha, acorta el código u oculta un campo del contenido."
                ),
            })
        } else {
            Some(error.to_string())
        }
    }

    pub fn mark_config_dirty(&mut self) {
        self.config_dirty = true;
    }

    pub fn add_row(&mut self) {
        self.rows.push(ProductRow {
            name: String::new(),
            price: "0.00".to_string(),
            code: String::new(),
            copies: self.config.copies.max(1),
        });
        self.selected_row = Some(self.rows.len() - 1);
        self.code_unlocked_row = None;
        self.confirm_print_all = false;
        self.products_dirty = true;
    }

    pub fn remove_row(&mut self, index: usize) {
        if index < self.rows.len() {
            self.rows.remove(index);
            self.selected_row = if self.rows.is_empty() {
                None
            } else {
                Some(match self.selected_row {
                    Some(selected) if selected == index => index.min(self.rows.len() - 1),
                    Some(selected) if selected > index => selected - 1,
                    Some(selected) => selected.min(self.rows.len() - 1),
                    None => 0,
                })
            };
            self.confirm_remove = None;
            self.confirm_print_all = false;
            self.code_unlocked_row = None;
        }
    }

    /// Arma confirmación para quitar un producto sin borrarlo al primer clic.
    pub fn request_remove(&mut self, index: usize) {
        if index < self.rows.len() {
            self.confirm_remove = Some(index);
        }
    }

    pub fn cancel_remove(&mut self) {
        self.confirm_remove = None;
    }

    /// Confirma la eliminación pendiente, actualiza la selección y guarda la lista.
    pub fn confirm_remove_row(&mut self) -> bool {
        let Some(index) = self.confirm_remove.take() else {
            return false;
        };
        if index >= self.rows.len() {
            return false;
        }
        self.remove_row(index);
        self.persist_rows_best_effort("Producto quitado de la lista.");
        true
    }

    fn row_to_item(row: &ProductRow, prefix: Option<usize>) -> Result<LabelItem> {
        let tag = |msg: &str| match prefix {
            Some(position) => Error::new(format!("Producto {position}: {msg}")),
            None => Error::new(msg.to_string()),
        };
        let price_cents = if row.price.trim().is_empty() {
            0
        } else {
            parse_price_cents(&row.price).map_err(|error| tag(error.message()))?
        };
        let product = Product::new(row.name.trim(), row.code.trim(), price_cents);
        product.validate().map_err(|error| tag(error.message()))?;
        if !(1..=500).contains(&row.copies) {
            return Err(tag("Copias: usa un entero de 1 a 500."));
        }
        Ok(LabelItem {
            product,
            copies: row.copies,
        })
    }

    /// Valida el formulario de alta rápida, agrega el producto al principio,
    /// lo selecciona, genera su vista previa y guarda la lista.
    pub fn add_draft(&mut self) -> bool {
        let item = match Self::row_to_item(&self.draft, None) {
            Ok(item) => item,
            Err(error) => {
                self.set_error(error.message().to_string());
                return false;
            }
        };
        if self.rows.len() >= 200 {
            self.set_error("Límite alcanzado: máximo 200 productos en la lista.");
            return false;
        }
        let current_total: u64 = self.rows.iter().map(|row| u64::from(row.copies)).sum();
        if current_total + u64::from(item.copies) > 500 {
            self.set_error("Límite alcanzado: máximo 500 etiquetas en total por lote.");
            return false;
        }
        let product_name = item.product.name.clone();
        self.rows.insert(0, ProductRow::from_item(item));
        self.selected_row = Some(0);
        self.search.clear();
        self.show_new_form = false;
        self.confirm_remove = None;
        self.confirm_print_all = false;
        self.code_unlocked_row = None;
        self.draft = ProductRow::empty_draft(self.config.copies.max(1));

        let saved_ok = match self.items() {
            Ok(items) => match store::save_items(&self.products_path, &items) {
                Ok(()) => {
                    self.products_dirty = false;
                    true
                }
                Err(error) => {
                    self.products_dirty = true;
                    self.set_error(error.message().to_string());
                    false
                }
            },
            Err(_) => {
                self.products_dirty = true;
                true
            }
        };
        if !saved_ok {
            return true;
        }
        self.render_preview_for(0);
        if !self.status.is_error {
            self.set_ok(format!(
                "Producto «{product_name}» agregado y guardado; vista previa lista."
            ));
        }
        true
    }

    pub fn select_row(&mut self, index: usize) {
        if index < self.rows.len() {
            if self.selected_row != Some(index) {
                self.code_unlocked_row = None;
            }
            self.selected_row = Some(index);
            if self.confirm_remove != Some(index) {
                self.confirm_remove = None;
            }
            self.render_preview_for(index);
        }
    }

    pub fn is_code_unlocked(&self, index: usize) -> bool {
        self.code_unlocked_row == Some(index)
    }

    pub fn unlock_code(&mut self, index: usize) {
        if index < self.rows.len() {
            self.code_unlocked_row = Some(index);
        }
    }

    pub fn lock_code(&mut self) {
        self.code_unlocked_row = None;
    }

    pub fn duplicate_code_owner(&self, code: &str, exclude_index: Option<usize>) -> Option<&str> {
        let trimmed = code.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.rows
            .iter()
            .enumerate()
            .find(|(index, row)| Some(*index) != exclude_index && row.code.trim() == trimmed)
            .map(|(_, row)| {
                let name = row.name.trim();
                if name.is_empty() {
                    "otro producto"
                } else {
                    name
                }
            })
    }

    /// Capacidad máxima de dígitos CODE128 que caben a lo ancho de la etiqueta.
    fn code128_digit_capacity(config: &LabelConfig) -> Option<usize> {
        let geometry = crate::layout::label_geometry(config);
        let module_dots = geometry.module_dots.max(1);
        let max_modules = geometry.usable_width / module_dots;
        // CODE128: silencio inicial(10) + inicio(11) + N datos(11·N) + checksum(11)
        // + fin(13) + silencio final(10) = 55 + 11·N módulos.
        let digits = (max_modules - 55) / 11;
        (digits >= 1).then(|| (digits as usize).min(13))
    }

    /// Genera un código interno único que quepa en la simbología y el tamaño actuales.
    fn generate_internal_code(&self, existing: &[String]) -> Result<String> {
        let codes = || existing.iter().map(String::as_str);
        if self.config.barcode == BarcodeType::Ean13 {
            return crate::barcode::generate_unique_internal_ean13(codes());
        }
        let Some(max_digits) = Self::code128_digit_capacity(&self.config) else {
            return Err(Error::new(
                "La etiqueta actual es demasiado angosta para un código CODE128; amplía el ancho o reduce el margen.",
            ));
        };
        for _ in 0..64 {
            let base = crate::barcode::generate_unique_internal_ean13(codes())?;
            let candidate: String = base.chars().take(max_digits).collect();
            if !existing.iter().any(|code| code.trim() == candidate) {
                return Ok(candidate);
            }
        }
        Err(Error::new(
            "No se pudo generar un código único; intenta de nuevo.",
        ))
    }

    /// Genera un código interno único en el formulario de alta, solo si está vacío.
    /// Usa EAN-13 interno (13 dígitos) en simbología EAN-13 y CODE128 compatible con
    /// el ancho de la etiqueta en la simbología CODE128.
    pub fn generate_draft_code(&mut self) -> bool {
        if !self.draft.code.trim().is_empty() {
            self.set_error(
                "El producto ya tiene un código. Bórralo primero si quieres generar uno nuevo.",
            );
            return false;
        }
        let existing: Vec<String> = self.rows.iter().map(|row| row.code.clone()).collect();
        match self.generate_internal_code(&existing) {
            Ok(code) => {
                self.draft.code = code;
                self.set_ok("Código interno generado; revisa los datos y agrega el producto.");
                true
            }
            Err(error) => {
                self.set_error(error.message().to_string());
                false
            }
        }
    }

    /// Genera un código interno único para el producto seleccionado, solo si
    /// está desbloqueado y su código está vacío.
    pub fn generate_selected_code(&mut self) -> bool {
        let Some(index) = self.selected_row.filter(|&i| i < self.rows.len()) else {
            self.set_error("Selecciona un producto primero.");
            return false;
        };
        if !self.is_code_unlocked(index) {
            self.set_error("Desbloquea el código antes de modificarlo o generar uno nuevo.");
            return false;
        }
        if !self.rows[index].code.trim().is_empty() {
            self.set_error("Borra el código actual antes de generar uno nuevo.");
            return false;
        }
        let existing: Vec<String> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(_, row)| row.code.clone())
            .collect();
        match self.generate_internal_code(&existing) {
            Ok(code) => {
                self.rows[index].code = code;
                self.products_dirty = true;
                self.confirm_print_all = false;
                self.refresh_live_preview();
                self.set_ok("Código interno generado; guarda los cambios para fijarlo.");
                true
            }
            Err(error) => {
                self.set_error(error.message().to_string());
                false
            }
        }
    }

    pub fn filtered_row_indices(&self) -> Vec<usize> {
        let needle = self.search.trim().to_lowercase();
        if needle.is_empty() {
            return (0..self.rows.len()).collect();
        }
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                row.name.to_lowercase().contains(&needle)
                    || row.code.to_lowercase().contains(&needle)
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn persist_rows_best_effort(&mut self, ok_message: &str) {
        match self.items() {
            Ok(items) => match store::save_items(&self.products_path, &items) {
                Ok(()) => {
                    self.products_dirty = false;
                    self.set_ok(ok_message);
                }
                Err(error) => {
                    self.products_dirty = true;
                    self.set_error(error.message().to_string());
                }
            },
            Err(_) if self.rows.is_empty() => match store::save_items(&self.products_path, &[]) {
                Ok(()) => {
                    self.products_dirty = false;
                    self.set_ok(ok_message);
                }
                Err(error) => {
                    self.products_dirty = true;
                    self.set_error(error.message().to_string());
                }
            },
            Err(_) => {
                self.products_dirty = true;
                self.set_ok(ok_message);
            }
        }
    }

    /// Convierte las filas en el lote validado (precios, códigos y límites).
    pub fn items(&self) -> Result<Vec<LabelItem>> {
        let mut items = Vec::with_capacity(self.rows.len());
        for (index, row) in self.rows.iter().enumerate() {
            items.push(Self::row_to_item(row, Some(index + 1))?);
        }
        validate_batch(&items)?;
        Ok(items)
    }

    pub fn import_file(&mut self, path: &Path) {
        match import::import_file(path, self.config.copies) {
            Ok(items) => {
                let count = items.len();
                let was_empty = self.rows.is_empty();
                self.rows
                    .extend(items.into_iter().map(ProductRow::from_item));
                if was_empty && !self.rows.is_empty() {
                    self.selected_row = Some(0);
                }
                self.products_dirty = true;
                self.confirm_print_all = false;
                self.set_ok(format!(
                    "Importados {count} productos desde {}.",
                    path.display()
                ));
            }
            Err(error) => self.set_error(error.message().to_string()),
        }
    }

    /// La importación por arrastre solo se ejecuta en Configuración.
    pub fn handle_dropped_file(&mut self, path: &Path) {
        match self.view {
            AppView::Settings => self.import_file(path),
            AppView::Print => {
                self.set_error("Para importar archivos CSV o JSON, abre Configuración.");
            }
        }
    }

    pub fn import_typed_path(&mut self) {
        let raw = self.import_path.trim().to_string();
        if raw.is_empty() {
            self.set_error("Escribe la ruta de un archivo .csv o .json para importar.");
            return;
        }
        self.import_file(Path::new(&raw));
    }

    pub fn save_config(&mut self) {
        match self.config.validate() {
            Ok(()) => match store::save_config(&self.config_path, &self.config) {
                Ok(_) => {
                    self.config_dirty = false;
                    self.config_damaged = false;
                    self.set_ok(format!(
                        "Configuración guardada en {}.",
                        self.config_path.display()
                    ));
                }
                Err(error) => self.set_error(error.message().to_string()),
            },
            Err(error) => self.set_error(error.message().to_string()),
        }
    }

    pub fn save_products(&mut self) {
        match self.items() {
            Ok(items) => match store::save_items(&self.products_path, &items) {
                Ok(()) => {
                    self.products_dirty = false;
                    self.code_unlocked_row = None;
                    self.set_ok(format!(
                        "Lista de {} productos guardada en {}.",
                        items.len(),
                        self.products_path.display()
                    ));
                }
                Err(error) => self.set_error(error.message().to_string()),
            },
            Err(error) => self.set_error(error.message().to_string()),
        }
    }

    /// Valida configuración y productos y rasteriza el lote completo.
    pub fn render_batch(&self) -> Result<(Vec<LabelItem>, Vec<RenderedLabel>)> {
        let items = self.items()?;
        self.config.validate()?;
        let font = TextFont::load(self.config.font_path.as_deref())?;
        let rendered = render_batch(&font, &items, &self.config)?;
        Ok((items, rendered))
    }

    fn render_single(&self, index: usize) -> Result<(LabelItem, RenderedLabel)> {
        let row = self
            .rows
            .get(index)
            .ok_or_else(|| Error::new("Selecciona un producto para imprimir."))?;
        let item = Self::row_to_item(row, Some(index + 1))?;
        self.config.validate()?;
        let font = TextFont::load(self.config.font_path.as_deref())?;
        let bitmap = render_label(&font, &item.product, &self.config)?;
        Ok((
            item.clone(),
            RenderedLabel {
                bitmap,
                copies: item.copies,
            },
        ))
    }

    /// Genera la vista previa de un producto específico sin imprimir nada.
    pub fn render_preview_for(&mut self, index: usize) {
        match self.render_single(index) {
            Ok((item, rendered)) => {
                self.preview = Some(rendered.bitmap);
                self.preview_generation += 1;
                self.live_preview_error = None;
                self.set_ok(format!(
                    "Vista previa de «{}» ({} × {} puntos) lista.",
                    item.product.name,
                    self.preview.as_ref().unwrap().width(),
                    self.preview.as_ref().unwrap().height()
                ));
            }
            Err(error) => self.set_error(error.message().to_string()),
        }
    }

    fn render_initial_preview_silent(&mut self) {
        if let Some(index) = self.selected_row.filter(|&i| i < self.rows.len())
            && let Ok((_, rendered)) = self.render_single(index)
        {
            self.preview = Some(rendered.bitmap);
            self.preview_generation += 1;
            self.live_preview_error = None;
        }
    }

    /// Re-renderiza en vivo el producto seleccionado al editar producto o configuración,
    /// conservando la última vista previa válida si algún campo está incompleto mientras se escribe.
    pub fn refresh_live_preview(&mut self) {
        let Some(index) = self.selected_row.filter(|&i| i < self.rows.len()) else {
            self.live_preview_error = None;
            return;
        };
        match self.render_single(index) {
            Ok((_, rendered)) => {
                self.preview = Some(rendered.bitmap);
                self.preview_generation += 1;
                self.live_preview_error = None;
            }
            Err(error) => {
                self.live_preview_error = Some(error.message().to_string());
            }
        }
    }

    /// Genera la imagen de la etiqueta seleccionada (o de la primera si no hay selección).
    pub fn render_preview(&mut self) {
        if let Some(index) = self.selected_row.filter(|&i| i < self.rows.len()) {
            self.render_preview_for(index);
            return;
        }
        match self.render_batch() {
            Ok((_, rendered)) => match rendered.first() {
                Some(first) => {
                    self.preview = Some(first.bitmap.clone());
                    self.preview_generation += 1;
                    self.live_preview_error = None;
                    self.set_ok(format!(
                        "Vista previa de {} × {} puntos lista; revísala antes de imprimir.",
                        first.bitmap.width(),
                        first.bitmap.height()
                    ));
                }
                None => self.set_error("Agrega al menos un producto para etiquetar."),
            },
            Err(error) => self.set_error(error.message().to_string()),
        }
    }

    /// Envía únicamente las etiquetas del producto seleccionado a la impresora.
    pub fn print_selected(&mut self) {
        let Some(index) = self.selected_row.filter(|&i| i < self.rows.len()) else {
            self.set_error("Selecciona o agrega un producto para imprimir.");
            return;
        };
        let (item, rendered) = match self.render_single(index) {
            Ok(single) => single,
            Err(error) => {
                self.set_error(error.message().to_string());
                return;
            }
        };
        let copies = rendered.copies;
        match output::print_labels(&self.config, &[rendered]) {
            Ok(()) => {
                self.confirm_print_all = false;
                let mode = match self.config.printer.mode {
                    PrinterMode::Driver => "driver",
                    PrinterMode::Tspl => "tspl",
                };
                self.set_ok(format!(
                    "Enviadas {copies} etiquetas de «{}» a {} (modo {mode}).",
                    item.product.name,
                    self.config.printer.target.trim()
                ));
            }
            Err(error) => self.set_error(error.message().to_string()),
        }
    }

    /// Envía el lote completo a la impresora configurada.
    pub fn print(&mut self) {
        let (items, rendered) = match self.render_batch() {
            Ok(batch) => batch,
            Err(error) => {
                self.set_error(error.message().to_string());
                return;
            }
        };
        match output::print_labels(&self.config, &rendered) {
            Ok(()) => {
                self.confirm_print_all = false;
                let total: u32 = rendered.iter().map(|label| label.copies).sum();
                let mode = match self.config.printer.mode {
                    PrinterMode::Driver => "driver",
                    PrinterMode::Tspl => "tspl",
                };
                self.set_ok(format!(
                    "Enviadas {total} etiquetas de {} productos a {} (modo {mode}).",
                    items.len(),
                    self.config.printer.target.trim()
                ));
            }
            Err(error) => self.set_error(error.message().to_string()),
        }
    }
}

/// Convierte el mapa de bits monocromo (1 = tinta) a imagen RGBA para egui.
pub fn bitmap_color_image(bitmap: &Bitmap) -> ColorImage {
    let width = bitmap.width() as usize;
    let height = bitmap.height() as usize;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..bitmap.height() {
        for x in 0..bitmap.width() {
            let value = if bitmap.is_ink(x, y) { 0 } else { 255 };
            rgba.extend_from_slice(&[value, value, value, 255]);
        }
    }
    ColorImage::from_rgba_unmultiplied([width, height], &rgba)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayoutMode {
    Wide,
    Medium,
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum CompactTab {
    Catalog,
    #[default]
    Detail,
    Preview,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PanelWidths {
    left_default: f32,
    left_min: f32,
    left_max: f32,
    right_default: f32,
    right_min: f32,
    right_max: f32,
}

fn viewport_layout_mode(width: f32) -> LayoutMode {
    if width >= 1060.0 {
        LayoutMode::Wide
    } else if width >= 760.0 {
        LayoutMode::Medium
    } else {
        LayoutMode::Compact
    }
}

fn panel_widths(width: f32) -> PanelWidths {
    let left_default = (width * 0.225).clamp(250.0, SIDEBAR_DEFAULT_WIDTH);
    let left_max = (width * 0.30).clamp(280.0, 380.0);
    let right_default = (width * 0.295).clamp(310.0, DOCK_DEFAULT_WIDTH);
    let right_max = (width * 0.36).clamp(330.0, 440.0);
    PanelWidths {
        left_default,
        left_min: 230.0,
        left_max,
        right_default,
        right_min: 280.0,
        right_max,
    }
}

fn form_columns_for_width(available_width: f32, desired_max: usize) -> usize {
    if desired_max >= 3 && available_width >= 520.0 {
        3
    } else if desired_max >= 2 && available_width >= 400.0 {
        2
    } else {
        1
    }
}

fn preview_image_size(bitmap_px: [f32; 2], available: [f32; 2]) -> [f32; 2] {
    let bw = bitmap_px[0].max(1.0);
    let bh = bitmap_px[1].max(1.0);
    let max_w = available[0].clamp(140.0, 380.0);
    let max_h = available[1].clamp(120.0, 360.0);
    let scale = (max_w / bw).min(max_h / bh).min(1.6);
    [bw * scale, bh * scale]
}

const TOAST_OK_SECS: f64 = 4.5;
const TOAST_ERR_SECS: f64 = 8.0;

#[derive(Clone, Debug)]
struct ToastState {
    message: String,
    is_error: bool,
    elapsed: f64,
    last_tick: Option<f64>,
    hovered: bool,
}

struct LabelApp {
    state: AppState,
    texture: Option<(u64, TextureHandle)>,
    logo_textures: Option<logo::LogoTextures>,
    focus_new_name: bool,
    medium_preview_tab: bool,
    compact_tab: CompactTab,
    toast: Option<ToastState>,
    last_status_seq: u64,
    last_status_message: String,
    last_status_is_error: bool,
    #[cfg(test)]
    last_toast_rect: Option<egui::Rect>,
}

fn banner_frame(fill: egui::Color32, border: egui::Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
        .inner_margin(egui::Margin::symmetric(14, 10))
}

fn styled_text_edit<'a>(text: &'a mut String, hint: &str) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text)
        .hint_text(hint)
        .margin(egui::Margin::symmetric(11, 8))
}

fn input_field(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    ui.scope(|ui| {
        let widgets = &mut ui.style_mut().visuals.widgets;
        for widget in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            widget.corner_radius = egui::CornerRadius::same(RADIUS_CARD);
        }
        ui.style_mut().visuals.selection.stroke = egui::Stroke::new(1.5, ACCENT);
        ui.add(styled_text_edit(text, hint).desired_width(width))
    })
    .inner
}

fn prefixed_input(
    ui: &mut egui::Ui,
    prefix: &str,
    text: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    let prefix = format!("{prefix}  ");
    ui.scope(|ui| {
        let widgets = &mut ui.style_mut().visuals.widgets;
        for widget in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            widget.corner_radius = egui::CornerRadius::same(RADIUS_CARD);
        }
        ui.style_mut().visuals.selection.stroke = egui::Stroke::new(1.5, ACCENT);
        // El prefijo va dentro del átomo del TextEdit para compartir el mismo
        // centro vertical que el texto editable y el resto de inputs.
        ui.add(
            egui::TextEdit::singleline(text)
                .prefix(egui::RichText::new(prefix).size(14.0).color(TEXT_SUBTLE))
                .hint_text(hint)
                .margin(egui::Margin::symmetric(11, 8))
                .desired_width(width),
        )
    })
    .inner
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .size(12.5)
            .color(TEXT_SECONDARY)
            .strong(),
    );
}

fn section_divider(ui: &mut egui::Ui) {
    let avail = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(avail, 1.0), egui::Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        egui::Stroke::new(1.0, BORDER),
    );
}

fn paint_right_border(ui: &egui::Ui) {
    let rect = ui.min_rect();
    ui.painter().line_segment(
        [
            egui::pos2(rect.right(), rect.top()),
            egui::pos2(rect.right(), rect.bottom()),
        ],
        egui::Stroke::new(1.0, BORDER),
    );
}

fn paint_left_border(ui: &egui::Ui) {
    let rect = ui.min_rect();
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.top()),
            egui::pos2(rect.left(), rect.bottom()),
        ],
        egui::Stroke::new(1.0, BORDER),
    );
}

fn paint_top_border(ui: &egui::Ui) {
    let rect = ui.min_rect();
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.top()),
            egui::pos2(rect.right(), rect.top()),
        ],
        egui::Stroke::new(1.0, BORDER),
    );
}

fn measure_button_width(ui: &egui::Ui, text: &str, bold: bool, min_w: f32) -> f32 {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_w = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_id, TEXT_PRIMARY)
        .size()
        .x;
    let pad = ui.spacing().button_padding.x * 2.0;
    let extra = if bold { 8.0 } else { 2.0 };
    (text_w + pad + extra).max(min_w)
}

fn responsive_row_or_stack(
    ui: &mut egui::Ui,
    min_left_width: f32,
    right_reserve: f32,
    right_align: egui::Align,
    add_left: impl FnOnce(&mut egui::Ui),
    add_right: impl FnOnce(&mut egui::Ui),
) {
    let avail = ui.available_width();
    let spacing = ui.spacing().item_spacing.x;
    let left_w = avail - right_reserve - spacing;
    if left_w >= min_left_width {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_max_width(left_w);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    add_left(ui);
                },
            );
            ui.with_layout(egui::Layout::right_to_left(right_align), |ui| {
                add_right(ui);
            });
        });
    } else {
        ui.vertical(|ui| {
            ui.set_width(avail);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            add_left(ui);
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                add_right(ui);
            });
        });
    }
}

fn centered_workspace(
    ui: &mut egui::Ui,
    compact: bool,
    add_contents: impl FnOnce(&mut egui::Ui, f32),
) {
    let outer_pad = if compact {
        14.0
    } else {
        f32::from(CONTENT_PADDING)
    };
    let top_pad = if compact {
        14.0
    } else {
        f32::from(CONTENT_PADDING)
    };
    let bottom_pad = if compact {
        18.0
    } else {
        f32::from(CONTENT_PADDING)
    };
    let avail_w = ui.available_width();
    let content_w = (avail_w - outer_pad * 2.0).clamp(160.0, 680.0);
    let left_pad = ((avail_w - content_w) * 0.5).max(0.0);

    ui.add_space(top_pad);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(left_pad);
        ui.allocate_ui_with_layout(
            egui::vec2(content_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                add_contents(ui, content_w);
            },
        );
    });
    ui.add_space(bottom_pad);
}

fn primary_button<'a>(text: impl Into<String>) -> egui::Button<'a> {
    egui::Button::new(
        egui::RichText::new(text.into())
            .strong()
            .color(egui::Color32::WHITE),
    )
    .fill(ACCENT)
    .stroke(egui::Stroke::NONE)
    .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON))
}

fn add_primary_button(
    ui: &mut egui::Ui,
    enabled: bool,
    text: impl Into<String>,
    min_size: egui::Vec2,
    wrap: bool,
) -> egui::Response {
    let label = text.into();
    ui.scope(|ui| {
        let widgets = &mut ui.style_mut().visuals.widgets;
        if enabled {
            widgets.inactive.weak_bg_fill = ACCENT;
            widgets.inactive.bg_fill = ACCENT;
            widgets.inactive.bg_stroke = egui::Stroke::NONE;
            widgets.inactive.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

            widgets.hovered.weak_bg_fill = ACCENT_HOVER;
            widgets.hovered.bg_fill = ACCENT_HOVER;
            widgets.hovered.bg_stroke = egui::Stroke::NONE;
            widgets.hovered.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);

            widgets.active.weak_bg_fill = ACCENT_ACTIVE;
            widgets.active.bg_fill = ACCENT_ACTIVE;
            widgets.active.bg_stroke = egui::Stroke::NONE;
            widgets.active.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
        } else {
            widgets.inactive.weak_bg_fill = DISABLED_BG;
            widgets.inactive.bg_fill = DISABLED_BG;
            widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER);
            widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_SUBTLE);
        }
        let mut btn = primary_button(label).min_size(min_size);
        if wrap {
            btn = btn.wrap();
        }
        ui.add_enabled(enabled, btn)
    })
    .inner
}

fn secondary_button<'a>(text: impl Into<String>) -> egui::Button<'a> {
    egui::Button::new(egui::RichText::new(text.into()).color(TEXT_PRIMARY))
        .fill(INPUT_BG)
        .stroke(egui::Stroke::new(1.0, INPUT_BORDER))
        .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON))
}

/// Acción destructiva de baja relevancia: sin borde ni fondo.
fn ghost_button<'a>(text: impl Into<String>) -> egui::Button<'a> {
    egui::Button::new(egui::RichText::new(text.into()).color(TEXT_SECONDARY))
        .fill(egui::Color32::TRANSPARENT)
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON))
}

/// Guardar cambios: fondo negro y letra blanca.
fn dark_button<'a>(text: impl Into<String>) -> egui::Button<'a> {
    egui::Button::new(
        egui::RichText::new(text.into())
            .strong()
            .color(egui::Color32::WHITE),
    )
    .fill(TEXT_PRIMARY)
    .stroke(egui::Stroke::NONE)
    .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON))
}

fn accent_tinted_button<'a>(text: impl Into<String>) -> egui::Button<'a> {
    egui::Button::new(egui::RichText::new(text.into()).strong().color(ACCENT))
        .fill(ACCENT_TINT)
        .stroke(egui::Stroke::new(1.0, ACCENT_BORDER))
        .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON))
}

fn danger_soft_button<'a>(text: impl Into<String>) -> egui::Button<'a> {
    egui::Button::new(egui::RichText::new(text.into()).strong().color(ERR_TEXT))
        .fill(ERR_BG)
        .stroke(egui::Stroke::new(1.0, ERR_BORDER))
        .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON))
}

fn pill(
    ui: &mut egui::Ui,
    text: &str,
    fill: egui::Color32,
    border: egui::Color32,
    text_color: egui::Color32,
) {
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(egui::CornerRadius::same(RADIUS_PILL))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(11.5)
                    .color(text_color)
                    .strong(),
            );
        });
}

fn format_row_price(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "$0.00".to_string();
    }
    match parse_price_cents(trimmed) {
        Ok(cents) => format_money(cents),
        Err(_) => format!("${trimmed}"),
    }
}

fn padlock_button(ui: &mut egui::Ui, locked: bool, size: egui::Vec2) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let active = response.is_pointer_button_down_on();
        let fill = if locked {
            if active {
                SEGMENT_BG
            } else if hovered {
                DISABLED_BG
            } else {
                INPUT_BG
            }
        } else {
            ACCENT_TINT
        };
        let stroke = if !locked {
            egui::Stroke::new(1.0, ACCENT_BORDER)
        } else if hovered || active {
            egui::Stroke::new(1.0, INPUT_BORDER_HOVER)
        } else {
            egui::Stroke::new(1.0, INPUT_BORDER)
        };
        let icon_color = if !locked {
            ACCENT
        } else if hovered || active {
            TEXT_PRIMARY
        } else {
            TEXT_SECONDARY
        };

        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            egui::CornerRadius::same(RADIUS_CARD),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );

        let c = rect.center();
        let body_rect =
            egui::Rect::from_center_size(egui::pos2(c.x, c.y + 3.0), egui::vec2(12.0, 8.5));
        painter.rect_filled(body_rect, 2.0, icon_color);
        painter.circle_filled(egui::pos2(c.x, c.y + 2.8), 1.3, fill);

        let radius = 3.5;
        let arc_y = if locked { c.y - 4.0 } else { c.y - 5.3 };
        let mut shackle = Vec::with_capacity(11);
        shackle.push(egui::pos2(c.x - radius, c.y - 1.2));
        for step in 0..=8 {
            let angle = std::f32::consts::PI + (step as f32 / 8.0) * std::f32::consts::PI;
            shackle.push(egui::pos2(
                c.x + radius * angle.cos(),
                arc_y + radius * angle.sin(),
            ));
        }
        shackle.push(egui::pos2(
            c.x + radius,
            if locked { c.y - 1.2 } else { c.y - 3.9 },
        ));
        painter.add(egui::Shape::line(
            shackle,
            egui::Stroke::new(1.7, icon_color),
        ));
    }

    let tip = if locked {
        "Desbloquear código de barras para editar"
    } else {
        "Bloquear código de barras"
    };
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
}

fn paint_chevron(
    painter: &egui::Painter,
    center: egui::Pos2,
    expanded: bool,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.6, color);
    if expanded {
        painter.line_segment(
            [
                egui::pos2(center.x - 4.5, center.y - 2.0),
                egui::pos2(center.x, center.y + 2.5),
            ],
            stroke,
        );
        painter.line_segment(
            [
                egui::pos2(center.x, center.y + 2.5),
                egui::pos2(center.x + 4.5, center.y - 2.0),
            ],
            stroke,
        );
    } else {
        painter.line_segment(
            [
                egui::pos2(center.x - 2.0, center.y - 4.5),
                egui::pos2(center.x + 2.5, center.y),
            ],
            stroke,
        );
        painter.line_segment(
            [
                egui::pos2(center.x + 2.5, center.y),
                egui::pos2(center.x - 2.0, center.y + 4.5),
            ],
            stroke,
        );
    }
}

fn copies_stepper_with_pills(ui: &mut egui::Ui, copies: &mut u32) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        let minus = egui::Button::new(egui::RichText::new("−").size(14.0).color(TEXT_PRIMARY))
            .fill(INPUT_BG)
            .stroke(egui::Stroke::new(1.0, INPUT_BORDER))
            .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON))
            .min_size(egui::vec2(32.0, 32.0));
        if ui.add_enabled(*copies > 1, minus).clicked() {
            *copies = copies.saturating_sub(1).max(1);
            changed = true;
        }

        if ui
            .add_sized(
                egui::vec2(56.0, 32.0),
                egui::DragValue::new(copies).speed(1.0).range(1..=500),
            )
            .changed()
        {
            changed = true;
        }

        let plus = egui::Button::new(egui::RichText::new("+").size(14.0).color(TEXT_PRIMARY))
            .fill(INPUT_BG)
            .stroke(egui::Stroke::new(1.0, INPUT_BORDER))
            .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON))
            .min_size(egui::vec2(32.0, 32.0));
        if ui.add_enabled(*copies < 500, plus).clicked() {
            *copies = (*copies + 1).min(500);
            changed = true;
        }

        ui.add_space(4.0);
        for quick in [1_u32, 2, 5, 10] {
            let active = *copies == quick;
            let quick_btn = egui::Button::new(
                egui::RichText::new(format!("{quick}"))
                    .size(12.5)
                    .color(if active { ACCENT } else { TEXT_SECONDARY })
                    .strong(),
            )
            .fill(if active { ACCENT_TINT } else { INPUT_BG })
            .stroke(egui::Stroke::new(
                1.0,
                if active { ACCENT_BORDER } else { INPUT_BORDER },
            ))
            .corner_radius(egui::CornerRadius::same(RADIUS_PILL))
            .min_size(egui::vec2(32.0, 28.0));
            if ui.add(quick_btn).clicked() && *copies != quick {
                *copies = quick;
                changed = true;
            }
        }
    });
    changed
}

impl LabelApp {
    fn new(mut state: AppState) -> Self {
        if !state.status.is_error {
            state.render_initial_preview_silent();
        }
        Self {
            state,
            texture: None,
            logo_textures: None,
            focus_new_name: false,
            medium_preview_tab: false,
            compact_tab: CompactTab::Detail,
            toast: None,
            last_status_seq: 0,
            last_status_message: String::new(),
            last_status_is_error: false,
            #[cfg(test)]
            last_toast_rect: None,
        }
    }

    fn refresh_texture(&mut self, ctx: &egui::Context) {
        let Some(bitmap) = self.state.preview.as_ref() else {
            self.texture = None;
            return;
        };
        let generation = self.state.preview_generation;
        if self.texture.as_ref().map(|(current, _)| *current) == Some(generation) {
            return;
        }
        let image = bitmap_color_image(bitmap);
        // Filtro lineal solo para mostrar en pantalla: el bitmap 1 bit real se
        // conserva intacto para imprimir, y al reducirse a ~0.8× evita el
        // aliasing que hacía ver la vista previa pixelada o rota.
        let handle = ctx.load_texture("vista-previa", image, TextureOptions::LINEAR);
        self.texture = Some((generation, handle));
    }

    fn sync_toast(&mut self) {
        if self.state.status_seq != self.last_status_seq
            || self.state.status.message != self.last_status_message
            || self.state.status.is_error != self.last_status_is_error
        {
            self.last_status_seq = self.state.status_seq;
            self.last_status_message = self.state.status.message.clone();
            self.last_status_is_error = self.state.status.is_error;
            if self.state.status.message.trim().is_empty() {
                self.toast = None;
            } else {
                self.toast = Some(ToastState {
                    message: self.state.status.message.clone(),
                    is_error: self.state.status.is_error,
                    elapsed: 0.0,
                    last_tick: None,
                    hovered: false,
                });
            }
        }
    }

    fn render_toast(&mut self, ui: &mut egui::Ui, viewport_w: f32, below: Option<egui::Rect>) {
        #[cfg(test)]
        {
            self.last_toast_rect = None;
        }
        self.sync_toast();
        let Some(toast) = self.toast.as_mut() else {
            return;
        };

        let now = ui.ctx().input(|input| input.time);
        let dt = toast
            .last_tick
            .map(|prev| (now - prev).max(0.0))
            .unwrap_or(0.0);
        toast.last_tick = Some(now);
        if !toast.hovered {
            toast.elapsed += dt;
        }

        let duration = if toast.is_error {
            TOAST_ERR_SECS
        } else {
            TOAST_OK_SECS
        };
        let remaining = duration - toast.elapsed;
        if remaining <= 0.0 {
            self.toast = None;
            return;
        }

        if !toast.hovered {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(remaining.max(0.05)));
        }

        let message = toast.message.clone();
        let is_error = toast.is_error;
        let (fill, border, dot_color, text_color) = if is_error {
            (ERR_BG, ERR_BORDER, ERR_DOT, ERR_TEXT)
        } else {
            (OK_BG, OK_BORDER, OK_DOT, OK_TEXT)
        };

        let max_w = (viewport_w - 32.0).clamp(180.0, 380.0);
        let text_max_w = (max_w - 84.0).max(80.0);
        let mut dismissed = false;

        // En la esquina superior derecha, a la altura de la barra superior;
        // se apila debajo del indicador de cambios sin guardar si está visible.
        let mut top_offset: f32 = 10.0;
        if let Some(rect) = below {
            top_offset = top_offset.max(rect.bottom() + 8.0);
        }
        let area_resp = egui::Area::new(ui.make_persistent_id("status_toast"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, top_offset))
            .interactable(true)
            .show(ui.ctx(), |ui| {
                let frame = egui::Frame::new()
                    .fill(fill)
                    .stroke(egui::Stroke::new(1.0, border))
                    .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
                    .inner_margin(egui::Margin::symmetric(14, 11))
                    .shadow(egui::Shadow {
                        offset: [0, 4],
                        blur: 14,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(24),
                    });
                frame.show(ui, |ui| {
                    ui.set_max_width(max_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 4.0, dot_color);

                        ui.scope(|ui| {
                            ui.set_max_width(text_max_w);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&message).size(12.5).color(text_color),
                                )
                                .wrap(),
                            );
                        });

                        let close_btn = egui::Button::new(
                            egui::RichText::new("×").size(14.0).color(text_color),
                        )
                        .fill(egui::Color32::TRANSPARENT)
                        .stroke(egui::Stroke::NONE)
                        .min_size(egui::vec2(22.0, 22.0))
                        .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON));
                        if ui
                            .add(close_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Cerrar aviso")
                            .clicked()
                        {
                            dismissed = true;
                        }
                    });
                });
            });

        let rect = area_resp.response.rect;
        #[cfg(test)]
        {
            self.last_toast_rect = Some(rect);
        }
        let hovered = area_resp.response.hovered()
            || ui.ctx().input(|input| {
                input
                    .pointer
                    .hover_pos()
                    .is_some_and(|pos| rect.contains(pos))
            });

        if dismissed {
            self.toast = None;
            ui.ctx().request_repaint();
        } else if let Some(toast) = self.toast.as_mut() {
            toast.hovered = hovered;
        }
    }

    fn brand_header(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let textures = self
            .logo_textures
            .get_or_insert_with(|| logo::LogoTextures::load(&ctx));
        let isotipo_id = textures.isotipo.id();
        let wordmark_id = textures.wordmark.id();
        let iso_size = egui::vec2(30.0, 30.0);
        let wordmark_h = 19.0;
        let wordmark_w =
            wordmark_h * (logo::WORDMARK_SIZE[0] as f32 / logo::WORDMARK_SIZE[1] as f32);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                egui::vec2(30.0, 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Image::new(egui::load::SizedTexture::new(isotipo_id, iso_size))
                            .fit_to_exact_size(iso_size),
                    );
                },
            );
            ui.add_space(9.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add(
                    egui::Image::new(egui::load::SizedTexture::new(
                        wordmark_id,
                        egui::vec2(wordmark_w, wordmark_h),
                    ))
                    .fit_to_exact_size(egui::vec2(wordmark_w, wordmark_h)),
                );
                ui.label(
                    egui::RichText::new("by CLA Tech")
                        .size(11.0)
                        .color(TEXT_SUBTLE),
                );
            });
        });
    }

    fn printer_status_pill(&mut self, ui: &mut egui::Ui, mode: LayoutMode, max_pill_w: f32) {
        let target = self.state.config.printer.target.trim();
        // Sin impresora no se muestra píldora en la cabecera: el aviso central
        // («Falta configurar una impresora») ya guía a Configuración.
        if target.is_empty() {
            return;
        }
        let (pill_fill, pill_stroke, dot_color, text_color, text) = (
            SURFACE_BG,
            BORDER,
            OK_DOT,
            TEXT_PRIMARY,
            format!("{target} · Lista"),
        );

        let clamped_pill_w = max_pill_w.max(120.0);
        let resp = egui::Frame::new()
            .fill(pill_fill)
            .stroke(egui::Stroke::new(1.0, pill_stroke))
            .corner_radius(egui::CornerRadius::same(RADIUS_PILL))
            .inner_margin(egui::Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.set_max_width(clamped_pill_w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let (dot_rect, _) =
                        ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 4.0, dot_color);
                    let max_text_w = (clamped_pill_w - 42.0).max(60.0);
                    ui.scope(|ui| {
                        ui.set_max_width(max_text_w);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(text).size(12.5).color(text_color),
                            )
                            .truncate(),
                        );
                    });
                });
            })
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp
            .on_hover_text("Abrir configuración de impresora")
            .clicked()
        {
            self.state.view = AppView::Settings;
            if mode == LayoutMode::Compact {
                self.compact_tab = CompactTab::Settings;
            }
            self.state.confirm_print_all = false;
        }
    }

    fn measure_segmented_width(&self, ui: &egui::Ui, labels: &[&str]) -> f32 {
        let font_id = egui::FontId::new(13.0, egui::FontFamily::Proportional);
        let buttons_w: f32 = labels
            .iter()
            .map(|label| {
                let text_w = ui
                    .painter()
                    .layout_no_wrap((*label).to_string(), font_id.clone(), TEXT_PRIMARY)
                    .size()
                    .x;
                text_w + 24.0 + 4.0
            })
            .sum();
        let gaps = (labels.len().saturating_sub(1) as f32) * 2.0;
        buttons_w + gaps + 6.0
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, mode: LayoutMode) {
        let avail_w = ui.available_width();
        if mode == LayoutMode::Compact {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                if avail_w < 360.0 {
                    self.brand_header(ui);
                    self.printer_status_pill(ui, mode, avail_w);
                } else {
                    let pill_max = (avail_w - 200.0).clamp(120.0, 260.0);
                    ui.horizontal(|ui| {
                        self.brand_header(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            self.printer_status_pill(ui, mode, pill_max);
                        });
                    });
                }

                let mut view_copy = self.state.view;
                if widgets::segmented_tabs(
                    ui,
                    &mut view_copy,
                    &[
                        (AppView::Print, "Imprimir"),
                        (AppView::Settings, "Configuración"),
                    ],
                ) {
                    self.state.view = view_copy;
                    self.state.confirm_print_all = false;
                    self.compact_tab = if view_copy == AppView::Settings {
                        CompactTab::Settings
                    } else if self.compact_tab == CompactTab::Settings {
                        CompactTab::Detail
                    } else {
                        self.compact_tab
                    };
                }

                if self.state.view == AppView::Print {
                    let mut tab = self.compact_tab;
                    if widgets::segmented_tabs(
                        ui,
                        &mut tab,
                        &[
                            (CompactTab::Catalog, "Catálogo"),
                            (CompactTab::Detail, "Producto"),
                            (CompactTab::Preview, "Vista previa"),
                            (CompactTab::Settings, "Config"),
                        ],
                    ) {
                        self.compact_tab = tab;
                        self.state.view = if tab == CompactTab::Settings {
                            AppView::Settings
                        } else {
                            AppView::Print
                        };
                        self.state.confirm_print_all = false;
                    }
                }
            });
            return;
        }

        let tabs_w = self.measure_segmented_width(ui, &["Imprimir", "Configuración"]);
        let spacing = ui.spacing().item_spacing.x;
        let side_w = ((avail_w - tabs_w - spacing * 2.0) * 0.5).max(160.0);

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(side_w, 36.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_size(egui::vec2(side_w, 36.0));
                    self.brand_header(ui);
                },
            );

            let mut view_copy = self.state.view;
            if widgets::segmented_tabs(
                ui,
                &mut view_copy,
                &[
                    (AppView::Print, "Imprimir"),
                    (AppView::Settings, "Configuración"),
                ],
            ) {
                self.state.view = view_copy;
                self.state.confirm_print_all = false;
            }

            let right_w = ui.available_width().max(120.0);
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, 36.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.set_min_size(egui::vec2(right_w, 36.0));
                    self.printer_status_pill(ui, mode, right_w.min(260.0));
                },
            );
        });
    }

    fn catalog_panel(&mut self, ui: &mut egui::Ui, mode: LayoutMode) {
        // Cabecera
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(16, 14))
            .show(ui, |ui| {
                let btn_w = measure_button_width(ui, "+ Nuevo", false, 82.0);
                responsive_row_or_stack(
                    ui,
                    110.0,
                    btn_w,
                    egui::Align::Center,
                    |ui| {
                        ui.label(
                            egui::RichText::new("Productos")
                                .font(egui::FontId::new(15.5, display_font_family()))
                                .color(TEXT_PRIMARY),
                        );
                    },
                    |ui| {
                        if ui
                            .add(secondary_button("+ Nuevo").min_size(egui::vec2(80.0, 32.0)))
                            .clicked()
                        {
                            self.state.view = AppView::Print;
                            self.state.open_new_form();
                            self.focus_new_name = true;
                            self.medium_preview_tab = false;
                            if mode == LayoutMode::Compact {
                                self.compact_tab = CompactTab::Detail;
                            }
                        }
                    },
                );
            });
        section_divider(ui);

        // Buscador
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(16, 10))
            .show(ui, |ui| {
                let spacing = ui.spacing().item_spacing.x;
                // El icono de limpiar ocupa siempre un lugar exacto de 32 px:
                // atenuado con el buscador vacío y activo al haber texto. La
                // fila mide justo el ancho disponible para que el estado del
                // texto no cambie el ancho del campo ni del sidebar.
                let clear_w = 32.0;
                let row_w = ui.available_width();
                ui.horizontal(|ui| {
                    ui.set_min_width(row_w);
                    ui.set_max_width(row_w);
                    let search_w = (row_w - clear_w - spacing).max(80.0);
                    input_field(
                        ui,
                        &mut self.state.search,
                        "Buscar producto o código...",
                        search_w,
                    );
                    let has_query = !self.state.search.is_empty();
                    let (slot, _) =
                        ui.allocate_exact_size(egui::vec2(clear_w, 32.0), egui::Sense::hover());
                    let resp = ui.interact(
                        slot,
                        ui.make_persistent_id("search_clear_icon"),
                        if has_query {
                            egui::Sense::click()
                        } else {
                            egui::Sense::hover()
                        },
                    );
                    let painter = ui.painter();
                    if has_query {
                        painter.rect_filled(
                            slot,
                            egui::CornerRadius::same(RADIUS_BUTTON),
                            if resp.hovered() { SIDEBAR_BG } else { INPUT_BG },
                        );
                        painter.rect_stroke(
                            slot,
                            egui::CornerRadius::same(RADIUS_BUTTON),
                            egui::Stroke::new(1.0, INPUT_BORDER),
                            egui::StrokeKind::Inside,
                        );
                    }
                    painter.text(
                        slot.center(),
                        egui::Align2::CENTER_CENTER,
                        "×",
                        egui::FontId::proportional(16.0),
                        if has_query {
                            TEXT_SECONDARY
                        } else {
                            INPUT_BORDER
                        },
                    );
                    if has_query {
                        let resp = resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Limpiar búsqueda");
                        if resp.clicked() {
                            self.state.search.clear();
                        }
                    }
                });
            });
        section_divider(ui);

        let indices = self.state.filtered_row_indices();

        // Pie fijo inferior
        egui::Panel::bottom("catalogo_footer")
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR_BG)
                    .inner_margin(egui::Margin::symmetric(16, 12)),
            )
            .show(ui, |ui| {
                let count = self.state.rows.len();
                ui.label(
                    egui::RichText::new(if count == 1 {
                        "1 producto".to_string()
                    } else {
                        format!("{count} productos")
                    })
                    .size(12.0)
                    .color(TEXT_SUBTLE),
                );
            });

        // Lista desplazable de productos
        let mut select_index: Option<usize> = None;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(SIDEBAR_BG)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                if self.state.rows.is_empty() {
                                    ui.add_space(16.0);
                                    egui::Frame::new()
                                        .fill(SURFACE_BG)
                                        .stroke(egui::Stroke::new(1.0, BORDER))
                                        .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
                                        .inner_margin(egui::Margin::same(16))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    egui::RichText::new("Sin productos")
                                                        .strong()
                                                        .size(13.5)
                                                        .color(TEXT_PRIMARY),
                                                );
                                                ui.add_space(4.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(
                                                            "Agrega el primero para generar su etiqueta.",
                                                        )
                                                        .size(12.0)
                                                        .color(TEXT_SUBTLE),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.add_space(10.0);
                                                if ui
                                                    .add(
                                                        secondary_button("+ Nuevo producto")
                                                            .min_size(egui::vec2(150.0, 32.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    self.state.view = AppView::Print;
                                                    self.state.open_new_form();
                                                    self.focus_new_name = true;
                                                    self.medium_preview_tab = false;
                                                    if mode == LayoutMode::Compact {
                                                        self.compact_tab = CompactTab::Detail;
                                                    }
                                                }
                                            });
                                        });
                                } else if indices.is_empty() {
                                    ui.add_space(16.0);
                                    egui::Frame::new()
                                        .fill(SURFACE_BG)
                                        .stroke(egui::Stroke::new(1.0, BORDER))
                                        .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
                                        .inner_margin(egui::Margin::same(16))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    egui::RichText::new("Sin resultados")
                                                        .strong()
                                                        .size(13.5)
                                                        .color(TEXT_PRIMARY),
                                                );
                                                ui.add_space(4.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(
                                                            "Ningún producto coincide con tu búsqueda.",
                                                        )
                                                        .size(12.0)
                                                        .color(TEXT_SUBTLE),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.add_space(8.0);
                                                if ui.add(secondary_button("Limpiar")).clicked() {
                                                    self.state.search.clear();
                                                }
                                            });
                                        });
                                } else {
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    for row_index in indices {
                                        let row = &self.state.rows[row_index];
                                        let selected = self.state.selected_row == Some(row_index);
                                        let copies_text = format!("×{}", row.copies);
                                        let title_text = if row.name.trim().is_empty() {
                                            "Producto sin nombre".to_string()
                                        } else {
                                            row.name.trim().to_string()
                                        };
                                        let price_text = format_row_price(&row.price);
                                        let code_text = if row.code.trim().is_empty() {
                                            "sin código".to_string()
                                        } else {
                                            row.code.trim().to_string()
                                        };

                                        let card_id = ui.make_persistent_id(("catalog_row", row_index));
                                        let frame = egui::Frame::new()
                                            .fill(if selected {
                                                ACCENT_TINT
                                            } else {
                                                egui::Color32::TRANSPARENT
                                            })
                                            .stroke(egui::Stroke::NONE)
                                            .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
                                            .inner_margin(egui::Margin::symmetric(12, 10))
                                            .show(ui, |ui| {
                                                ui.set_width((ui.available_width()).max(80.0));
                                                let pill_font =
                                                    egui::FontId::new(11.5, egui::FontFamily::Proportional);
                                                let pill_w = ui
                                                    .painter()
                                                    .layout_no_wrap(
                                                        copies_text.clone(),
                                                        pill_font,
                                                        TEXT_SECONDARY,
                                                    )
                                                    .size()
                                                    .x
                                                    + 18.0;
                                                let name_w =
                                                    (ui.available_width() - pill_w - 8.0).max(60.0);
                                                ui.horizontal(|ui| {
                                                    ui.allocate_ui_with_layout(
                                                        egui::vec2(name_w, 18.0),
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(title_text)
                                                                        .font(egui::FontId::new(
                                                                            13.5,
                                                                            display_font_family(),
                                                                        ))
                                                                        .color(TEXT_PRIMARY),
                                                                )
                                                                .truncate(),
                                                            );
                                                        },
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            pill(
                                                                ui,
                                                                &copies_text,
                                                                if selected {
                                                                    SURFACE_BG
                                                                } else {
                                                                    SEGMENT_BG
                                                                },
                                                                if selected {
                                                                    ACCENT_BORDER
                                                                } else {
                                                                    BORDER
                                                                },
                                                                if selected {
                                                                    ACCENT
                                                                } else {
                                                                    TEXT_SECONDARY
                                                                },
                                                            );
                                                        },
                                                    );
                                                });
                                                ui.add_space(4.0);
                                                let meta_w = ui.available_width().max(60.0);
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(meta_w, 16.0),
                                                    egui::Layout::left_to_right(egui::Align::Center),
                                                    |ui| {
                                                        ui.spacing_mut().item_spacing.x = 5.0;
                                                        ui.label(
                                                            egui::RichText::new(price_text)
                                                                .size(12.5)
                                                                .color(TEXT_SECONDARY)
                                                                .strong(),
                                                        );
                                                        ui.label(
                                                            egui::RichText::new("·")
                                                                .size(12.0)
                                                                .color(TEXT_SUBTLE),
                                                        );
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(code_text)
                                                                    .font(egui::FontId::new(
                                                                        11.5,
                                                                        egui::FontFamily::Monospace,
                                                                    ))
                                                                    .color(TEXT_SUBTLE),
                                                            )
                                                            .truncate(),
                                                        );
                                                    },
                                                );
                                            });
                                        let rect = frame.response.rect;
                                        let resp = ui
                                            .interact(rect, card_id, egui::Sense::click())
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if !selected && resp.hovered() {
                                            ui.painter().rect_stroke(
                                                rect,
                                                egui::CornerRadius::same(RADIUS_CARD),
                                                egui::Stroke::new(1.0, BORDER),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if resp.clicked() {
                                            select_index = Some(row_index);
                                        }
                                    }
                                }
                            });
                    });
            });

        if let Some(index) = select_index {
            self.state.select_row(index);
            self.medium_preview_tab = false;
            if mode == LayoutMode::Compact {
                self.compact_tab = CompactTab::Detail;
            }
        }
    }

    fn inspector_panel(&mut self, ui: &mut egui::Ui, mode: LayoutMode) {
        let compact = mode == LayoutMode::Compact;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                centered_workspace(ui, compact, |ui, _content_w| {
                    // Banner compacto arriba si config_damaged o falta destino
                    if self.state.config_damaged || self.state.config.printer.target.trim().is_empty()
                    {
                        let banner_msg = if self.state.config_damaged {
                            "Tu archivo config.json está dañado; se usan valores válidos hasta guardar."
                        } else {
                            "Falta configurar una impresora de destino antes de enviar etiquetas."
                        };
                        banner_frame(WARN_BG, WARN_BORDER).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let btn_w = measure_button_width(ui, "Configurar ahora", false, 128.0);
                            responsive_row_or_stack(
                                ui,
                                170.0,
                                btn_w,
                                egui::Align::Center,
                                |ui| {
                                    ui.label(egui::RichText::new(banner_msg).size(12.5).color(WARN_TEXT));
                                },
                                |ui| {
                                    if ui.add(secondary_button("Configurar ahora")).clicked() {
                                        self.state.view = AppView::Settings;
                                        if compact {
                                            self.compact_tab = CompactTab::Settings;
                                        }
                                    }
                                },
                            );
                        });
                        ui.add_space(12.0);
                    }

                    // Editor del producto seleccionado (sin tarjeta externa)
                    if let Some(row_index) = self
                        .state
                        .selected_row
                        .filter(|&i| i < self.state.rows.len())
                    {
                        let confirm_remove = self.state.confirm_remove == Some(row_index);
                        let code_unlocked = self.state.is_code_unlocked(row_index);
                        let barcode_kind = self.state.config.barcode;
                        let duplicate_owner = self
                            .state
                            .duplicate_code_owner(&self.state.rows[row_index].code, Some(row_index))
                            .map(str::to_string);
                        let human_preview_err = self.state.human_preview_error();

                        let mut do_save_products = false;
                        let mut do_request_remove = false;
                        let mut do_confirm_remove = false;
                        let mut do_cancel_remove = false;
                        let mut do_unlock_code = false;
                        let mut do_lock_code = false;
                        let mut do_generate_selected_code = false;

                        let heading_title = {
                            let name = self.state.rows[row_index].name.trim();
                            if name.is_empty() {
                                "Producto sin nombre".to_string()
                            } else {
                                name.to_string()
                            }
                        };
                        let dirty = self.state.products_dirty;
                        let action_spacing = ui.spacing().item_spacing.x;
                        let cancel_w = measure_button_width(ui, "Cancelar", false, 78.0);
                        let confirm_w = measure_button_width(ui, "Sí, eliminar", true, 96.0);
                        let save_w = measure_button_width(ui, "Guardar", true, 82.0);
                        let delete_w = measure_button_width(ui, "Eliminar", false, 80.0);
                        let right_reserve = if confirm_remove {
                            cancel_w + confirm_w + action_spacing
                        } else if dirty {
                            save_w + delete_w + action_spacing
                        } else {
                            delete_w
                        };

                        // Fila 1: nombre a la izquierda y acciones separadas a la
                        // derecha, todas sobre el mismo riel de 32 px centrado.
                        let header_spacing = ui.spacing().item_spacing.x;
                        let header_avail = ui.available_width();
                        let header_left_w = header_avail - right_reserve - header_spacing;
                        let mut add_delete_actions = |ui: &mut egui::Ui| {
                            if confirm_remove {
                                if ui
                                    .add(
                                        danger_soft_button("Sí, eliminar")
                                            .min_size(egui::vec2(96.0, 32.0)),
                                    )
                                    .clicked()
                                {
                                    do_confirm_remove = true;
                                }
                                if ui
                                    .add(secondary_button("Cancelar").min_size(egui::vec2(78.0, 32.0)))
                                    .clicked()
                                {
                                    do_cancel_remove = true;
                                }
                            } else {
                                // Primero Eliminar (extremo derecho) y Guardar a su lado.
                                if ui
                                    .add(
                                        ghost_button("Eliminar")
                                            .min_size(egui::vec2(80.0, 32.0)),
                                    )
                                    .clicked()
                                {
                                    do_request_remove = true;
                                }
                                if dirty
                                    && ui
                                        .add(
                                            dark_button("Guardar")
                                                .min_size(egui::vec2(82.0, 32.0)),
                                        )
                                        .clicked()
                                {
                                    do_save_products = true;
                                }
                            }
                        };
                        if header_left_w >= 180.0 {
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(header_left_w, 32.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_max_width(header_left_w);
                                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&heading_title)
                                                    .font(egui::FontId::new(
                                                        19.0,
                                                        display_font_family(),
                                                    ))
                                                    .color(TEXT_PRIMARY),
                                            )
                                            .wrap(),
                                        );
                                    },
                                );
                                let right_w = ui.available_width();
                                ui.allocate_ui_with_layout(
                                    egui::vec2(right_w, 32.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| add_delete_actions(ui),
                                );
                            });
                        } else {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&heading_title)
                                        .font(egui::FontId::new(19.0, display_font_family()))
                                        .color(TEXT_PRIMARY),
                                )
                                .wrap(),
                            );
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| add_delete_actions(ui));
                        }
                        if !dirty {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                pill(ui, "✓ Guardado", OK_BG, OK_BORDER, OK_TEXT);
                            });
                        }

                        ui.add_space(14.0);
                        section_divider(ui);
                        ui.add_space(16.0);

                        let mut edited = false;
                        {
                            let row = &mut self.state.rows[row_index];

                            field_label(ui, "Nombre en la etiqueta");
                            if input_field(ui, &mut row.name, "Nombre en la etiqueta", f32::INFINITY)
                                .changed()
                            {
                                edited = true;
                            }
                            if row.name.trim().is_empty()
                                || row.name.len() > 120
                                || row.name.chars().any(|c| c.is_control())
                            {
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(
                                        "Escribe un nombre de 1 a 120 caracteres.",
                                    )
                                    .size(12.0)
                                    .color(ERR_TEXT),
                                );
                            } else {
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(
                                        "Se recorta con «…» si supera el ancho de la etiqueta.",
                                    )
                                    .size(12.0)
                                    .color(TEXT_SUBTLE),
                                );
                            }

                            ui.add_space(16.0);

                            let two_cols = form_columns_for_width(ui.available_width(), 2) == 2;
                            let render_price =
                                |ui: &mut egui::Ui, row: &mut ProductRow, edited: &mut bool| {
                                    field_label(ui, "Precio");
                                    if prefixed_input(
                                        ui,
                                        "$",
                                        &mut row.price,
                                        "145.00",
                                        f32::INFINITY,
                                    )
                                    .changed()
                                    {
                                        *edited = true;
                                    }
                                    if !row.price.trim().is_empty()
                                        && parse_price_cents(&row.price).is_err()
                                    {
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(
                                                "Escribe un precio válido, por ejemplo 145.00.",
                                            )
                                            .size(12.0)
                                            .color(ERR_TEXT),
                                        );
                                    }
                                };

                            let render_code =
                                |ui: &mut egui::Ui,
                                 row: &mut ProductRow,
                                 edited: &mut bool,
                                 do_unlock: &mut bool,
                                 do_lock: &mut bool,
                                 do_generate: &mut bool| {
                                    field_label(ui, "Código de barras");
                                    let lock_spacing = 6.0;
                                    let lock_w = 36.0;
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = lock_spacing;
                                        let input_w =
                                            (ui.available_width() - lock_w - lock_spacing).max(80.0);
                                        let input_h = if code_unlocked {
                                            let resp =
                                                input_field(ui, &mut row.code, "CAF-250-ALT", input_w);
                                            if resp.changed() {
                                                *edited = true;
                                            }
                                            resp.rect.height()
                                        } else {
                                            let mut locked_code = row.code.clone();
                                            ui.add_enabled(
                                                false,
                                                styled_text_edit(&mut locked_code, "Sin código")
                                                    .desired_width(input_w),
                                            )
                                            .rect
                                            .height()
                                        };
                                        if padlock_button(
                                            ui,
                                            !code_unlocked,
                                            egui::vec2(lock_w, input_h),
                                        )
                                        .clicked()
                                        {
                                            if code_unlocked {
                                                *do_lock = true;
                                            } else {
                                                *do_unlock = true;
                                            }
                                        }
                                    });

                                    if code_unlocked && row.code.trim().is_empty() {
                                        ui.add_space(6.0);
                                        if ui.add(secondary_button("Generar código")).clicked() {
                                            *do_generate = true;
                                        }
                                    }

                                    if row.code.trim().is_empty() {
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(
                                                "Ingresa o genera un código de barras.",
                                            )
                                            .size(12.0)
                                            .color(ERR_TEXT),
                                        );
                                    } else if barcode_kind == BarcodeType::Ean13
                                        && crate::barcode::encode_barcode(
                                            row.code.trim(),
                                            BarcodeType::Ean13,
                                        )
                                        .is_err()
                                    {
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(
                                                "Un código EAN-13 necesita 13 dígitos válidos.",
                                            )
                                            .size(12.0)
                                            .color(ERR_TEXT),
                                        );
                                    } else if let Some(owner) = duplicate_owner.as_deref() {
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Aviso: código ya asignado a «{owner}»."
                                            ))
                                            .size(12.0)
                                            .color(WARN_TEXT),
                                        );
                                    }

                                    if let Some(preview_err) = human_preview_err.as_deref() {
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(preview_err)
                                                    .size(12.0)
                                                    .color(WARN_TEXT),
                                            )
                                            .wrap(),
                                        );
                                    }
                                };

                            if two_cols {
                                ui.columns(2, |cols| {
                                    render_price(&mut cols[0], row, &mut edited);
                                    render_code(
                                        &mut cols[1],
                                        row,
                                        &mut edited,
                                        &mut do_unlock_code,
                                        &mut do_lock_code,
                                        &mut do_generate_selected_code,
                                    );
                                });
                            } else {
                                render_price(ui, row, &mut edited);
                                ui.add_space(16.0);
                                render_code(
                                    ui,
                                    row,
                                    &mut edited,
                                    &mut do_unlock_code,
                                    &mut do_lock_code,
                                    &mut do_generate_selected_code,
                                );
                            }

                            ui.add_space(16.0);
                            field_label(ui, "Cantidad de copias");
                            if copies_stepper_with_pills(ui, &mut row.copies) {
                                edited = true;
                            }
                        }

                        if edited {
                            self.state.products_dirty = true;
                            self.state.confirm_print_all = false;
                            self.state.refresh_live_preview();
                        }
                        if do_save_products {
                            self.state.save_products();
                        }
                        if do_request_remove {
                            self.state.request_remove(row_index);
                        }
                        if do_confirm_remove {
                            self.state.confirm_remove_row();
                        }
                        if do_cancel_remove {
                            self.state.cancel_remove();
                        }
                        if do_unlock_code {
                            self.state.unlock_code(row_index);
                        }
                        if do_lock_code {
                            self.state.lock_code();
                        }
                        if do_generate_selected_code {
                            self.state.generate_selected_code();
                        }
                    } else {
                        ui.add_space(32.0);
                        ui.vertical_centered(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        "Selecciona un producto de la lista o crea uno nuevo para editar su etiqueta.",
                                    )
                                    .size(13.5)
                                    .color(TEXT_SUBTLE),
                                )
                                .wrap(),
                            );
                            ui.add_space(12.0);
                            if ui
                                .add(
                                    secondary_button("+ Nuevo producto")
                                        .min_size(egui::vec2(160.0, 36.0)),
                                )
                                .clicked()
                            {
                                self.state.open_new_form();
                                self.focus_new_name = true;
                            }
                        });
                    }
                });
            });
    }

    fn settings_panel(&mut self, ui: &mut egui::Ui, mode: LayoutMode) {
        let compact = mode == LayoutMode::Compact;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                centered_workspace(ui, compact, |ui, _content_w| {
                    let mut save_clicked = false;
                    let save_w = measure_button_width(ui, "Guardar cambios", true, 136.0);

                    responsive_row_or_stack(
                        ui,
                        180.0,
                        save_w,
                        egui::Align::Center,
                        |ui| {
                            ui.label(
                                egui::RichText::new("Configuración")
                                    .font(egui::FontId::new(19.0, display_font_family()))
                                    .color(TEXT_PRIMARY),
                            );
                        },
                        |ui| {
                            if add_primary_button(
                                ui,
                                true,
                                "Guardar cambios",
                                egui::vec2(136.0, 36.0),
                                false,
                            )
                            .clicked()
                            {
                                save_clicked = true;
                            }
                        },
                    );

                    if self.state.config_damaged {
                        ui.add_space(12.0);
                        banner_frame(WARN_BG, WARN_BORDER).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        "El archivo config.json está dañado. Se muestran valores válidos temporales y no se tocará el archivo hasta pulsar Guardar cambios.",
                                    )
                                    .size(12.5)
                                    .color(WARN_TEXT),
                                )
                                .wrap(),
                            );
                        });
                    }

                    ui.add_space(14.0);
                    section_divider(ui);
                    ui.add_space(16.0);

                    let mut config = self.state.config.clone();
                    let mut refresh_printers_clicked = false;
                    let mut print_test_clicked = false;

                    // 1. Impresora
                    widgets::section_title(ui, "Impresora");
                    ui.add_space(8.0);
                    let selected_printer_text = if config.printer.target.trim().is_empty() {
                        "Seleccionar impresora...".to_string()
                    } else {
                        config.printer.target.trim().to_string()
                    };
                    let combo_w = ui.available_width().clamp(160.0, 360.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                        egui::ComboBox::from_id_salt("printer_selector")
                            .width(combo_w)
                            .truncate()
                            .selected_text(selected_printer_text)
                            .show_ui(ui, |ui| {
                                if self.state.printers.is_empty() {
                                    ui.label(
                                        egui::RichText::new("Sin impresoras detectadas")
                                            .size(12.5)
                                            .color(TEXT_SUBTLE),
                                    );
                                } else {
                                    for printer in &self.state.printers {
                                        ui.selectable_value(
                                            &mut config.printer.target,
                                            printer.clone(),
                                            printer,
                                        );
                                    }
                                }
                            });
                        if ui
                            .add(
                                secondary_button("Buscar impresoras")
                                    .min_size(egui::vec2(130.0, 32.0)),
                            )
                            .clicked()
                        {
                            refresh_printers_clicked = true;
                        }
                        let has_target = !config.printer.target.trim().is_empty();
                        if ui
                            .add_enabled(
                                has_target,
                                secondary_button("Imprimir prueba")
                                    .min_size(egui::vec2(124.0, 32.0)),
                            )
                            .clicked()
                        {
                            print_test_clicked = true;
                        }
                    });
                    if self.state.printers.is_empty() {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    "Si no ves tu impresora, puedes escribir el destino en Ajustes avanzados y calibración.",
                                )
                                .size(12.0)
                                .color(TEXT_SUBTLE),
                            )
                            .wrap(),
                        );
                    }
                    if let Some(err) = &self.state.printer_list_error {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(egui::RichText::new(err).size(12.0).color(ERR_TEXT))
                                .wrap(),
                        );
                    }

                    ui.add_space(10.0);
                    field_label(ui, "Modo de conexión");
                    widgets::segmented_tabs(
                        ui,
                        &mut config.printer.mode,
                        &[
                            (PrinterMode::Tspl, "TSPL2 directo"),
                            (PrinterMode::Driver, "Driver del sistema"),
                        ],
                    );

                    ui.add_space(18.0);

                    // 2. Tamaño de etiqueta
                    widgets::section_title(ui, "Tamaño de etiqueta");
                    ui.add_space(8.0);
                    let mut chosen_preset = self.state.size_preset;
                    let presets = [
                        (
                            SizePreset::Standard50x30,
                            widgets::LabelIcon::Standard,
                            "50 × 30 mm",
                            "Estándar",
                        ),
                        (
                            SizePreset::Large50x45,
                            widgets::LabelIcon::Large,
                            "50 × 45 mm",
                            "Grande · EAN-13",
                        ),
                        (
                            SizePreset::Custom,
                            widgets::LabelIcon::Custom,
                            "Personalizado",
                            "Otras medidas",
                        ),
                    ];
                    let avail = ui.available_width();
                    if avail >= 360.0 {
                        let gap = ui.spacing().item_spacing.x;
                        let card_w = ((avail - gap * 2.0) / 3.0).max(96.0);
                        ui.horizontal(|ui| {
                            for (preset, icon, title, subtitle) in presets {
                                if widgets::preset_card(
                                    ui,
                                    icon,
                                    title,
                                    subtitle,
                                    chosen_preset == preset,
                                    card_w,
                                )
                                .clicked()
                                {
                                    chosen_preset = preset;
                                }
                            }
                        });
                    } else {
                        for (preset, icon, title, subtitle) in presets {
                            if widgets::preset_card(
                                ui,
                                icon,
                                title,
                                subtitle,
                                chosen_preset == preset,
                                avail,
                            )
                            .clicked()
                            {
                                chosen_preset = preset;
                            }
                            ui.add_space(6.0);
                        }
                    }

                    if chosen_preset != self.state.size_preset {
                        self.state.size_preset = chosen_preset;
                        if let Some((w, h)) = chosen_preset.dimensions() {
                            config.width_mm = w;
                            config.height_mm = h;
                        }
                    }

                    if self.state.size_preset == SizePreset::Custom {
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(12.0, 8.0);
                            ui.horizontal(|ui| {
                                field_label(ui, "Ancho (mm)");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut config.width_mm)
                                            .speed(0.5)
                                            .range(10.0..=150.0),
                                    )
                                    .changed()
                                {
                                    self.state.size_preset = SizePreset::Custom;
                                }
                            });
                            ui.horizontal(|ui| {
                                field_label(ui, "Alto (mm)");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut config.height_mm)
                                            .speed(0.5)
                                            .range(10.0..=200.0),
                                    )
                                    .changed()
                                {
                                    self.state.size_preset = SizePreset::Custom;
                                }
                            });
                        });
                    }

                    ui.add_space(18.0);

                    // 3. Contenido de la etiqueta
                    widgets::section_title(ui, "Contenido de la etiqueta");
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(SURFACE_BG)
                        .stroke(egui::Stroke::new(1.0, BORDER))
                        .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
                        .inner_margin(egui::Margin::symmetric(14, 4))
                        .show(ui, |ui| {
                            ui.set_width((ui.available_width()).max(120.0));
                            let toggle_row =
                                |ui: &mut egui::Ui, label: &str, value: &mut bool, divider: bool| {
                                    ui.add_space(8.0);
                                    let row_w = ui.available_width().max(80.0);
                                    ui.horizontal(|ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2((row_w - 52.0).max(60.0), 24.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new(label)
                                                        .size(13.5)
                                                        .color(TEXT_PRIMARY),
                                                );
                                            },
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                widgets::toggle_switch(ui, value);
                                            },
                                        );
                                    });
                                    ui.add_space(8.0);
                                    if divider {
                                        section_divider(ui);
                                    }
                                };

                            toggle_row(ui, "Nombre del producto", &mut config.show_name, true);
                            toggle_row(ui, "Precio", &mut config.show_price, true);
                            toggle_row(ui, "Código de barras", &mut config.show_code, false);
                        });

                    if !config.show_name && !config.show_price && !config.show_code {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("Activa al menos un contenido para la etiqueta.")
                                .size(12.0)
                                .color(ERR_TEXT),
                        );
                    }

                    ui.add_space(18.0);

                    // 4. Acordeón colapsado por defecto: Ajustes avanzados y calibración
                    let expanded = self.state.advanced_open;
                    let mut toggle_adv = false;
                    egui::Frame::new()
                        .fill(SURFACE_BG)
                        .stroke(egui::Stroke::new(1.0, BORDER))
                        .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width((ui.available_width()).max(120.0));
                            let header_id = ui.make_persistent_id("advanced_accordion_header");
                            let header_frame = egui::Frame::NONE.show(ui, |ui| {
                                let avail_w = ui.available_width().max(80.0);
                                ui.horizontal(|ui| {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2((avail_w - 30.0).max(60.0), 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.y = 3.0;
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(
                                                        "Ajustes avanzados y calibración",
                                                    )
                                                    .font(egui::FontId::new(
                                                        14.5,
                                                        display_font_family(),
                                                    ))
                                                    .color(TEXT_PRIMARY),
                                                )
                                                .wrap(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(
                                                        "Destino manual, simbología, márgenes, desplazamiento X/Y, soporte de rollo y fuente.",
                                                    )
                                                    .size(12.0)
                                                    .color(TEXT_SUBTLE),
                                                )
                                                .wrap(),
                                            );
                                        },
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let (chev_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(20.0, 20.0),
                                                egui::Sense::hover(),
                                            );
                                            paint_chevron(
                                                ui.painter(),
                                                chev_rect.center(),
                                                expanded,
                                                TEXT_SECONDARY,
                                            );
                                        },
                                    );
                                });
                            });
                            let header_resp = ui
                                .interact(header_frame.response.rect, header_id, egui::Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if header_resp.clicked() {
                                toggle_adv = true;
                            }

                            if expanded {
                                ui.add_space(12.0);
                                section_divider(ui);
                                ui.add_space(12.0);

                                field_label(
                                    ui,
                                    "Destino manual (cola, tcp://host:9100 o /dev/usb/lp0)",
                                );
                                input_field(
                                    ui,
                                    &mut config.printer.target,
                                    "Cola, tcp://host:9100 o /dev/usb/lp0",
                                    f32::INFINITY,
                                );
                                ui.add_space(12.0);

                                let two_cols =
                                    form_columns_for_width(ui.available_width(), 2) == 2;
                                let render_barcode = |ui: &mut egui::Ui, cfg: &mut LabelConfig| {
                                    field_label(ui, "Simbología");
                                    widgets::segmented_tabs(
                                        ui,
                                        &mut cfg.barcode,
                                        &[
                                            (BarcodeType::Code128, "CODE128"),
                                            (BarcodeType::Ean13, "EAN-13"),
                                        ],
                                    );
                                };
                                let render_media = |ui: &mut egui::Ui, cfg: &mut LabelConfig| {
                                    field_label(ui, "Soporte de rollo");
                                    widgets::segmented_tabs(
                                        ui,
                                        &mut cfg.media,
                                        &[
                                            (MediaType::Gap, "Gap"),
                                            (MediaType::BlackMark, "Marca negra"),
                                            (MediaType::Continuous, "Continuo"),
                                        ],
                                    );
                                };

                                if two_cols && ui.available_width() >= 520.0 {
                                    ui.columns(2, |cols| {
                                        render_barcode(&mut cols[0], &mut config);
                                        render_media(&mut cols[1], &mut config);
                                    });
                                } else {
                                    render_barcode(ui, &mut config);
                                    ui.add_space(10.0);
                                    render_media(ui, &mut config);
                                }

                                ui.add_space(12.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(12.0, 8.0);
                                    ui.horizontal(|ui| {
                                        field_label(ui, "Margen (mm)");
                                        ui.add(
                                            egui::DragValue::new(&mut config.margin_mm)
                                                .speed(0.1)
                                                .range(0.0..=20.0),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        field_label(ui, "Resolución (DPI)");
                                        ui.add(
                                            egui::DragValue::new(&mut config.dpi)
                                                .speed(1.0)
                                                .range(100..=600),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        field_label(ui, "Desplazamiento X (mm)");
                                        ui.add(
                                            egui::DragValue::new(&mut config.offset_x_mm)
                                                .speed(0.1)
                                                .range(-20.0..=20.0),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        field_label(ui, "Desplazamiento Y (mm)");
                                        ui.add(
                                            egui::DragValue::new(&mut config.offset_y_mm)
                                                .speed(0.1)
                                                .range(-20.0..=20.0),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        field_label(ui, "Copias por defecto");
                                        ui.add(
                                            egui::DragValue::new(&mut config.copies)
                                                .speed(1.0)
                                                .range(1..=500),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        field_label(ui, "Gap (mm)");
                                        ui.add(
                                            egui::DragValue::new(&mut config.gap_mm)
                                                .speed(0.1)
                                                .range(0.0..=20.0),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        field_label(ui, "Densidad");
                                        ui.add(
                                            egui::DragValue::new(&mut config.density)
                                                .speed(1.0)
                                                .range(0..=15),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        field_label(ui, "Velocidad");
                                        ui.add(
                                            egui::DragValue::new(&mut config.speed)
                                                .speed(1.0)
                                                .range(1..=10),
                                        );
                                    });
                                });

                                ui.add_space(12.0);
                                field_label(ui, "Fuente TTF (opcional)");
                                let mut font_text = config.font_path.clone().unwrap_or_default();
                                if input_field(
                                    ui,
                                    &mut font_text,
                                    "Vacío: fuente del sistema o LABEL_PRINTER_FONT",
                                    f32::INFINITY,
                                )
                                .changed()
                                {
                                    config.font_path = if font_text.trim().is_empty() {
                                        None
                                    } else {
                                        Some(font_text.trim().to_string())
                                    };
                                }

                                if let Err(err) = config.validate() {
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(err.message())
                                                .size(12.0)
                                                .color(ERR_TEXT),
                                        )
                                        .wrap(),
                                    );
                                }

                                ui.add_space(14.0);
                                section_divider(ui);
                                ui.add_space(12.0);

                                field_label(ui, "Importación masiva (.csv / .json)");
                                ui.label(
                                    egui::RichText::new(
                                        "Arrastra un archivo .csv o .json a esta ventana o escribe su ruta local.",
                                    )
                                    .size(12.0)
                                    .color(TEXT_SUBTLE),
                                );
                                ui.add_space(6.0);
                                let spacing = ui.spacing().item_spacing.x;
                                let import_w = measure_button_width(ui, "Importar", false, 78.0);
                                let save_prod_w = if self.state.products_dirty {
                                    measure_button_width(ui, "Guardar productos", false, 134.0)
                                        + spacing
                                } else {
                                    0.0
                                };
                                let btn_reserve = import_w + spacing + save_prod_w;
                                if ui.available_width() < btn_reserve + 160.0 {
                                    input_field(
                                        ui,
                                        &mut self.state.import_path,
                                        "Ruta de archivo .csv o .json",
                                        f32::INFINITY,
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.add(secondary_button("Importar")).clicked() {
                                            self.state.import_typed_path();
                                        }
                                        if self.state.products_dirty
                                            && ui
                                                .add(secondary_button("Guardar productos"))
                                                .clicked()
                                        {
                                            self.state.save_products();
                                        }
                                    });
                                } else {
                                    ui.horizontal(|ui| {
                                        let input_w =
                                            (ui.available_width() - btn_reserve).max(120.0);
                                        input_field(
                                            ui,
                                            &mut self.state.import_path,
                                            "Ruta de archivo .csv o .json",
                                            input_w,
                                        );
                                        if ui.add(secondary_button("Importar")).clicked() {
                                            self.state.import_typed_path();
                                        }
                                        if self.state.products_dirty
                                            && ui
                                                .add(secondary_button("Guardar productos"))
                                                .clicked()
                                        {
                                            self.state.save_products();
                                        }
                                    });
                                }
                            }
                        });

                    if toggle_adv {
                        self.state.toggle_advanced();
                    }

                    if config != self.state.config {
                        self.state.config = config;
                        self.state.config_dirty = true;
                        self.state.confirm_print_all = false;
                        self.state.refresh_live_preview();
                        ui.ctx().request_repaint();
                    }

                    if refresh_printers_clicked {
                        self.state.refresh_printers();
                    }
                    if print_test_clicked {
                        self.state.print_test();
                    }
                    if save_clicked {
                        self.state.save_config();
                    }
                });
            });
    }

    fn preview_header(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(PREVIEW_BG)
            .inner_margin(egui::Margin::symmetric(18, 14))
            .show(ui, |ui| {
                let badge_text = format!(
                    "{} · {} DPI",
                    label_size_text(self.state.config.width_mm, self.state.config.height_mm),
                    self.state.config.dpi
                );
                let show_guides = self.state.show_safe_guides;
                let mut toggle_guides = false;
                let guides_w = measure_button_width(ui, "Guías", false, 60.0);

                responsive_row_or_stack(
                    ui,
                    140.0,
                    guides_w,
                    egui::Align::Center,
                    |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.label(
                                egui::RichText::new("Vista previa real")
                                    .font(egui::FontId::new(15.5, display_font_family()))
                                    .color(TEXT_PRIMARY),
                            );
                            pill(ui, &badge_text, SURFACE_BG, BORDER, TEXT_SECONDARY);
                        });
                    },
                    |ui| {
                        let guides_btn = egui::Button::new(
                            egui::RichText::new("Guías")
                                .size(12.5)
                                .color(if show_guides { ACCENT } else { TEXT_SECONDARY })
                                .strong(),
                        )
                        .fill(if show_guides { ACCENT_TINT } else { SURFACE_BG })
                        .stroke(egui::Stroke::new(
                            1.0,
                            if show_guides {
                                ACCENT_BORDER
                            } else {
                                INPUT_BORDER
                            },
                        ))
                        .corner_radius(egui::CornerRadius::same(RADIUS_BUTTON))
                        .min_size(egui::vec2(60.0, 30.0));
                        if ui.add(guides_btn).clicked() {
                            toggle_guides = true;
                        }
                    },
                );
                if toggle_guides {
                    self.state.toggle_safe_guides();
                }
            });
    }

    fn preview_stage_body(&mut self, ui: &mut egui::Ui, compact: bool) {
        let outer_margin = if compact { 14 } else { 20 };
        let avail_h = (ui.available_height() - 100.0).clamp(140.0, 360.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(outer_margin))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match &self.texture {
                            Some((_, handle)) => {
                                let [bw, bh] = {
                                    let bitmap = self
                                        .state
                                        .preview
                                        .as_ref()
                                        .expect("textura sin mapa de bits");
                                    [bitmap.width() as f32, bitmap.height() as f32]
                                };
                                let max_stage_w = (ui.available_width() - 28.0).max(140.0);
                                let aspect = (self.state.config.width_mm
                                    / self.state.config.height_mm.max(1.0))
                                    as f32;
                                let ref_h = (bw / aspect.max(0.1)).max(1.0);
                                let [img_w, img_h] =
                                    preview_image_size([bw, ref_h], [max_stage_w, avail_h]);
                                let size = egui::vec2(img_w, img_h.max(bh * 0.1));

                                ui.vertical_centered(|ui| {
                                    egui::Frame::new()
                                        .fill(SURFACE_BG)
                                        .stroke(egui::Stroke::new(1.0, DOCK_CARD_BORDER))
                                        .corner_radius(egui::CornerRadius::same(6))
                                        .inner_margin(egui::Margin::same(10))
                                        .shadow(egui::Shadow {
                                            offset: [0, 4],
                                            blur: 14,
                                            spread: 0,
                                            color: egui::Color32::from_black_alpha(18),
                                        })
                                        .show(ui, |ui| {
                                            let img_resp = ui.add(
                                                egui::Image::from_texture(
                                                    egui::load::SizedTexture::new(handle.id(), size),
                                                )
                                                .fit_to_exact_size(size),
                                            );

                                            if self.state.show_safe_guides {
                                                let rect = img_resp.rect;
                                                let w_mm = self.state.config.width_mm.max(1.0);
                                                let h_mm = self.state.config.height_mm.max(1.0);
                                                let inset_x = ((self.state.config.margin_mm / w_mm)
                                                    as f32
                                                    * rect.width())
                                                .min(rect.width() * 0.45);
                                                let inset_y = ((self.state.config.margin_mm / h_mm)
                                                    as f32
                                                    * rect.height())
                                                .min(rect.height() * 0.45);
                                                let guide_rect = egui::Rect::from_min_max(
                                                    egui::pos2(
                                                        rect.left() + inset_x,
                                                        rect.top() + inset_y,
                                                    ),
                                                    egui::pos2(
                                                        rect.right() - inset_x,
                                                        rect.bottom() - inset_y,
                                                    ),
                                                );
                                                let guide_stroke = egui::Stroke::new(
                                                    1.2,
                                                    ACCENT_BORDER.gamma_multiply(0.85),
                                                );
                                                widgets::draw_dashed_rect(
                                                    ui.painter(),
                                                    guide_rect,
                                                    guide_stroke,
                                                );

                                                let dx = (self.state.config.offset_x_mm / w_mm)
                                                    as f32
                                                    * rect.width();
                                                let dy = (self.state.config.offset_y_mm / h_mm)
                                                    as f32
                                                    * rect.height();
                                                let cx = (rect.center().x + dx)
                                                    .clamp(rect.left() + 2.0, rect.right() - 2.0);
                                                let cy = (rect.center().y + dy)
                                                    .clamp(rect.top() + 2.0, rect.bottom() - 2.0);
                                                let axis_stroke = egui::Stroke::new(
                                                    1.0,
                                                    ACCENT.gamma_multiply(0.45),
                                                );
                                                ui.painter().add(egui::Shape::dashed_line(
                                                    &[
                                                        egui::pos2(cx, rect.top()),
                                                        egui::pos2(cx, rect.bottom()),
                                                    ],
                                                    axis_stroke,
                                                    3.0,
                                                    3.0,
                                                ));
                                                ui.painter().add(egui::Shape::dashed_line(
                                                    &[
                                                        egui::pos2(rect.left(), cy),
                                                        egui::pos2(rect.right(), cy),
                                                    ],
                                                    axis_stroke,
                                                    3.0,
                                                    3.0,
                                                ));
                                            }
                                        });
                                    ui.add_space(10.0);
                                    ui.label(
                                        egui::RichText::new(label_size_text(
                                            self.state.config.width_mm,
                                            self.state.config.height_mm,
                                        ))
                                        .size(12.0)
                                        .color(TEXT_SUBTLE),
                                    );
                                });
                            }
                            None => {
                                ui.add_space(36.0);
                                ui.vertical_centered(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(
                                                "Agrega o selecciona un producto para ver la etiqueta.",
                                            )
                                            .size(13.0)
                                            .color(TEXT_SUBTLE),
                                        )
                                        .wrap(),
                                    );
                                });
                                ui.add_space(36.0);
                            }
                        }

                        if let Some(human_err) = self.state.human_preview_error() {
                            ui.add_space(12.0);
                            banner_frame(WARN_BG, WARN_BORDER).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(human_err)
                                            .size(12.5)
                                            .color(WARN_TEXT),
                                    )
                                    .wrap(),
                                );
                            });
                        }
                    });
            });
    }

    fn print_dock_contents(&mut self, ui: &mut egui::Ui, compact_row: bool) {
        let total_labels: u32 = self.state.rows.iter().map(|row| row.copies).sum();
        if self.state.rows.len() > 1 && self.state.confirm_print_all {
            banner_frame(WARN_BG, WARN_BORDER).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "¿Imprimir {} etiquetas de {} productos?",
                                total_labels,
                                self.state.rows.len()
                            ))
                            .size(12.5)
                            .color(WARN_TEXT),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if add_primary_button(
                            ui,
                            true,
                            "Sí, imprimir",
                            egui::vec2(104.0, 32.0),
                            false,
                        )
                        .clicked()
                        {
                            self.state.print();
                        }
                        if ui
                            .add(secondary_button("Cancelar").min_size(egui::vec2(84.0, 32.0)))
                            .clicked()
                        {
                            self.state.confirm_print_all = false;
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }

        let has_printer = !self.state.config.printer.target.trim().is_empty();
        let selected_copies = self
            .state
            .selected_row
            .and_then(|index| self.state.rows.get(index))
            .map(|row| row.copies);
        let single_label = match selected_copies {
            Some(1) => "Imprimir 1 etiqueta".to_string(),
            Some(copies) => format!("Imprimir {copies} etiquetas"),
            None => "Imprimir 1 etiqueta".to_string(),
        };
        let batch_label = format!("Imprimir toda la lista ({total_labels})");

        let spacing = ui.spacing().item_spacing.x;
        let single_w = measure_button_width(ui, &single_label, true, 140.0);
        let batch_w = measure_button_width(ui, &batch_label, false, 140.0);
        let can_fit_row = compact_row && ui.available_width() >= single_w + batch_w + spacing + 8.0;

        if can_fit_row {
            ui.columns(2, |cols| {
                let w0 = cols[0].available_width();
                if add_primary_button(
                    &mut cols[0],
                    has_printer && selected_copies.is_some(),
                    &single_label,
                    egui::vec2(w0, 40.0),
                    true,
                )
                .clicked()
                {
                    self.state.print_selected();
                }

                let w1 = cols[1].available_width();
                let batch_btn = secondary_button(&batch_label)
                    .wrap()
                    .min_size(egui::vec2(w1, 40.0));
                if cols[1]
                    .add_enabled(has_printer && !self.state.rows.is_empty(), batch_btn)
                    .clicked()
                {
                    if self.state.rows.len() > 1 {
                        self.state.confirm_print_all = true;
                    } else {
                        self.state.print();
                    }
                }
            });
        } else {
            let full_w = ui.available_width();
            if add_primary_button(
                ui,
                has_printer && selected_copies.is_some(),
                &single_label,
                egui::vec2(full_w, 40.0),
                true,
            )
            .clicked()
            {
                self.state.print_selected();
            }

            ui.add_space(8.0);
            let batch_btn = secondary_button(&batch_label)
                .wrap()
                .min_size(egui::vec2(full_w, 36.0));
            if ui
                .add_enabled(has_printer && !self.state.rows.is_empty(), batch_btn)
                .clicked()
            {
                if self.state.rows.len() > 1 {
                    self.state.confirm_print_all = true;
                } else {
                    self.state.print();
                }
            }
        }
    }

    fn preview_dock_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.refresh_texture(&ctx);

        self.preview_header(ui);
        section_divider(ui);

        egui::Panel::bottom("estacion_impresion_dock")
            .frame(
                egui::Frame::new()
                    .fill(SURFACE_BG)
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ui, |ui| {
                paint_top_border(ui);
                self.print_dock_contents(ui, false);
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(PREVIEW_BG)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| self.preview_stage_body(ui, false));
    }

    fn render_ui(&mut self, ui: &mut egui::Ui) {
        let viewport_w = ui.available_width();
        self.render_panels(ui);
        let unsaved_rect = self.render_unsaved_toast(ui);
        self.render_toast(ui, viewport_w, unsaved_rect);
        self.new_product_modal(ui.ctx());
    }

    /// Modal de alta manual: se superpone al área de trabajo sin desplazar el
    /// editor y enfoca el campo de nombre al abrirse. No usa scroll: el
    /// contenido se compacta para caber entero incluso en la ventana mínima.
    fn new_product_modal(&mut self, ctx: &egui::Context) {
        if !self.state.show_new_form {
            return;
        }
        let viewport = ctx.content_rect();
        let width = (viewport.width() - 48.0).clamp(280.0, 440.0);
        let tight = viewport.height() < 600.0;
        let frame = egui::Frame::new()
            .fill(SURFACE_BG)
            .stroke(egui::Stroke::new(1.0, BORDER))
            .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
            .inner_margin(egui::Margin::same(if tight { 14 } else { 20 }))
            .shadow(egui::Shadow {
                offset: [0, 10],
                blur: 28,
                spread: 0,
                color: egui::Color32::from_black_alpha(48),
            });
        let gap = if tight { 8.0 } else { 12.0 };
        let modal = egui::Modal::new(egui::Id::unique("nuevo_producto_modal"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = if tight { 3.0 } else { 5.0 };
                ui.label(
                    egui::RichText::new("Nuevo producto")
                        .font(egui::FontId::new(16.0, display_font_family()))
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(if tight { 6.0 } else { 10.0 });
                section_divider(ui);
                ui.add_space(gap);

                field_label(ui, "Nombre en la etiqueta");
                let name_resp = input_field(
                    ui,
                    &mut self.state.draft.name,
                    "Ej: Café molido de altura 250g",
                    f32::INFINITY,
                );
                if self.focus_new_name {
                    name_resp.request_focus();
                    self.focus_new_name = false;
                }
                ui.add_space(gap);

                let mut generate_draft_code = false;
                let draft_barcode_kind = self.state.config.barcode;
                let draft_dup = self
                    .state
                    .duplicate_code_owner(&self.state.draft.code, None)
                    .map(str::to_string);

                let render_draft_price = |ui: &mut egui::Ui, price: &mut String| {
                    field_label(ui, "Precio");
                    prefixed_input(ui, "$", price, "145.00", f32::INFINITY);
                    if !price.trim().is_empty() && parse_price_cents(price).is_err() {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("Escribe un precio válido, por ejemplo 145.00.")
                                .size(12.0)
                                .color(ERR_TEXT),
                        );
                    }
                };

                let render_draft_code =
                    |ui: &mut egui::Ui, code: &mut String, do_generate: &mut bool| {
                        field_label(ui, "Código de barras");
                        input_field(ui, code, "Escanea o genera un código", f32::INFINITY);
                        if code.trim().is_empty() {
                            ui.add_space(6.0);
                            if ui.add(secondary_button("Generar código")).clicked() {
                                *do_generate = true;
                            }
                        } else if draft_barcode_kind == BarcodeType::Ean13
                            && crate::barcode::encode_barcode(code.trim(), BarcodeType::Ean13)
                                .is_err()
                        {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(
                                    "Un código EAN-13 necesita 13 dígitos válidos.",
                                )
                                .size(12.0)
                                .color(ERR_TEXT),
                            );
                        } else if let Some(owner) = draft_dup.as_deref() {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Aviso: código ya asignado a «{owner}»."
                                ))
                                .size(12.0)
                                .color(WARN_TEXT),
                            );
                        }
                    };

                if form_columns_for_width(ui.available_width(), 2) == 2 {
                    ui.columns(2, |cols| {
                        render_draft_price(&mut cols[0], &mut self.state.draft.price);
                        render_draft_code(
                            &mut cols[1],
                            &mut self.state.draft.code,
                            &mut generate_draft_code,
                        );
                    });
                } else {
                    render_draft_price(ui, &mut self.state.draft.price);
                    ui.add_space(gap);
                    render_draft_code(ui, &mut self.state.draft.code, &mut generate_draft_code);
                }

                if generate_draft_code {
                    self.state.generate_draft_code();
                }

                ui.add_space(gap);
                field_label(ui, "Cantidad de copias");
                let mut draft_copies = self.state.draft.copies;
                if copies_stepper_with_pills(ui, &mut draft_copies) {
                    self.state.set_draft_copies(draft_copies);
                }

                ui.add_space(if tight { 10.0 } else { 14.0 });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            accent_tinted_button("Agregar producto")
                                .min_size(egui::vec2(148.0, 36.0)),
                        )
                        .clicked()
                    {
                        self.state.add_draft();
                    }
                    if ui
                        .add(secondary_button("Cancelar").min_size(egui::vec2(90.0, 36.0)))
                        .clicked()
                    {
                        self.state.close_new_form();
                    }
                });
            });
        if modal.should_close() {
            self.state.close_new_form();
        }
    }

    /// Toast persistente en la parte superior central, debajo de la cabecera,
    /// mientras la vista activa tenga cambios sin guardar.
    fn render_unsaved_toast(&self, ui: &mut egui::Ui) -> Option<egui::Rect> {
        let dirty = match self.state.view {
            AppView::Print => self.state.products_dirty,
            AppView::Settings => self.state.config_dirty,
        };
        if !dirty {
            return None;
        }
        let top_offset = 10.0;
        let area_resp = egui::Area::new(ui.make_persistent_id("unsaved_changes_toast"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, top_offset))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(WARN_BG)
                    .stroke(egui::Stroke::new(1.0, WARN_BORDER))
                    .corner_radius(egui::CornerRadius::same(RADIUS_PILL))
                    .inner_margin(egui::Margin::symmetric(14, 7))
                    .shadow(egui::Shadow {
                        offset: [0, 4],
                        blur: 14,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(24),
                    })
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("● Cambios sin guardar")
                                .size(12.5)
                                .strong()
                                .color(WARN_TEXT),
                        );
                    });
            });
        Some(area_resp.response.rect)
    }

    fn render_panels(&mut self, ui: &mut egui::Ui) {
        let dropped: Vec<PathBuf> = ui.ctx().input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect()
        });
        for path in dropped {
            self.state.handle_dropped_file(&path);
        }

        let viewport_w = ui.available_width();
        let mode = viewport_layout_mode(viewport_w);
        let widths = panel_widths(viewport_w);

        if mode != LayoutMode::Compact && self.state.view == AppView::Settings {
            self.compact_tab = CompactTab::Settings;
        }

        egui::Panel::top("barra_superior")
            .frame(
                egui::Frame::new()
                    .fill(HEADER_BG)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ui, |ui| {
                self.top_bar(ui, mode);
            });

        match mode {
            LayoutMode::Wide => {
                egui::Panel::left("catalogo_productos")
                    .resizable(true)
                    .default_size(widths.left_default)
                    .min_size(widths.left_min)
                    .max_size(widths.left_max)
                    .frame(
                        egui::Frame::new()
                            .fill(SIDEBAR_BG)
                            .inner_margin(egui::Margin::ZERO),
                    )
                    .show(ui, |ui| {
                        self.catalog_panel(ui, mode);
                        paint_right_border(ui);
                    });

                egui::Panel::right("vista_previa_dock")
                    .resizable(true)
                    .default_size(widths.right_default)
                    .min_size(widths.right_min)
                    .max_size(widths.right_max)
                    .frame(
                        egui::Frame::new()
                            .fill(PREVIEW_BG)
                            .inner_margin(egui::Margin::ZERO),
                    )
                    .show(ui, |ui| {
                        self.preview_dock_panel(ui);
                        paint_left_border(ui);
                    });

                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(SURFACE_BG)
                            .inner_margin(egui::Margin::ZERO),
                    )
                    .show(ui, |ui| match self.state.view {
                        AppView::Print => self.inspector_panel(ui, mode),
                        AppView::Settings => self.settings_panel(ui, mode),
                    });
            }
            LayoutMode::Medium => {
                if self.state.view == AppView::Settings {
                    egui::Panel::right("vista_previa_dock")
                        .resizable(true)
                        .default_size(widths.right_default)
                        .min_size(widths.right_min)
                        .max_size(widths.right_max)
                        .frame(
                            egui::Frame::new()
                                .fill(PREVIEW_BG)
                                .inner_margin(egui::Margin::ZERO),
                        )
                        .show(ui, |ui| {
                            self.preview_dock_panel(ui);
                            paint_left_border(ui);
                        });

                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(SURFACE_BG)
                                .inner_margin(egui::Margin::ZERO),
                        )
                        .show(ui, |ui| self.settings_panel(ui, mode));
                } else {
                    egui::Panel::left("catalogo_productos")
                        .resizable(true)
                        .default_size(widths.left_default)
                        .min_size(widths.left_min)
                        .max_size(widths.left_max)
                        .frame(
                            egui::Frame::new()
                                .fill(SIDEBAR_BG)
                                .inner_margin(egui::Margin::ZERO),
                        )
                        .show(ui, |ui| {
                            self.catalog_panel(ui, mode);
                            paint_right_border(ui);
                        });

                    egui::Panel::bottom("compact_print_dock")
                        .frame(
                            egui::Frame::new()
                                .fill(SURFACE_BG)
                                .inner_margin(egui::Margin::symmetric(18, 12)),
                        )
                        .show(ui, |ui| {
                            paint_top_border(ui);
                            self.print_dock_contents(ui, true);
                        });

                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(SURFACE_BG)
                                .inner_margin(egui::Margin::ZERO),
                        )
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .fill(SURFACE_BG)
                                .inner_margin(egui::Margin::symmetric(20, 10))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        widgets::segmented_tabs(
                                            ui,
                                            &mut self.medium_preview_tab,
                                            &[(false, "Editar producto"), (true, "Vista previa")],
                                        );
                                        if self.medium_preview_tab {
                                            let guides_w =
                                                measure_button_width(ui, "Guías", false, 60.0);
                                            let show_guides = self.state.show_safe_guides;
                                            let mut draw_guides = |ui: &mut egui::Ui| {
                                                let guides_btn = egui::Button::new(
                                                    egui::RichText::new("Guías")
                                                        .size(12.5)
                                                        .color(if show_guides {
                                                            ACCENT
                                                        } else {
                                                            TEXT_SECONDARY
                                                        })
                                                        .strong(),
                                                )
                                                .fill(if show_guides {
                                                    ACCENT_TINT
                                                } else {
                                                    SURFACE_BG
                                                })
                                                .stroke(egui::Stroke::new(
                                                    1.0,
                                                    if show_guides {
                                                        ACCENT_BORDER
                                                    } else {
                                                        INPUT_BORDER
                                                    },
                                                ))
                                                .corner_radius(egui::CornerRadius::same(
                                                    RADIUS_BUTTON,
                                                ))
                                                .min_size(egui::vec2(60.0, 28.0));
                                                if ui.add(guides_btn).clicked() {
                                                    self.state.toggle_safe_guides();
                                                }
                                            };
                                            if ui.available_width() >= guides_w + 8.0 {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    draw_guides,
                                                );
                                            } else {
                                                draw_guides(ui);
                                            }
                                        }
                                    });
                                });
                            section_divider(ui);

                            if self.medium_preview_tab {
                                let ctx = ui.ctx().clone();
                                self.refresh_texture(&ctx);
                                self.preview_stage_body(ui, false);
                            } else {
                                self.inspector_panel(ui, mode);
                            }
                        });
                }
            }
            LayoutMode::Compact => {
                if matches!(self.compact_tab, CompactTab::Detail | CompactTab::Preview) {
                    egui::Panel::bottom("compact_print_dock")
                        .frame(
                            egui::Frame::new()
                                .fill(SURFACE_BG)
                                .inner_margin(egui::Margin::symmetric(14, 12)),
                        )
                        .show(ui, |ui| {
                            paint_top_border(ui);
                            self.print_dock_contents(ui, true);
                        });
                }

                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(if self.compact_tab == CompactTab::Preview {
                                PREVIEW_BG
                            } else if self.compact_tab == CompactTab::Catalog {
                                SIDEBAR_BG
                            } else {
                                SURFACE_BG
                            })
                            .inner_margin(egui::Margin::ZERO),
                    )
                    .show(ui, |ui| match self.compact_tab {
                        CompactTab::Catalog => self.catalog_panel(ui, mode),
                        CompactTab::Detail => self.inspector_panel(ui, mode),
                        CompactTab::Preview => {
                            let ctx = ui.ctx().clone();
                            self.refresh_texture(&ctx);
                            self.preview_header(ui);
                            section_divider(ui);
                            self.preview_stage_body(ui, true);
                        }
                        CompactTab::Settings => self.settings_panel(ui, mode),
                    });
            }
        }
    }
}

impl eframe::App for LabelApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_ui(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "label-printer-gui-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn state(dir: &Path) -> AppState {
        AppState::load(dir.join("config.json"), dir.join("products.json"), None)
    }

    #[test]
    fn imagen_rgba_refleja_tinta_y_papel() {
        let mut bitmap = Bitmap::new(2, 1);
        bitmap.set_ink(0, 0);
        let image = bitmap_color_image(&bitmap);
        assert_eq!(image.resolution(), [2, 1]);
        let pixels: Vec<u8> = image
            .pixels()
            .iter()
            .flat_map(|pixel| pixel.to_array())
            .collect();
        assert_eq!(&pixels[0..4], &[0, 0, 0, 255]);
        assert_eq!(&pixels[4..8], &[255, 255, 255, 255]);
    }

    #[test]
    fn carga_configuracion_y_productos_o_avisa_del_danado() {
        let dir = scratch("load");
        let fresh = state(&dir);
        assert_eq!(fresh.config, LabelConfig::default());
        assert!(fresh.rows.is_empty());
        assert!(fresh.status.message.is_empty());

        std::fs::write(dir.join("config.json"), "{roto").unwrap();
        std::fs::write(
            dir.join("products.json"),
            r#"[{"name":"Café","priceCents":1234,"code":"AB","copies":2}]"#,
        )
        .unwrap();
        let loaded = state(&dir);
        assert_eq!(loaded.config, LabelConfig::default());
        assert!(loaded.status.is_error);
        assert!(loaded.status.message.contains("preferencias de etiquetas"));
        assert_eq!(loaded.rows.len(), 1);
        assert_eq!(loaded.rows[0].price, "12.34");
        assert_eq!(loaded.rows[0].copies, 2);
        // El archivo dañado no se reemplaza al abrir.
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json")).unwrap(),
            "{roto"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn filas_se_convierten_en_lote_validado() {
        let dir = scratch("items");
        let mut app = state(&dir);
        app.add_row();
        app.rows[0] = ProductRow {
            name: "Café".into(),
            price: "12.34".into(),
            code: "AB".into(),
            copies: 2,
        };
        let items = app.items().unwrap();
        assert_eq!(items[0].product.price_cents, 1234);
        assert_eq!(items[0].product.price_text(), "$12.34");
        assert_eq!(items[0].copies, 2);

        app.rows[0].price = "abc".into();
        assert!(
            app.items()
                .unwrap_err()
                .message()
                .starts_with("Producto 1: Precio inválido")
        );
        app.rows[0].price = "0".into();
        app.rows[0].copies = 0;
        assert_eq!(
            app.items().unwrap_err().message(),
            "Producto 1: Copias: usa un entero de 1 a 500."
        );
        app.rows[0].copies = 1;
        app.rows[0].code = String::new();
        assert!(
            app.items()
                .unwrap_err()
                .message()
                .starts_with("Producto 1: Código de producto inválido")
        );
        app.remove_row(0);
        assert_eq!(
            app.items().unwrap_err().message(),
            "Agrega al menos un producto para etiquetar."
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn importar_csv_y_json_agrega_filas_y_reporta_errores() {
        let dir = scratch("import");
        let mut app = state(&dir);
        let csv = dir.join("lista.csv");
        std::fs::write(
            &csv,
            "name,code,price,copies\nCafé,AB,12.34,2\nAtún,KUUL,15.5,\n",
        )
        .unwrap();
        app.import_file(&csv);
        assert!(!app.status.is_error, "{}", app.status.message);
        assert_eq!(app.rows.len(), 2);
        assert_eq!(app.rows[1].copies, 1, "copias por omisión = config.copies");
        assert!(app.status.message.contains("Importados 2 productos"));
        app.import_path = dir.join("no-existe.csv").to_string_lossy().into_owned();
        app.import_typed_path();
        assert!(app.status.is_error);
        app.import_path = "  ".into();
        app.import_typed_path();
        assert!(app.status.is_error);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn guardar_configuracion_valida_y_no_toca_invalida() {
        let dir = scratch("save");
        let mut app = state(&dir);
        app.config.width_mm = 60.0;
        app.save_config();
        assert!(!app.status.is_error, "{}", app.status.message);
        assert_eq!(
            store::load_config(&dir.join("config.json"))
                .unwrap()
                .width_mm,
            60.0
        );
        let before = std::fs::read_to_string(dir.join("config.json")).unwrap();
        app.config.copies = 0;
        app.save_config();
        assert!(app.status.is_error);
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json")).unwrap(),
            before
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn vista_previa_rasteriza_sin_imprimir_y_valida_el_contenido() {
        let dir = scratch("preview");
        let mut app = state(&dir);
        app.rows.push(ProductRow {
            name: "Café".into(),
            price: "12.34".into(),
            code: "AB".into(),
            copies: 1,
        });
        // Sin destino de impresora la vista previa funciona igual.
        assert!(app.config.printer.target.is_empty());
        app.render_preview();
        assert!(!app.status.is_error, "{}", app.status.message);
        let preview = app.preview.clone().unwrap();
        assert_eq!((preview.width(), preview.height()), (400, 240));
        assert_eq!(app.preview_generation, 1);

        // Un EAN-13 completo no cabe en 50×30 mm: error y la previa anterior queda.
        app.rows[0].code = "4006381333931".into();
        app.config.barcode = BarcodeType::Ean13;
        app.render_preview();
        assert!(app.status.is_error);
        assert!(app.status.message.contains("no cabe"));
        assert_eq!(app.preview_generation, 1);
        app.config.height_mm = 45.0;
        app.render_preview();
        assert!(!app.status.is_error, "{}", app.status.message);
        assert_eq!(app.preview_generation, 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn imprimir_sin_destino_falla_con_mensaje_claro() {
        let dir = scratch("print");
        let mut app = state(&dir);
        app.rows.push(ProductRow {
            name: "Café".into(),
            price: "12.34".into(),
            code: "AB".into(),
            copies: 1,
        });
        app.print();
        assert!(app.status.is_error);
        assert!(
            app.status.message.contains("Configura la impresora"),
            "{}",
            app.status.message
        );
        // Con un dispositivo TSPL real (archivo) se confirma el envío.
        let device = dir.join("lp0");
        std::fs::write(&device, b"").unwrap();
        app.config.printer.mode = PrinterMode::Tspl;
        app.config.printer.target = device.to_string_lossy().into_owned();
        app.print();
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(app.status.message.contains("modo tspl"));
        assert!(!std::fs::read(&device).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn guardar_productos_ida_y_vuelta() {
        let dir = scratch("products");
        let mut app = state(&dir);
        app.rows.push(ProductRow {
            name: "Café".into(),
            price: "12.34".into(),
            code: "AB".into(),
            copies: 3,
        });
        app.save_products();
        assert!(!app.status.is_error, "{}", app.status.message);
        let loaded = state(&dir);
        assert_eq!(loaded.rows, app.rows);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn vista_inicial_oculta_configuracion_y_prioriza_impresion() {
        let dir = scratch("view");
        let mut app = state(&dir);
        assert_eq!(app.view, AppView::Print);
        app.view = AppView::Settings;
        assert_eq!(app.view, AppView::Settings);
        app.view = AppView::Print;
        assert_eq!(app.view, AppView::Print);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn alta_manual_agrega_selecciona_previsualiza_y_guarda() {
        let dir = scratch("draft");
        let mut app = state(&dir);
        app.draft = ProductRow {
            name: String::new(),
            price: "15.00".into(),
            code: "7501".into(),
            copies: 2,
        };
        assert!(!app.add_draft());
        assert!(app.status.is_error);
        assert!(app.rows.is_empty());

        app.draft.name = "Galletas".into();
        assert!(app.add_draft());
        assert!(!app.status.is_error, "{}", app.status.message);
        assert_eq!(app.rows.len(), 1);
        assert_eq!(app.rows[0].name, "Galletas");
        assert_eq!(app.selected_row, Some(0));
        assert!(app.preview.is_some());
        assert!(app.draft.name.is_empty());
        assert!(app.draft.code.is_empty());
        assert_eq!(state(&dir).rows, app.rows);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn imprimir_solo_producto_seleccionado() {
        let dir = scratch("print_one");
        let mut app = state(&dir);
        let device = dir.join("lp0");
        std::fs::write(&device, b"").unwrap();
        app.config.printer.mode = PrinterMode::Tspl;
        app.config.printer.target = device.to_string_lossy().into_owned();
        app.rows.push(ProductRow {
            name: "Uno".into(),
            price: "10.00".into(),
            code: "111".into(),
            copies: 4,
        });
        app.rows.push(ProductRow {
            name: "Dos".into(),
            price: "20.00".into(),
            code: "222".into(),
            copies: 2,
        });
        app.select_row(1);
        app.print_selected();
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(app.status.message.contains("2 etiquetas de «Dos»"));
        let sent = std::fs::read(&device).unwrap();
        assert!(sent.windows(9).any(|window| window == b"PRINT 1,2"));
        assert!(!sent.windows(9).any(|window| window == b"PRINT 1,4"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn busqueda_filtra_productos_y_quitar_requiere_confirmacion() {
        let dir = scratch("search_remove");
        let mut app = state(&dir);
        app.draft = ProductRow {
            name: "Café Molido".into(),
            price: "50.00".into(),
            code: "CAF-1".into(),
            copies: 1,
        };
        assert!(app.add_draft());
        app.draft = ProductRow {
            name: "Té Verde".into(),
            price: "30.00".into(),
            code: "TE-2".into(),
            copies: 1,
        };
        assert!(app.add_draft());

        app.search = "café".into();
        assert_eq!(app.filtered_row_indices(), vec![1]);
        app.search = "te-2".into();
        assert_eq!(app.filtered_row_indices(), vec![0]);

        app.request_remove(0);
        assert_eq!(app.confirm_remove, Some(0));
        assert_eq!(app.rows.len(), 2);
        assert!(app.confirm_remove_row());
        assert_eq!(app.rows.len(), 1);
        assert_eq!(app.confirm_remove, None);
        assert_eq!(state(&dir).rows.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn importar_arrastrando_solo_aplica_en_configuracion() {
        let dir = scratch("drop_scope");
        let mut app = state(&dir);
        let csv = dir.join("lista.csv");
        std::fs::write(&csv, "name,code,price,copies\nCafé,AB,12.34,1\n").unwrap();

        app.handle_dropped_file(&csv);
        assert!(app.rows.is_empty());
        assert!(app.status.is_error);
        assert!(app.status.message.contains("Configuración"));

        app.view = AppView::Settings;
        app.handle_dropped_file(&csv);
        assert_eq!(app.rows.len(), 1);
        assert!(!app.status.is_error, "{}", app.status.message);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn theme_visuals_uses_requested_palette() {
        let visuals = theme_visuals();
        assert!(!visuals.dark_mode);
        assert_eq!(visuals.panel_fill, theme::SURFACE_BG);
        assert_eq!(visuals.window_fill, theme::SURFACE_BG);
        assert_eq!(visuals.override_text_color, Some(theme::TEXT_PRIMARY));
        assert_eq!(visuals.selection.stroke.color, theme::ACCENT);
        assert_eq!(visuals.selection.bg_fill, theme::ACCENT_TINT);
        assert_eq!(visuals.faint_bg_color, theme::SIDEBAR_BG);
        assert_eq!(visuals.extreme_bg_color, theme::INPUT_BG);
        assert_eq!(visuals.widgets.inactive.bg_fill, theme::INPUT_BG);
        assert_eq!(visuals.widgets.inactive.weak_bg_fill, theme::INPUT_BG);
        assert_eq!(
            visuals.widgets.inactive.bg_stroke.color,
            theme::INPUT_BORDER
        );
        assert_eq!(visuals.widgets.noninteractive.bg_fill, theme::SURFACE_BG);
        assert_eq!(
            visuals.widgets.noninteractive.fg_stroke.color,
            theme::TEXT_PRIMARY
        );
        assert_eq!(visuals.warn_fg_color, theme::WARN_TEXT);
        assert_eq!(visuals.error_fg_color, theme::ERR_TEXT);
        assert_eq!(visuals.hyperlink_color, theme::ACCENT);
    }

    #[test]
    fn theme_fonts_registers_inter_and_montserrat() {
        let fonts = theme_fonts();
        assert!(fonts.font_data.contains_key("inter"));
        assert!(fonts.font_data.contains_key("montserrat"));

        let proportional = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .expect("falta familia Proportional");
        assert_eq!(proportional.first().map(String::as_str), Some("inter"));
        assert!(
            proportional.len() > 1,
            "Proportional debe conservar fuentes fallback"
        );

        let display = fonts
            .families
            .get(&display_font_family())
            .expect("falta familia display");
        assert_eq!(display.first().map(String::as_str), Some("montserrat"));
        assert_eq!(display.get(1).map(String::as_str), Some("inter"));
        assert!(
            display.len() > 2,
            "display debe incluir fallback sans-serif"
        );
    }

    #[test]
    fn bundled_fonts_are_valid_non_empty_fonts() {
        let fonts = theme_fonts();
        for name in ["inter", "montserrat"] {
            let data = fonts
                .font_data
                .get(name)
                .unwrap_or_else(|| panic!("falta font_data para {name}"));
            assert!(!data.bytes().is_empty(), "{name} está vacía");
            let parsed = fontdue::Font::from_bytes(data.bytes(), fontdue::FontSettings::default());
            assert!(parsed.is_ok(), "{name} no se parsea: {parsed:?}");
        }
    }

    #[test]
    fn logo_real_embebido_tiene_geometria_y_alfa_validos() {
        let isotipo = logo::isotipo_image();
        assert_eq!(isotipo.resolution(), [120, 120]);
        let iso: Vec<u8> = isotipo
            .pixels()
            .iter()
            .flat_map(|pixel| pixel.to_array())
            .collect();
        assert_eq!(iso.len(), 120 * 120 * 4);
        assert!(
            iso.chunks_exact(4).any(|p| p[3] == 0),
            "esquinas transparentes"
        );
        assert!(
            iso.chunks_exact(4)
                .any(|p| p[3] == 255 && p[0] > 140 && p[2] > 160 && p[1] < 60),
            "cuadrado magenta opaco"
        );
        assert!(
            iso.chunks_exact(4)
                .any(|p| p[3] == 255 && p[0] > 240 && p[1] > 240 && p[2] > 240),
            "banda blanca del isotipo"
        );

        let wordmark = logo::wordmark_image();
        assert_eq!(wordmark.resolution(), [424, 92]);
        let wm: Vec<u8> = wordmark
            .pixels()
            .iter()
            .flat_map(|pixel| pixel.to_array())
            .collect();
        assert_eq!(wm.len(), 424 * 92 * 4);
        assert!(
            wm.chunks_exact(4)
                .any(|p| p[3] == 255 && p[0] < 48 && p[1] < 48 && p[2] < 48),
            "letras SARGA en tinta oscura"
        );
        assert!(
            wm.chunks_exact(4)
                .any(|p| p[3] == 255 && p[0] > 140 && p[2] > 160 && p[1] < 60),
            "punto final magenta"
        );
    }

    #[test]
    fn nuevo_producto_modal_enfoca_el_campo_nombre() {
        let dir = scratch("modal_focus");
        let mut app = LabelApp::new(state(&dir));
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 820.0));

        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| app.render_ui(ui));
            output.textures_delta.clear();
        }
        assert!(
            ctx.memory(|m| m.focused()).is_none(),
            "sin el formulario abierto no hay campo enfocado"
        );

        app.state.open_new_form();
        app.focus_new_name = true;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| app.render_ui(ui));
            output.textures_delta.clear();
        }
        assert!(app.state.show_new_form, "el modal sigue abierto");
        assert!(
            ctx.memory(|m| m.focused()).is_some(),
            "el campo de nombre recibe el foco al abrir el modal"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn buscador_del_catalogo_no_cambia_de_ancho_al_escribir() {
        let dir = scratch("search_stable");
        let mut state = state(&dir);
        for i in 0..2 {
            state.rows.push(ProductRow {
                name: format!("Producto número {i} de prueba larga"),
                price: "145.50".into(),
                code: format!("COD-{i}"),
                copies: 2,
            });
        }
        state.select_row(0);
        let mut app = LabelApp::new(state);
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080.0, 760.0));

        let search_rect = |app: &mut LabelApp| -> egui::Rect {
            let mut found = None;
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.0),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw, |ui| app.render_ui(ui));
                output.textures_delta.clear();
                found = None;
                for clipped in &output.shapes {
                    if let egui::epaint::Shape::Rect(shape) = &clipped.shape
                        && shape.fill == INPUT_BG
                        && shape.stroke.color == INPUT_BORDER
                        && shape.rect.left() < 30.0
                        && shape.rect.top() > 120.0
                        && shape.rect.top() < 210.0
                        && shape.rect.left() < 30.0
                    {
                        found = Some(shape.rect);
                    }
                }
            }
            found.expect("Debe dibujarse el campo de búsqueda en el sidebar")
        };

        app.state.search.clear();
        let empty = search_rect(&mut app);
        for query in ["Café", "Producto", "zzz"] {
            app.state.search = query.into();
            let rect = search_rect(&mut app);
            assert!(
                (rect.left() - empty.left()).abs() <= 0.5
                    && (rect.right() - empty.right()).abs() <= 0.5
                    && (rect.top() - empty.top()).abs() <= 0.5
                    && (rect.bottom() - empty.bottom()).abs() <= 0.5,
                "El buscador no debe cambiar de tamaño con {query:?}: vacío={empty:?} actual={rect:?}"
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn boton_limpiar_del_buscador_es_un_icono_desactivado_hasta_escribir() {
        let dir = scratch("search_clear_icon");
        let mut state = state(&dir);
        state.rows.push(ProductRow {
            name: "Café".into(),
            price: "10.00".into(),
            code: "C-1".into(),
            copies: 2,
        });
        state.select_row(0);
        let mut app = LabelApp::new(state);
        let ctx = egui::Context::default();
        apply_theme(&ctx);

        let icon_center = |texts: &[(String, egui::Rect, egui::Rect)]| -> egui::Pos2 {
            texts
                .iter()
                .find(|(text, raw, _)| text == "×" && raw.left() < 265.0 && raw.top() < 210.0)
                .map(|(_, _, visible)| visible.center())
                .expect("Debe dibujarse el icono × junto al buscador")
        };
        let click = |app: &mut LabelApp, ctx: &egui::Context, at: egui::Pos2, t: f64| {
            let _ = run_ui_frame(app, ctx, t, vec![egui::Event::PointerMoved(at)]);
            let _ = run_ui_frame(
                app,
                ctx,
                t,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            let _ = run_ui_frame(
                app,
                ctx,
                t + 0.1,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        };

        let _ = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let icon = icon_center(&texts);
        click(&mut app, &ctx, icon, 0.1);
        assert!(
            app.state.search.is_empty(),
            "Con el buscador vacío el icono está desactivado y no cambia nada"
        );
        assert_eq!(app.state.rows.len(), 1);

        app.state.search = "Café".into();
        let _ = run_ui_frame(&mut app, &ctx, 0.3, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 0.3, Vec::new());
        let icon = icon_center(&texts);
        click(&mut app, &ctx, icon, 0.4);
        assert!(
            app.state.search.is_empty(),
            "Con texto escrito, el icono limpia la búsqueda"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn estado_nuevo_producto_y_guias_de_margen() {
        let dir = scratch("workbench_flags");
        let mut app = state(&dir);
        assert!(!app.show_new_form);
        assert!(!app.show_safe_guides);

        app.open_new_form();
        assert!(app.show_new_form);
        app.draft = ProductRow {
            name: "Té Verde".into(),
            price: "35.00".into(),
            code: "TE-01".into(),
            copies: 1,
        };
        assert!(app.add_draft());
        assert!(!app.show_new_form);

        app.open_new_form();
        app.close_new_form();
        assert!(!app.show_new_form);

        app.toggle_safe_guides();
        assert!(app.show_safe_guides);
        app.toggle_safe_guides();
        assert!(!app.show_safe_guides);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn config_dirty_se_marca_y_se_limpia_al_guardar() {
        let dir = scratch("config_dirty");
        let mut app = state(&dir);
        assert!(!app.config_dirty);

        app.config.width_mm = 60.0;
        app.mark_config_dirty();
        assert!(app.config_dirty);

        app.save_config();
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(!app.config_dirty);

        app.config.copies = 0;
        app.mark_config_dirty();
        app.save_config();
        assert!(app.status.is_error);
        assert!(app.config_dirty);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn edicion_en_vivo_actualiza_vista_previa_sin_borrar_estado_ante_error_temporal() {
        let dir = scratch("live_preview");
        let mut app = state(&dir);
        app.rows.push(ProductRow {
            name: "Café".into(),
            price: "12.50".into(),
            code: "CAF-1".into(),
            copies: 2,
        });
        app.select_row(0);
        let gen1 = app.preview_generation;
        assert!(app.preview.is_some());
        assert!(app.live_preview_error.is_none());

        app.rows[0].name = "Café Molido".into();
        app.refresh_live_preview();
        assert_eq!(app.preview_generation, gen1 + 1);
        assert!(app.live_preview_error.is_none());

        app.rows[0].price = "12.".into();
        app.refresh_live_preview();
        assert_eq!(app.preview_generation, gen1 + 1);
        assert!(app.live_preview_error.is_some());
        assert!(app.preview.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn responsividad_calcula_modos_y_columnas_por_ancho() {
        assert_eq!(viewport_layout_mode(1280.0), LayoutMode::Wide);
        assert_eq!(viewport_layout_mode(1060.0), LayoutMode::Wide);
        assert_eq!(viewport_layout_mode(920.0), LayoutMode::Medium);
        assert_eq!(viewport_layout_mode(760.0), LayoutMode::Medium);
        assert_eq!(viewport_layout_mode(640.0), LayoutMode::Compact);

        let w_wide = panel_widths(1280.0);
        assert!(w_wide.left_default >= w_wide.left_min);
        assert!(w_wide.left_default <= w_wide.left_max);
        assert!(w_wide.right_default >= w_wide.right_min);
        assert!(w_wide.right_default <= w_wide.right_max);
        assert!(w_wide.left_default + w_wide.right_default < 1280.0 - 400.0);

        assert_eq!(form_columns_for_width(600.0, 3), 3);
        assert_eq!(form_columns_for_width(450.0, 3), 2);
        assert_eq!(form_columns_for_width(340.0, 3), 1);
        assert_eq!(form_columns_for_width(410.0, 2), 2);
        assert_eq!(form_columns_for_width(340.0, 2), 1);

        let fitted = preview_image_size([400.0, 240.0], [200.0, 300.0]);
        assert_eq!(fitted, [200.0, 120.0]);

        let tall = preview_image_size([300.0, 600.0], [340.0, 240.0]);
        assert_eq!(tall, [120.0, 240.0]);
    }

    #[test]
    fn theme_sets_pointing_hand_interact_cursor() {
        let visuals = theme_visuals();
        assert_eq!(
            visuals.interact_cursor,
            Some(egui::CursorIcon::PointingHand)
        );

        let ctx = egui::Context::default();
        apply_theme(&ctx);
        assert_eq!(
            ctx.style_of(ctx.theme()).visuals.interact_cursor,
            Some(egui::CursorIcon::PointingHand)
        );
    }

    fn collect_text_rects(
        shape: &egui::epaint::Shape,
        clip_rect: egui::Rect,
        out: &mut Vec<(String, egui::Rect, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                let raw = text.galley.rect.translate(text.pos.to_vec2());
                let visible = raw.intersect(clip_rect);
                if visible.width() > 1.0 && visible.height() > 1.0 {
                    out.push((text.galley.job.text.clone(), raw, visible));
                }
            }
            egui::epaint::Shape::Vec(shapes) => {
                for inner in shapes {
                    collect_text_rects(inner, clip_rect, out);
                }
            }
            _ => {}
        }
    }

    fn check_no_text_overlaps(
        app: &mut LabelApp,
        ctx: &egui::Context,
        size: [f32; 2],
        scenario: &str,
    ) -> Vec<String> {
        let mut collisions = Vec::new();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]));

        // 1) Verifica primero todos los paneles sin la capa flotante del toast.
        let mut panel_output = egui::FullOutput::default();
        for _ in 0..3 {
            panel_output.textures_delta.clear();
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            panel_output = ctx.run_ui(raw, |ui| {
                app.render_panels(ui);
            });
        }
        panel_output.textures_delta.clear();
        let mut panel_texts = Vec::new();
        for clipped in &panel_output.shapes {
            collect_text_rects(&clipped.shape, clipped.clip_rect, &mut panel_texts);
        }
        for (text, raw, visible) in &panel_texts {
            // Ignora el texto dentro de un TextEdit de una sola línea, que hace scroll horizontal.
            let is_input_value = text == "Café Molido Especial de Altura 250g Edición Limitada"
                && (raw.height() - 17.0).abs() < 2.0;
            if !is_input_value
                && raw.top() >= visible.top() - 0.5
                && raw.bottom() <= visible.bottom() + 0.5
                && (raw.right() > visible.right() + 2.0 || raw.left() < visible.left() - 2.0)
            {
                collisions.push(format!(
                    "[{scenario} {}x{}] horizontal clip of {text:?}: raw={raw:?} visible={visible:?}",
                    size[0], size[1]
                ));
            }
        }
        for i in 0..panel_texts.len() {
            for j in (i + 1)..panel_texts.len() {
                let (ref t1, _, r1) = panel_texts[i];
                let (ref t2, _, r2) = panel_texts[j];
                let inter = r1.intersect(r2);
                if inter.width() > 1.5 && inter.height() > 1.5 {
                    collisions.push(format!(
                        "[{scenario} {}x{}] overlap between {t1:?} ({r1:?}) and {t2:?} ({r2:?})",
                        size[0], size[1]
                    ));
                }
            }
        }

        // 2) Verifica además el toast flotante completo (que quepa y no solape su botón de cierre).
        // El modal de alta es una capa superior aparte: se oculta aquí para aislar el toast.
        if !app.state.status.message.is_empty() {
            let modal_was_open = app.state.show_new_form;
            app.state.show_new_form = false;
            let mut full_output = egui::FullOutput::default();
            for _ in 0..3 {
                full_output.textures_delta.clear();
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.0),
                    ..Default::default()
                };
                full_output = ctx.run_ui(raw, |ui| {
                    app.render_ui(ui);
                });
            }
            full_output.textures_delta.clear();
            if let Some(toast_rect) = app.last_toast_rect {
                if toast_rect.left() < screen.left() - 0.5
                    || toast_rect.right() > screen.right() + 0.5
                    || toast_rect.top() < screen.top() - 0.5
                    || toast_rect.bottom() > screen.bottom() + 0.5
                {
                    collisions.push(format!(
                        "[{scenario} {}x{}] toast outside viewport: {toast_rect:?}",
                        size[0], size[1]
                    ));
                }
                let mut all_texts = Vec::new();
                for clipped in &full_output.shapes {
                    collect_text_rects(&clipped.shape, clipped.clip_rect, &mut all_texts);
                }
                let toast_texts: Vec<_> = all_texts
                    .into_iter()
                    .filter(|(text, raw, visible)| {
                        toast_rect.contains(visible.center())
                            && !panel_texts
                                .iter()
                                .any(|(pt, praw, _)| pt == text && *praw == *raw)
                    })
                    .collect();
                for (text, raw, visible) in &toast_texts {
                    if raw.top() >= visible.top() - 0.5
                        && raw.bottom() <= visible.bottom() + 0.5
                        && (raw.right() > visible.right() + 2.0
                            || raw.left() < visible.left() - 2.0)
                    {
                        collisions.push(format!(
                            "[{scenario} {}x{}] toast horizontal clip of {text:?}: raw={raw:?} visible={visible:?}",
                            size[0], size[1]
                        ));
                    }
                }
                for i in 0..toast_texts.len() {
                    for j in (i + 1)..toast_texts.len() {
                        let (ref t1, _, r1) = toast_texts[i];
                        let (ref t2, _, r2) = toast_texts[j];
                        let inter = r1.intersect(r2);
                        if inter.width() > 1.5 && inter.height() > 1.5 {
                            collisions.push(format!(
                                "[{scenario} {}x{}] toast overlap between {t1:?} ({r1:?}) and {t2:?} ({r2:?})",
                                size[0], size[1]
                            ));
                        }
                    }
                }
            }
            app.state.show_new_form = modal_was_open;
        }

        collisions
    }

    fn render_ui_texts(
        app: &mut LabelApp,
        ctx: &egui::Context,
        size: [f32; 2],
    ) -> Vec<(String, egui::Rect, egui::Rect)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]));
        let mut output = egui::FullOutput::default();
        for _ in 0..3 {
            output.textures_delta.clear();
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            };
            output = ctx.run_ui(raw, |ui| app.render_ui(ui));
        }
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_text_rects(&clipped.shape, clipped.clip_rect, &mut texts);
        }
        texts
    }

    /// Comprueba que el modal de alta quepa en el viewport sin recortes ni
    /// solapes internos, comparando contra la escena sin modal.
    fn check_modal_fits(
        app: &mut LabelApp,
        ctx: &egui::Context,
        size: [f32; 2],
        scenario: &str,
    ) -> Vec<String> {
        let mut collisions = Vec::new();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]));
        let modal_was_open = app.state.show_new_form;
        app.state.show_new_form = false;
        let baseline = render_ui_texts(app, ctx, size);
        app.state.show_new_form = true;
        let with_modal = render_ui_texts(app, ctx, size);
        app.state.show_new_form = modal_was_open;

        let modal_texts: Vec<_> = with_modal
            .iter()
            .filter(|(text, raw, _)| {
                !baseline
                    .iter()
                    .any(|(base_text, base_raw, _)| base_text == text && base_raw == raw)
            })
            .cloned()
            .collect();
        let tag = format!("[{scenario} {}x{}]", size[0], size[1]);
        for required in [
            "Nuevo producto",
            "Nombre en la etiqueta",
            "Agregar producto",
        ] {
            if !modal_texts.iter().any(|(text, _, _)| text == required) {
                collisions.push(format!("{tag} missing modal text {required:?}"));
            }
        }
        for (text, raw, visible) in &modal_texts {
            if raw.left() < screen.left() - 0.5 || raw.right() > screen.right() + 0.5 {
                collisions.push(format!(
                    "{tag} modal horizontal clip of {text:?}: raw={raw:?} screen={screen:?}"
                ));
            }
            if visible.top() < screen.top() - 0.5 || visible.bottom() > screen.bottom() + 0.5 {
                collisions.push(format!(
                    "{tag} modal vertical clip of {text:?}: visible={visible:?}"
                ));
            }
        }
        for i in 0..modal_texts.len() {
            for j in (i + 1)..modal_texts.len() {
                let (ref t1, _, r1) = modal_texts[i];
                let (ref t2, _, r2) = modal_texts[j];
                let inter = r1.intersect(r2);
                if inter.width() > 1.5 && inter.height() > 1.5 {
                    collisions.push(format!(
                        "{tag} modal overlap between {t1:?} ({r1:?}) and {t2:?} ({r2:?})"
                    ));
                }
            }
        }
        collisions
    }

    #[test]
    fn gui_layout_never_overlaps_text_or_buttons_across_viewports() {
        let dir = scratch("layout_no_overlap");
        let mut state = state(&dir);
        state.rows.push(ProductRow {
            name: "Café Molido Especial de Altura 250g Edición Limitada".into(),
            price: "145.50".into(),
            code: "CAF-250-ALT-ESP".into(),
            copies: 12,
        });
        state.rows.push(ProductRow {
            name: "Té Verde Matcha Orgánico Ceremonial 100g".into(),
            price: "290.00".into(),
            code: "TEA-MTC-100".into(),
            copies: 3,
        });
        state.select_row(0);
        state.products_dirty = true;
        state.show_new_form = true;
        state.confirm_remove = Some(0);
        state.confirm_print_all = true;
        state.search = "Café".into();
        state.status.is_error = true;
        state.status.message =
            "No se encontró la impresora térmica configurada en la cola indicada.".into();

        let mut app = LabelApp::new(state);

        let mut all_collisions = Vec::new();
        let viewports = [
            [1280.0, 1100.0],
            [1060.0, 1100.0],
            [900.0, 1100.0],
            [840.0, 1100.0],
            [760.0, 1100.0],
            [640.0, 1100.0],
            [520.0, 1100.0],
            [520.0, 560.0],
            [520.0, 500.0],
        ];

        for size in viewports {
            let ctx = egui::Context::default();
            apply_theme(&ctx);

            for (show_new, unlocked) in [(true, None), (false, Some(0))] {
                app.state.show_new_form = show_new;
                app.state.code_unlocked_row = unlocked;
                app.state.view = AppView::Print;
                app.compact_tab = CompactTab::Detail;
                app.medium_preview_tab = false;
                all_collisions.extend(check_no_text_overlaps(
                    &mut app,
                    &ctx,
                    size,
                    if show_new {
                        "print-detail-new"
                    } else {
                        "print-detail-edit"
                    },
                ));
                if show_new {
                    all_collisions.extend(check_modal_fits(
                        &mut app,
                        &ctx,
                        size,
                        "new-product-modal",
                    ));
                }
            }
            app.state.code_unlocked_row = None;

            if size[0] < 760.0 {
                app.compact_tab = CompactTab::Catalog;
                all_collisions.extend(check_no_text_overlaps(
                    &mut app,
                    &ctx,
                    size,
                    "compact-catalog",
                ));
                app.compact_tab = CompactTab::Preview;
                all_collisions.extend(check_no_text_overlaps(
                    &mut app,
                    &ctx,
                    size,
                    "compact-preview",
                ));
            } else if size[0] < 1060.0 {
                app.medium_preview_tab = true;
                all_collisions.extend(check_no_text_overlaps(
                    &mut app,
                    &ctx,
                    size,
                    "medium-preview",
                ));
            }

            app.state.view = AppView::Settings;
            app.compact_tab = CompactTab::Settings;
            app.state.config_dirty = true;
            app.state.config.printer.target = "tcp://impresora-bodega.local:9100".into();
            all_collisions.extend(check_no_text_overlaps(&mut app, &ctx, size, "settings"));
            app.state.config.printer.target.clear();
        }

        // Modal en su variante más alta: precio inválido y código duplicado
        // agregan avisos en línea y aun así debe caber sin scroll en la ventana mínima.
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        app.state.draft.price = "abc".into();
        app.state.draft.code = app.state.rows[0].code.clone();
        app.state.view = AppView::Print;
        app.state.show_new_form = true;
        app.state.confirm_remove = None;
        app.state.status.message.clear();
        all_collisions.extend(check_modal_fits(
            &mut app,
            &ctx,
            [520.0, 500.0],
            "new-product-modal-warnings",
        ));
        app.state.show_new_form = false;

        // Estado vacío (sin productos y sin selección) en compacto y ancho.
        app.state.rows.clear();
        app.state.selected_row = None;
        app.state.show_new_form = false;
        app.state.search.clear();
        for size in [[1280.0, 820.0], [520.0, 560.0]] {
            let ctx = egui::Context::default();
            apply_theme(&ctx);
            app.state.view = AppView::Print;
            app.compact_tab = CompactTab::Detail;
            all_collisions.extend(check_no_text_overlaps(&mut app, &ctx, size, "empty-detail"));
            if size[0] < 760.0 {
                app.compact_tab = CompactTab::Catalog;
                all_collisions.extend(check_no_text_overlaps(
                    &mut app,
                    &ctx,
                    size,
                    "empty-catalog",
                ));
            }
        }

        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            all_collisions.is_empty(),
            "Found {} layout overlaps:\n{}",
            all_collisions.len(),
            all_collisions.join("\n")
        );
    }

    #[test]
    fn generar_codigo_en_borrador_solo_cuando_esta_vacio_y_queda_bloqueado_al_guardar() {
        let dir = scratch("gen_draft");
        let mut app = state(&dir);
        app.draft.name = "Miel de Abeja".into();
        app.draft.price = "95.00".into();

        assert!(app.generate_draft_code());
        assert!(!app.status.is_error, "{}", app.status.message);
        let generated = app.draft.code.clone();
        // Por defecto (CODE128, 50 × 30 mm) el código generado debe caber.
        assert_eq!(generated.len(), 11);
        assert!(generated.starts_with("20"));
        assert!(crate::barcode::encode_barcode(&generated, BarcodeType::Code128).is_ok());

        // No sobrescribe un código ya escrito/escaneado ni generado.
        assert!(!app.generate_draft_code());
        assert!(app.status.is_error);
        assert_eq!(app.draft.code, generated);

        assert!(app.add_draft());
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(app.preview.is_some());
        assert_eq!(app.rows[0].code, generated);
        assert_eq!(app.selected_row, Some(0));
        assert!(!app.is_code_unlocked(0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn codigo_de_producto_existente_protegido_contra_cambios_accidentales() {
        let dir = scratch("code_lock");
        let mut app = state(&dir);
        app.draft = ProductRow {
            name: "Producto A".into(),
            price: "10.00".into(),
            code: String::new(),
            copies: 1,
        };
        assert!(app.generate_draft_code());
        let code_a = app.draft.code.clone();
        assert_eq!(code_a.len(), 11);
        assert!(crate::barcode::encode_barcode(&code_a, BarcodeType::Code128).is_ok());
        assert!(app.add_draft());

        app.draft = ProductRow {
            name: "Producto B".into(),
            price: "20.00".into(),
            code: "7501000000012".into(),
            copies: 1,
        };
        assert!(app.add_draft());

        // Producto B (índice 0) y A (índice 1) quedan bloqueados al cargar/guardar.
        assert!(!app.is_code_unlocked(0));
        assert!(!app.is_code_unlocked(1));
        assert!(!app.generate_selected_code());
        assert!(app.status.is_error);
        assert_eq!(app.rows[0].code, "7501000000012");

        // Cambiar de fila vuelve a bloquear cualquier edición previa.
        app.unlock_code(0);
        assert!(app.is_code_unlocked(0));
        app.select_row(1);
        assert!(!app.is_code_unlocked(0));
        assert!(!app.is_code_unlocked(1));

        // Al desbloquear, borrar y generar, crea un código único y al guardar vuelve a bloquear.
        app.unlock_code(1);
        assert!(app.is_code_unlocked(1));
        // Con código presente todavía no sobrescribe sin borrar primero.
        assert!(!app.generate_selected_code());
        assert_eq!(app.rows[1].code, code_a);

        app.rows[1].code.clear();
        assert!(app.generate_selected_code());
        assert_ne!(app.rows[1].code, "7501000000012");
        assert_eq!(app.rows[1].code.len(), 11);
        assert!(crate::barcode::encode_barcode(&app.rows[1].code, BarcodeType::Code128).is_ok());

        app.save_products();
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(!app.is_code_unlocked(1));

        // Detecta duplicados excluyendo el propio índice.
        assert_eq!(app.duplicate_code_owner("7501000000012", Some(0)), None);
        assert_eq!(
            app.duplicate_code_owner("7501000000012", Some(1)),
            Some("Producto B")
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn codigo_generado_cabe_en_la_simbologia_y_el_tamano_actuales() {
        let dir = scratch("gen_fit");
        let mut app = state(&dir);
        app.draft.name = "Miel de Abeja".into();
        app.draft.price = "95.00".into();
        assert!(app.generate_draft_code());
        let code128 = app.draft.code.clone();
        assert_eq!(code128.len(), 11);
        assert!(crate::barcode::encode_barcode(&code128, BarcodeType::Code128).is_ok());
        assert!(app.add_draft());
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(app.preview.is_some());
        assert!(app.live_preview_error.is_none());

        // Con EAN-13 en 50 × 45 mm se genera un EAN-13 interno de 13 dígitos válido.
        app.config.barcode = BarcodeType::Ean13;
        app.apply_size_preset(SizePreset::Large50x45);
        app.draft = ProductRow {
            name: "Producto EAN".into(),
            price: "10.00".into(),
            code: String::new(),
            copies: 1,
        };
        assert!(app.generate_draft_code());
        let ean = app.draft.code.clone();
        assert_eq!(ean.len(), 13);
        assert!(crate::barcode::encode_barcode(&ean, BarcodeType::Ean13).is_ok());
        assert!(app.add_draft());
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(app.live_preview_error.is_none());

        // Una etiqueta demasiado angosta avisa sin asignar un código que no cabe.
        app.config.barcode = BarcodeType::Code128;
        app.config.width_mm = 10.0;
        app.config.margin_mm = 2.0;
        app.draft = ProductRow {
            name: "Angosto".into(),
            price: "5.00".into(),
            code: String::new(),
            copies: 1,
        };
        assert!(!app.generate_draft_code());
        assert!(app.draft.code.is_empty());
        assert!(app.status.is_error);
        assert!(app.status.message.contains("demasiado angosta"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn topbar_ubica_selector_de_modo_del_lado_derecho() {
        let dir = scratch("topbar_mode_right");
        let mut app = LabelApp::new(state(&dir));

        for width in [1280.0_f32, 900.0, 840.0, 760.0] {
            let ctx = egui::Context::default();
            apply_theme(&ctx);
            let render_texts = |app: &mut LabelApp| {
                let mut output = egui::FullOutput::default();
                for _ in 0..3 {
                    output.textures_delta.clear();
                    let raw = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 800.0),
                        )),
                        ..Default::default()
                    };
                    output = ctx.run_ui(raw, |ui| {
                        app.render_ui(ui);
                    });
                }
                output.textures_delta.clear();
                let mut texts = Vec::new();
                for clipped in &output.shapes {
                    collect_text_rects(&clipped.shape, clipped.clip_rect, &mut texts);
                }
                texts
            };

            // Sin impresora: el aviso vive en el banner central, no en la topbar.
            let texts = render_texts(&mut app);
            assert!(
                !texts
                    .iter()
                    .any(|(text, _, _)| text == "Sin impresora · Configurar"),
                "No debe mostrarse la píldora de sin impresora en {width}px"
            );
            let rect_for = |texts: &[(String, egui::Rect, egui::Rect)], needle: &str| {
                texts
                    .iter()
                    .find(|(text, _, _)| text == needle)
                    .map(|(_, _, visible)| *visible)
                    .unwrap_or_else(|| panic!("No se encontró {needle:?} en {width}px"))
            };
            let brand = rect_for(&texts, "by CLA Tech");
            let imprimir = rect_for(&texts, "Imprimir");
            let config = rect_for(&texts, "Configuración");
            assert!(
                brand.right() < width * 0.35,
                "La marca debe quedar a la izquierda en {width}px: {brand:?}"
            );
            assert!(
                imprimir.right() < config.left(),
                "'Imprimir' debe ir antes de 'Configuración' en {width}px: {imprimir:?} vs {config:?}"
            );
            let tabs_center = (imprimir.left() + config.right()) * 0.5;
            assert!(
                (tabs_center - width * 0.5).abs() < 30.0,
                "El selector debe quedar centrado en {width}px: {tabs_center} vs {}",
                width * 0.5
            );
            assert!(
                (brand.center().y - config.center().y).abs() < 16.0,
                "La topbar debe mantenerse alineada en una fila en {width}px: {brand:?} vs {config:?}"
            );

            // Con impresora configurada, la píldora de estado queda a la derecha.
            app.state.config.printer.target = "HOLYHAH 3B-365B".into();
            let texts = render_texts(&mut app);
            let pill = rect_for(&texts, "HOLYHAH 3B-365B · Lista");
            assert!(
                pill.left() > config.right(),
                "La píldora de impresora debe quedar a la derecha del selector en {width}px: {pill:?} vs {config:?}"
            );
            assert!(
                pill.right() > width - 60.0,
                "La píldora de impresora debe quedar pegada al extremo derecho en {width}px: {pill:?}"
            );
            app.state.config.printer.target.clear();
        }

        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn run_ui_frame(
        app: &mut LabelApp,
        ctx: &egui::Context,
        time: f64,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect, egui::Rect)> {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1080.0, 760.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            app.render_ui(ui);
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_text_rects(&clipped.shape, clipped.clip_rect, &mut texts);
        }
        texts
    }

    #[test]
    fn input_de_precio_centra_prefijo_y_valor_en_la_misma_linea() {
        let dir = scratch("price_center");
        let mut state = state(&dir);
        state.rows.push(ProductRow {
            name: "Café".into(),
            price: "150.00".into(),
            code: "CAF-1".into(),
            copies: 1,
        });
        state.select_row(0);
        let mut app = LabelApp::new(state);
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let _ = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let find = |pred: &dyn Fn(&str) -> bool, what: &str| {
            texts
                .iter()
                .find(|(text, _, _)| pred(text))
                .map(|(_, _, rect)| *rect)
                .unwrap_or_else(|| {
                    panic!(
                        "No se encontró {what}; textos: {:?}",
                        texts.iter().map(|t| &t.0).collect::<Vec<_>>()
                    )
                })
        };
        let prefix = find(&|text| text.trim() == "$", "prefijo $");
        let value = find(&|text| text == "150.00", "valor 150.00");
        assert!(
            (prefix.center().y - value.center().y).abs() <= 2.0,
            "El prefijo $ ({prefix:?}) y el valor ({value:?}) deben quedar centrados en la misma línea"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nombre_del_producto_y_boton_eliminar_estan_alineados() {
        let dir = scratch("title_align");
        let mut state = state(&dir);
        state.rows.push(ProductRow {
            name: "Producto Alineado".into(),
            price: "150.00".into(),
            code: "CAF-1".into(),
            copies: 1,
        });
        state.select_row(0);
        let mut app = LabelApp::new(state);
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let _ = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let title = texts
            .iter()
            .filter(|(text, _, rect)| text == "Producto Alineado" && rect.height() > 18.0)
            .map(|(_, _, rect)| *rect)
            .max_by(|a, b| a.height().total_cmp(&b.height()))
            .expect("Debe renderizar el título del producto en 19px");
        let delete = texts
            .iter()
            .find(|(text, _, _)| text == "Eliminar")
            .map(|(_, _, rect)| *rect)
            .expect("Debe renderizar el botón Eliminar");
        assert!(
            (title.center().y - delete.center().y).abs() <= 2.0,
            "El nombre ({title:?}) y el botón Eliminar ({delete:?}) deben estar alineados horizontalmente"
        );
        assert!(
            delete.left() - title.right() > 60.0,
            "El nombre ({title:?}) y Eliminar ({delete:?}) deben quedar separados"
        );

        // Con cambios sin guardar: Guardar (negro/blanco) aparece junto a Eliminar.
        app.state.products_dirty = true;
        let _ = run_ui_frame(&mut app, &ctx, 0.1, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 0.1, Vec::new());
        let find = |needle: &str| {
            texts
                .iter()
                .find(|(text, _, _)| text == needle)
                .map(|(_, _, rect)| *rect)
                .unwrap_or_else(|| panic!("No se encontró {needle:?}"))
        };
        let save = find("Guardar");
        let delete = find("Eliminar");
        let title = texts
            .iter()
            .filter(|(text, _, rect)| text == "Producto Alineado" && rect.height() > 18.0)
            .map(|(_, _, rect)| *rect)
            .max_by(|a, b| a.height().total_cmp(&b.height()))
            .expect("Debe renderizar el título del producto");
        assert!(
            (save.center().y - delete.center().y).abs() <= 2.0
                && (title.center().y - delete.center().y).abs() <= 2.0,
            "Guardar ({save:?}), Eliminar ({delete:?}) y el nombre ({title:?}) deben estar alineados"
        );
        assert!(
            save.right() < delete.left() && delete.left() - save.right() < 40.0,
            "Guardar ({save:?}) debe quedar junto a Eliminar ({delete:?})"
        );
        assert!(
            save.left() - title.right() > 60.0,
            "Las acciones ({save:?}) deben quedar separadas del nombre ({title:?})"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cambios_sin_guardar_se_muestran_como_toast_superior_derecha() {
        let dir = scratch("unsaved_toast");
        let mut state = state(&dir);
        state.rows.push(ProductRow {
            name: "Café".into(),
            price: "150.00".into(),
            code: "CAF-1".into(),
            copies: 1,
        });
        state.select_row(0);
        state.products_dirty = true;
        let mut app = LabelApp::new(state);
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let _ = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let warnings: Vec<egui::Rect> = texts
            .iter()
            .filter(|(text, _, _)| text == "● Cambios sin guardar")
            .map(|(_, _, rect)| *rect)
            .collect();
        assert_eq!(warnings.len(), 1, "Debe haber un solo indicador (toast)");
        let toast = warnings[0];
        assert!(
            toast.right() <= 1080.0 - 16.0 + 0.5 && toast.right() >= 1080.0 - 32.0,
            "El toast debe quedar pegado al borde derecho: {toast:?}"
        );
        assert!(
            toast.right() > 1080.0 / 2.0 && toast.top() < 56.0,
            "El toast debe quedar arriba a la derecha, en la barra superior: {toast:?}"
        );

        // Al guardar desaparece.
        app.state.products_dirty = false;
        let _ = run_ui_frame(&mut app, &ctx, 0.1, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 0.1, Vec::new());
        assert!(
            !texts
                .iter()
                .any(|(text, _, _)| text == "● Cambios sin guardar")
        );

        // En Configuración informa los cambios de configuración sin guardar.
        app.state.view = AppView::Settings;
        app.state.config_dirty = true;
        let _ = run_ui_frame(&mut app, &ctx, 0.2, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 0.2, Vec::new());
        assert_eq!(
            texts
                .iter()
                .filter(|(text, _, _)| text == "● Cambios sin guardar")
                .count(),
            1
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn producto_seleccionado_cambia_de_fondo_sin_barra_lateral() {
        fn collect_rects(shape: &egui::epaint::Shape, out: &mut Vec<(egui::Rect, egui::Color32)>) {
            match shape {
                egui::epaint::Shape::Rect(rect) => out.push((rect.rect, rect.fill)),
                egui::epaint::Shape::Vec(shapes) => {
                    for inner in shapes {
                        collect_rects(inner, out);
                    }
                }
                _ => {}
            }
        }

        let dir = scratch("selected_card_tint");
        let mut state = state(&dir);
        state.rows.push(ProductRow {
            name: "Café".into(),
            price: "150.00".into(),
            code: "CAF-1".into(),
            copies: 1,
        });
        state.rows.push(ProductRow {
            name: "Té".into(),
            price: "90.00".into(),
            code: "TEA-1".into(),
            copies: 1,
        });
        state.select_row(0);
        let mut app = LabelApp::new(state);
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let mut output = egui::FullOutput::default();
        for _ in 0..3 {
            output.textures_delta.clear();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 820.0),
                )),
                ..Default::default()
            };
            output = ctx.run_ui(raw, |ui| app.render_panels(ui));
        }
        let mut rects = Vec::new();
        for clipped in &output.shapes {
            collect_rects(&clipped.shape, &mut rects);
        }
        assert!(
            rects.iter().any(|(rect, fill)| *fill == ACCENT_TINT
                && rect.width() > 120.0
                && rect.height() > 30.0),
            "La tarjeta seleccionada debe pintarse con fondo tintado"
        );
        assert!(
            !rects
                .iter()
                .any(|(rect, fill)| *fill == ACCENT && rect.width() <= 4.0 && rect.height() > 20.0),
            "No debe quedar la barra lateral de acento"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn toast_flotante_se_oculta_por_tiempo_y_reaparece_si_se_repite_el_aviso() {
        let dir = scratch("toast_timer");
        let mut app = LabelApp::new(state(&dir));
        let ctx = egui::Context::default();
        apply_theme(&ctx);

        app.state.set_ok("Etiqueta impresa.");
        // Dos pasadas para completar el sizing pass inicial del Area anclada.
        let _ = run_ui_frame(&mut app, &ctx, 1.0, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 1.0, Vec::new());
        assert!(app.toast.is_some());
        assert!(texts.iter().any(|(t, _, _)| t == "Etiqueta impresa."));

        // Antes de los 4.5 s sigue visible.
        let texts = run_ui_frame(&mut app, &ctx, 5.0, Vec::new());
        assert!(app.toast.is_some());
        assert!(texts.iter().any(|(t, _, _)| t == "Etiqueta impresa."));

        // Pasados los 4.5 s se cierra solo.
        let texts = run_ui_frame(&mut app, &ctx, 5.6, Vec::new());
        assert!(app.toast.is_none());
        assert!(!texts.iter().any(|(t, _, _)| t == "Etiqueta impresa."));

        // Repetir el mismo mensaje vuelve a mostrar el toast.
        app.state.set_ok("Etiqueta impresa.");
        let _ = run_ui_frame(&mut app, &ctx, 6.0, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 6.0, Vec::new());
        assert!(app.toast.is_some());
        assert!(texts.iter().any(|(t, _, _)| t == "Etiqueta impresa."));

        // Un error dura más (8.0 s).
        app.state.set_error("No se encontró la impresora.");
        let _ = run_ui_frame(&mut app, &ctx, 10.0, Vec::new());
        let _ = run_ui_frame(&mut app, &ctx, 10.0, Vec::new());
        let texts = run_ui_frame(&mut app, &ctx, 15.0, Vec::new());
        assert!(app.toast.is_some());
        assert!(
            texts
                .iter()
                .any(|(t, _, _)| t == "No se encontró la impresora.")
        );
        let texts = run_ui_frame(&mut app, &ctx, 18.2, Vec::new());
        assert!(app.toast.is_none());
        assert!(
            !texts
                .iter()
                .any(|(t, _, _)| t == "No se encontró la impresora.")
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn toast_flotante_aparece_arriba_a_la_derecha() {
        let dir = scratch("toast_corner");
        let mut app = LabelApp::new(state(&dir));
        let ctx = egui::Context::default();
        apply_theme(&ctx);

        app.state.set_ok("Cambios guardados.");
        for _ in 0..2 {
            let _ = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        }
        let toast = app.last_toast_rect.expect("Debe renderizar el toast");
        assert!(
            (toast.right() - (1080.0 - 16.0)).abs() <= 12.0,
            "El toast debe quedar pegado al borde derecho: {toast:?}"
        );
        assert!(
            toast.top() < 56.0,
            "El toast debe quedar dentro de la barra superior: {toast:?}"
        );

        // Con cambios sin guardar también visible, el aviso de estado se apila debajo.
        app.state.products_dirty = true;
        app.state.set_ok("Cambios guardados.");
        for _ in 0..2 {
            let _ = run_ui_frame(&mut app, &ctx, 0.1, Vec::new());
        }
        let toast = app.last_toast_rect.expect("Debe renderizar el toast");
        let texts = run_ui_frame(&mut app, &ctx, 0.1, Vec::new());
        let unsaved = texts
            .iter()
            .find(|(text, _, _)| text == "● Cambios sin guardar")
            .map(|(_, _, rect)| *rect)
            .expect("Debe mostrar el indicador de cambios sin guardar");
        assert!(
            toast.top() >= unsaved.bottom() + 4.0,
            "El toast de estado no debe solapar el aviso de cambios sin guardar: toast={toast:?} unsaved={unsaved:?}"
        );
        assert!(
            unsaved.top() < 56.0,
            "El aviso de cambios sin guardar debe quedar dentro de la barra superior: {unsaved:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn toast_flotante_se_pausa_al_pasar_el_cursor_y_se_cierra_con_el_boton() {
        let dir = scratch("toast_hover_close");
        let mut app = LabelApp::new(state(&dir));
        let ctx = egui::Context::default();
        apply_theme(&ctx);

        app.state.set_ok("Cambios guardados.");
        let _ = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let _ = run_ui_frame(&mut app, &ctx, 0.0, Vec::new());
        let toast_rect = app.last_toast_rect.expect("Debe renderizar el toast");

        // Mover el cursor sobre el toast pausa su temporizador.
        let _ = run_ui_frame(
            &mut app,
            &ctx,
            1.0,
            vec![egui::Event::PointerMoved(toast_rect.center())],
        );
        let texts = run_ui_frame(
            &mut app,
            &ctx,
            10.0,
            vec![egui::Event::PointerMoved(toast_rect.center())],
        );
        assert!(app.toast.is_some());
        assert!(texts.iter().any(|(t, _, _)| t == "Cambios guardados."));

        // Click en el botón "×" del toast lo descarta inmediatamente (el
        // buscador del sidebar también dibuja un "×", por eso se filtra por rect).
        let close_pos = texts
            .iter()
            .find(|(t, _, r)| t == "×" && toast_rect.contains(r.center()))
            .map(|(_, _, r)| r.center())
            .expect("Debe mostrar botón de cierre");
        let _ = run_ui_frame(
            &mut app,
            &ctx,
            10.1,
            vec![
                egui::Event::PointerMoved(close_pos),
                egui::Event::PointerButton {
                    pos: close_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_ui_frame(
            &mut app,
            &ctx,
            10.2,
            vec![egui::Event::PointerButton {
                pos: close_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.toast.is_none());
        let texts = run_ui_frame(&mut app, &ctx, 10.25, Vec::new());
        assert!(!texts.iter().any(|(t, _, _)| t == "Cambios guardados."));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn estado_inicial_con_productos_selecciona_el_primero_y_previsualiza() {
        let dir = scratch("initial_selection");
        std::fs::write(
            dir.join("products.json"),
            r#"[{"name":"Café","priceCents":1250,"code":"CAF-1","copies":2},{"name":"Té","priceCents":900,"code":"TE-2","copies":1}]"#,
        )
        .unwrap();

        let loaded = state(&dir);
        assert_eq!(loaded.selected_row, Some(0));
        assert!(loaded.preview.is_some());
        assert_eq!(loaded.preview_generation, 1);
        assert!(loaded.live_preview_error.is_none());
        assert!(loaded.status.message.is_empty());

        let app = LabelApp::new(loaded);
        assert_eq!(app.state.selected_row, Some(0));
        assert!(app.state.preview.is_some());
        assert!(app.state.status.message.is_empty());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn config_danada_marca_bandera_sin_sobrescribir_y_limpia_al_guardar() {
        let dir = scratch("config_damaged");
        std::fs::write(dir.join("config.json"), "{invalido").unwrap();

        let mut app = state(&dir);
        assert!(app.config_damaged);
        assert!(app.status.is_error);
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json")).unwrap(),
            "{invalido"
        );

        app.save_config();
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(!app.config_damaged);
        assert!(!app.config_dirty);
        assert!(store::load_config(&dir.join("config.json")).is_ok());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tarjetas_de_tamano_aplican_presets_y_respetan_personalizado() {
        let dir = scratch("size_presets");
        let mut app = state(&dir);
        app.rows.push(ProductRow {
            name: "Café".into(),
            price: "25.00".into(),
            code: "CAF-1".into(),
            copies: 1,
        });
        app.select_row(0);
        let gen1 = app.preview_generation;

        assert_eq!(app.size_preset, SizePreset::Standard50x30);
        assert!(!app.config_dirty);

        app.apply_size_preset(SizePreset::Large50x45);
        assert_eq!(app.size_preset, SizePreset::Large50x45);
        assert_eq!((app.config.width_mm, app.config.height_mm), (50.0, 45.0));
        assert!(app.config_dirty);
        assert_eq!(app.preview_generation, gen1 + 1);

        app.apply_size_preset(SizePreset::Custom);
        assert_eq!(app.size_preset, SizePreset::Custom);
        assert_eq!((app.config.width_mm, app.config.height_mm), (50.0, 45.0));

        app.apply_size_preset(SizePreset::Standard50x30);
        assert_eq!(app.size_preset, SizePreset::Standard50x30);
        assert_eq!((app.config.width_mm, app.config.height_mm), (50.0, 30.0));
        assert_eq!(SizePreset::from_dimensions(60.0, 40.0), SizePreset::Custom);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn botones_rapidos_de_copias_actualizan_seleccion_o_borrador_y_acotan_rango() {
        let dir = scratch("quick_copies");
        let mut app = state(&dir);

        app.set_selected_copies(5);
        assert_eq!(app.draft.copies, 5);
        app.set_draft_copies(0);
        assert_eq!(app.draft.copies, 1);
        app.set_draft_copies(999);
        assert_eq!(app.draft.copies, 500);

        app.rows.push(ProductRow {
            name: "Café".into(),
            price: "15.00".into(),
            code: "CAF-1".into(),
            copies: 1,
        });
        app.select_row(0);
        app.products_dirty = false;

        for quick in [2_u32, 5, 10, 1] {
            app.set_selected_copies(quick);
            assert_eq!(app.rows[0].copies, quick);
            assert!(app.products_dirty);
        }
        app.set_selected_copies(0);
        assert_eq!(app.rows[0].copies, 1);
        app.set_selected_copies(999);
        assert_eq!(app.rows[0].copies, 500);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ajustes_avanzados_colapsados_por_defecto_y_alternables() {
        let dir = scratch("advanced_accordion");
        let mut app = state(&dir);
        assert!(!app.advanced_open);
        app.toggle_advanced();
        assert!(app.advanced_open);
        app.toggle_advanced();
        assert!(!app.advanced_open);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn error_de_vista_previa_se_traduce_a_lenguaje_de_mostrador() {
        let dir = scratch("human_preview_error");
        let mut app = state(&dir);
        app.rows.push(ProductRow {
            name: "Café".into(),
            price: "12.34".into(),
            code: "4006381333931".into(),
            copies: 1,
        });
        app.config.barcode = BarcodeType::Ean13;
        app.select_row(0);
        app.refresh_live_preview();

        assert!(app.live_preview_error.is_some());
        let msg = app
            .human_preview_error()
            .expect("Debe exponer error amigable");
        assert!(msg.contains("no cabe"), "{msg}");
        assert!(msg.contains("50 × 30 mm"), "{msg}");
        assert!(msg.contains("50 × 45 mm"), "{msg}");

        app.apply_size_preset(SizePreset::Large50x45);
        assert!(app.live_preview_error.is_none());
        assert!(app.human_preview_error().is_none());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn imprimir_prueba_envia_una_sola_copia_aunque_el_producto_tenga_mas() {
        let dir = scratch("print_test");
        let mut app = state(&dir);
        let device = dir.join("lp0");
        std::fs::write(&device, b"").unwrap();
        app.config.printer.mode = PrinterMode::Tspl;
        app.config.printer.target = device.to_string_lossy().into_owned();

        app.print_test();
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(app.status.message.contains("Etiqueta de prueba"));
        let sent_sample = std::fs::read(&device).unwrap();
        assert!(sent_sample.windows(9).any(|w| w == b"PRINT 1,1"));

        std::fs::write(&device, b"").unwrap();
        app.rows.push(ProductRow {
            name: "Molido".into(),
            price: "85.00".into(),
            code: "MOL-1".into(),
            copies: 6,
        });
        app.select_row(0);
        app.print_test();
        assert!(!app.status.is_error, "{}", app.status.message);
        assert!(app.status.message.contains("«Molido»"));
        let sent_selected = std::fs::read(&device).unwrap();
        assert!(sent_selected.windows(9).any(|w| w == b"PRINT 1,1"));
        assert!(!sent_selected.windows(9).any(|w| w == b"PRINT 1,6"));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn configuracion_avanzada_y_personalizada_no_solapa_en_viewports() {
        let dir = scratch("settings_advanced_layout");
        let mut state = state(&dir);
        state.view = AppView::Settings;
        state.advanced_open = true;
        state.size_preset = SizePreset::Custom;
        state.config_dirty = true;
        state.config_damaged = true;
        state.printer_list_error = Some("No se pudo ejecutar lpstat.".into());
        state.config.printer.target = "tcp://impresora-bodega.local:9100".into();

        let mut app = LabelApp::new(state);
        app.compact_tab = CompactTab::Settings;

        let mut collisions = Vec::new();
        for size in [
            [1280.0, 1100.0],
            [900.0, 1100.0],
            [760.0, 1100.0],
            [520.0, 1100.0],
        ] {
            let ctx = egui::Context::default();
            apply_theme(&ctx);
            collisions.extend(check_no_text_overlaps(
                &mut app,
                &ctx,
                size,
                "settings-advanced",
            ));
        }

        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            collisions.is_empty(),
            "Found {} layout overlaps in advanced settings:\n{}",
            collisions.len(),
            collisions.join("\n")
        );
    }

    #[test]
    fn modo_de_conexion_es_visible_en_configuracion_sin_abrir_avanzados() {
        let dir = scratch("settings_mode_visible");
        let mut state = state(&dir);
        state.view = AppView::Settings;
        state.advanced_open = false;

        let mut app = LabelApp::new(state);
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0));
        let mut output = egui::FullOutput::default();
        for _ in 0..2 {
            output.textures_delta.clear();
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            output = ctx.run_ui(raw, |ui| {
                app.render_panels(ui);
            });
        }
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_text_rects(&clipped.shape, clipped.clip_rect, &mut texts);
        }
        let rendered: Vec<&str> = texts.iter().map(|(text, _, _)| text.as_str()).collect();
        std::fs::remove_dir_all(&dir).unwrap();

        assert!(
            rendered.iter().any(|t| t.contains("Modo de conexión")),
            "Modo de conexión debe ser visible con avanzados cerrados; textos: {rendered:?}"
        );
        assert!(
            rendered.iter().any(|t| t.contains("TSPL2 directo")),
            "TSPL2 directo debe ser visible con avanzados cerrados; textos: {rendered:?}"
        );
        assert!(
            rendered.iter().any(|t| t.contains("Driver del sistema")),
            "Driver del sistema debe ser visible con avanzados cerrados; textos: {rendered:?}"
        );
    }
}
