//! Enlace con la cola de impresión de Windows: enumeración de impresoras,
//! envío RAW de trabajos TSPL y rasterizado GDI de etiquetas de 1 bit por punto.

use std::ffi::c_void;
use std::io::Error as IoError;
use std::ptr;

use crate::error::{Error, Result};
use crate::layout::RenderedLabel;
use crate::output::{
    DriverDeviceCaps, DriverPagePlacement, DriverPaperTenthsMm, validate_driver_device_caps,
};
use crate::require;

type Handle = *mut c_void;
type Bool = i32;

const PRINTER_ENUM_LOCAL: u32 = 0x0000_0002;
const PRINTER_ENUM_CONNECTIONS: u32 = 0x0000_0004;
const DIB_RGB_COLORS: u32 = 0;
const HORZRES: i32 = 8;
const VERTRES: i32 = 10;
const LOGPIXELSX: i32 = 88;
const LOGPIXELSY: i32 = 90;
const PHYSICALWIDTH: i32 = 110;
const PHYSICALHEIGHT: i32 = 111;
const PHYSICALOFFSETX: i32 = 112;
const PHYSICALOFFSETY: i32 = 113;
const DM_ORIENTATION: u32 = 0x0000_0001;
const DM_PAPERSIZE: u32 = 0x0000_0002;
const DM_PAPERLENGTH: u32 = 0x0000_0004;
const DM_PAPERWIDTH: u32 = 0x0000_0008;
const DM_FORMNAME: u32 = 0x0001_0000;
const DMORIENT_PORTRAIT: i16 = 1;
const DMPAPER_USER: i16 = 256;
const DM_OUT_BUFFER: u32 = 2;
const DM_IN_BUFFER: u32 = 8;
const IDOK: i32 = 1;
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

/// Cabecera pública `DEVMODEW` (220 bytes); el driver puede añadir `dmDriverExtra` bytes detrás.
#[repr(C)]
struct DevModeW {
    dm_device_name: [u16; 32],
    dm_spec_version: u16,
    dm_driver_version: u16,
    dm_size: u16,
    dm_driver_extra: u16,
    dm_fields: u32,
    dm_orientation: i16,
    dm_paper_size: i16,
    dm_paper_length: i16,
    dm_paper_width: i16,
    dm_scale: i16,
    dm_copies: i16,
    dm_default_source: i16,
    dm_print_quality: i16,
    dm_color: i16,
    dm_duplex: i16,
    dm_y_resolution: i16,
    dm_tt_option: i16,
    dm_collate: i16,
    dm_form_name: [u16; 32],
    dm_log_pixels: u16,
    dm_bits_per_pel: u32,
    dm_pels_width: u32,
    dm_pels_height: u32,
    dm_display_flags: u32,
    dm_display_frequency: u32,
    dm_icm_method: u32,
    dm_icm_intent: u32,
    dm_media_type: u32,
    dm_dither_type: u32,
    dm_reserved1: u32,
    dm_reserved2: u32,
    dm_panning_width: u32,
    dm_panning_height: u32,
}

