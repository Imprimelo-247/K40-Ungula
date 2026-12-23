# Pendientes

Anotaciones para cuando pasemos a compilar y empaquetar para otras plataformas.

## Compilaciones Linux y macOS (pendiente)

- Compilar y empaquetar `k40-ungula` y `k40` para Linux y macOS; por ahora solo
  se compila y prueba en Windows.
- Revisar en Linux el backend de notificación de archivos (`notify` usa inotify)
  y en macOS FSEvents para la integración con TraceDraw.

## Linux: regla udev en el paquete

- Añadir la regla udev del K40 (CH340, `1a86:5512`) al paquete Linux
  (`.deb` / `.rpm` o equivalente), para que el usuario pueda usar el láser sin
  permisos de administrador.
- La regla debe instalarse en `/etc/udev/rules.d/` y el paquete debe recargar
  las reglas (`udevadm control --reload-rules`).

## Windows: ayuda en el instalador

- Añadir en el instalador de Windows un texto de ayuda o un enlace a Zadig.
- El texto debe explicar que el K40 necesita el driver WinUSB (con Zadig)
  antes de conectar el láser con K40 Úngula.
- Enlace de referencia: https://zadig.akeo.ie/
