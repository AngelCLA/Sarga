# SARGA.

**SARGA.** by CLA Tech es una aplicación de escritorio y línea de comandos para **imprimir solo etiquetas
adhesivas de productos**. No incluye inventario, ventas, tickets, cloud ni base de datos: entran productos
(a mano o desde CSV/JSON) y salen etiquetas rasterizadas a 203 DPI con código de barras CODE128 o EAN-13.

> El nombre del producto es **SARGA.** y el ejecutable compilado es `sarga` (`sarga.exe` en Windows).
> La carpeta de configuración y las variables de entorno conservan el identificador histórico `label-printer`
> para no romper los datos ni los scripts ya guardados.

Proyecto Rust independiente (Cargo). Las reglas de contenido, geometría y validación de etiquetas son
compatibles con SEDA, pero sin el resto de servicios.

## Requisitos

- Rust ≥ 1.87 (`edition 2024`) y Cargo.
- Una fuente TTF del sistema (`DejaVuSans.ttf`, `Arial.ttf`, `segoeui.ttf`…) o una indicada con `--font` /
  `LABEL_PRINTER_FONT`.
- Para la vía **driver** en Linux/macOS: `lp` (CUPS). En Windows: la cola de impresión del sistema.
- Para la vía **TSPL**: impresora de etiquetas compatible TSPL2 (referencia: HOLYHAH 3B-365B USB, 203 DPI)
  por TCP 9100, dispositivo o cola RAW.

Dependencias: `eframe`/`egui` (ventana, renderer glow), `fontdue` (texto TTF), `serde`/`serde_json`.
Ninguna otra. El codificador CODE128/EAN-13, el rasterizado y el mapa de bits están implementados aquí.

## Compilar y ejecutar

```bash
cargo build --release          # binario en target/release/sarga
cargo test                     # pruebas unitarias + integración del binario (Unix)
cargo run                      # abre la ventana de SARGA.
cargo run -- help              # ayuda de la línea de comandos

# Compilación cruzada a Windows (requiere cargo-xwin)
cargo xwin build --release --target x86_64-pc-windows-msvc
# genera target/x86_64-pc-windows-msvc/release/sarga.exe
```

En Linux, `eframe` necesita las bibliotecas de desarrollo habituales (xkbcommon, libxcb, GL/EGL, wayland o X11).

## Ventana (GUI)

**SARGA.** (by CLA Tech) se abre con `sarga` o `sarga gui`. Es un entorno claro minimalista pensado para operación en caja y organizado con cabecera fija, barra lateral de catálogo, área de trabajo y vista previa real (adaptable a ventanas medianas y compactas):

- **Cabecera superior**: logotipo real **SARGA.** (isotipo y letras del SVG de marca), selector segmentado **Imprimir | Configuración** y píldora clicable de estado cuando hay impresora configurada (`<destino> · Lista`); si falta, el aviso aparece en el banner central.
- **Productos** (izquierda): botón **+ Nuevo**, buscador por nombre o código, lista seleccionable con marca activa, precio formateado y copias, y el total de productos (la importación **CSV / JSON** vive en Configuración).
- **Área central** (según la pestaña superior):
  - **Imprimir** (vista inicial): editor del producto seleccionado con estado de guardado, botón **Eliminar** con confirmación en dos pasos, precio con prefijo `$`, **Código de barras** protegido con candado de desbloqueo y generador EAN-13 interno, control de **Cantidad de copias** (`−` / `+` y accesos rápidos `1`, `2`, `5`, `10`) y validación en línea. El alta manual abre el formulario **Nuevo producto** en un modal centrado que no desplaza el área de trabajo y enfoca el campo de nombre al abrirse.
  - **Configuración**: botón **Guardar cambios**, sección **Impresora** (selector con **Buscar impresoras**, **Imprimir prueba** de 1 copia y selector visible de **Modo de conexión**: `TSPL2 directo` por omisión o `Driver del sistema`), tarjetas de **Tamaño de etiqueta** (`50 × 30 mm` Estándar, `50 × 45 mm` Grande · EAN-13 y `Personalizado`), switches de **Contenido de la etiqueta** (nombre/precio/código) y el acordeón colapsado por defecto **Ajustes avanzados y calibración** (destino manual, simbología, soporte gap / marca negra / continuo, margen, DPI, calibración X/Y, copias por defecto, gap, densidad/velocidad TSPL, fuente TTF opcional e **Importación masiva (.csv / .json)** por ruta o arrastrando el archivo mientras estás en Configuración).
