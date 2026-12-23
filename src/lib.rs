//! Motor de etiquetas adhesivas: configuración, códigos de barras, rasterizado
//! a 203 DPI, importación de productos y transporte a impresoras.

pub mod barcode;
pub mod config;
pub mod error;
pub mod font;
pub mod gui;
pub mod import;
pub mod layout;
pub mod model;
pub mod output;
pub mod raster;
pub mod store;
pub mod tspl;

#[cfg(windows)]
pub mod win;
