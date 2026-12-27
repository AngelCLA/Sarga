# Registro de cambios

Todos los cambios relevantes de **SARGA.** se documentan en este archivo. El formato sigue
[Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y el proyecto usa
[Versionado Semántico](https://semver.org/lang/es/).

## [0.1.1] - 2026-12-27

### Cambiado

- El alta manual de producto abre el formulario **Nuevo producto** en un modal centrado sobre el área de
  trabajo: el editor ya no se desplaza y el campo de nombre recibe el foco al abrirse.
- La barra lateral de productos ya no muestra el botón **Importar CSV / JSON**: la importación queda
  únicamente en Configuración, para mantener limpia la vista inicial y evitar activarla por error.
- El pie del catálogo muestra solo la cantidad de productos, sin sumar etiquetas.
- Todos los avisos flotantes (toast de estado y cambios sin guardar) aparecen ahora en la esquina superior
  derecha, a la altura de la barra superior, apilados; el de estado queda debajo si ambos están visibles.
- El buscador del catálogo usa un icono **×** fijo de 32 px junto al campo, desactivado y atenuado hasta que
  hay texto: escribir o borrar no cambia el ancho del campo ni del sidebar (la fila mide exactamente el ancho
  disponible), incluso cuando el sidebar está angosto.
- El modo de impresión **TSPL2 directo** pasa a ser el predeterminado en la interfaz y en la CLI, y el selector
  **Modo de conexión** queda visible en la sección **Impresora** de Configuración (y no dentro del acordeón de
  ajustes avanzados). Los valores explícitos guardados en `config.json` o `--mode` se siguen respetando.

### Corregido

- **Modo Driver en Windows**: `CreateDCW` ahora negocia el tamaño físico de etiqueta mediante `DEVMODEW`
  (`DocumentPropertiesW`), valida DPI y dimensiones de página antes de iniciar el documento y compensa el
  margen físico del driver (`PHYSICALOFFSETX`/`Y`). Corrige el arrastre de cuatro etiquetas y el desplazamiento
  superior izquierdo al imprimir 50 × 30 mm en impresoras como la HOLYHAH 3B-365B. Si el driver rechaza el
  tamaño pedido, se detiene con un mensaje claro en lugar de desperdiciar etiquetas.

## [0.1.0] - 2026-12-22

Primera versión pública de **SARGA.** by CLA Tech.

### Añadido

- Interfaz de escritorio clara y minimalista para mostrador con tema, tokens y widgets propios de **SARGA.**
  (cabecera con logotipo real, catálogo de productos, editor y configuración, vista previa real y estación de
  impresión).
- Gestión de productos en la ventana: alta, edición, búsqueda, eliminación con confirmación en dos pasos,
  candado del código de barras, generador de códigos internos compatible con la simbología y el tamaño activos,
  accesos rápidos de copias y validación en línea.
- Configuración por capas: impresora (detección de impresoras del sistema e impresión de prueba), tamaños de
  etiqueta predefinidos y personalizados, contenido visible con switches y acordeón de ajustes avanzados
  (`driver`/`TSPL2`, destino, simbología, márgenes, calibración X/Y, DPI, soporte, gap, densidad, velocidad,
  fuente TTF e importación masiva).
- Vista previa real del bitmap 1 bit con proporción física de la etiqueta, guías de margen/offset y aviso de
  cambios sin guardar.
- Importación de productos desde CSV y JSON (por ruta o arrastrando el archivo en Configuración).
- CLI `sarga` con subcomandos `gui`, `printers`, `preview`, `tspl`, `print` y `help`, con opciones para
  configuración, simbología, medidas, medios, DPI, modo y destino.
- Motor propio de etiquetas: codificadores CODE128 y EAN-13, rasterizado 1 bit a 203 DPI (configurable),
  geometría con márgenes/offsets, truncado con «…» y trabajos TSPL2.
- Impresión por el driver del sistema (CUPS `lp` en Unix; spooler/GDI en Windows) y por TSPL directo (TCP,
  dispositivo o cola RAW).
- Límites de lote (200 productos / 500 etiquetas), validaciones de precio/código/dimensiones y aviso no
  destructivo cuando `config.json` está dañado.
- Documentación en español, licencia MIT, licencias OFL de las fuentes embebidas, plantillas de issues/PR,
  guía de contribución, política de seguridad y flujos de integración continua y publicación.