#[link(name = "winspool")]
unsafe extern "system" {
    fn OpenPrinterW(name: *const u16, printer: *mut Handle, defaults: *const c_void) -> Bool;
    fn ClosePrinter(printer: Handle) -> Bool;
    fn DocumentPropertiesW(
        hwnd: Handle,
        printer: Handle,
        device_name: *const u16,
        dev_mode_out: *mut u8,
        dev_mode_in: *const u8,
        mode: u32,
    ) -> i32;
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

/// Construye un `DEVMODEW` alineado con las dimensiones físicas de la etiqueta
/// (`0.1 mm`), sincronizando también el bloque privado `dmDriverExtra` del driver.
fn build_custom_devmode(
    device: &[u16],
    paper: DriverPaperTenthsMm,
    paper_size_code: i16,
) -> Option<Vec<u64>> {
    let mut printer_handle: Handle = ptr::null_mut();
    if unsafe { OpenPrinterW(device.as_ptr(), &mut printer_handle, ptr::null()) } == 0 {
        return None;
    }
    let result = (|| -> Option<Vec<u64>> {
        let needed = unsafe {
            DocumentPropertiesW(
                ptr::null_mut(),
                printer_handle,
                device.as_ptr(),
                ptr::null_mut(),
                ptr::null(),
                0,
            )
        };
        if needed < std::mem::size_of::<DevModeW>() as i32 {
            return None;
        }
        let words = (needed as usize).div_ceil(std::mem::size_of::<u64>());
        let mut input_buf = vec![0u64; words];
        let input_ptr = input_buf.as_mut_ptr() as *mut u8;
        let fetched = unsafe {
            DocumentPropertiesW(
                ptr::null_mut(),
                printer_handle,
                device.as_ptr(),
                input_ptr,
                ptr::null(),
                DM_OUT_BUFFER,
            )
        };
        if fetched != IDOK {
            return None;
        }
        let devmode = unsafe { &mut *(input_ptr as *mut DevModeW) };
        devmode.dm_fields = (devmode.dm_fields & !DM_FORMNAME)
            | DM_ORIENTATION
            | DM_PAPERSIZE
            | DM_PAPERWIDTH
            | DM_PAPERLENGTH;
        devmode.dm_form_name = [0; 32];
        devmode.dm_orientation = DMORIENT_PORTRAIT;
        devmode.dm_paper_size = paper_size_code;
        devmode.dm_paper_width = paper.width;
        devmode.dm_paper_length = paper.height;

        let mut merged_buf = vec![0u64; words];
        let merged_ptr = merged_buf.as_mut_ptr() as *mut u8;
        let merged = unsafe {
            DocumentPropertiesW(
                ptr::null_mut(),
                printer_handle,
                device.as_ptr(),
                merged_ptr,
                input_ptr as *const u8,
                DM_IN_BUFFER | DM_OUT_BUFFER,
            )
        };
        if merged == IDOK {
            Some(merged_buf)
        } else {
            Some(input_buf)
        }
    })();
    unsafe { ClosePrinter(printer_handle) };
    result
}

fn query_device_caps(dc: Handle) -> DriverDeviceCaps {
    unsafe {
        DriverDeviceCaps {
            dpi_x: GetDeviceCaps(dc, LOGPIXELSX),
            dpi_y: GetDeviceCaps(dc, LOGPIXELSY),
            horz_res: GetDeviceCaps(dc, HORZRES),
            vert_res: GetDeviceCaps(dc, VERTRES),
            physical_width: GetDeviceCaps(dc, PHYSICALWIDTH),
            physical_height: GetDeviceCaps(dc, PHYSICALHEIGHT),
            physical_offset_x: GetDeviceCaps(dc, PHYSICALOFFSETX),
            physical_offset_y: GetDeviceCaps(dc, PHYSICALOFFSETY),
        }
    }
}

fn validate_all_labels(
    printer: &str,
    caps: &DriverDeviceCaps,
    labels: &[RenderedLabel],
    dpi: u32,
) -> Result<DriverPagePlacement> {
    let mut placement = DriverPagePlacement {
        dest_x: 0,
        dest_y: 0,
    };
    for label in labels {
        placement = validate_driver_device_caps(
            printer,
            caps,
            label.bitmap.width(),
            label.bitmap.height(),
            dpi,
        )?;
    }
    Ok(placement)
}

fn create_validated_dc(
    printer: &str,
    driver: &[u16],
    device: &[u16],
    labels: &[RenderedLabel],
    dpi: u32,
    paper: DriverPaperTenthsMm,
) -> Result<(Handle, DriverPagePlacement)> {
    // Intenta primero `DMPAPER_USER` (estándar en drivers Seagull/4BARCODE) y
    // luego `0` (ancho/alto explícito en drivers Unidrv).
    let mut last_validation_err: Option<Error> = None;
    let mut any_dc_created = false;
    for paper_code in [DMPAPER_USER, 0] {
        if let Some(devmode) = build_custom_devmode(device, paper, paper_code) {
            let dc = unsafe {
                CreateDCW(
                    driver.as_ptr(),
                    device.as_ptr(),
                    ptr::null(),
                    devmode.as_ptr() as *const c_void,
                )
            };
            if !dc.is_null() {
                any_dc_created = true;
                let caps = query_device_caps(dc);
                match validate_all_labels(printer, &caps, labels, dpi) {
                    Ok(placement) => return Ok((dc, placement)),
                    Err(err) => {
                        unsafe { DeleteDC(dc) };
                        last_validation_err = Some(err);
                    }
                }
            }
        }
    }
    if let Some(err) = last_validation_err {
        return Err(err);
    }
    if !any_dc_created {
        let dc = unsafe { CreateDCW(driver.as_ptr(), device.as_ptr(), ptr::null(), ptr::null()) };
        if dc.is_null() {
            return Err(last_error(printer, "crear el contexto de impresión"));
        }
        let caps = query_device_caps(dc);
        match validate_all_labels(printer, &caps, labels, dpi) {
            Ok(placement) => return Ok((dc, placement)),
            Err(err) => {
                unsafe { DeleteDC(dc) };
                return Err(err);
            }
        }
    }
    Err(last_error(printer, "crear el contexto de impresión"))
}

/// Imprime las etiquetas por GDI derivando las medidas físicas desde el mapa de bits.
pub fn print_bmp_pages(printer: &str, labels: &[RenderedLabel], dpi: u32) -> Result<()> {
    require!(
        !labels.is_empty(),
        "Agrega al menos un producto para etiquetar."
    );
    let first = &labels[0].bitmap;
    let paper = DriverPaperTenthsMm::from_bitmap_dots(first.width(), first.height(), dpi)?;
    print_bmp_pages_with_paper(printer, labels, dpi, paper)
}

/// Imprime las etiquetas por GDI: negocia el tamaño físico de página con el
/// driver (`DEVMODEW`) y dibuja una página por copia a la resolución exacta.
pub(crate) fn print_bmp_pages_with_paper(
    printer: &str,
    labels: &[RenderedLabel],
    dpi: u32,
    paper: DriverPaperTenthsMm,
) -> Result<()> {
    require!(
        !labels.is_empty(),
        "Agrega al menos un producto para etiquetar."
    );
    let driver = wide("WINSPOOL");
    let device = wide(printer);
    let (dc, placement) = create_validated_dc(printer, &driver, &device, labels, dpi, paper)?;
    let result = (|| -> Result<()> {
        let doc_name = wide("Etiquetas");
        let doc = DocInfoW {
            cb_size: std::mem::size_of::<DocInfoW>() as u32,
            doc_name: doc_name.as_ptr(),
            output_file: ptr::null(),
            data_type: ptr::null(),
            fw_type: 0,
        };
        if unsafe { StartDocW(dc, &doc) } <= 0 {
            return Err(last_error(printer, "iniciar el documento"));
        }
        match print_pages(dc, printer, labels, placement) {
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

fn print_pages(
    dc: Handle,
    printer: &str,
    labels: &[RenderedLabel],
    placement: DriverPagePlacement,
) -> Result<()> {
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
            if unsafe { StartPage(dc) } <= 0 {
                return Err(last_error(printer, "iniciar la página"));
            }
            let lines = unsafe {
                SetDIBitsToDevice(
                    dc,
                    placement.dest_x,
                    placement.dest_y,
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
            if unsafe { EndPage(dc) } <= 0 {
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

        // DEVMODEW: 220 bytes con offsets exactos del SDK de Windows.
        assert!(size_of::<DevModeW>() == 220);
        assert!(offset_of!(DevModeW, dm_size) == 68);
        assert!(offset_of!(DevModeW, dm_driver_extra) == 70);
        assert!(offset_of!(DevModeW, dm_fields) == 72);
        assert!(offset_of!(DevModeW, dm_orientation) == 76);
        assert!(offset_of!(DevModeW, dm_paper_size) == 78);
        assert!(offset_of!(DevModeW, dm_paper_length) == 80);
        assert!(offset_of!(DevModeW, dm_paper_width) == 82);
        assert!(offset_of!(DevModeW, dm_form_name) == 102);
        assert!(offset_of!(DevModeW, dm_log_pixels) == 166);
        assert!(offset_of!(DevModeW, dm_bits_per_pel) == 168);
    };
}
