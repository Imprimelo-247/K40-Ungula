# K40 Úngula

Control para grabadoras láser K40 escrito en Rust: interfaz gráfica (`k40-ungula`) y
herramienta de línea de comandos (`k40`), con envío por USB y conversión de SVG, DXF y
G-code a EGV. Es un port a Rust de [K40 Whisperer](https://www.scorchworks.com/K40whisperer/k40whisperer.html)
(Copyright © Scorch, GPL-3.0-or-later).

## Estado

- **Windows**: compilado y probado (GUI + CLI).
- **Linux y macOS**: compilación y empaquetado pendientes (ver [PENDIENTES.md](PENDIENTES.md)).

## Requisitos

- Windows 10/11.
- Para hablar con el láser, el K40 necesita un driver compatible instalado con
  [Zadig](https://zadig.akeo.ie/) (CH340, `1a86:5512`): **WinUSB**, **libusb-win32**
  o **libusbK**. K40 Úngula usa `nusb` para WinUSB, `rusb` (libusb) para
  libusbK y WinUSB, y `libusb0.dll` para libusb-win32 (el mismo que usan K40
  Whisperer y MeerK40t).
- Para compilar: Rust reciente con soporte de *edition 2024* (probado con Cargo 1.99).

## Compilar

```bash
cargo build --release -p k40-gui   # -> target/release/k40-ungula.exe
cargo build --release -p k40-cli   # -> target/release/k40.exe
cargo test --workspace
```

## Interfaz gráfica (`k40-ungula`)

- Abre diseños SVG, DXF y G-code (o arrástralos a la ventana).
- En SVG: trazo **rojo** (`#FF0000`) = corte vectorial, **azul** (`#0000FF`) = grabado
  vectorial; el resto (incluidos los rellenos) se envía como grabado raster.
- En DXF: azul (ACI 5) o capa con `ENGRAVE` en el nombre = grabado; el resto, corte.
- Vista previa, perfiles por color, simulación, tiempos estimados, ajustes de raster,
  rotativo, consola de movimiento, envío por operaciones (grabado / delineado / corte) y
  guardado de EGV.
- **Ajustes (F2) → Integración con TraceDraw**: recibe diseños desde el plugin de
  TraceDraw vigilando una carpeta de intercambio (con `notify`, sin sondeo) y puede
  enviarlos al láser automáticamente.

## Línea de comandos (`k40`)

```bash
# SVG -> EGV y envío al láser
k40 svg diseno.svg -o diseno.egv --send --wait

# DXF -> EGV y envío
k40 dxf diseno.dxf -o diseno.egv --send --wait

# G-code -> EGV
k40 gcode trabajo.nc -o trabajo.egv --send --wait

# Enviar un EGV ya generado
k40 send diseno.egv --wait

# Diagnóstico USB / placa M3
k40 usb --m3-info

# Utilidades de velocidad (LaserSpeed)
k40 speed 100 --board M2
k40 decode CV1410801 --board M2
```

`k40 --help` y `k40 <comando> --help` muestran todas las opciones (velocidades de corte,
grabado y raster, pasadas, espejo, rotación, potencia, tablero, etc.).

## Plugin opcional para TraceDraw

La carpeta [Plugin/](Plugin/) contiene un plugin de [TraceDraw](https://github.com/tracedraw/tracedraw)
para enviar el dibujo actual (o la selección) a K40 Úngula con un clic. K40 Úngula genera
una copia del plugin con la carpeta de intercambio ya configurada desde
**Ajustes (F2) → Integración con TraceDraw → Generar plugin para TraceDraw…**.
Instrucciones en [Plugin/README.md](Plugin/README.md).

## Estructura

| Ruta | Contenido |
|---|---|
| `crates/k40-core` | Lógica sin interfaz: SVG, DXF, G-code, EGV, velocidades, rutas, trabajos |
| `crates/k40-cli` | Binario `k40` (clap) |
| `crates/k40-gui` | Aplicación egui `k40-ungula` |
| `crates/k40-usb` | Protocolo USB del K40 con `nusb` (WinUSB), `rusb` (libusb) y `libusb0.dll` (libusb-win32) |
| `crates/k40-i18n` | Traducciones (es / en) |
| `Plugin/` | Plugin opcional de TraceDraw y su documentación |
| `scripts/` | Generadores de fixtures de pruebas |

## Licencia

GPL-3.0-or-later. Ver [LICENSE](LICENSE). Basado en K40 Whisperer de Scorch
(<https://www.scorchworks.com/K40whisperer/k40whisperer.html>).
