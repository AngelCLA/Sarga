#![cfg(unix)]

//! Pruebas de integración del binario `sarga`.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_sarga");

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "sarga-cli-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    fn script(&self, name: &str, body: &str) -> String {
        let path = self.path(name);
        std::fs::write(&path, body).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn csv(&self) -> PathBuf {
        self.write(
            "productos.csv",
            "name,code,price,copies\nCafé,AB,12.34,2\nAtún,KUUL,15.5,\n",
        )
    }

    fn command(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .env("LABEL_PRINTER_CONFIG", self.path("config.json"))
            .output()
            .unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_string()
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap()
}

fn bmp_width(bytes: &[u8]) -> i32 {
    i32::from_le_bytes(bytes[18..22].try_into().unwrap())
}

fn bmp_height(bytes: &[u8]) -> i32 {
    i32::from_le_bytes(bytes[22..26].try_into().unwrap())
}

fn contains(bytes: &[u8], needle: &str) -> bool {
    bytes
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn ayuda_version_y_errores_de_uso() {
    let scratch = Scratch::new("help");
    let help = scratch.command(&["help"]);
    assert_eq!(code(&help), 0);
    let text = stdout(&help);
    for expected in ["preview", "tspl", "print", "printers", "gui"] {
        assert!(text.contains(expected), "falta {expected} en la ayuda");
    }
    let preview_help = scratch.command(&["help", "preview"]);
    assert_eq!(code(&preview_help), 0);
    assert!(stdout(&preview_help).contains("--width-mm"));
    let version = scratch.command(&["--version"]);
    assert_eq!(code(&version), 0);
    assert!(stdout(&version).starts_with("sarga "));

    let unknown = scratch.command(&["magia"]);
    assert_eq!(code(&unknown), 2);
    assert!(stderr(&unknown).contains("subcomando desconocido"));
    assert!(stderr(&unknown).contains("Usa «sarga help»"));
    let bad_option = scratch.command(&["preview", "x.csv", "--inventada", "1"]);
    assert_eq!(code(&bad_option), 2);
    assert!(stderr(&bad_option).contains("opción desconocida --inventada"));
    let missing_value = scratch.command(&["preview", "x.csv", "--out"]);
    assert_eq!(code(&missing_value), 2);
    assert!(stderr(&missing_value).contains("falta el valor de --out"));
    let missing_input = scratch.command(&["preview"]);
    assert_eq!(code(&missing_input), 2);
    assert!(stderr(&missing_input).contains("falta el archivo de entrada"));
}

#[test]
fn preview_escribe_bmp_con_medidas_fisicas() {
    let scratch = Scratch::new("preview");
    let csv = scratch.csv();
    let out = scratch.path("vista.bmp");
    let output = scratch.command(&[
        "preview",
        csv.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let message = stdout(&output);
    assert!(
        message.starts_with("Vista previa: etiqueta 1/2 «Café»"),
        "{message}"
    );
    assert!(message.contains("400×240 puntos"), "{message}");
    assert!(message.contains("50 × 30 mm a 203 DPI"), "{message}");
    assert!(message.contains(out.to_str().unwrap()), "{message}");
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(&bytes[0..2], b"BM");
    assert_eq!(bmp_width(&bytes), 400);
    assert_eq!(bmp_height(&bytes), 240);

    // La segunda etiqueta se elige con --index y las medidas salen de la config.
    let config = scratch.write(
        "config-60.json",
        r#"{"widthMm": 60, "heightMm": 45, "dpi": 203}"#,
    );
    let out2 = scratch.path("vista2.bmp");
    let second = scratch.command(&[
        "preview",
        csv.to_str().unwrap(),
        "--index",
        "2",
        "--out",
        out2.to_str().unwrap(),
        "--config",
        config.to_str().unwrap(),
    ]);
    assert_eq!(code(&second), 0, "stderr: {}", stderr(&second));
    assert!(
        stdout(&second).contains("etiqueta 2/2 «Atún»"),
        "{}",
        stdout(&second)
    );
    let bytes = std::fs::read(&out2).unwrap();
    assert_eq!(bmp_width(&bytes), 480);
    assert_eq!(bmp_height(&bytes), 360);

    let overflow = scratch.command(&[
        "preview",
        csv.to_str().unwrap(),
        "--index",
        "9",
        "--out",
        out2.to_str().unwrap(),
    ]);
    assert_eq!(code(&overflow), 1);
    assert!(stderr(&overflow).contains("Índice fuera de rango"));
}

#[test]
fn preview_no_imprime_y_reporte_errores_de_dominio() {
    let scratch = Scratch::new("errors");
    let csv = scratch.csv();
    let missing = scratch.command(&["preview", "no-existe.csv"]);
    assert_eq!(code(&missing), 1);
    assert!(stderr(&missing).starts_with("error: "));
    assert!(!stderr(&missing).contains("Usa «sarga help»"));

    // EAN-13 completo en 50×30 mm: no cabe y el mensaje lo explica.
    let ean = scratch.write("ean.csv", "name,code\nCafé,4006381333931\n");
    let overflow = scratch.command(&[
        "preview",
        ean.to_str().unwrap(),
        "--barcode",
        "EAN13",
        "--out",
        scratch.path("x.bmp").to_str().unwrap(),
    ]);
    assert_eq!(code(&overflow), 1);
    assert!(
        stderr(&overflow).contains("no cabe a 203 DPI"),
        "{}",
        stderr(&overflow)
    );

    let bad_copies = scratch.command(&["preview", csv.to_str().unwrap(), "--copies", "0"]);
    assert_eq!(code(&bad_copies), 1);
    assert!(stderr(&bad_copies).contains("Copias: usa un entero de 1 a 500."));
}

#[test]
fn tspl_escribe_el_trabajo_completo() {
    let scratch = Scratch::new("tspl");
    let csv = scratch.csv();
    let out = scratch.path("trabajo.tspl");
    let output = scratch.command(&[
        "tspl",
        csv.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--no-price",
        "--density",
        "12",
    ]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let message = stdout(&output);
    assert!(
        message.starts_with("Trabajo TSPL: 2 productos, 3 etiquetas →"),
        "{message}"
    );
    let job = std::fs::read(&out).unwrap();
    for expected in [
        "SIZE 50.0 mm,30.0 mm\r\n",
        "GAP 2.0 mm,0.0 mm\r\n",
        "DIRECTION 0,0\r\n",
        "DENSITY 12\r\n",
        "SPEED 3\r\n",
        "BITMAP 0,0,50,240,0,",
        "PRINT 1,2\r\n",
        "PRINT 1,1\r\n",
    ] {
        assert!(contains(&job, expected), "falta {expected:?}");
    }
    assert!(
        !contains(&job, "PRINT 1,3"),
        "copias del archivo, no del default"
    );
    let missing_out = scratch.command(&["tspl", csv.to_str().unwrap()]);
    assert_eq!(code(&missing_out), 2);
    assert!(stderr(&missing_out).contains("tspl: falta --out ARCHIVO.tspl"));
}

#[test]
fn print_usa_tspl_por_defecto_sin_flag_mode() {
    let scratch = Scratch::new("print-default-tspl");
    let csv = scratch.csv();
    let device = scratch.write("lp0", "");
    let output = scratch.command(&[
        "print",
        csv.to_str().unwrap(),
        "--target",
        device.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        format!(
            "Enviadas 3 etiquetas a {} (modo tspl)",
            device.to_string_lossy()
        )
    );
    let job = std::fs::read(&device).unwrap();
    assert!(contains(&job, "SIZE 50.0 mm,30.0 mm\r\n"));
    assert!(contains(&job, "BITMAP 0,0,50,240,0,"));
    assert!(job.ends_with(b"PRINT 1,1\r\n"));
}

#[test]
fn print_envia_tspl_al_dispositivo_indicado() {
    let scratch = Scratch::new("print-device");
    let csv = scratch.csv();
    let device = scratch.write("lp0", "");
    let output = scratch.command(&[
        "print",
        csv.to_str().unwrap(),
        "--mode",
        "tspl",
        "--target",
        device.to_str().unwrap(),
    ]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        format!(
            "Enviadas 3 etiquetas a {} (modo tspl)",
            device.to_string_lossy()
        )
    );
    let job = std::fs::read(&device).unwrap();
    assert!(contains(&job, "BITMAP 0,0,50,240,0,"));
    assert!(job.ends_with(b"PRINT 1,1\r\n"));
    // El dispositivo inexistente falla con salida 1.
    let missing = scratch.command(&[
        "print",
        csv.to_str().unwrap(),
        "--mode",
        "tspl",
        "--target",
        scratch.path("no-existe").to_str().unwrap(),
    ]);
    assert_eq!(code(&missing), 1);
    assert!(stderr(&missing).contains("No se pudo abrir la impresora"));
}

#[test]
fn print_en_modo_driver_usa_lp_con_copias() {
    let scratch = Scratch::new("print-driver");
    let csv = scratch.csv();
    let capture = scratch.path("captura");
    std::fs::create_dir_all(&capture).unwrap();
    let lp = scratch.script(
        "lp",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{0}/args'\nfor last; do :; done\ncp \"$last\" '{0}/pagina.bmp'\n",
            capture.display()
        ),
    );
    let config = scratch.write(
        "config.json",
        r#"{"printer": {"mode": "driver", "target": "Etiquetas"}}"#,
    );
    let output = Command::new(BIN)
        .args(["print", csv.to_str().unwrap()])
        .env("LABEL_PRINTER_CONFIG", &config)
        .env("LABEL_PRINTER_LP", &lp)
        .output()
        .unwrap();
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "Enviadas 3 etiquetas a Etiquetas (modo driver)"
    );
    let args = std::fs::read_to_string(capture.join("args")).unwrap();
    let lines: Vec<&str> = args.lines().collect();
    // Primera etiqueta: 2 copias; segunda: 1 copia (copias del CSV).
    assert_eq!(
        lines[0..6],
        ["-d", "Etiquetas", "-n", "2", "-o", "print-scaling=none"]
    );
    let second_job = lines
        .iter()
        .position(|line| *line == "-n")
        .map(|start| lines[start + 1]);
    assert_eq!(lines.iter().filter(|line| **line == "-d").count(), 2);
    assert!(second_job.is_some());
    let page = std::fs::read(capture.join("pagina.bmp")).unwrap();
    assert_eq!(&page[0..2], b"BM");
    assert_eq!(bmp_width(&page), 400);
    assert_eq!(bmp_height(&page), 240);
}

#[test]
fn printers_lista_las_colas_del_sistema() {
    let scratch = Scratch::new("printers");
    let lpstat = scratch.script(
        "lpstat",
        "#!/bin/sh\n[ \"$1\" = \"-e\" ] || exit 9\nprintf 'Etiquetas\\nZebra\\n'\n",
    );
    let output = Command::new(BIN)
        .args(["printers"])
        .env("LABEL_PRINTER_CONFIG", scratch.path("config.json"))
        .env("LABEL_PRINTER_LPSTAT", &lpstat)
        .output()
        .unwrap();
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "Etiquetas\nZebra");
    let empty = scratch.script("lpstat-vacio", "#!/bin/sh\nexit 0\n");
    let output = Command::new(BIN)
        .args(["printers"])
        .env("LABEL_PRINTER_CONFIG", scratch.path("config.json"))
        .env("LABEL_PRINTER_LPSTAT", &empty)
        .output()
        .unwrap();
    assert_eq!(code(&output), 0);
    assert_eq!(stdout(&output), "No hay impresoras instaladas.");
}

#[test]
fn json_de_entrada_y_overrides_de_configuracion() {
    let scratch = Scratch::new("json");
    let input = scratch.write(
        "productos.json",
        r#"[{"name":"Arroz","code":"7","price":"25.00","copies":1}]"#,
    );
    let out = scratch.path("job.tspl");
    let output = scratch.command(&[
        "tspl",
        input.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--width-mm",
        "60",
        "--height-mm",
        "45",
        "--media",
        "continuous",
        "--speed",
        "2",
        "--no-code",
    ]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let job = std::fs::read(&out).unwrap();
    assert!(contains(&job, "SIZE 60.0 mm,45.0 mm\r\n"));
    assert!(contains(&job, "GAP 0.0 mm,0.0 mm\r\n"));
    assert!(contains(&job, "SPEED 2\r\n"));
    assert!(contains(&job, "BITMAP 0,0,60,360,0,"));

    let bad_media = scratch.command(&[
        "tspl",
        input.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--media",
        "rollo",
    ]);
    assert_eq!(code(&bad_media), 2);
    assert!(stderr(&bad_media).contains("soporte no compatible"));
}

#[test]
fn configuracion_danada_no_se_toca_y_bloquea_el_envio() {
    let scratch = Scratch::new("corrupt-config");
    let config = scratch.write("config.json", "{roto");
    let csv = scratch.csv();
    let output = scratch.command(&["print", csv.to_str().unwrap()]);
    assert_eq!(code(&output), 1);
    assert!(stderr(&output).contains("No se pudieron leer las preferencias de etiquetas"));
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "{roto");
}

#[test]
fn tspl_rechaza_index_no_documentado() {
    let scratch = Scratch::new("tspl-index");
    let csv = scratch.csv();
    let out = scratch.path("job.tspl");
    let output = scratch.command(&[
        "tspl",
        csv.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--index",
        "2",
    ]);
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("opción desconocida --index"));
    assert!(!out.exists());
}

#[test]
fn destino_tcp_malformado_se_rechaza_con_mensaje_claro() {
    let scratch = Scratch::new("bad-tcp");
    let csv = scratch.csv();
    for target in ["tcp://host:0", "host:0", "host:70000"] {
        let output = scratch.command(&[
            "print",
            csv.to_str().unwrap(),
            "--mode",
            "tspl",
            "--target",
            target,
        ]);
        assert_eq!(code(&output), 1, "destino {target}");
        assert!(
            stderr(&output).contains("Destino TCP inválido"),
            "{}",
            stderr(&output)
        );
    }
}