- **Vista previa real** (derecha, siempre visible): etiqueta rasterizada actualizada al instante sobre tarjeta con proporción física real (`width_mm / height_mm`), insignia con medidas y DPI, interruptor **Guías** para visualizar márgenes y offsets X/Y, y acciones fijas **Imprimir N etiquetas** e **Imprimir toda la lista** (con confirmación cuando hay más de un producto). Al iniciar con productos guardados, selecciona y previsualiza automáticamente el primero.

La vista previa muestra la etiqueta rasterizada exacta que se enviará; no imprime nada.
Enviar confirma únicamente el envío a la cola o al puerto de la impresora, no que haya salido papel.

Preferencias y productos se guardan como JSON local (la carpeta conserva el identificador técnico `label-printer`):

- Linux/macOS: `${XDG_CONFIG_HOME:-~/.config}/label-printer/{config,products}.json`
- Windows: `%APPDATA%\label-printer\{config,products}.json`
- `LABEL_PRINTER_CONFIG=<archivo>` cambia la ruta de `config.json` (y `products.json` a su lado).

Si `config.json` está dañado, la ventana lo avisa, muestra valores válidos y **no** toca el archivo hasta que
pulses **Guardar cambios**; la CLI falla cerrada con el mismo aviso.

## Línea de comandos

La CLI de **SARGA.** usa el ejecutable `sarga`:

```
sarga                                abre la ventana de SARGA.
sarga gui [--config F] [--font F]    abre la ventana
sarga printers                       lista las impresoras del sistema (lpstat / cola de Windows)
sarga preview <archivo> [--out X.bmp] [--index N] [comunes]
sarga tspl <archivo> --out X.tspl [comunes]
sarga print <archivo> [comunes]
sarga help [subcomando] | --version
```

Opciones comunes de `preview`, `tspl` y `print`:

| Opción | Significado |
| --- | --- |
| `--config ARCHIVO` | Configuración local a usar (si no existe, se usan valores predeterminados) |
| `--font ARCHIVO` | Fuente TTF (sustituye a `fontPath`) |
| `--copies N` | Copias por omisión para productos importados sin copias |
| `--barcode CODE128\|EAN13` | Simbología |
| `--width-mm`, `--height-mm` | Medidas de la etiqueta (10–150 × 10–200 mm) |
| `--margin-mm`, `--offset-x-mm`, `--offset-y-mm` | Margen y calibración en mm (margen 0–20, offsets ±20) |
| `--dpi N` | Resolución (100–600; por omisión 203) |
| `--media gap\|blackMark\|continuous` | Soporte del rollo |
| `--gap-mm N` | Separación entre etiquetas (o paso de marca negra) |
| `--density N`, `--speed N` | Densidad TSPL (0–15) y velocidad en ips (1–10) |
| `--mode tspl\|driver` | Vía de impresión (por omisión `tspl`) |
| `--target DESTINO` | Cola del driver, cola RAW, `tcp://host:puerto`, `host:puerto` o `/dev/usb/lp0` |
| `--no-name`, `--no-price`, `--no-code` | Omiten el contenido correspondiente |

Errores de dominio (archivo inválido, no cabe, fallo de envío) → `error: ...` y salida 1.
Errores de uso (opción o subcomando desconocido, valor faltante) → salida 2.

Ejemplos:

```bash
# Ver el lote en BMP (400×240 puntos para 50×30 mm a 203 DPI)
sarga preview productos.csv --out vista.bmp --index 2

# Generar el trabajo TSPL sin imprimir y revisarlo
sarga tspl productos.csv --out etiquetas.tspl --no-price --width-mm 60 --height-mm 45

# Imprimir por TSPL directo a una impresora de red (puerto 9100)
sarga print productos.csv --mode tspl --target tcp://192.168.1.50

# Imprimir por el driver del sistema a la cola instalada
sarga print productos.csv --mode driver --target "HOLYHAH 3B-365B"
```

### Entrada de productos

CSV con encabezado (separador `,`, comillas dobles con `""`):

```csv
name,price,code,copies
"Café, molido",12.34,AB,2
Atún,15.5,KUUL,
```

Columnas aceptadas sin distinguir mayúsculas: `name`/`nombre`/`producto`, `code`/`codigo`/`código`,
`price`/`precio` (unidades monetarias: `12.34`) y `copies`/`copias` (opcional; vacío = copias por omisión).
`name` y `code` son obligatorios; el precio vacío equivale a 0.

