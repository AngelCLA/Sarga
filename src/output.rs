use std::net::{Shutdown, TcpStream, ToSocketAddrs};
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(not(unix))]
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::config::{LabelConfig, PrinterConfig, PrinterMode};
use crate::error::{Error, Result};
use crate::layout::RenderedLabel;
use crate::require;
use crate::tspl;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(unix)]
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Destino resuelto de impresión.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// Impresora de red que escucha TSPL en un puerto TCP (normalmente 9100).
    Tcp { host: String, port: u16 },
    /// Dispositivo o archivo al que se escriben los bytes TSPL tal cual.
    Device(PathBuf),
    /// Cola de impresión que recibe el TSPL como trabajo RAW.
    RawQueue(String),
    /// Cola del driver del sistema: recibe la etiqueta rasterizada (BMP/GDI).
    DriverQueue(String),
}

/// Herramienta `lp`/`lpstat` usada en sistemas tipo Unix. Se puede sustituir
/// con la variable `LABEL_PRINTER_LP` o `LABEL_PRINTER_LPSTAT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LpTool {
    pub program: String,
}

impl Default for LpTool {
    fn default() -> Self {
        Self {
            program: std::env::var("LABEL_PRINTER_LP").unwrap_or_else(|_| "lp".to_string()),
        }
    }
}

impl LpTool {
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
        }
    }
}

/// Traduce la configuración de impresora a un destino concreto.
///
/// En modo `tspl`: `tcp://host[:puerto]`, `host:puerto`, una ruta de
/// dispositivo (`/dev/usb/lp0`) o el nombre de una cola que recibe RAW.
/// En modo `driver`: el nombre de la cola de impresión del sistema.
pub fn resolve_endpoint(printer: &PrinterConfig) -> Result<Endpoint> {
    let target = printer.target.trim();
    require!(
        !target.is_empty(),
        "Configura la impresora de etiquetas con --target o en Configuración."
    );
    match printer.mode {
        PrinterMode::Driver => Ok(Endpoint::DriverQueue(target.to_string())),
        PrinterMode::Tspl => {
            if let Some(rest) = target.strip_prefix("tcp://") {
                return parse_tcp_target(rest);
            }
            if target.starts_with('/') || target.starts_with("\\\\") {
                return Ok(Endpoint::Device(PathBuf::from(target)));
            }
            if target.contains(':') {
                let (host, port) = split_host_port(target).ok_or_else(|| {
                    Error::new(format!(
                        "Destino TCP inválido «{target}»: usa host:puerto (1–65535) o tcp://host:puerto."
                    ))
                })?;
                return Ok(Endpoint::Tcp { host, port });
            }
            Ok(Endpoint::RawQueue(target.to_string()))
        }
    }
}

fn parse_tcp_target(target: &str) -> Result<Endpoint> {
    if let Some((host, port)) = split_host_port(target) {
        return Ok(Endpoint::Tcp { host, port });
    }
    let host = target.trim();
    require!(
        !host.is_empty() && !host.contains('/') && !host.contains(':'),
        "Destino TCP inválido: usa tcp://host:puerto (puerto 1–65535)."
    );
    Ok(Endpoint::Tcp {
        host: host.to_string(),
        port: 9100,
    })
}

