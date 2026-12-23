//! Enlace con la cola de impresión de Windows: enumeración de impresoras,
//! envío RAW de trabajos TSPL y rasterizado GDI de etiquetas de 1 bit por punto.

use std::ffi::c_void;
use std::io::Error as IoError;
use std::ptr;

use crate::error::{Error, Result};
use crate::layout::RenderedLabel;
use crate::require;

type Handle = *mut c_void;
type Bool = i32;

const PRINTER_ENUM_LOCAL: u32 = 0x0000_0002;
const PRINTER_ENUM_CONNECTIONS: u32 = 0x0000_0004;
const DIB_RGB_COLORS: u32 = 0;
const LOGPIXELSX: i32 = 88;
const LOGPIXELSY: i32 = 90;
const WRITE_CHUNK: usize = 64 * 1024;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

/// `DOCINFOW`: cbSize, lpszDocName, lpszOutput, lpszDatatype, fwType.
#[repr(C)]
struct DocInfoW {
    cb_size: u32,
    doc_name: *const u16,
    output_file: *const u16,
    data_type: *const u16,
    fw_type: u32,
}

#[repr(C)]
struct DocInfo1W {
    doc_name: *const u16,
    output_file: *const u16,
    data_type: *const u16,
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RgbQuad {
    blue: u8,
    green: u8,
    red: u8,
    reserved: u8,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [RgbQuad; 2],
}

/// `PRINTER_INFO_4W`: pPrinterName, pServerName, Attributes.
#[repr(C)]
struct PrinterInfo4W {
    printer_name: *mut u16,
    server_name: *mut u16,
    attributes: u32,
}

#[link(name = "winspool")]
unsafe extern "system" {
    fn OpenPrinterW(name: *const u16, printer: *mut Handle, defaults: *const c_void) -> Bool;
    fn ClosePrinter(printer: Handle) -> Bool;
    fn StartDocPrinterW(printer: Handle, level: u32, doc_info: *const u8) -> u32;
    fn EndDocPrinter(printer: Handle) -> Bool;
    fn StartPagePrinter(printer: Handle) -> Bool;
    fn EndPagePrinter(printer: Handle) -> Bool;
    fn WritePrinter(printer: Handle, data: *const c_void, count: u32, written: *mut u32) -> Bool;
    fn EnumPrintersW(
        flags: u32,
        name: *mut u16,
        level: u32,
        buffer: *mut u8,
        size: u32,
        needed: *mut u32,
        returned: *mut u32,
    ) -> Bool;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDCW(
        driver: *const u16,
        device: *const u16,
        output: *const u16,
        init: *const c_void,
    ) -> Handle;
    fn DeleteDC(dc: Handle) -> Bool;
    fn StartDocW(dc: Handle, doc: *const DocInfoW) -> i32;
    fn EndDoc(dc: Handle) -> i32;
    fn AbortDoc(dc: Handle) -> i32;
    fn StartPage(dc: Handle) -> i32;
    fn EndPage(dc: Handle) -> i32;
    fn GetDeviceCaps(dc: Handle, index: i32) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn SetDIBitsToDevice(
        dc: Handle,
        x_dest: i32,
        y_dest: i32,
        width: u32,
        height: u32,
        x_src: i32,
        y_src: i32,
        start_scan: u32,
        scan_lines: u32,
        bits: *const c_void,
        bitmap_info: *const BitmapInfo,
        color_use: u32,
    ) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error(printer: &str, action: &str) -> Error {
    let error = IoError::last_os_error();
    Error::new(format!(
        "Error de impresión de Windows al {action} en la cola «{printer}»: {error}"
    ))
}

fn from_wide(pointer: *const u16) -> String {
    if pointer.is_null() {
        return String::new();
    }
    let mut length = 0usize;
    while unsafe { *pointer.add(length) } != 0 {
        length += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(pointer, length) })
}

/// Impresoras instaladas (locales y conexiones) según la cola de Windows.
pub fn list_printers() -> Result<Vec<String>> {
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let mut needed: u32 = 0;
    let mut returned: u32 = 0;
    let probe = unsafe {
        EnumPrintersW(
            flags,
            ptr::null_mut(),
            4,
            ptr::null_mut(),
            0,
            &mut needed,
            &mut returned,
        )
    };
    if probe == 0 && needed == 0 {
        // Sin impresoras instaladas la API devuelve 0 sin error; un fallo real
        // del spooler trae otro código y no debe ocultarse.
        let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
        if code == 0 || code == ERROR_INSUFFICIENT_BUFFER as i32 {
            return Ok(Vec::new());
        }
        return Err(Error::new(format!(
            "No se pudieron listar las impresoras de Windows: {}",
            IoError::from_raw_os_error(code)
        )));
    }
    let mut buffer = vec![0u8; needed as usize];
    let ok = unsafe {
        EnumPrintersW(
            flags,
            ptr::null_mut(),
            4,
            buffer.as_mut_ptr(),
            needed,
            &mut needed,
            &mut returned,
        )
    };
    require!(ok != 0, "No se pudieron listar las impresoras de Windows.");
    let mut printers = Vec::new();
    let entries = unsafe {
        std::slice::from_raw_parts(buffer.as_ptr() as *const PrinterInfo4W, returned as usize)
    };
    for entry in entries {
        let name = from_wide(entry.printer_name);
        if !name.is_empty() {
            printers.push(name);
        }
    }
    printers.sort();
    printers.dedup();
    Ok(printers)
}

/// Envía un trabajo TSPL como RAW a la cola de impresión indicada.
pub fn raw_spool(printer: &str, job: &[u8]) -> Result<()> {
    require!(!job.is_empty(), "Trabajo de impresión vacío.");
    let name = wide(printer);
    let mut handle: Handle = ptr::null_mut();
    if unsafe { OpenPrinterW(name.as_ptr(), &mut handle, ptr::null()) } == 0 {
        return Err(last_error(printer, "abrir"));
    }
    let result = (|| -> Result<()> {
        let doc_name = wide("Etiquetas");
        let data_type = wide("RAW");
        let doc = DocInfo1W {
            doc_name: doc_name.as_ptr(),
            output_file: ptr::null(),
            data_type: data_type.as_ptr(),
        };
        if unsafe { StartDocPrinterW(handle, 1, &doc as *const DocInfo1W as *const u8) } == 0 {
            return Err(last_error(printer, "iniciar el documento"));
        }
        let page_result = (|| -> Result<()> {
            if unsafe { StartPagePrinter(handle) } == 0 {
                return Err(last_error(printer, "iniciar la página"));
            }
            let mut offset = 0usize;
            while offset < job.len() {
                let end = (offset + WRITE_CHUNK).min(job.len());
                let chunk = &job[offset..end];
                let mut written: u32 = 0;
                let ok = unsafe {
                    WritePrinter(
                        handle,
                        chunk.as_ptr() as *const c_void,
                        chunk.len() as u32,
                        &mut written,
                    )
                };
                require!(
                    ok != 0 && written > 0,
                    "Error de impresión de Windows al escribir en la cola «{}»: {}",
                    printer,
                    IoError::last_os_error()
                );
                offset += (written as usize).min(chunk.len());
            }
            let ok = unsafe { EndPagePrinter(handle) };
            require!(
                ok != 0,
                "Error de impresión de Windows al cerrar la página en la cola «{printer}»: {}",
                IoError::last_os_error()
            );
            Ok(())
        })();
        if page_result.is_err() {
            unsafe { EndDocPrinter(handle) };
            return page_result;
        }
        let ok = unsafe { EndDocPrinter(handle) };
        require!(
            ok != 0,
            "Error de impresión de Windows al cerrar el documento en la cola «{printer}»: {}",
            IoError::last_os_error()
        );
        Ok(())
    })();
    unsafe { ClosePrinter(handle) };
    result
}

/// Imprime las etiquetas por GDI: una página por copia, dibujando el mapa de
/// bits de 1 bit por punto a la resolución del driver.
pub fn print_bmp_pages(printer: &str, labels: &[RenderedLabel], dpi: u32) -> Result<()> {
    require!(
        !labels.is_empty(),
        "Agrega al menos un producto para etiquetar."
    );
    let driver = wide("WINSPOOL");
    let device = wide(printer);
    let dc = unsafe { CreateDCW(driver.as_ptr(), device.as_ptr(), ptr::null(), ptr::null()) };
    if dc.is_null() {
        return Err(last_error(printer, "crear el contexto de impresión"));
    }
    let result = (|| -> Result<()> {
        let device_dpi_x = unsafe { GetDeviceCaps(dc, LOGPIXELSX) };
        let device_dpi_y = unsafe { GetDeviceCaps(dc, LOGPIXELSY) };
        require!(
            device_dpi_x == dpi as i32 && device_dpi_y == dpi as i32,
            "El driver de «{}» reporta {}×{} DPI y la etiqueta está configurada a {} DPI; ajusta la resolución en Configuración.",
            printer,
            device_dpi_x,
            device_dpi_y,
            dpi
        );
        let doc_name = wide("Etiquetas");
        let data_type = wide("RAW");
        let doc = DocInfoW {
            cb_size: std::mem::size_of::<DocInfoW>() as u32,
            doc_name: doc_name.as_ptr(),
            output_file: ptr::null(),
            data_type: data_type.as_ptr(),
            fw_type: 0,
        };
        if unsafe { StartDocW(dc, &doc) } <= 0 {
            return Err(last_error(printer, "iniciar el documento"));
        }
        match print_pages(dc, printer, labels) {
            Ok(()) => {
                let ok = unsafe { EndDoc(dc) };
                require!(
                    ok > 0,
                    "Error de impresión de Windows al cerrar el documento en la cola «{printer}»: {}",
                    IoError::last_os_error()
                );
                Ok(())
            }
            Err(error) => {
                unsafe { AbortDoc(dc) };
                Err(error)
            }
        }
    })();
    unsafe { DeleteDC(dc) };
    result
}

fn print_pages(dc: Handle, printer: &str, labels: &[RenderedLabel]) -> Result<()> {
    for label in labels {
        let bitmap = &label.bitmap;
        let pixels = bitmap.bmp_pixels_bottom_up();
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: 40,
                width: bitmap.width() as i32,
                height: bitmap.height() as i32,
                planes: 1,
                bit_count: 1,
                compression: 0,
                size_image: 0,
                x_pels_per_meter: 0,
                y_pels_per_meter: 0,
                clr_used: 2,
                clr_important: 2,
            },
            colors: [
                RgbQuad {
                    blue: 255,
                    green: 255,
                    red: 255,
                    reserved: 0,
                },
                RgbQuad {
                    blue: 0,
                    green: 0,
                    red: 0,
                    reserved: 0,
                },
            ],
        };
        for _ in 0..label.copies {
            if unsafe { StartPage(dc) } == 0 {
                return Err(last_error(printer, "iniciar la página"));
            }
            let lines = unsafe {
                SetDIBitsToDevice(
                    dc,
                    0,
                    0,
                    bitmap.width(),
                    bitmap.height(),
                    0,
                    0,
                    0,
                    bitmap.height(),
                    pixels.as_ptr() as *const c_void,
                    &info,
                    DIB_RGB_COLORS,
                )
            };
            if lines == 0 {
                unsafe { EndPage(dc) };
                return Err(last_error(printer, "dibujar la etiqueta"));
            }
            if unsafe { EndPage(dc) } == 0 {
                return Err(last_error(printer, "cerrar la página"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use std::mem::{offset_of, size_of};

    const POINTER: usize = size_of::<*const u16>();

    const _: () = {
        // DOCINFOW: cbSize en 0, tres punteros alineados y fwType al final.
        assert!(offset_of!(DocInfoW, cb_size) == 0);
        assert!(offset_of!(DocInfoW, doc_name) == POINTER);
        assert!(offset_of!(DocInfoW, output_file) == 2 * POINTER);
        assert!(offset_of!(DocInfoW, data_type) == 3 * POINTER);
        assert!(offset_of!(DocInfoW, fw_type) == 4 * POINTER);
        assert!(size_of::<DocInfoW>() == if POINTER == 8 { 40 } else { 20 });

        // PRINTER_INFO_4W: pPrinterName, pServerName, Attributes.
        assert!(offset_of!(PrinterInfo4W, printer_name) == 0);
        assert!(offset_of!(PrinterInfo4W, server_name) == POINTER);
        assert!(offset_of!(PrinterInfo4W, attributes) == 2 * POINTER);
        assert!(size_of::<PrinterInfo4W>() == if POINTER == 8 { 24 } else { 12 });

        // DOC_INFO_1W: tres punteros.
        assert!(size_of::<DocInfo1W>() == 3 * POINTER);

        // BITMAPINFOHEADER: 40 bytes; BITMAPINFO con paleta de 2 colores: 48.
        assert!(size_of::<BitmapInfoHeader>() == 40);
        assert!(size_of::<RgbQuad>() == 4);
        assert!(size_of::<BitmapInfo>() == 48);
    };
}