JSON: una lista de productos o un objeto `{ "products": [ ... ] }`:

```json
[
  { "name": "Café", "code": "AB", "price": "12.34", "copies": 2 },
  { "name": "Atún", "code": "KUUL", "price": 15.5 },
  { "name": "Arroz", "code": "7", "priceCents": 2500 }
]
```

`price` va en unidades monetarias (número o texto); `priceCents` en centavos enteros. Campos extra se ignoran.

Límites del lote: **200 productos** y **500 etiquetas** (suma de copias).

### Reglas de contenido y validación

- **EAN-13**: exactamente 13 dígitos con dígito verificador válido; no completa códigos de 12 dígitos.
- **CODE128**: 1–60 caracteres ASCII imprimibles; el verificador se calcula solo.
- Medidas en mm a la resolución configurada (203 DPI por omisión) con módulos enteros (EAN-13: 3 puntos,
  CODE128: 2 puntos a 203 DPI) y filas de texto de 28 puntos.
- Un **EAN-13 con nombre, precio y código no cabe en 50 × 30 mm**: la altura mínima de barras lo rechaza
  (usa 50 × 45 mm o más alto, o quita contenido). Los mensajes de rechazo dicen «no cabe a N DPI».
- Márgenes y offsets se validan juntos: `2·margen + 2·|offset| < medida`.

## Impresión

Dos vías, elegidas con `--mode` en la CLI o en la ventana:

### `tspl` (directo, por omisión)

Se codifica un trabajo TSPL2 completo (`\r\n`, `SIZE`, `GAP`/`BLINE`, `DIRECTION 0,0`, `DENSITY`, `SPEED`,
y por etiqueta `CLS` + `BITMAP 0,0,<bytes>,<alto>,0,<ráster>` + `PRINT 1,<copias>`) y se envía al destino:

- `tcp://host[:puerto]` o `host:puerto` (puerto por omisión 9100).
- Ruta de dispositivo (`/dev/usb/lp0`, `\\...`): se escribe tal cual.
- Nombre de cola: RAW. En Windows `OpenPrinter`+`StartDocPrinter("RAW")`+`WritePrinter`; en Unix
  `lp -d <cola> -o raw` con el trabajo por stdin.

El `BITMAP` usa la polaridad del manual TSC: **bit 0 = punto impreso** (el ráster interno, donde 1 = tinta, se
invierte al codificar), MSB primero, filas alineadas a byte; los bits sobrantes de la última columna quedan en
blanco. `GAP 0.0 mm,0.0 mm` = papel continuo; `BLINE` = marca negra.

### `driver`

Se rasteriza la etiqueta a 1 bit por punto y se entrega al driver como página del tamaño físico:

- **Windows**: GDI sobre `CreateDC("WINSPOOL", cola)` negociando `DEVMODEW` (`DocumentPropertiesW`) con el
  ancho y alto físicos en `0.1 mm`. Se comprueba antes de iniciar el documento que el driver reporte los mismos
  DPI y un tamaño de página compatible con la etiqueta (evitando arrastrar varias etiquetas o desplazar el origen
  si el driver bloquea el tamaño de papel) y se compensa el margen físico (`PHYSICALOFFSETX`/`Y`). Un documento
  con una página por copia.
- **Linux/macOS**: `lp -d <cola> -n <copias> -o print-scaling=none <etiqueta.bmp>`.

Prepara la impresora así: driver del fabricante instalado, papel con las medidas físicas en mm
en el driver **y** en la configuración (`50 × 45 mm` para EAN-13 completo, `50 × 30 mm` solo CODE128),
orientación y tipo de soporte (gap o marca negra) correctos, calibración del sensor hecha, «ajustar a página»
desactivado (100% / tamaño real), sin encabezados ni márgenes del driver.

`LABEL_PRINTER_LP` y `LABEL_PRINTER_LPSTAT` permiten sustituir `lp` y `lpstat` (usado por las pruebas).

## Ajustar y comprobar en la impresora real

1. Empieza con **una copia de un producto**. Verifica con regla las medidas y los márgenes; corrige pequeños
   desplazamientos con `--offset-x-mm`/`--offset-y-mm`.
2. Si avanza varias etiquetas o pierde el inicio, recalibra el gap en el controlador (o en la impresora) y
   confirma `--media`/`--gap-mm`. No reduzcas el margen hasta recortar zonas blancas del código.
3. Escanea la etiqueta física con el lector habitual y compara con el código del producto. Para EAN-13,
   configura el lector para devolver el dígito de control y comprueba que coinciden los 13 dígitos.
