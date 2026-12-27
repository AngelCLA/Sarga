use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use label_printer::barcode::BarcodeType;
use label_printer::config::{LabelConfig, MediaType, PrinterMode};
use label_printer::error::Error;
use label_printer::font::TextFont;
use label_printer::layout::{RenderedLabel, render_batch};
use label_printer::model::LabelItem;
use label_printer::{import, output, store, tspl};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const COMMON_FLAGS: &[&str] = &[
    "config",
    "font",
    "copies",
    "barcode",
    "width-mm",
    "height-mm",
    "margin-mm",
    "offset-x-mm",
    "offset-y-mm",
    "dpi",
    "media",
    "gap-mm",
    "density",
    "speed",
    "mode",
    "target",
];
const COMMON_SWITCHES: &[&str] = &["no-name", "no-price", "no-code"];

/// Fallo de la línea de comandos: error de dominio (salida 1) o de uso (salida 2).
#[derive(Debug)]
enum Failure {
    Domain(Error),
    Usage(String),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Failure::Domain(error)
    }
}

type CliResult<T> = std::result::Result<T, Failure>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Domain(error)) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
        Err(Failure::Usage(message)) => {
            eprintln!("error: {message}");
            eprintln!("Usa «sarga help».");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> CliResult<()> {
    let Some(first) = args.first() else {
        return gui_command(&Parsed::default());
    };
    let rest = &args[1..];
    match first.as_str() {
        "help" | "--help" | "-h" => {
            print_help(rest.first().map(String::as_str));
            Ok(())
        }
        "--version" | "-V" | "version" => {
            println!("sarga {VERSION}");
            Ok(())
        }
        "gui" => {
            let parsed = Parsed::parse(rest, &["config", "font"], &[])?;
            parsed.expect_no_positional("gui")?;
            gui_command(&parsed)
        }
        "printers" => {
            let parsed = Parsed::parse(rest, &[], &[])?;
            parsed.expect_no_positional("printers")?;
            printers_command()
        }
        "preview" => preview_command(&Parsed::parse(
            rest,
            &with_out_and_index(COMMON_FLAGS),
            COMMON_SWITCHES,
        )?),
        "tspl" => tspl_command(&Parsed::parse(
            rest,
            &with_out(COMMON_FLAGS),
            COMMON_SWITCHES,
        )?),
        "print" => print_command(&Parsed::parse(rest, COMMON_FLAGS, COMMON_SWITCHES)?),
        other => Err(Failure::Usage(format!("subcomando desconocido «{other}»"))),
    }
}

fn with_out(flags: &[&'static str]) -> Vec<&'static str> {
    let mut all = flags.to_vec();
    all.push("out");
    all
}

/// `--index` elige la etiqueta en `preview`; `tspl` siempre codifica el lote.
fn with_out_and_index(flags: &[&'static str]) -> Vec<&'static str> {
    let mut all = with_out(flags);
    all.push("index");
    all
}

#[derive(Default)]
struct Parsed {
    flags: BTreeMap<String, String>,
    switches: BTreeSet<String>,
    positional: Vec<String>,
}

impl Parsed {
    fn parse(
        args: &[String],
        allowed_flags: &[&str],
        allowed_switches: &[&str],
    ) -> CliResult<Self> {
        let mut parsed = Parsed::default();
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if let Some(rest) = arg.strip_prefix("--") {
                let (key, inline) = match rest.split_once('=') {
                    Some((key, value)) => (key, Some(value.to_string())),
                    None => (rest, None),
                };
                if allowed_switches.contains(&key) {
                    if inline.is_some() {
                        return Err(Failure::Usage(format!("--{key} no lleva valor")));
                    }
                    parsed.switches.insert(key.to_string());
                    continue;
                }
                if !allowed_flags.contains(&key) {
                    return Err(Failure::Usage(format!("opción desconocida --{key}")));
                }
                let value = match inline {
                    Some(value) => value,
                    None => iter
                        .next()
                        .cloned()
                        .ok_or_else(|| Failure::Usage(format!("falta el valor de --{key}")))?,
                };
                if parsed.flags.insert(key.to_string(), value).is_some() {
                    return Err(Failure::Usage(format!("--{key} está repetida")));
                }
            } else if arg.starts_with('-') && arg.len() > 1 {
                return Err(Failure::Usage(format!("opción desconocida {arg}")));
            } else {
                parsed.positional.push(arg.clone());
            }
        }
        Ok(parsed)
    }

    fn flag(&self, key: &str) -> Option<&str> {
        self.flags.get(key).map(String::as_str)
    }

    fn switch(&self, key: &str) -> bool {
        self.switches.contains(key)
    }

    fn expect_no_positional(&self, command: &str) -> CliResult<()> {
        if self.positional.is_empty() {
            Ok(())
        } else {
            Err(Failure::Usage(format!(
                "{command}: sobran argumentos ({})",
                self.positional.join(" ")
            )))
        }
    }

    fn required_positional(&self, command: &str, what: &str) -> CliResult<&str> {
        match self.positional.as_slice() {
            [one] => Ok(one.as_str()),
            [] => Err(Failure::Usage(format!("{command}: falta {what}"))),
            _ => Err(Failure::Usage(format!(
                "{command}: sobran argumentos ({})",
                self.positional.join(" ")
            ))),
        }
    }
}

fn number(value: &str, option: &str, unit: &str) -> CliResult<f64> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())
        .ok_or_else(|| {
            Failure::Usage(format!(
                "valor inválido para --{option}: usa un número en {unit}"
            ))
        })
}

fn integer(value: &str, option: &str) -> CliResult<u32> {
    value
        .trim()
        .parse::<u32>()
        .map_err(|_| Failure::Usage(format!("valor inválido para --{option}: usa un entero")))
}

/// Configuración efectiva del comando: archivo local más las opciones dadas.
struct Prepared {
    config: LabelConfig,
    default_copies: u32,
}

fn prepare(options: &Parsed) -> CliResult<Prepared> {
    let config_path = options
        .flag("config")
        .map(PathBuf::from)
        .unwrap_or_else(store::config_file_path);
    let mut config = store::load_config(&config_path)?;
    if let Some(value) = options.flag("width-mm") {
        config.width_mm = number(value, "width-mm", "mm")?;
    }
    if let Some(value) = options.flag("height-mm") {
        config.height_mm = number(value, "height-mm", "mm")?;
    }
    if let Some(value) = options.flag("margin-mm") {
        config.margin_mm = number(value, "margin-mm", "mm")?;
    }
    if let Some(value) = options.flag("offset-x-mm") {
        config.offset_x_mm = number(value, "offset-x-mm", "mm")?;
    }
    if let Some(value) = options.flag("offset-y-mm") {
        config.offset_y_mm = number(value, "offset-y-mm", "mm")?;
    }
    if let Some(value) = options.flag("gap-mm") {
        config.gap_mm = number(value, "gap-mm", "mm")?;
    }
    if let Some(value) = options.flag("dpi") {
        config.dpi = integer(value, "dpi")?;
    }
    if let Some(value) = options.flag("density") {
        config.density = u8::try_from(integer(value, "density")?).map_err(|_| {
            Failure::Usage("valor inválido para --density: usa un entero de 0 a 15".into())
        })?;
    }
    if let Some(value) = options.flag("speed") {
        config.speed = u8::try_from(integer(value, "speed")?).map_err(|_| {
            Failure::Usage("valor inválido para --speed: usa un entero de 1 a 10".into())
        })?;
    }
    if let Some(value) = options.flag("barcode") {
        config.barcode = match value.trim().to_ascii_lowercase().as_str() {
            "code128" => BarcodeType::Code128,
            "ean13" => BarcodeType::Ean13,
            other => {
                return Err(Failure::Usage(format!(
                    "simbología no compatible «{other}»: usa CODE128 o EAN13"
                )));
            }
        };
    }
    if let Some(value) = options.flag("media") {
        config.media = match value.trim().to_ascii_lowercase().as_str() {
            "gap" => MediaType::Gap,
            "blackmark" => MediaType::BlackMark,
            "continuous" => MediaType::Continuous,
            other => {
                return Err(Failure::Usage(format!(
                    "soporte no compatible «{other}»: usa gap, blackMark o continuous"
                )));
            }
        };
    }
    if let Some(value) = options.flag("mode") {
        config.printer.mode = match value.trim().to_ascii_lowercase().as_str() {
            "driver" => PrinterMode::Driver,
            "tspl" => PrinterMode::Tspl,
            other => {
                return Err(Failure::Usage(format!(
                    "modo desconocido «{other}»: usa driver o tspl"
                )));
            }
        };
    }
    if let Some(value) = options.flag("target") {
        config.printer.target = value.trim().to_string();
    }
    if let Some(value) = options.flag("font") {
        config.font_path = Some(value.to_string());
    }
    if options.switch("no-name") {
        config.show_name = false;
    }
    if options.switch("no-price") {
        config.show_price = false;
    }
    if options.switch("no-code") {
        config.show_code = false;
    }
    let default_copies = match options.flag("copies") {
        Some(value) => {
            let copies = integer(value, "copies")?;
            if !(1..=500).contains(&copies) {
                return Err(Failure::Domain(Error::new(
                    "Copias: usa un entero de 1 a 500.",
                )));
            }
            copies
        }
        None => config.copies,
    };
    config.validate()?;
    Ok(Prepared {
        config,
        default_copies,
    })
}

struct Batch {
    items: Vec<LabelItem>,
    rendered: Vec<RenderedLabel>,
}

fn load_batch(input: &str, prepared: &Prepared) -> CliResult<Batch> {
    let items = import::import_file(Path::new(input), prepared.default_copies)?;
    let font = TextFont::load(prepared.config.font_path.as_deref())?;
    let rendered = render_batch(&font, &items, &prepared.config)?;
    Ok(Batch { items, rendered })
}

fn total_labels(rendered: &[RenderedLabel]) -> u32 {
    rendered.iter().map(|label| label.copies).sum()
}

fn gui_command(options: &Parsed) -> CliResult<()> {
    let config_path = options.flag("config").map(PathBuf::from);
    let font = options.flag("font").map(str::to_string);
    Ok(label_printer::gui::run(config_path, font)?)
}

fn printers_command() -> CliResult<()> {
    let printers = output::list_printers()?;
    if printers.is_empty() {
        println!("No hay impresoras instaladas.");
    } else {
        for printer in printers {
            println!("{printer}");
        }
    }
    Ok(())
}

fn preview_command(options: &Parsed) -> CliResult<()> {
    let input = options.required_positional("preview", "el archivo de entrada (.csv o .json)")?;
    let prepared = prepare(options)?;
    let batch = load_batch(input, &prepared)?;
    let index = match options.flag("index") {
        Some(value) => integer(value, "index")?,
        None => 1,
    };
    let position = index.checked_sub(1).map(|value| value as usize);
    let label = position
        .and_then(|position| batch.rendered.get(position).zip(batch.items.get(position)))
        .ok_or_else(|| {
            Failure::Domain(Error::new(format!(
                "Índice fuera de rango: el lote tiene {} productos.",
                batch.items.len()
            )))
        })?;
    let out = PathBuf::from(options.flag("out").unwrap_or("etiqueta.bmp"));
    let bytes = label.0.bitmap.bmp(prepared.config.dpi);
    std::fs::write(&out, &bytes).map_err(|error| {
        Failure::Domain(Error::new(format!(
            "No se pudo escribir la vista previa en {}: {error}",
            out.display()
        )))
    })?;
    println!(
        "Vista previa: etiqueta {}/{} «{}» {}×{} puntos ({} × {} mm a {} DPI) → {}",
        index,
        batch.rendered.len(),
        label.1.product.name,
        label.0.bitmap.width(),
        label.0.bitmap.height(),
        prepared.config.width_mm,
        prepared.config.height_mm,
        prepared.config.dpi,
        out.display()
    );
    Ok(())
}

fn tspl_command(options: &Parsed) -> CliResult<()> {
    let input = options.required_positional("tspl", "el archivo de entrada (.csv o .json)")?;
    let out = options
        .flag("out")
        .ok_or_else(|| Failure::Usage("tspl: falta --out ARCHIVO.tspl".to_string()))?;
    let prepared = prepare(options)?;
    let batch = load_batch(input, &prepared)?;
    let job = tspl::encode_job(&batch.rendered, &prepared.config)?;
    let out = PathBuf::from(out);
    std::fs::write(&out, &job).map_err(|error| {
        Failure::Domain(Error::new(format!(
            "No se pudo escribir el trabajo TSPL en {}: {error}",
            out.display()
        )))
    })?;
    println!(
        "Trabajo TSPL: {} productos, {} etiquetas → {}",
        batch.items.len(),
        total_labels(&batch.rendered),
        out.display()
    );
    Ok(())
}

fn print_command(options: &Parsed) -> CliResult<()> {
    let input = options.required_positional("print", "el archivo de entrada (.csv o .json)")?;
    let prepared = prepare(options)?;
    let batch = load_batch(input, &prepared)?;
    output::print_labels(&prepared.config, &batch.rendered)?;
    let mode = match prepared.config.printer.mode {
        PrinterMode::Driver => "driver",
        PrinterMode::Tspl => "tspl",
    };
    println!(
        "Enviadas {} etiquetas a {} (modo {})",
        total_labels(&batch.rendered),
        prepared.config.printer.target.trim(),
        mode
    );
    Ok(())
}

fn print_help(subcommand: Option<&str>) {
    let text = match subcommand {
        Some("gui") => GUI_HELP,
        Some("printers") => PRINTERS_HELP,
        Some("preview") => PREVIEW_HELP,
        Some("tspl") => TSPL_HELP,
        Some("print") => PRINT_HELP,
        Some(other) if other != "help" => {
            println!("No hay ayuda para «{other}».");
            return;
        }
        _ => GENERAL_HELP,
    };
    print!("{text}");
    if matches!(subcommand, Some("preview" | "tspl" | "print")) {
        print!("\n{COMMON_OPTIONS_HELP}");
    }
}

const COMMON_OPTIONS_HELP: &str = "\
Opciones comunes (preview, tspl, print):
  --config ARCHIVO        Archivo de configuración local (por omisión, el del usuario)
  --font ARCHIVO          Fuente TTF para el texto (o variable LABEL_PRINTER_FONT)
  --copies N              Copias por omisión para productos importados sin copias
  --barcode CODE128|EAN13 Simbología del código de barras
  --width-mm N            Ancho de la etiqueta en mm (10–150)
  --height-mm N           Alto de la etiqueta en mm (10–200)
  --margin-mm N           Margen seguro en mm (0–20)
  --offset-x-mm N         Calibración horizontal en mm (±20)
  --offset-y-mm N         Calibración vertical en mm (±20)
  --dpi N                 Resolución de la etiqueta (100–600; por omisión 203)
  --media gap|blackMark|continuous   Tipo de soporte del rollo
  --gap-mm N              Separación entre etiquetas (o paso de marca negra)
  --density N             Densidad de impresión TSPL (0–15)
  --speed N               Velocidad de impresión TSPL en ips (1–10)
  --mode tspl|driver      Vía de impresión (por omisión tspl)
  --target DESTINO        Cola del driver, cola RAW, host:puerto o /dev/usb/lp0
  --no-name               Omite el nombre del producto
  --no-price              Omite el precio
  --no-code               Omite el código bajo las barras
";

const GENERAL_HELP: &str = "\
sarga — imprime etiquetas adhesivas de productos (solo etiquetas).

Uso:
  sarga                        Abre la ventana de etiquetas
  sarga gui [opciones]         Abre la ventana de etiquetas
  sarga preview <archivo>      Genera un BMP de vista previa
  sarga tspl <archivo> --out ARCHIVO.tspl
                                       Escribe el trabajo TSPL listo para enviar
  sarga print <archivo>        Envía las etiquetas a la impresora
  sarga printers               Lista las impresoras del sistema
  sarga help [subcomando]      Muestra esta ayuda

El archivo de entrada es .csv (name,code,price,copies; también en español) o
.json (lista de productos o { \"products\": [...] }).
El precio se escribe en unidades monetarias (12.34) o en centavos (priceCents).

Mira «sarga help preview», «tspl», «print», «gui» o «printers».
";

const GUI_HELP: &str = "\
Uso: sarga gui [--config ARCHIVO] [--font ARCHIVO]

Abre la ventana de etiquetas: lista de productos (edición manual e importación
CSV/JSON, también arrastrando archivos a la ventana), configuración de
impresora y medidas, botón Guardar configuración, vista previa y envío.
";

const PRINTERS_HELP: &str = "\
Uso: sarga printers

Lista las impresoras instaladas en el sistema (lpstat en Unix, cola de
impresión en Windows), una por línea.
";

const PREVIEW_HELP: &str = "\
Uso: sarga preview <archivo.csv|.json> [--out ARCHIVO.bmp] [--index N]
                           [opciones comunes]
(--index es exclusivo de preview.)

Rasteriza el lote y guarda la etiqueta N (1-based, por omisión 1) como BMP de
1 bit por punto con su resolución; no imprime. --out por omisión: etiqueta.bmp.
";

const TSPL_HELP: &str = "\
Uso: sarga tspl <archivo.csv|.json> --out ARCHIVO.tspl [opciones comunes]

Escribe el trabajo TSPL2 completo (SIZE, GAP/BLINE, DIRECTION, DENSITY, SPEED
y un BITMAP + PRINT por etiqueta) en --out; no imprime.
";

const PRINT_HELP: &str = "\
Uso: sarga print <archivo.csv|.json> [opciones comunes]

Envía las etiquetas a la impresora configurada. Con --mode tspl escribe el
trabajo TSPL por TCP (host:puerto, por omisión 9100), dispositivo o cola RAW;
con --mode driver entrega la etiqueta rasterizada al driver del sistema.
Confirma solo el envío a la cola: verifica la impresora antes de repetir.
";

#[cfg(test)]
mod tests {
    use super::*;
    use label_printer::model::{Product, parse_price_cents};

    fn parse(args: &[&str]) -> CliResult<Parsed> {
        Parsed::parse(
            &args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>(),
            &with_out_and_index(COMMON_FLAGS),
            COMMON_SWITCHES,
        )
    }

    #[test]
    fn opciones_y_posicionales_se_parsean() {
        let parsed = parse(&[
            "plantilla.csv",
            "--out",
            "x.bmp",
            "--no-price",
            "--width-mm=60",
        ])
        .unwrap();
        assert_eq!(parsed.positional, vec!["plantilla.csv"]);
        assert_eq!(parsed.flag("out"), Some("x.bmp"));
        assert_eq!(parsed.flag("width-mm"), Some("60"));
        assert!(parsed.switch("no-price"));
        assert!(!parsed.switch("no-name"));
        assert_eq!(
            parsed.required_positional("preview", "archivo").unwrap(),
            "plantilla.csv"
        );
        assert!(parse(&["--out"]).is_err());
        assert!(parse(&["--magia", "1"]).is_err());
        assert!(parse(&["--no-name=1"]).is_err());
        assert!(parse(&["--out", "a", "--out", "b"]).is_err());
        assert!(parse(&["-x"]).is_err());
    }

    #[test]
    fn conversiones_y_errores_de_uso() {
        assert_eq!(number("50.5", "width-mm", "mm").unwrap(), 50.5);
        assert!(matches!(
            number("abc", "width-mm", "mm"),
            Err(Failure::Usage(_))
        ));
        assert_eq!(integer("12", "copies").unwrap(), 12);
        assert!(matches!(integer("-1", "copies"), Err(Failure::Usage(_))));
        assert!(matches!(
            parse(&["a", "b"]).unwrap().required_positional("x", "y"),
            Err(Failure::Usage(_))
        ));
        assert!(matches!(
            parse(&[]).unwrap().required_positional("x", "y"),
            Err(Failure::Usage(_))
        ));
    }

    #[test]
    fn precios_de_fila_se_convierten_a_centavos() {
        assert_eq!(parse_price_cents("12.34").unwrap(), 1234);
        let product = Product::new("Café", "AB", 1234);
        assert_eq!(product.price_text(), "$12.34");
    }
}
