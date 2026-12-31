//! Translations for K40 Úngula and the command line tool.
//!
//! The source text is Spanish. Each text is a key in the English table.
//! To add a language, add a table like `english` and a `Language` value.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU8, Ordering};

/// Language of the user interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Es,
    En,
}

impl Language {
    /// Code saved in the settings or given on the command line.
    pub fn code(self) -> &'static str {
        match self {
            Language::Es => "es",
            Language::En => "en",
        }
    }

    /// Language from a code like `es` or `en`. Unknown codes give Spanish.
    pub fn from_code(code: &str) -> Self {
        if code.to_ascii_lowercase().starts_with("en") {
            Language::En
        } else {
            Language::Es
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Sets the language of all texts shown after this call.
pub fn set_language(language: Language) {
    CURRENT.store(
        match language {
            Language::Es => 0,
            Language::En => 1,
        },
        Ordering::Relaxed,
    );
}

/// Current language.
pub fn language() -> Language {
    if CURRENT.load(Ordering::Relaxed) == 1 {
        Language::En
    } else {
        Language::Es
    }
}

/// Translates a source text (Spanish) to the current language.
/// Unknown texts are shown as they are.
pub fn tr(key: &'static str) -> &'static str {
    match language() {
        Language::Es => key,
        Language::En => english(key),
    }
}

/// Translates a template and fills each `{}` with one argument, in order.
#[macro_export]
macro_rules! tr_fmt {
    ($key:expr $(, $arg:expr )* $(,)?) => {{
        let template = $crate::tr($key);
        let mut out = String::new();
        let mut rest = template;
        $(
            if let Some(pos) = rest.find("{}") {
                out.push_str(&rest[..pos]);
                out.push_str(&format!("{}", $arg));
                rest = &rest[pos + 2..];
            } else {
                out.push_str(&format!("{}", $arg));
            }
        )*
        out.push_str(rest);
        out
    }};
}

/// English text for each Spanish source text.
fn english(key: &'static str) -> &'static str {
    match key {
        // Operations and EGV labels.
        "grabado raster" => "raster engraving",
        "grabado vectorial" => "vector engraving",
        "corte vectorial" => "vector cutting",
        "grabado raster y vectorial" => "raster and vector engraving",
        "grabado y corte vectorial" => "vector engraving and cutting",
        "grabado raster, grabado vectorial y corte" => {
            "raster engraving, vector engraving and cutting"
        }

        // Recovery and settings messages.
        "no se pudo enviar la orden de Inicio: {}" => "could not send the Home command: {}",
        "no se pudo preparar la vuelta al inicio: {}" => "could not prepare the return to home: {}",
        "no se pudo mover al inicio del diseño: {}" => "could not move to the design start: {}",
        "No se pudieron leer los ajustes: {}" => "Could not read the settings: {}",
        "Error al guardar los ajustes: {}" => "Error saving the settings: {}",
        "No se pudieron guardar los ajustes: {}" => "Could not save the settings: {}",
        "No se encontró la carpeta de configuración del usuario." => {
            "The user configuration folder was not found."
        }
        "Ajustes (JSON)" => "Settings (JSON)",
        "Ajustes leídos de {}" => "Settings read from {}",
        "Ajustes no válidos: {}" => "Invalid settings: {}",
        "No se pudo leer {}: {}" => "Could not read {}: {}",
        "Error al cargar el SVG: {}" => "Error loading the SVG: {}",
        "El SVG no tiene ancho o alto explícito. Se usa el tamaño del viewBox." => {
            "The SVG has no explicit width or height. The viewBox size is used."
        }
        "Se ignoró una imagen externa no permitida." => {
            "A disallowed external image was ignored."
        }
        "Se ignoró una imagen demasiado grande." => {
            "An image that is too large was ignored."
        }
        "Error al crear la vista previa: {}" => "Error creating the preview: {}",
        "Error al cargar el G-code: {}" => "Error loading the G-code: {}",
        "El archivo es demasiado grande (máximo 64 MiB)." => {
            "The file is too large (maximum 64 MiB)."
        }
        "Aviso G-code: {}" => "G-code warning: {}",
        "Error al cargar el DXF: {}" => "Error loading the DXF: {}",
        "Unidades del DXF" => "DXF units",
        "El DXF no indica unidades. ¿Está dibujado en milímetros?\n\nSí = milímetros, No = pulgadas" => {
            "The DXF does not specify units. Is it drawn in millimeters?\n\nYes = millimeters, No = inches"
        }
        "DXF: {}" => "DXF: {}",
        "Diseño (SVG, DXF, G-code)" => "Design (SVG, DXF, G-code)",
        "No hay ningún diseño abierto." => "No design is open.",
        "No se encontró el archivo: {}" => "File not found: {}",
        "Hay un trabajo en curso. Detenlo antes de quitar el diseño." => {
            "A job is running. Stop it before removing the design."
        }
        "No hay datos para: {}." => "No data for: {}.",
        "Error al generar el EGV: {}" => "Error generating the EGV: {}",
        "No se puede guardar un EGV con los ajustes de potencia M3 activados." => {
            "Cannot save an EGV with M3 power settings on."
        }
        "Datos guardados en: {}" => "Data saved to: {}",
        "No se pudo escribir {}: {}" => "Could not write {}: {}",
        "{} no tiene datos EGV." => "{} has no EGV data.",

        // Sending and status messages.
        "Devolviendo el cabezal al inicio del diseño…" => {
            "Returning the head to the design start…"
        }
        "Conectando con el láser…" => "Connecting to the laser…",
        "Datos listos; enviando…" => "Data ready; sending…",
        "Enviando al láser… {}%" => "Sending to the laser… {}%",
        "Esperando a que termine el láser…" => "Waiting for the laser to finish…",
        "Trabajo detenido. El cabezal volvió al inicio del diseño." => {
            "Job stopped. The head returned to the design start."
        }
        "sin detalle" => "no details",
        "Trabajo detenido, pero no se pudo devolver el cabezal al inicio ({}). Pulsa «Inicio» antes de mover o cortar." => {
            "Job stopped, but the head could not return to the start ({}). Press «Home» before moving or cutting."
        }
        "Error al enviar: {}. El cabezal volvió al inicio del diseño." => {
            "Send error: {}. The head returned to the design start."
        }
        "Error al enviar: {}. No se pudo devolver el cabezal al inicio ({}). Pulsa «Inicio» antes de mover o cortar." => {
            "Send error: {}. The head could not return to the start ({}). Press «Home» before moving or cutting."
        }
        "Error al enviar: {}" => "Send error: {}",
        "Posición del cabezal desconocida. Pulsa «Inicio» o «Inicializar láser» antes de mover o cortar." => {
            "Head position unknown. Press «Home» or «Initialize laser» before moving or cutting."
        }
        "El diseño no cabe en el área de trabajo con espejo o rotación activados. Desactívalos para cortar solo la parte que cabe." => {
            "The design does not fit in the work area with mirror or rotation on. Turn them off to cut only the part that fits."
        }
        "El diseño no cabe en el área de trabajo desde la posición actual del cabezal. Mueve el cabezal o el diseño." => {
            "The design does not fit in the work area from the current head position. Move the head or the design."
        }
        "Hay un trabajo en curso. Detenlo antes de inicializar el láser." => {
            "A job is running. Stop it before initializing the laser."
        }
        "El láser respondió {} (se esperaba {})." => "The laser replied {} (expected {}).",
        "El láser encontrado no responde." => "The laser found does not respond.",
        "Láser inicializado. Cabezal en inicio." => "Laser initialized. Head at home.",
        "Error al ir a inicio: {}" => "Error going home: {}",
        "Error al desbloquear el riel: {}" => "Error unlocking the rail: {}",
        "Riel desbloqueado. Posición del cabezal desconocida; pulsa «Inicio» antes de mover o cortar." => {
            "Rail unlocked. Head position unknown; press «Home» before moving or cutting."
        }
        "Hay un trabajo en curso. Detenlo antes de ir a inicio." => {
            "A job is running. Stop it before going home."
        }
        "Cabezal en inicio." => "Head at home.",
        "Inicio: {}" => "Home: {}",
        "Hay un trabajo en curso. Detenlo antes de desbloquear el riel." => {
            "A job is running. Stop it before unlocking the rail."
        }
        "Desbloquear riel: {}" => "Unlock rail: {}",
        "Hay un trabajo en curso. Detenlo antes de ejecutar esta orden." => {
            "A job is running. Stop it before running this command."
        }
        "Deteniendo el trabajo y devolviendo el cabezal al inicio…" => {
            "Stopping the job and returning the head to the start…"
        }
        "No hay ningún trabajo en curso." => "No job is running.",
        "No se puede disparar mientras hay un envío en curso." => {
            "Cannot fire while a send is in progress."
        }
        "Disparo de prueba: {} ms, potencia {}%." => "Test fire: {} ms, power {}%.",
        "Potencia PWM ajustada a {}% (sin disparo)." => "PWM power set to {}% (no fire).",
        "Error en el disparo de prueba: {}" => "Test fire error: {}",
        "Posición del cabezal desconocida. Pulsa «Inicio» antes de mover con los botones." => {
            "Head position unknown. Press «Home» before moving with the buttons."
        }
        "Láser no conectado: posición del diseño actualizada sin mover. Posición real del cabezal desconocida." => {
            "Laser not connected: design position updated without moving. Real head position unknown."
        }
        "Láser no conectado: marca de referencia movida solo en la vista." => {
            "Laser not connected: reference mark moved in the view only."
        }
        "Error al mover: {}" => "Move error: {}",
        "Error al preparar el movimiento: {}" => "Error preparing the move: {}",
        "Error al mover: {}. Posición del cabezal desconocida; pulsa «Inicio»." => {
            "Move error: {}. Head position unknown; press «Home»."
        }
        "No se movió el cabezal: {}. Posición desconocida; pulsa «Inicio» al conectar." => {
            "The head did not move: {}. Position unknown; press «Home» after connecting."
        }
        "Error al volver al inicio del diseño: {}. Posición del cabezal desconocida; pulsa «Inicio»." => {
            "Error returning to the design start: {}. Head position unknown; press «Home»."
        }
        "No se pudo ir a inicio: {}. Posición desconocida." => {
            "Could not go home: {}. Position unknown."
        }
        "El tiempo de raster solo se calcula con un SVG abierto." => {
            "Raster time is only calculated with an SVG open."
        }
        "El SVG no tiene contenido raster." => "The SVG has no raster content.",
        "El paso del raster debe ser de al menos 1 mil (0.001 in)." => {
            "Raster step must be at least 1 mil (0.001 in)."
        }
        "Tiempo de raster aproximado: {} ({} líneas)" => {
            "Approximate raster time: {} ({} lines)"
        }
        "Error al calcular el raster: {}" => "Error calculating the raster: {}",
        "Current Position: desconocida" => "Current Position: unknown",

        // Menus.
        "Archivo" => "File",
        "Guardar archivo de ajustes…" => "Save settings file…",
        "Leer archivo de ajustes…" => "Read settings file…",
        "Abrir diseño (SVG/DXF/G-code)…" => "Open design (SVG/DXF/G-code)…",
        "Recargar diseño" => "Reload design",
        "Enviar archivo EGV al láser…" => "Send EGV file to the laser…",
        "Guardar archivo EGV" => "Save EGV file",
        "Grabado raster" => "Raster engraving",
        "Grabado vectorial" => "Vector engraving",
        "Corte vectorial" => "Vector cutting",
        "Operaciones G-code" => "G-code operations",
        "Grabado raster y vectorial" => "Raster and vector engraving",
        "Grabado y corte vectorial" => "Vector engraving and cutting",
        "Raster, grabado vectorial y corte" => "Raster, vector engraving and cutting",
        "Salir" => "Exit",
        "Ver" => "View",
        "Refrescar   <F5>" => "Refresh   <F5>",
        "Mostrar imagen raster" => "Show raster image",
        "Mostrar grabado vectorial" => "Show vector engraving",
        "Mostrar corte vectorial" => "Show vector cutting",
        "Mostrar trazados G-code" => "Show G-code paths",
        "Mostrar tiempos estimados" => "Show estimated times",
        "Zoom al tamaño del diseño" => "Zoom to design size",
        "Herramientas" => "Tools",
        "Calcular tiempo de raster" => "Calculate raster time",
        "Trazar contorno con el cabezal <Ctrl-T>…" => {
            "Trace outline with the head <Ctrl-T>…"
        }
        "Inicializar láser <Ctrl-I>" => "Initialize laser <Ctrl-I>",
        "Descongelar láser <Ctrl-F>" => "Unfreeze laser <Ctrl-F>",
        "Descongelar láser" => "Unfreeze laser",
        "USB" => "USB",
        "Reiniciar USB" => "Reset USB",
        "Liberar USB" => "Release USB",
        "Ajustes" => "Settings",
        "Ajustes generales <F2>" => "General settings <F2>",
        "Ajustes de raster <F3>" => "Raster settings <F3>",
        "Ajustes rotativos <F4>" => "Rotary settings <F4>",
        "Ajustes avanzados <F6>" => "Advanced settings <F6>",
        "Ayuda" => "Help",
        "Conectado" => "Connected",
        "Sin conexión" => "Disconnected",

        // Left panel.
        "Inicializar láser" => "Initialize laser",
        "Abrir diseño" => "Open design",
        "Controles de posición" => "Position controls",
        "Inicio" => "Home",
        "Desbloquear riel" => "Unlock rail",
        "Paso" => "Step",
        "Mover a" => "Move to",
        "Ejecutar G-code" => "Run G-code",
        "Fracción de potencia (0–1)" => "Power fraction (0–1)",
        "Velocidad" => "Speed",
        "Fracción" => "Fraction",
        "de potencia" => "of power",
        "Grabado, delineado y corte" => "Engrave, outline and cut",
        "Grabado raster, vectorial y corte" => "Raster, vector engraving and cutting",
        "Grabado y delineado" => "Engrave and outline",
        "Corte" => "Cut",
        "Grabado" => "Engrave",
        "Delineado y corte" => "Outline and cut",
        "Grabado vectorial y corte" => "Vector engraving and cutting",
        "Delineado" => "Outline",
        "Tiempo (ms)" => "Time (ms)",
        "Potencia (0–1)" => "Power (0–1)",
        "Disparo de prueba" => "Test fire",
        "Pausa/Parar" => "Pause/Stop",

        // Advanced panel.
        "Ocultar avanzados" => "Hide advanced",
        "Agrupar tareas de grabado" => "Group engraving tasks",
        "Agrupar tareas vectoriales" => "Group vector tasks",
        "Ajustes avanzados" => "Advanced settings",
        "Invertir color del raster" => "Invert raster color",
        "Espejo del diseño" => "Mirror design",
        "Rotar el diseño" => "Rotate design",
        "Cortar primero lo interior" => "Cut inner paths first",
        "Usar coordenadas de entrada" => "Use input coordinates",
        "Pasos G-code" => "G-code passes",
        "Pasos grabado raster" => "Raster engraving passes",
        "Pasos grabado vectorial" => "Vector engraving passes",
        "Pasos corte vectorial" => "Vector cutting passes",
        "Motor rotativo (eje Y)" => "Rotary motor (Y axis)",
        "Escala rotativa" => "Rotary scale",
        "Escala X láser" => "Laser X scale",
        "Escala Y láser" => "Laser Y scale",

        // Canvas and time estimates.
        "Abre un archivo SVG, DXF o G-code" => "Open an SVG, DXF or G-code file",
        "Gcode: {}" => "Gcode: {}",
        "Corte vectorial: {}" => "Vector cutting: {}",
        "Grabado vectorial: {}" => "Vector engraving: {}",
        "Grabado raster: {}" => "Raster engraving: {}",
        "El G-code no tiene movimientos para el láser" => {
            "The G-code has no laser movements"
        }
        "El DXF no tiene líneas para el láser" => "The DXF has no laser lines",

        // General settings window.
        "Ajustes generales" => "General settings",
        "Idioma" => "Language",
        "Unidades" => "Units",
        "Ir a inicio al inicializar" => "Go home on initialize",
        "Ir a inicio en esquina superior derecha" => "Home at upper right corner",
        "Preprocesar datos CRC" => "Preprocess CRC data",
        "Esperar a que termine el láser" => "Wait for the laser to finish",
        "Reducir uso de memoria" => "Reduce memory use",
        "Después de terminar el trabajo:" => "After the job ends:",
        "Sonido" => "Sound",
        "Informe" => "Report",
        "Ejecutar archivo por lotes" => "Run batch file",
        "Ruta del archivo por lotes" => "Batch file path",
        "Nombre de placa" => "Board name",
        "Ancho del área láser" => "Laser area width",
        "Alto del área láser" => "Laser area height",
        "Factor de escala X" => "X scale factor",
        "Factor de escala Y" => "Y scale factor",
        "Opciones de Laser-M3" => "Laser-M3 options",
        "PWM de hardware (M3)" => "Hardware PWM (M3)",
        "Usar potencia en códigos de velocidad (Wxxx)" => {
            "Use power in speed codes (Wxxx)"
        }
        "Solo M3 con firmware 2024.01.18g o posterior. Las M3 anteriores son M2+." => {
            "M3 with firmware 2024.01.18g or later only. Earlier M3 boards are M2+."
        }
        "Corregir velocidad real (92 %)" => "Correct rated speed (92%)",
        "Quitar límite de 240 mm/s" => "Remove 240 mm/s limit",
        "Corregir velocidades bajas" => "Correct low speeds",
        "Ráster horizontal (aceleración)" => "Horizontal raster (acceleration)",
        "Aceleración forzada (0 = auto)" => "Forced acceleration (0 = auto)",
        "Mostrar ajustes de potencia" => "Show power settings",
        "Mostrar botón de disparo de prueba" => "Show test fire button",
        "Potencia máxima (%)" => "Maximum power (%)",
        "(demasiado alta puede dañar el tubo láser)" => {
            "(too high can damage the laser tube)"
        }
        "Archivo de configuración" => "Configuration file",
        "Guardar" => "Save",
        "Descartar" => "Discard",
        "Cerrar" => "Close",
        "¿Guardar los cambios realizados?" => "Save the changes you made?",
        "Si los descartas, los ajustes vuelven a como estaban antes de abrir esta ventana." => {
            "If you discard them, the settings go back to how they were before you opened this window."
        }

        // Raster settings window.
        "Ajustes de raster" => "Raster settings",
        "Paso de barrido" => "Scan step",
        "Resolución" => "Resolution",
        "Semitonos (dither)" => "Halftone (dither)",
        "Resolución de semitonos" => "Halftone resolution",
        "Pendiente, negro ({})" => "Black slope ({})",
        "Pendiente, blanco ({})" => "White slope ({})",
        "Transición ({})" => "Transition ({})",
        "Grabar de abajo hacia arriba" => "Engrave from bottom to top",
        "Restablecer" => "Reset",

        // Rotary settings window.
        "Ajustes rotativos" => "Rotary settings",
        "Usar ajustes rotativos (eje Y)" => "Use rotary settings (Y axis)",
        "Factor de escala rotativo (eje Y)" => "Rotary scale factor (Y axis)",
        "Velocidad rápida (0 por defecto)" => "Rapid speed (0 by default)",

        // Report, USB and trace messages.
        "Informe del trabajo" => "Job report",
        "No se pudo ejecutar el archivo por lotes: {}" => {
            "Could not run the batch file: {}"
        }
        "Trabajo terminado." => "Job finished.",
        "\n\nSalida del archivo por lotes:\n{}" => "\n\nBatch file output:\n{}",
        "\n\nErrores del archivo por lotes:\n{}" => "\n\nBatch file errors:\n{}",
        "USB reiniciado." => "USB reset.",
        "Reiniciar USB: {}" => "Reset USB: {}",
        "USB liberado." => "USB released.",
        "No hay diseño SVG cargado." => "No SVG design is loaded.",
        "No hay diseño cargado." => "No design is loaded.",
        "No hay datos para trazar." => "No data to trace.",
        "Error al preparar el trazado: {}" => "Error preparing the trace: {}",
        "Trazar contorno" => "Trace outline",
        "Láser encendido al trazar" => "Laser on while tracing",
        "Separación diseño-trazo" => "Design-trace gap",
        "Velocidad de trazado" => "Trace speed",
        "Potencia durante el trazado (0–1)" => "Power while tracing (0–1)",
        "Cancelar" => "Cancel",
        "Acerca de K40 Úngula" => "About K40 Úngula",
        "Portado a Rust desde K40 Whisperer de Scorch (www.scorchworks.com)." => {
            "Ported to Rust from Scorch's K40 Whisperer (www.scorchworks.com)."
        }
        "Licencia GPL-3.0." => "GPL-3.0 license.",

        // USB errors.
        " (en Linux, añade una regla udev para 1a86:5512)" => {
            " (on Linux, add a udev rule for 1a86:5512)"
        }
        " (en Windows, instala el controlador WinUSB para 1a86:5512 con Zadig)" => {
            " (on Windows, install the WinUSB driver for 1a86:5512 with Zadig)"
        }
        "No se encontró el láser (USB 1a86:5512). Conéctalo y enciéndelo.{}" => {
            "Laser not found (USB 1a86:5512). Connect it and turn it on.{}"
        }
        "Error USB: {}{}" => "USB error: {}{}",
        "Envío detenido por el usuario." => "Transfer stopped by the user.",
        "El búfer del láser está lleno; esperando…" => {
            "The laser buffer is full; waiting…"
        }
        "El láser no responde tras {} tiempos de espera USB. Revisa el cable USB y la alimentación." => {
            "The laser does not respond after {} USB timeouts. Check the USB cable and power."
        }
        "Tiempo de espera USB #{}" => "USB timeout #{}",
        "Demasiados errores de transmisión ({} errores CRC). Revisa el cable USB." => {
            "Too many transmission errors ({} CRC errors). Check the USB cable."
        }
        "Error de transmisión (CRC) #{}" => "Transmission error (CRC) #{}",
        "El láser dejó de responder al terminar la operación." => {
            "The laser stopped responding when the job ended."
        }
        "El K40 no aceptó la petición USB de inicio (177): {}" => {
            "The K40 did not accept the USB start request (177): {}"
        }

        // Default folder for opening designs.
        "Carpeta predeterminada para abrir diseños" => {
            "Default folder for opening designs"
        }
        "Ruta de la carpeta" => "Folder path",
        "Elegir carpeta…" => "Choose folder…",
        "Quitar" => "Clear",
        "La carpeta no existe." => "The folder does not exist.",
        "La carpeta predeterminada no existe. Se usa la última carpeta." => {
            "The default folder does not exist. Using the last folder."
        }

        // TraceDraw integration (spool folder).
        "Integración con TraceDraw" => "TraceDraw integration",
        "Recibir trabajos de TraceDraw" => "Receive jobs from TraceDraw",
        "Enviar al láser automáticamente" => "Send to the laser automatically",
        "Carpeta de intercambio" => "Spool folder",
        "Copiar ruta" => "Copy path",
        "Ruta copiada: {}" => "Path copied: {}",
        "Generar plugin para TraceDraw…" => "Generate plugin for TraceDraw…",
        "Genera el plugin con esta carpeta y en TraceDraw usa Tools > Plugins > Install Plugin… con el archivo generado." => {
            "Generate the plugin with this folder and in TraceDraw use Tools > Plugins > Install Plugin… with the generated file."
        }
        "Plugin generado en {}. En TraceDraw: Tools > Plugins > Install Plugin…" => {
            "Plugin written to {}. In TraceDraw: Tools > Plugins > Install Plugin…"
        }
        "Escuchando: {}" => "Watching: {}",
        "El vigilante no está activo." => "The watcher is not active.",
        "No se pudo vigilar la carpeta de TraceDraw: {}" => {
            "Could not watch the TraceDraw folder: {}"
        }
        "Recibido de TraceDraw: {}" => "Received from TraceDraw: {}",

        // Simulation window.
        "Simular" => "Simulate",
        "Abrir la simulación del trabajo" => "Open the job simulation",
        "Simulación" => "Simulation",
        "Reproducir" => "Play",
        "Pausar" => "Pause",
        "Reiniciar" => "Restart",
        "Mostrar recorrido" => "Show travel",
        "Mostrar trazado" => "Show toolpath",
        "Mostrar imagen" => "Show image",
        "No hay recorrido para simular." => "No path to simulate.",
        "Desplazamiento" => "Travel",
        "Ahora: {}" => "Now: {}",
        "Cabezal: X={} mm Y={} mm" => "Head: X={} mm Y={} mm",

        // Profiles, selection and undo/redo.
        "Deshacer" => "Undo",
        "Rehacer" => "Redo",
        "Deshacer (Ctrl+Z)" => "Undo (Ctrl+Z)",
        "Rehacer (Ctrl+Y o Ctrl+Mayús+Z)" => "Redo (Ctrl+Y or Ctrl+Shift+Z)",
        "Perfiles" => "Profiles",
        "Los perfiles se aplican a líneas SVG." => "Profiles apply to SVG lines.",
        "Haz clic en una línea del SVG para seleccionarla." => {
            "Click an SVG line to select it."
        }
        "Seleccionada: {} líneas. Pulsa un cuadrito para pintarla." => {
            "Selected: {} lines. Click a square to paint it."
        }
        "Delineado azul" => "Blue outline",
        "Delineado verde" => "Green outline",
        "Corte rojo" => "Red cut",
        "Corte naranja" => "Orange cut",
        "Grabado negro" => "Black engrave",
        "Grabado morado" => "Purple engrave",

        // Command line runtime messages.
        "Paquetes listos; enviando {} bytes al láser." => {
            "Packets ready; sending {} bytes to the laser."
        }
        "Enviando al láser: {}%" => "Sending to the laser: {}%",
        "Listo." => "Ready.",
        "aviso: {}" => "warning: {}",
        "aviso: el DXF no indica unidades; se usan milímetros" => {
            "warning: the DXF does not specify units; using millimeters"
        }
        "{}: {} unidades, {} líneas de corte, {} de grabado, {} avisos" => {
            "{}: {} units, {} cut lines, {} engrave lines, {} warnings"
        }
        "Enviando {} bytes de EGV a {}" => "Sending {} bytes of EGV to {}",
        "Láser listo (respuesta {})." => "Laser ready (response {}).",
        "El láser respondió con el código {} (se esperaba {})." => {
            "The laser replied with code {} (expected {})."
        }
        "El láser respondió {} ({}); se esperaba {} ({})." => {
            "The laser replied {} ({}); expected {} ({})."
        }
        "El láser respondió {} ({}). Se esperaba {} ({})." => {
            "The laser replied {} ({}). Expected {} ({})."
        }
        "Láser listo (respuesta {}: {})." => "Laser ready (response {}: {}).",
        "Listo" => "Ready",
        "Ocupado" => "Busy",
        "Rechazado" => "Rejected",
        "Terminado" => "Finished",
        "Bajo consumo (low power)" => "Low power",
        "M3 terminado (serie confirmada)" => "M3 finished (serial confirmed)",
        "Fallo USB" => "USB failure",
        "Código {}" => "Code {}",
        "Pedir información M3 (AT01)" => "Request M3 information (AT01)",
        "Petición AT01 enviada a la placa M3." => "AT01 request sent to the M3 board.",
        "Información M3 (AT01): {}" => "M3 information (AT01): {}",
        "Número de serie confirmado." => "Serial number confirmed.",
        "El número de serie no corresponde a la placa." => {
            "The serial number does not match the board."
        }
        "error: {}" => "error: {}",
        "no se pudo leer {}: {}" => "could not read {}: {}",
        "no se pudo escribir {}: {}" => "could not write {}: {}",
        "JSON no válido en {}: {}" => "invalid JSON in {}: {}",
        "el ecoord {} debe tener 3 o 5 valores; tiene {}" => {
            "ecoord {} must have 3 or 5 values, has {}"
        }
        "Se escribieron {} bytes en {} ({} puntos)" => {
            "Wrote {} bytes to {} ({} points)"
        }
        "{}: {} x {} mm, {} líneas de corte, {} de grabado, raster: {}" => {
            "{}: {} x {} mm, {} cut lines, {} engrave lines, raster: {}"
        }
        "{}: {} puntos G-code, {} avisos" => "{}: {} G-code points, {} warnings",
        "Se escribieron {} bytes EGV en {}" => "Wrote {} EGV bytes to {}",
        "Wrote {} EGV bytes to {}" => "Wrote {} EGV bytes to {}",

        _ => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_language_and_formats_text() {
        set_language(Language::Es);
        assert_eq!(tr("Abrir diseño"), "Abrir diseño");
        assert_eq!(tr_fmt!("Error al enviar: {}", 3), "Error al enviar: 3");
        set_language(Language::En);
        assert_eq!(tr("Abrir diseño"), "Open design");
        assert_eq!(tr_fmt!("Error al enviar: {}", 3), "Send error: 3");
        assert_eq!(tr("texto desconocido"), "texto desconocido");
        set_language(Language::Es);
    }
}