fn split_host_port(target: &str) -> Option<(String, u16)> {
    let (host, port) = target.rsplit_once(':')?;
    if host.is_empty() || host.contains('/') {
        return None;
    }
    if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let port: u16 = port.parse().ok()?;
    if port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

/// Imprime las etiquetas ya rasterizadas por la vía configurada.
pub fn print_labels(config: &LabelConfig, labels: &[RenderedLabel]) -> Result<()> {
    config.validate()?;
    require!(
        !labels.is_empty(),
        "Agrega al menos un producto para etiquetar."
    );
    let endpoint = resolve_endpoint(&config.printer)?;
    match config.printer.mode {
        PrinterMode::Tspl => {
            let job = tspl::encode_job(labels, config)?;
            send_tspl_job(&endpoint, &job)
        }
        PrinterMode::Driver => {
            let paper = DriverPaperTenthsMm::from_mm(config.width_mm, config.height_mm)?;
            driver_pages(&endpoint, labels, config.dpi, paper)
        }
    }
}

/// Envía un trabajo TSPL completo al destino indicado.
pub fn send_tspl_job(endpoint: &Endpoint, job: &[u8]) -> Result<()> {
    require!(!job.is_empty(), "Trabajo de impresión vacío.");
    match endpoint {
        Endpoint::Tcp { host, port } => send_tcp(host, *port, job),
        Endpoint::Device(path) => {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .map_err(|error| {
                    Error::new(format!(
                        "No se pudo abrir la impresora {}: {error}",
                        path.display()
                    ))
                })?;
            file.write_all(job)
                .and_then(|_| file.flush())
                .map_err(|error| {
                    Error::new(format!(
                        "No se pudo escribir en la impresora {}: {error}",
                        path.display()
                    ))
                })
        }
        Endpoint::RawQueue(queue) => spool_raw_with(queue, job, &LpTool::default()),
        Endpoint::DriverQueue(_) => Err(Error::new(
            "El modo TSPL no usa colas del driver: usa un dispositivo, host:puerto o una cola RAW.",
        )),
    }
}

fn send_tcp(host: &str, port: u16, job: &[u8]) -> Result<()> {
    let address = (host, port)
        .to_socket_addrs()
        .map_err(|error| {
            Error::new(format!(
                "No se pudo resolver la impresora {host}:{port}: {error}"
            ))
        })?
        .next()
        .ok_or_else(|| Error::new(format!("No se pudo resolver la impresora {host}:{port}.")))?;
    let mut stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(|error| {
        Error::new(format!(
            "No se pudo conectar a la impresora {host}:{port}: {error}"
        ))
    })?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    stream.write_all(job).map_err(|error| {
        Error::new(format!(
            "No se pudo enviar el trabajo a la impresora {host}:{port}: {error}"
        ))
    })?;
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
    Ok(())
}

use std::io::Write;

/// Tamaño físico de página en décimas de milímetro (`0.1 mm`) para `DEVMODEW`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DriverPaperTenthsMm {
    pub width: i16,
    pub height: i16,
}

impl DriverPaperTenthsMm {
    pub fn from_mm(width_mm: f64, height_mm: f64) -> Result<Self> {
        require!(
            width_mm.is_finite() && height_mm.is_finite() && width_mm > 0.0 && height_mm > 0.0,
            "Dimensiones de etiqueta inválidas."
        );
        let width = (width_mm * 10.0).round();
        let height = (height_mm * 10.0).round();
        require!(
            (1.0..=f64::from(i16::MAX)).contains(&width)
                && (1.0..=f64::from(i16::MAX)).contains(&height),
            "Dimensiones de etiqueta fuera de rango para el driver."
        );
        Ok(Self {
            width: width as i16,
            height: height as i16,
        })
    }

    pub fn from_bitmap_dots(width_dots: u32, height_dots: u32, dpi: u32) -> Result<Self> {
        require!(
            (100..=600).contains(&dpi),
            "Resolución: usa de 100 a 600 DPI."
        );
        let width_mm = f64::from(width_dots) * 25.4 / f64::from(dpi);
        let height_mm = f64::from(height_dots) * 25.4 / f64::from(dpi);
        Self::from_mm(width_mm, height_mm)
    }
}

/// Métricas del contexto de impresión del driver (`GetDeviceCaps` en Windows GDI).
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DriverDeviceCaps {
    pub dpi_x: i32,
    pub dpi_y: i32,
    pub horz_res: i32,
    pub vert_res: i32,
    pub physical_width: i32,
    pub physical_height: i32,
    pub physical_offset_x: i32,
    pub physical_offset_y: i32,
}

/// Destino en puntos dentro del contexto del driver para alinear el origen
/// físico `(0, 0)` del bitmap con la esquina física de la etiqueta.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DriverPagePlacement {
    pub dest_x: i32,
    pub dest_y: i32,
}

