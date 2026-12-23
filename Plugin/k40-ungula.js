// Plugin de TraceDraw para enviar el dibujo a K40 Úngula.
//
// Instalación recomendada (sin editar nada a mano):
//   1. En K40 Úngula abre Ajustes (F2) > Integración con TraceDraw, elige la
//      carpeta si quieres cambiarla y pulsa "Generar plugin para TraceDraw…".
//      K40 Úngula escribe una copia de este archivo con SPOOL_DIR ya puesto.
//   2. En TraceDraw: Tools > Plugins > Install Plugin... y elige ese archivo.
//   3. En K40 Úngula marca "Recibir trabajos de TraceDraw" y pulsa Guardar.
//   4. Opcional: en TraceDraw, Options > Customization, asigna un atajo a
//      "Enviar a K40 Úngula".
//
// Si prefieres configurarlo a mano: copia la ruta que muestra K40 Úngula
// (botón "Copiar ruta") en SPOOL_DIR, abajo, usando barras "/" o "\\" dobles,
// y sin dejar la palabra CAMBIAR.
//
// Uso: Tools > Plugins > K40 Úngula > "Enviar a K40 Úngula". El plugin exporta
// la página actual a un archivo .k40.svg en la carpeta de intercambio; si K40
// Úngula está abierto con "Recibir trabajos de TraceDraw" activado, carga el
// diseño al instante (y lo envía al láser si activaste "Enviar al láser
// automáticamente").
//
// Colores para el K40: trazo rojo (#FF0000) = corte, azul (#0000FF) = grabado
// vectorial; el resto (incluidos los rellenos) se envía como raster.

const SPOOL_DIR = 'C:/Users/CAMBIAR/AppData/Roaming/k40-ungula/spool';

function k40SafeName(text) {
  const clean = String(text || 'trabajo')
    .replace(/\.[^.]+$/, '')
    .replace(/[^A-Za-z0-9_-]+/g, '_')
    .replace(/^_+|_+$/g, '');
  return clean || 'trabajo';
}

function k40Send(selectionOnly, format) {
  if (SPOOL_DIR.indexOf('CAMBIAR') >= 0) {
    throw new Error(
      'K40 Ungula: edita SPOOL_DIR en el plugin con la carpeta de intercambio que muestra K40 Ungula.'
    );
  }
  const dir = SPOOL_DIR.replace(/[\\/]+$/, '');
  const ext = format === 'dxf' ? '.k40.dxf' : '.k40.svg';
  const path = dir + '/' + k40SafeName(ActiveDocument.Name) + '-' + Date.now() + ext;
  ActiveDocument.Export(path, format, selectionOnly);
  print('K40 Ungula: enviado a ' + path);
  return path;
}

const TraceDrawPlugin = {
  name: 'K40 Úngula',
  description: 'Envía el dibujo a K40 Úngula para cortarlo o grabarlo.',
  version: '1.0',
  commands: [
    {
      name: 'Enviar a K40 Úngula',
      run() {
        k40Send(false, 'svg');
      },
    },
    {
      name: 'Enviar selección a K40 Úngula',
      run() {
        k40Send(true, 'svg');
      },
    },
    {
      name: 'Enviar a K40 Úngula (DXF, solo vectores)',
      run() {
        k40Send(false, 'dxf');
      },
    },
  ],
};
