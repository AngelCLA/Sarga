# Registro de cambios

Todos los cambios relevantes de **SARGA.** se documentan en este archivo. El formato sigue
[Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y el proyecto usa
[Versionado Semántico](https://semver.org/lang/es/).

## [Sin publicar]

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