/// Valida que el contexto del driver coincida en DPI y tamaño de etiqueta
/// (evitando arrastre de varias etiquetas o desplazamiento cuando un driver
/// ignora el tamaño solicitado) y calcula la compensación del margen físico.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn validate_driver_device_caps(
    printer: &str,
    caps: &DriverDeviceCaps,
    bitmap_width: u32,
    bitmap_height: u32,
    dpi: u32,
) -> Result<DriverPagePlacement> {
    require!(
        caps.dpi_x == dpi as i32 && caps.dpi_y == dpi as i32,
        "El driver de «{}» reporta {}×{} DPI y la etiqueta está configurada a {} DPI; ajusta la resolución en Configuración.",
        printer,
        caps.dpi_x,
        caps.dpi_y,
        dpi
    );
    let page_width = if caps.physical_width > 0 {
        caps.physical_width
    } else {
        caps.horz_res
    };
    let page_height = if caps.physical_height > 0 {
        caps.physical_height
    } else {
        caps.vert_res
    };
    if page_width > 0 && page_height > 0 {
        let min_tol = ((2.0 * f64::from(dpi)) / 25.4).ceil() as i32;
        let max_tol = ((5.0 * f64::from(dpi)) / 25.4).ceil() as i32;
        let expected_w = bitmap_width as i32;
        let expected_h = bitmap_height as i32;
        let width_ok = ((expected_w - min_tol)..=(expected_w + max_tol)).contains(&page_width);
        let height_ok = ((expected_h - min_tol)..=(expected_h + max_tol)).contains(&page_height);
        if !width_ok || !height_ok {
            let driver_w_mm = f64::from(page_width) * 25.4 / f64::from(dpi);
            let driver_h_mm = f64::from(page_height) * 25.4 / f64::from(dpi);
            let label_w_mm = f64::from(bitmap_width) * 25.4 / f64::from(dpi);
            let label_h_mm = f64::from(bitmap_height) * 25.4 / f64::from(dpi);
            return Err(Error::new(format!(
                "El driver de «{printer}» usa papel de {driver_w_mm:.0}×{driver_h_mm:.0} mm y la etiqueta mide {label_w_mm:.0}×{label_h_mm:.0} mm; configura ese tamaño en las preferencias del driver o cambia a «TSPL2 directo»."
            )));
        }
    }
    Ok(DriverPagePlacement {
        dest_x: -caps.physical_offset_x.max(0),
        dest_y: -caps.physical_offset_y.max(0),
    })
}

/// Impresión por el driver del sistema: entrega cada etiqueta rasterizada
/// (1 bit por punto, resolución en metadatos) como una página de la cola.
pub fn send_driver_pages(endpoint: &Endpoint, labels: &[RenderedLabel], dpi: u32) -> Result<()> {
    require!(
        !labels.is_empty(),
        "Agrega al menos un producto para etiquetar."
    );
    match endpoint {
        Endpoint::DriverQueue(_) => {
            let first = &labels[0].bitmap;
            let paper = DriverPaperTenthsMm::from_bitmap_dots(first.width(), first.height(), dpi)?;
            driver_pages(endpoint, labels, dpi, paper)
        }
        _ => Err(Error::new(
            "El modo driver necesita una cola de impresión del sistema.",
        )),
    }
}

#[cfg(unix)]
fn driver_pages(
    endpoint: &Endpoint,
    labels: &[RenderedLabel],
    dpi: u32,
    _paper: DriverPaperTenthsMm,
) -> Result<()> {
    driver_pages_with(endpoint, labels, dpi, &LpTool::default())
}

#[cfg(windows)]
fn driver_pages(
    endpoint: &Endpoint,
    labels: &[RenderedLabel],
    dpi: u32,
    paper: DriverPaperTenthsMm,
) -> Result<()> {
    let Endpoint::DriverQueue(queue) = endpoint else {
        return Err(Error::new(
            "El modo driver necesita una cola de impresión del sistema.",
        ));
    };
    crate::win::print_bmp_pages_with_paper(queue, labels, dpi, paper)
}

/// Variante de `driver_pages` con ruta explícita de `lp` (pruebas).
#[cfg(unix)]
pub fn driver_pages_with(
    endpoint: &Endpoint,
    labels: &[RenderedLabel],
    dpi: u32,
    lp: &LpTool,
) -> Result<()> {
    let Endpoint::DriverQueue(queue) = endpoint else {
        return Err(Error::new(
            "El modo driver necesita una cola de impresión del sistema.",
        ));
    };
    for label in labels {
        let path = temp_path("bmp");
        let bitmap = label.bitmap.bmp(dpi);
        std::fs::write(&path, &bitmap).map_err(|error| {
            Error::new(format!("No se pudo escribir la etiqueta temporal: {error}"))
        })?;
        let copies = label.copies.to_string();
        let file = path.to_string_lossy().into_owned();
        let result = run_lp(
            lp,
            &[
                "-d",
                queue,
                "-n",
                &copies,
                "-o",
                "print-scaling=none",
                &file,
            ],
            None,
        );
        let _ = std::fs::remove_file(&path);
        result?;
    }
    Ok(())
}

