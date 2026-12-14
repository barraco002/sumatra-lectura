"""Rendimiento del índice: un PDF nuevo debe pasar una sola vez por pdfinfo.

Se ejecuta con el Python de calibre:

    calibre-debug -e pruebas\\rendimiento_indice.py

Usa datos de prueba en una carpeta temporal: no toca la configuración real de
Sumatra ni de calibre. calibre-debug ejecuta con -OO (sin assert): todo se
comprueba con comprobar().
"""
import os, shutil, sys, tempfile, time, traceback

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TMP = tempfile.mkdtemp(prefix='sumatra-lectura-rendimiento-')
for carpeta in ('datos', 'calibre', 'sumatra', 'libros'):
    os.makedirs(os.path.join(TMP, carpeta))
# Antes de importar el índice: todas sus rutas apuntan a la carpeta temporal.
os.environ.update(LECTURAS_DATOS=os.path.join(TMP, 'datos'), CALIBRE_CONFIG=os.path.join(TMP, 'calibre'),
                  SUMATRA_AJUSTES=os.path.join(TMP, 'sumatra', 'SumatraPDF-settings.txt'))
sys.path[:0] = [RAIZ, os.path.join(RAIZ, 'lecturas')]

from qt.core import QApplication, QPageSize, QPainter, QPdfWriter
app = QApplication.instance() or QApplication([])
import indice

PRUEBAS = []


def prueba(f):
    PRUEBAS.append(f)
    return f


def comprobar(condicion, mensaje=''):
    """calibre-debug ejecuta Python con -OO, que elimina los assert: las pruebas comprueban con esto."""
    if not condicion:
        raise AssertionError(mensaje)


# ------------------------------------------------------------------ material de prueba

def pdf(ruta, titulo, paginas):
    w = QPdfWriter(ruta)
    w.setTitle(titulo)
    w.setPageSize(QPageSize(QPageSize.PageSizeId.A5))
    p = QPainter(w)
    for i in range(paginas):
        if i:
            w.newPage()
        p.drawText(200, 400, f'{titulo}, página {i + 1}')
    p.end()
    return ruta


LIBRO = pdf(os.path.join(TMP, 'libros', 'Rimas.pdf'), 'Rimas', 3)
with open(indice.SUMATRA_AJUSTES, 'w', encoding='utf-8') as f:
    f.write('FileStates [\n'
            '\t[\n'
            f'\t\tFilePath = {LIBRO}\n'
            '\t\tPageNo = 2\n'
            '\t\tPageCount = 3\n'
            '\t]\n'
            ']\n')


# ------------------------------------------------------------------ conteo de poppler

@prueba
def pdf_nuevo_una_sola_pasada_de_poppler_y_repeticion_sin_llamadas():
    conteo = {}
    temporales = []
    poppler_original = indice._poppler
    temporal_original = indice._pdf_temporal

    def poppler_contado(herramienta, *args, **kwargs):
        conteo[herramienta] = conteo.get(herramienta, 0) + 1
        return poppler_original(herramienta, *args, **kwargs)

    def temporal_contado(ruta):
        temporales.append(ruta)
        return temporal_original(ruta)

    indice._poppler = poppler_contado
    indice._pdf_temporal = temporal_contado
    try:
        datos = indice.actualizar()
        comprobar(conteo == {'pdfinfo.exe': 1, 'pdftoppm.exe': 1},
                  f'un PDF nuevo debe pedir 1 pdfinfo y 1 pdftoppm, no doble pdfinfo: {conteo}')
        comprobar(len(temporales) == 1,
                  f'una versión debe resolverse una sola vez para poppler (sin segunda copia temporal): {len(temporales)}')
        rec = datos['libros'][indice.clave(LIBRO)]
        comprobar(rec['titulo'] == 'Rimas' and rec['paginas'] == 3 and rec['paginas_exactas'], rec)
        comprobar(abs((rec.get('progreso') or 0) - 2 / 3) < 1e-3, rec)
        comprobar(rec['portada'] and os.path.isfile(os.path.join(indice.DATOS_DIR, rec['portada'])),
                  'portada del PDF')

        conteo.clear()
        temporales.clear()
        t0 = time.perf_counter()
        indice.actualizar()
        segunda = time.perf_counter() - t0
        comprobar(not conteo, f'repetir actualizar sin cambios no debe llamar a poppler: {conteo}')
        comprobar(not temporales, f'repetir actualizar sin cambios no debe resolver temporales: {len(temporales)}')
        comprobar(segunda < 0.5, f'la segunda pasada usa la caché ({segunda:.2f} s)')
        print(f'      (PDF nuevo: 1 pdfinfo + 1 pdftoppm; segunda pasada {segunda * 1000:.0f} ms, 0 llamadas)')
    finally:
        indice._poppler = poppler_original
        indice._pdf_temporal = temporal_original


if __name__ == '__main__':
    fallos = 0
    for f in PRUEBAS:
        try:
            f()
            print('  ok    ', f.__name__)
        except Exception:
            fallos += 1
            print('  FALLA ', f.__name__)
            traceback.print_exc()
    print(f'\n{len(PRUEBAS) - fallos} de {len(PRUEBAS)} pruebas correctas')
    shutil.rmtree(TMP, ignore_errors=True)
    sys.exit(1 if fallos else 0)
