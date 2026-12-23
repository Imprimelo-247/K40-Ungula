# Plugin de TraceDraw para K40 Úngula

Complemento opcional para enviar diseños de [TraceDraw](https://github.com/tracedraw/tracedraw)
a K40 Úngula sin exportar y abrir archivos a mano. No forma parte del binario
de K40 Úngula: si no lo instalas, K40 Úngula funciona igual.

## Cómo funciona

1. El plugin de TraceDraw exporta la página actual (o la selección) como
   `<nombre>-<marca de tiempo>.k40.svg` en una carpeta de intercambio.
2. K40 Úngula vigila esa carpeta con el notificador del sistema operativo
   (sin sondeo ni proceso aparte). Al ver un archivo completo:
   - lo carga como diseño (con su vista previa, como si lo abrieras con
     *Archivo > Abrir diseño*),
   - lo mueve a `done/` si se cargó, o a `error/` si no se pudo leer,
   - y, si está activado *Enviar al láser automáticamente*, lo envía con las
     operaciones de raster, grabado vectorial y corte.

## Instalación

1. En K40 Úngula abre **Ajustes (F2) > Integración con TraceDraw**. Si quieres
   otra carpeta, elígela con **Elegir carpeta…**.
2. Pulsa **Generar plugin para TraceDraw…** y guarda el `k40-ungula.js` que
   escribe (ya lleva dentro la ruta de la carpeta; no hay que editar nada).
3. En TraceDraw: **Tools > Plugins > Install Plugin…** y elige ese archivo.
   Aparecerán los comandos en **Tools > Plugins > K40 Úngula**.
   Opcionalmente asígnales un atajo en **Options > Customization**.
4. En K40 Úngula marca **Recibir trabajos de TraceDraw** y pulsa **Guardar**.
   Si quieres que además dispare el trabajo sin pulsar los botones de envío,
   marca **Enviar al láser automáticamente** (necesita el láser inicializado,
   igual que un envío normal).

> ¿Por qué no basta un JSON con la ruta? El JavaScript de TraceDraw no puede
> leer archivos (solo `Export` e `ImportBitmap`), así que la carpeta va escrita
> dentro del propio plugin; por eso K40 Úngula genera la copia ya configurada.

Si prefieres editar el `Plugin/k40-ungula.js` del repositorio a mano, cambia
solo el texto entre comillas de `const SPOOL_DIR = '...'` por la ruta que
muestra K40 Úngula con **Copiar ruta** (por defecto
`%APPDATA%\k40-ungula\spool` en Windows, `~/.config/k40-ungula/spool` en
Linux) y luego instálalo con **Install Plugin…**.

## Comandos del plugin

- **Enviar a K40 Úngula**: exporta la página actual en SVG.
- **Enviar selección a K40 Úngula**: exporta solo los objetos seleccionados.
- **Enviar a K40 Úngula (DXF, solo vectores)**: exporta la página en DXF
  (sin raster).

## Reglas de color para el K40

- Trazo rojo (`#FF0000`): corte vectorial.
- Trazo azul (`#0000FF`): grabado vectorial.
- Cualquier otro contenido, incluidos los rellenos: grabado raster.

Para corte o grabado vectorial usa objetos **solo con contorno** (sin relleno).
En DXF, el azul (ACI 5) o una capa con `ENGRAVE` en el nombre se tratan como
grabado; el resto, como corte.

## Detalles del contrato

- Solo se aceptan archivos cuyo nombre termina en `.k40.svg`, `.k40.svgz` o
  `.k40.dxf`; el resto de archivos de la carpeta se ignoran.
- Un archivo se procesa cuando su tamaño deja de cambiar durante ~350 ms, para
  no leer una exportación a medias.
- Los archivos ya presentes al activar el vigilante no se reprocesan.
- Los archivos procesados quedan en `spool/done/` o `spool/error/`; puedes
  borrarlos cuando quieras.

## Por qué es resistente a actualizaciones de TraceDraw

El plugin vive en los ajustes de TraceDraw (no en su carpeta de instalación) y
solo usa `ActiveDocument.Export(...)`, una función documentada del modelo de
objetos de scripts. Toda la lógica de recepción, conversión a EGV y envío USB
está en K40 Úngula. Si una actualización de TraceDraw cambiara la API de
plugins, basta con reinstalar o adaptar este archivo; el resto sigue igual.
Si prefieres no usar el plugin, exportar a mano a la misma carpeta con la
extensión `.k40.svg` funciona exactamente igual.