/// Envía un trabajo RAW a una cola del sistema.
#[cfg(unix)]
pub fn spool_raw_with(queue: &str, job: &[u8], lp: &LpTool) -> Result<()> {
    run_lp(lp, &["-d", queue, "-o", "raw"], Some(job))
}

/// Envía un trabajo RAW a una cola de impresión de Windows.
#[cfg(windows)]
pub fn spool_raw_with(queue: &str, job: &[u8], _lp: &LpTool) -> Result<()> {
    crate::win::raw_spool(queue, job)
}

/// Lanza un proceso reintentando el error transitorio `ETXTBSY` (código 26),
/// que ocurre si otro proceso acaba de escribir el ejecutable.
#[cfg(unix)]
fn spawn_unix(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    for attempt in 0..5 {
        match command.spawn() {
            Ok(child) => return Ok(child),
            Err(error) if attempt < 4 && error.raw_os_error() == Some(26) => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("el bucle siempre retorna")
}

#[cfg(unix)]
fn run_lp(lp: &LpTool, args: &[&str], stdin_bytes: Option<&[u8]>) -> Result<()> {
    use std::process::{Command, Stdio};

    let mut command = Command::new(&lp.program);
    command.args(args);
    command.stdout(Stdio::null()).stderr(Stdio::piped());
    command.stdin(if stdin_bytes.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = spawn_unix(&mut command)
        .map_err(|error| Error::new(format!("No se pudo ejecutar {}: {error}", lp.program)))?;
    if let Some(bytes) = stdin_bytes
        && let Some(mut stdin) = child.stdin.take()
    {
        // Si la cola cierra la entrada antes de tiempo, el código de salida
        // y stderr explican el fallo.
        let _ = stdin.write_all(bytes);
    }
    let output = child.wait_with_output()?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(Error::new(format!(
        "La cola de impresión rechazó el trabajo ({}): {stderr}",
        output.status
    )))
}

/// Impresoras instaladas en el sistema según `lpstat`.
#[cfg(unix)]
pub fn list_printers() -> Result<Vec<String>> {
    let program = std::env::var("LABEL_PRINTER_LPSTAT").unwrap_or_else(|_| "lpstat".to_string());
    list_printers_with(&program)
}

#[cfg(unix)]
pub fn list_printers_with(program: &str) -> Result<Vec<String>> {
    use std::process::{Command, Stdio};

    let mut command = Command::new(program);
    command
        .arg("-e")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = spawn_unix(&mut command)
        .map_err(|error| Error::new(format!("No se pudo ejecutar {program}: {error}")))?;
    let output = child.wait_with_output()?;
    require!(
        output.status.success(),
        "No se pudieron listar las impresoras del sistema: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let mut printers: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect();
    printers.sort();
    printers.dedup();
    Ok(printers)
}

/// Impresoras instaladas en Windows según la cola de impresión.
#[cfg(windows)]
pub fn list_printers() -> Result<Vec<String>> {
    crate::win::list_printers()
}

/// Ruta temporal única para entregar una página al driver.
#[cfg(unix)]
fn temp_path(extension: &str) -> PathBuf {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "label-printer-{}-{counter}.{extension}",
        std::process::id()
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::config::PrinterConfig;
    use crate::raster::Bitmap;
    use std::io::Read;
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "label-printer-output-{}-{}-{name}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn script(dir: &std::path::Path, name: &str, body: &str) -> String {
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn label(copies: u32) -> RenderedLabel {
        let mut bitmap = Bitmap::new(16, 8);
        bitmap.set_ink(0, 0);
        RenderedLabel { bitmap, copies }
    }

    #[test]
    fn destinos_se_resuelven_segun_modo_y_formato() {
        let tspl = |target: &str| {
            resolve_endpoint(&PrinterConfig {
                mode: PrinterMode::Tspl,
                target: target.to_string(),
            })
            .unwrap()
        };
        assert_eq!(
            tspl("tcp://192.168.1.50"),
            Endpoint::Tcp {
                host: "192.168.1.50".into(),
                port: 9100
            }
        );
        assert_eq!(
            tspl("tcp://192.168.1.50:9101"),
            Endpoint::Tcp {
                host: "192.168.1.50".into(),
                port: 9101
            }
        );
        assert_eq!(
            tspl("192.168.1.50:9100"),
            Endpoint::Tcp {
                host: "192.168.1.50".into(),
                port: 9100
            }
        );
        assert_eq!(
            tspl("/dev/usb/lp0"),
            Endpoint::Device("/dev/usb/lp0".into())
        );
        assert_eq!(
            tspl("HOLYHAH 3B-365B"),
            Endpoint::RawQueue("HOLYHAH 3B-365B".into())
        );
        assert_eq!(
            resolve_endpoint(&PrinterConfig {
                mode: PrinterMode::Driver,
                target: "Etiquetas".into()
            })
            .unwrap(),
            Endpoint::DriverQueue("Etiquetas".into())
        );
        for bad in [
            "",
            "  ",
            "tcp://",
            "tcp://host:0",
            "host:0",
            "host:70000",
            "tcp://host/path",
            "tcp://host:9100:extra",
        ] {
            assert!(
                resolve_endpoint(&PrinterConfig {
                    mode: PrinterMode::Tspl,
                    target: bad.into()
                })
                .is_err(),
                "destino {bad:?} debe rechazarse"
            );
        }
        assert!(
            resolve_endpoint(&PrinterConfig {
                mode: PrinterMode::Driver,
                target: "   ".into()
            })
            .is_err()
        );
    }

    #[test]
    fn tcp_entrega_el_trabajo_completo() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, receiver) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            stream.read_to_end(&mut received).unwrap();
            sender.send(received).unwrap();
        });
        let job = tspl::encode_job(&[label(1)], &LabelConfig::default()).unwrap();
        let endpoint = Endpoint::Tcp {
            host: "127.0.0.1".into(),
            port,
        };
        send_tspl_job(&endpoint, &job).unwrap();
        let received = receiver.recv().unwrap();
        server.join().unwrap();
        assert_eq!(received, job);
    }

    #[test]
    fn dispositivo_escribe_el_trabajo_tal_cual() {
        let dir = scratch_dir("device");
        let path = dir.join("lp0");
        std::fs::write(&path, b"").unwrap();
        let job = b"PRINT 1,1\r\n";
        send_tspl_job(&Endpoint::Device(path.clone()), job).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), job);
        assert!(send_tspl_job(&Endpoint::Device(dir.join("no-existe")), job).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cola_raw_envia_datos_por_stdin_con_opcion_raw() {
        let dir = scratch_dir("raw");
        let lp = script(
            &dir,
            "lp",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}/args'\ncat > '{0}/stdin'\n",
                dir.display()
            ),
        );
        spool_raw_with("Etiquetas", b"job-raw", &LpTool::new(lp)).unwrap();
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert_eq!(args, "-d\nEtiquetas\n-o\nraw\n");
        assert_eq!(std::fs::read(dir.join("stdin")).unwrap(), b"job-raw");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cola_rechazada_produce_error_con_stderr() {
        let dir = scratch_dir("lpfail");
        let lp = script(&dir, "lp", "#!/bin/sh\necho 'sin impresora' >&2\nexit 1\n");
        let error = spool_raw_with("Etiquetas", b"x", &LpTool::new(lp)).unwrap_err();
        assert!(
            error.message().contains("sin impresora"),
            "{}",
            error.message()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn driver_envia_bmp_con_copias_y_sin_escalado() {
        let dir = scratch_dir("driver");
        let lp = script(
            &dir,
            "lp",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}/args'\nfor last; do :; done\ncp \"$last\" '{0}/page.bmp'\n",
                dir.display()
            ),
        );
        driver_pages_with(
            &Endpoint::DriverQueue("Etiquetas".into()),
            &[label(3)],
            203,
            &LpTool::new(lp),
        )
        .unwrap();
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        let lines: Vec<&str> = args.lines().collect();
        assert_eq!(lines[0], "-d");
        assert_eq!(lines[1], "Etiquetas");
        assert_eq!(lines[2], "-n");
        assert_eq!(lines[3], "3");
        assert_eq!(lines[4], "-o");
        assert_eq!(lines[5], "print-scaling=none");
        assert!(lines[6].ends_with(".bmp"));
        let page = std::fs::read(dir.join("page.bmp")).unwrap();
        assert_eq!(&page[0..2], b"BM");
        assert_eq!(i32::from_le_bytes(page[18..22].try_into().unwrap()), 16);
        assert_eq!(i32::from_le_bytes(page[22..26].try_into().unwrap()), 8);
        // El temporal se borra después de enviarlo.
        assert!(!std::path::Path::new(&lines[6]).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn listar_impresoras_ordenado_y_sin_duplicados() {
        let dir = scratch_dir("lpstat");
        let lpstat = script(
            &dir,
            "lpstat",
            "#!/bin/sh\nprintf 'Zebra LP2844\\nEtiquetas\\nZebra LP2844\\n\\n'\n",
        );
        let printers = list_printers_with(&lpstat).unwrap();
        assert_eq!(
            printers,
            vec!["Etiquetas".to_string(), "Zebra LP2844".to_string()]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn print_labels_envia_tspl_o_driver() {
        let dir = scratch_dir("print-labels");
        let device = dir.join("lp0");
        std::fs::write(&device, b"").unwrap();
        let config = LabelConfig {
            printer: PrinterConfig {
                mode: PrinterMode::Tspl,
                target: device.to_string_lossy().into_owned(),
            },
            ..LabelConfig::default()
        };
        print_labels(&config, &[label(1)]).unwrap();
        let expected = tspl::encode_job(&[label(1)], &config).unwrap();
        assert_eq!(std::fs::read(&device).unwrap(), expected);
        // Modo driver con cola: usa el script `lp` indicado.
        let lp = script(
            &dir,
            "lp",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}/args'\n",
                dir.display()
            ),
        );
        // El modo driver con cola entrega BMP al `lp` del sistema.
        driver_pages_with(
            &Endpoint::DriverQueue("Etiquetas".into()),
            &[label(1)],
            203,
            &LpTool::new(lp),
        )
        .unwrap();
        assert!(
            std::fs::read_to_string(dir.join("args"))
                .unwrap()
                .contains("-d\nEtiquetas\n")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn geometria_y_validacion_gdi_del_driver_detecta_papel_incorrecto_y_compensa_margen() {
        let paper = DriverPaperTenthsMm::from_mm(50.0, 30.0).unwrap();
        assert_eq!(
            paper,
            DriverPaperTenthsMm {
                width: 500,
                height: 300
            }
        );
        assert_eq!(
            DriverPaperTenthsMm::from_bitmap_dots(400, 240, 203).unwrap(),
            DriverPaperTenthsMm {
                width: 500,
                height: 300
            }
        );

        let negotiated_ok = DriverDeviceCaps {
            dpi_x: 203,
            dpi_y: 203,
            horz_res: 376,
            vert_res: 224,
            physical_width: 400,
            physical_height: 240,
            physical_offset_x: 12,
            physical_offset_y: 8,
        };
        let placement =
            validate_driver_device_caps("HOLYHAH 3B-365B", &negotiated_ok, 400, 240, 203).unwrap();
        assert_eq!(
            placement,
            DriverPagePlacement {
                dest_x: -12,
                dest_y: -8,
            }
        );

        // Si el driver ignora DEVMODEW y mantiene su papel por defecto (76×130 mm = 608×1039 puntos),
        // se aborta antes de StartDocW para no arrastrar 4 etiquetas ni imprimir desplazado.
        let unnegotiated_76x130 = DriverDeviceCaps {
            physical_width: 608,
            physical_height: 1039,
            horz_res: 608,
            vert_res: 1039,
            physical_offset_x: 0,
            physical_offset_y: 0,
            ..negotiated_ok
        };
        let err =
            validate_driver_device_caps("HOLYHAH 3B-365B", &unnegotiated_76x130, 400, 240, 203)
                .unwrap_err();
        assert!(err.message().contains("76×130 mm"), "{}", err.message());
        assert!(err.message().contains("50×30 mm"), "{}", err.message());
        assert!(err.message().contains("TSPL2 directo"), "{}", err.message());

        // También rechaza discrepancia de DPI.
        let wrong_dpi = DriverDeviceCaps {
            dpi_x: 300,
            dpi_y: 300,
            ..negotiated_ok
        };
        let dpi_err =
            validate_driver_device_caps("HOLYHAH 3B-365B", &wrong_dpi, 400, 240, 203).unwrap_err();
        assert!(
            dpi_err.message().contains("300×300 DPI"),
            "{}",
            dpi_err.message()
        );
    }
}
