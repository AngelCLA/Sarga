# Contribuir a SARGA.

Gracias por interesarte en **SARGA.** (by CLA Tech). Este documento resume el entorno, las comprobaciones y las
convenciones para enviar cambios.

## Reportar problemas e ideas

- Usa las plantillas de issues del repositorio para errores y solicitudes de funcionalidad.
- Para vulnerabilidades, sigue [SECURITY.md](SECURITY.md) y no abras un issue público.
- Todas las interacciones se rigen por [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## Entorno de desarrollo

- **Rust ≥ 1.87** (`edition 2024`) y Cargo.
- En Linux, `eframe` necesita bibliotecas de desarrollo (X11 o Wayland, GL/EGL y xkbcommon). En Debian/Ubuntu:
  ```bash
  sudo apt-get install -y libgl1-mesa-dev libxkbcommon-dev libxkbcommon-x11-dev \
    libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libx11-dev libegl1-mesa-dev libwayland-dev
  ```
- Una fuente TTF del sistema o una indicada con `--font` / `LABEL_PRINTER_FONT`.
- Opcional para compilar el `.exe` desde Linux: `cargo-xwin` y el target `x86_64-pc-windows-msvc`.

## Comprobaciones obligatorias

Antes de abrir un pull request, ejecuta y deja en verde:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Si trabajas en Windows o tienes el target instalado, añade:

```bash
cargo check --target x86_64-pc-windows-msvc --all-targets
# compilación cruzada del ejecutable desde Linux (requiere cargo-xwin):
cargo xwin build --release --target x86_64-pc-windows-msvc
```

Las pruebas de `lp`/`lpstat` y las de integración de la CLI son solo Unix (`#![cfg(unix)]`); el resto debe compilar
en Windows.

## Convenciones del proyecto

- **Sin dependencias nuevas** salvo justificación clara; el núcleo usa solo `eframe`/`egui`, `fontdue`, `serde`,
  `serde_json` y la biblioteca estándar.
- Mantén la **compatibilidad** de la CLI `sarga`, de las claves JSON `camelCase` de configuración/productos y de
  las rutas/variables existentes (`~/.config/label-printer`, `LABEL_PRINTER_*`) salvo cambio explícito y documentado.
- Comentarios, mensajes de usuario, documentación y registro de cambios en **español**, coherentes con el resto
  del repositorio; identificadores y nombres de API en inglés cuando corresponda.
- Añade o actualiza pruebas para cada cambio de comportamiento. No debilites pruebas de seguridad existentes
  (confirmación en dos pasos, límites de lote, validación de códigos, aviso de configuración dañada).
- No incluyas secretos, credenciales, rutas personales ni `config.json`/`products.json` reales en issues, capturas
  o commits.
- Commits con [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `test:`…)
  y cambios acotados; completa la plantilla de pull request y actualiza `README.md` / `CHANGELOG.md` si aplica.

## Licencia

Al enviar una contribución aceptas que se publique bajo la licencia MIT de este repositorio ([LICENSE](LICENSE)).
