# Seguridad

## Versiones soportadas

| Versión | Soporte |
| --- | --- |
| 0.1.x | Sí |

## Cómo reportar una vulnerabilidad

No abras un issue público para problemas de seguridad. Utiliza la función de **reporte privado de
vulnerabilidades** de GitHub (pestaña *Security* → *Report a vulnerability* / *Security Advisories*) cuando esté
disponible en el repositorio. Si no está habilitada, contacta de forma privada con los mantenedores a través de
su perfil de GitHub.

Incluye, si puedes:

- versión de **SARGA.** (`sarga --version`) y sistema operativo;
- pasos para reproducir el problema y el resultado esperado frente al obtenido;
- impacto estimado y archivos o entradas mínimas que lo reproducen;
- si aplica, configuración **saneada** (sin credenciales, rutas personales ni datos reales de clientes).

Intentaremos confirmar la recepción y coordinar la corrección y la divulgación en un plazo razonable. Este
proyecto lo mantiene CLA Tech con esfuerzo razonable y no ofrece un programa de recompensas económicas.

## Alcance

**SARGA.** funciona de forma local: no tiene servicios en la nube, base de datos ni credenciales propias. Se
consideran vulnerabilidades, entre otras:

- ejecución de comandos o escritura arbitraria a partir de archivos CSV/JSON, configuración o rutas de fuente;
- desbordamientos, pánicos o denegación de servicio con entradas malformadas;
- acceso o fuga de datos fuera de las rutas configuradas;
- problemas en el tratamiento de impresoras, colas o destinos de impresión.

Quedan fuera de alcance los problemas exclusivamente físicos de la impresora o del controlador del fabricante y
las pruebas que requieran acceso al equipo o a la red local de otra persona.

## Buenas prácticas para usuarios

- Descarga ejecutables y código solo desde el repositorio oficial o fuentes verificadas de CLA Tech.
- Revisa `config.json` antes de compartirlo: puede incluir nombres o direcciones de impresoras de tu red local.
- Mantén actualizadas las dependencias y tu cadena de Rust al compilar desde fuentes.
