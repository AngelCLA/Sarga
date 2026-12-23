## Resumen

Describe qué cambia y por qué.

## Tipo de cambio

- [ ] Corrección (`fix`)
- [ ] Funcionalidad (`feat`)
- [ ] Documentación / mantenimiento (`docs` / `chore`)
- [ ] Cambio incompatible (describe abajo)

## Cómo se probó

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --all-targets -- -D warnings`
- [ ] `cargo test`
- [ ] `cargo check --target x86_64-pc-windows-msvc --all-targets` (si aplica)

Describe pruebas manuales realizadas (impresión, vista previa, importación) y la impresora/sistema usados.

## Checklist

- [ ] Sin dependencias nuevas sin justificar.
- [ ] Compatibilidad de CLI `sarga`, configuración JSON `camelCase` y datos guardados preservada, o documentada si cambia.
- [ ] Pruebas nuevas/actualizadas para el comportamiento modificado.
- [ ] Documentación y `CHANGELOG.md` actualizados si corresponde.
- [ ] Sin secretos, credenciales ni configuraciones/datos reales.
- [ ] El cambio sigue [CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md).