4. Imprime un lote con cantidades distintas y verifica número de etiquetas, orientación, alineación de la
   primera y la última, y lectura repetida.

**Aceptación física pendiente:** las pruebas automatizadas no tocan hardware. En particular, la vía GDI de
Windows (spooler y `SetDIBitsToDevice`), la redirección RAW del spooler, el driver HOLYHAH, la calibración del
rollo y la lectura real a 203 DPI están **compiladas** para Windows pero no ejecutadas en un equipo con
impresora. Ejecuta la comprobación de esta sección en el equipo de destino antes de operar con lotes grandes.

## Estructura

| Módulo | Responsabilidad |
| --- | --- |
| `src/config.rs` | `LabelConfig` en JSON camelCase, validación, mínimos de barras |
| `src/store.rs` | Rutas de usuario y guardado atómico de configuración y productos |
| `src/model.rs` | `Product`, `LabelItem`, precio en centavos con formato es-MX, límites del lote |
| `src/barcode.rs` | Codificadores CODE128 y EAN-13 con goldens de regresión |
| `src/raster.rs` | `Bitmap` 1 = tinta, BMP de 1 bit con resolución, ráster TSPL invertido |
| `src/font.rs` | Carga de fuente TTF (ruta, `LABEL_PRINTER_FONT` o fuentes del sistema) |
| `src/layout.rs` | Geometría de la etiqueta: filas de texto, centrado, recorte con «…», barras |
| `src/import.rs` | Importación CSV/JSON con errores por fila |
| `src/tspl.rs` | Codificador de trabajos TSPL2 |
| `src/output.rs` | Resolución de destino, TCP/dispositivo/RAW/`lp` y listado de impresoras |
| `src/win.rs` | FFI de Windows: `EnumPrintersW`, spooler RAW y GDI 1bpp (solo `cfg(windows)`) |
| `src/gui.rs`, `src/gui/theme.rs`, `src/gui/widgets.rs`, `src/gui/logo.rs` | `AppState` probado sin ventana, tema claro, widgets, logotipo real y ventana egui de SARGA. |
| `assets/fonts/*`, `assets/sarga-*.rgba` | Fuentes embebidas (Inter, Montserrat) y logotipo real SARGA. en RGBA. |
| `src/main.rs` | CLI: análisis de argumentos, subcomandos y ayuda |

## Verificación automática

```bash
cargo test                                  # 114 pruebas (núcleo, salida, GUI sin ventana, binario)
cargo clippy --all-targets                  # sin avisos
cargo fmt --check
cargo check --target x86_64-pc-windows-msvc --all-targets   # compila el FFI y evalúa las guardas de layout Win32
```

Las pruebas de integración del binario y las de `lp`/`lpstat` son solo Unix (`#![cfg(unix)]`); la ventana no se
abre en entornos sin display: se prueba la lógica de `AppState`.

## Limitaciones conocidas

- Solo etiquetas: no hay inventario, ventas, tickets, usuarios ni sincronización.
- No habla ZPL ni ESC/POS; TSPL2 cubre la referencia HOLYHAH 3B-365B y compatibles.
- El texto se rasteriza con una fuente TTF: no se usan las fuentes internas de la impresora.
- Una etiqueta = un `BITMAP` de ancho completo; no hay rotación (`DIRECTION 0,0`) ni compresión.
- `tcp://` no soporta IPv6 literal ni TLS; un destino con `:` que no sea `host:puerto` válido (puerto 1–65535) se rechaza.
- No hay token de vista previa que caduque ni bloqueo de envío: la vista previa es opcional y `print` reenvía lo que reciba.

## Contribuir y comunidad

- [CONTRIBUTING.md](CONTRIBUTING.md) — entorno de desarrollo, comprobaciones y convenciones.
- [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) — normas de convivencia del proyecto.
- [SECURITY.md](SECURITY.md) — cómo reportar una vulnerabilidad de forma privada.
- [CHANGELOG.md](CHANGELOG.md) — historial de versiones.

## Licencia

El código de **SARGA.** se distribuye bajo la licencia [MIT](LICENSE) © 2026 CLA Tech.

Las fuentes embebidas en `assets/fonts/` se usan bajo SIL Open Font License 1.1; consulta
`assets/fonts/OFL-Inter.txt` y `assets/fonts/OFL-Montserrat.txt`.

El nombre **SARGA.** y su logotipo son activos de marca de CLA Tech y no están cubiertos por la
licencia MIT del código.
