"""Pruebas de concurrencia de lecturas.json y del cierre de la ventana.

Se ejecutan con el Python de calibre:

    calibre-debug -e pruebas\\lecturas_concurrencia.py

Usan una carpeta temporal: nunca tocan el lecturas.json real ni los ajustes reales.
calibre-debug ejecuta con -OO (sin assert): todo se comprueba con comprobar().
"""
import json, os, shutil, subprocess, sys, tempfile, threading, time, traceback, zipfile

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TMP = tempfile.mkdtemp(prefix='sumatra-lectura-concurrencia-')
for carpeta in ('datos', 'calibre', 'sumatra', 'libros'):
    os.makedirs(os.path.join(TMP, carpeta))
# Antes de importar el índice: todas sus rutas apuntan a la carpeta temporal.
os.environ.update(LECTURAS_DATOS=os.path.join(TMP, 'datos'), CALIBRE_CONFIG=os.path.join(TMP, 'calibre'),
                  SUMATRA_AJUSTES=os.path.join(TMP, 'sumatra', 'SumatraPDF-settings.txt'),
                  LECTURAS_SIN_INDICE='1', LECTURAS_ESQUEMA='claro')
sys.path[:0] = [RAIZ, os.path.join(RAIZ, 'lecturas')]

from qt.core import QApplication, QTimer
app = QApplication.instance() or QApplication([])
import indice, ventana

PRUEBAS = []


def prueba(f):
    PRUEBAS.append(f)
    return f


def comprobar(condicion, mensaje=''):
    if not condicion:
        raise AssertionError(mensaje)


# ------------------------------------------------------------------ material

def epub(ruta, titulo, autor, capitulos):
    opf = (f'<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" '
           f'unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
           f'<dc:identifier id="id">{titulo}</dc:identifier><dc:title>{titulo}</dc:title>'
           f'<dc:creator>{autor}</dc:creator><dc:language>es</dc:language></metadata><manifest>'
           + ''.join(f'<item id="c{i}" href="c{i}.xhtml" media-type="application/xhtml+xml"/>'
                     for i in range(len(capitulos)))
           + '</manifest><spine>' + ''.join(f'<itemref idref="c{i}"/>' for i in range(len(capitulos)))
           + '</spine></package>')
    with zipfile.ZipFile(ruta, 'w') as z:
        z.writestr(zipfile.ZipInfo('mimetype'), 'application/epub+zip')
        z.writestr('META-INF/container.xml',
                   '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
                   '<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>'
                   '</rootfiles></container>')
        z.writestr('OEBPS/content.opf', opf)
        for i, texto in enumerate(capitulos):
            z.writestr(f'OEBPS/c{i}.xhtml', f'<html xmlns="http://www.w3.org/1999/xhtml"><body><p>{texto}</p></body></html>',
                       compress_type=zipfile.ZIP_DEFLATED)
    return ruta


LIBRO = epub(os.path.join(TMP, 'libros', 'Niebla - Unamuno.epub'), 'Niebla', 'Unamuno', ['Hola ' * 500])


def _escribir_ajustes(posicion):
    with open(indice.SUMATRA_AJUSTES, 'w', encoding='utf-8') as f:
        f.write(f'FileStates [\n\t[\n\t\tFilePath = {LIBRO}\n\t\tPageNo = {posicion}\n\t\tPageCount = 0\n\t]\n]\n')
    ahora = time.time()
    os.utime(indice.SUMATRA_AJUSTES, (ahora, ahora))


def _preparar(posicion='bm:1:0:0'):
    _escribir_ajustes(posicion)
    datos = indice.actualizar()
    comprobar(indice.clave(LIBRO) in datos['libros'], 'el escenario debe dejar el libro en el índice')
    return datos


def _rec_en_disco():
    with open(indice.DATOS, encoding='utf-8') as f:
        return json.load(f)['libros'][indice.clave(LIBRO)]


def _instalar_bloqueo():
    original = indice._refrescar_archivo
    entrado, soltar = threading.Event(), threading.Event()

    def envoltorio(rec):
        entrado.set()
        soltar.wait(15)
        return original(rec)

    indice._refrescar_archivo = envoltorio
    return original, entrado, soltar


def _esperar(condicion, timeout=10):
    """Procesa la cola de Qt hasta que se cumpla la condición o venza el plazo."""
    fin = time.monotonic() + timeout
    while True:
        app.processEvents()
        if condicion():
            return True
        if time.monotonic() >= fin:
            return bool(condicion())
        time.sleep(0.01)


def _rutas_visibles(w):
    return [w.filtro.index(i, 0).data(ventana.ROL)['ruta'] for i in range(w.filtro.rowCount())]


def _cerrar_ventana(w, soltar=None):
    if soltar is not None:
        soltar.set()
    if w is None:
        return
    try:
        if w.indexador.isRunning():
            cancelar = getattr(w.indexador, 'cancelar', None)
            if cancelar:
                cancelar()
            _esperar(lambda: not w.indexador.isRunning(), 10)
    finally:
        w.hide()
        w.deleteLater()
        app.processEvents()


# ------------------------------------------------------------------ mutex y timeout

@prueba
def mutex_lecturas_serializa_y_es_recursivo():
    comprobar(getattr(indice, 'MUTEX_LECTURAS', None) == r'Local\SumatraLecturasJson',
              f"el mutex debe ser Local\\SumatraLecturasJson y es {getattr(indice, 'MUTEX_LECTURAS', None)!r}")
    comprobar(hasattr(indice, 'bloqueo_lecturas'), 'falta bloqueo_lecturas()')
    # Recursivo en el mismo hilo: actualizar() llama a guardar() con el bloqueo ya tomado.
    anidados = []

    def anidar():
        with indice.bloqueo_lecturas():
            with indice.bloqueo_lecturas():
                anidados.append(1)

    hilo = threading.Thread(target=anidar, daemon=True)
    hilo.start()
    hilo.join(10)
    comprobar(not hilo.is_alive(), 'el bloqueo anidado en el mismo hilo se colgó')
    comprobar(anidados == [1], 'el bloqueo anidado no llegó al fondo')
    # Serializa entre hilos: mientras este hilo lo tiene, otro espera.
    empezado, hecho, errores = threading.Event(), [], []

    def trabajador():
        empezado.set()
        try:
            with indice.bloqueo_lecturas():
                hecho.append(1)
        except BaseException as e:
            errores.append(e)

    with indice.bloqueo_lecturas():
        hilo = threading.Thread(target=trabajador, daemon=True)
        hilo.start()
        comprobar(empezado.wait(5), 'el hilo trabajador no arrancó')
        hilo.join(0.5)
        comprobar(hilo.is_alive(), 'bloqueo_lecturas no esperó a que se soltara el bloqueo de otro hilo')
        comprobar(not hecho, 'no debió adquirir el bloqueo mientras estaba tomado')
    hilo.join(10)
    comprobar(not hilo.is_alive(), 'el hilo no terminó después de soltar el bloqueo')
    comprobar(not errores, repr(errores))
    comprobar(hecho == [1], 'el bloqueo ajeno no se adquirió al soltar el propio')


@prueba
def poppler_aplica_timeout():
    original_run = subprocess.run
    tenia_timeout = hasattr(indice, 'TIMEOUT_POPPLER')
    timeout_previo = getattr(indice, 'TIMEOUT_POPPLER', None)
    llamadas = []

    def falso_run(cmd, **kwargs):
        llamadas.append((list(cmd), dict(kwargs)))
        timeout = kwargs.get('timeout')
        if timeout is None:  # sin timeout: el comando lento tardaría y volvería «bien»
            time.sleep(1.0)
            return subprocess.CompletedProcess(cmd, 0, stdout=b'', stderr=b'')
        if timeout > 2:  # el de 20 s: en el stub expira al instante, sin esperar de verdad
            raise subprocess.TimeoutExpired(cmd, timeout)
        time.sleep(timeout)  # un timeout corto: se espera lo que duraría un run de verdad
        raise subprocess.TimeoutExpired(cmd, timeout)

    subprocess.run = falso_run
    indice.subprocess.run = falso_run
    try:
        comprobar(getattr(indice, 'TIMEOUT_POPPLER', None) == 20,
                  f"TIMEOUT_POPPLER debe ser 20 y es {getattr(indice, 'TIMEOUT_POPPLER', None)!r}")
        t0 = time.monotonic()
        try:
            indice._poppler('pdfinfo.exe', '-enc', 'UTF-8', 'libro.pdf')
            comprobar(False, '_poppler debió expirar con el comando lento simulado')
        except subprocess.TimeoutExpired:
            pass
        comprobar(time.monotonic() - t0 < 5, '_poppler tardó demasiado en expirar')
        comprobar(llamadas[-1][1].get('timeout') == 20,
                  f"_poppler no pasó timeout=20 a subprocess.run: {llamadas[-1][1]!r}")
        # Con una constante corta (como en un arranque urgente), expira en ese plazo, no a los 20 s.
        indice.TIMEOUT_POPPLER = 0.3
        t0 = time.monotonic()
        try:
            indice._poppler('pdfinfo.exe', '-enc', 'UTF-8', 'libro.pdf')
            comprobar(False, '_poppler debió expirar con el timeout corto')
        except subprocess.TimeoutExpired:
            pass
        transcurrido = time.monotonic() - t0
        comprobar(0.25 <= transcurrido < 2, f'expiró a los {transcurrido:.2f} s, no a los 0,3 s pedidos')
        comprobar(llamadas[-1][1].get('timeout') == 0.3, 'no pasó el timeout corto a subprocess.run')
        # La limpieza de temporales también lleva timeout.
        indice.TIMEOUT_POPPLER = 20
        llamadas.clear()
        indice._limpiar(os.path.join(TMP, 'no-existe'))
        comprobar(llamadas and llamadas[-1][1].get('timeout') == 20,
                  f"_limpiar no pasó timeout=20 a subprocess.run: {llamadas!r}")
    finally:
        subprocess.run = original_run
        indice.subprocess.run = original_run
        if tenia_timeout:
            indice.TIMEOUT_POPPLER = timeout_previo
        elif hasattr(indice, 'TIMEOUT_POPPLER'):
            del indice.TIMEOUT_POPPLER


# ------------------------------------------------------------------ quitar/deshacer durante la indexación

@prueba
def quitar_durante_indexacion_conserva_oculto_y_posicion_fresca():
    _preparar('bm:1:0:0')
    w = ventana.Ventana()
    original, entrado, soltar = _instalar_bloqueo()
    try:
        comprobar(w.actual() and w.actual()['ruta'] == LIBRO, 'la ventana debe mostrar el libro del escenario')
        _escribir_ajustes('bm:1:9:0')  # lectura nueva mientras se indexa: la posición fresca
        w.indexador.start()
        comprobar(entrado.wait(10), 'el indexador no llegó al punto bloqueado')
        comprobar(w.indexador.isRunning(), 'el indexador debió seguir bloqueado')
        w.quitar(w.actual())
        soltar.set()
        comprobar(_esperar(lambda: not w.indexador.isRunning(), 10), 'el indexador no terminó tras soltar el bloqueo')
        comprobar(_esperar(lambda: _rec_en_disco().get('oculto') is True, 10),
                  'quitar durante la indexación no dejó oculto=true en lecturas.json')
        rec = _rec_en_disco()
        comprobar(rec.get('pos_sumatra') == 'bm:1:9:0',
                  f"la posición fresca se perdió: pos_sumatra={rec.get('pos_sumatra')!r}")
        comprobar(LIBRO not in _rutas_visibles(w), 'el libro quitado sigue visible en la lista')
        # Deshacer ya en parado (Ctrl+Z): vuelve, y la posición fresca sigue intacta.
        w.deshacer()
        rec = _rec_en_disco()
        comprobar(not rec.get('oculto'), 'deshacer no quitó el oculto')
        comprobar(rec.get('pos_sumatra') == 'bm:1:9:0', 'deshacer perdió la posición fresca')
        comprobar(LIBRO in _rutas_visibles(w), 'deshacer no devolvió el libro a la lista')
    finally:
        soltar.set()
        indice._refrescar_archivo = original
        _cerrar_ventana(w, soltar)


@prueba
def deshacer_de_quitar_en_cola_no_aplica_oculto():
    _preparar('bm:1:0:0')
    w = ventana.Ventana()
    original, entrado, soltar = _instalar_bloqueo()
    try:
        _escribir_ajustes('bm:1:9:0')
        w.indexador.start()
        comprobar(entrado.wait(10), 'el indexador no llegó al punto bloqueado')
        w.quitar(w.actual())
        w.deshacer()  # Ctrl+Z con el indexador aún bloqueado: cancela el quitar en cola
        comprobar(not w.quitados, 'deshacer en cola dejó quitados pendientes')
        soltar.set()
        comprobar(_esperar(lambda: not w.indexador.isRunning(), 10), 'el indexador no terminó tras soltar el bloqueo')
        _esperar(lambda: _rec_en_disco().get('pos_sumatra') == 'bm:1:9:0', 10)
        rec = _rec_en_disco()
        comprobar(rec.get('pos_sumatra') == 'bm:1:9:0',
                  f"la posición fresca se perdió: pos_sumatra={rec.get('pos_sumatra')!r}")
        comprobar(not rec.get('oculto'), 'el quitar deshecho en cola acabó aplicando oculto=true')
        comprobar(LIBRO in _rutas_visibles(w), 'el libro deshecho no está visible')
    finally:
        soltar.set()
        indice._refrescar_archivo = original
        _cerrar_ventana(w, soltar)


@prueba
def doble_quitar_en_cola_y_deshacer_no_deja_oculto():
    _preparar('bm:1:0:0')
    w = ventana.Ventana()
    original, entrado, soltar = _instalar_bloqueo()
    try:
        _escribir_ajustes('bm:1:9:0')
        w.indexador.start()
        comprobar(entrado.wait(10), 'el indexador no llegó al punto bloqueado')
        # La fila sigue visible mientras el quitar está en cola: quitar dos veces no debe duplicar la mutación.
        w.quitar(w.actual())
        w.quitar(w.actual())
        comprobar(len(w.mutaciones_pendientes) == 1,
                  f'el doble quitar en cola dejó {len(w.mutaciones_pendientes)} mutaciones, no 1')
        w.deshacer()
        comprobar(not w.mutaciones_pendientes and not w.quitados,
                  'deshacer no canceló el quitar en cola ni limpia quitados')
        soltar.set()
        comprobar(_esperar(lambda: not w.indexador.isRunning(), 10), 'el indexador no terminó tras soltar el bloqueo')
        _esperar(lambda: _rec_en_disco().get('pos_sumatra') == 'bm:1:9:0', 10)
        rec = _rec_en_disco()
        comprobar(rec.get('pos_sumatra') == 'bm:1:9:0',
                  f"la posición fresca se perdió: pos_sumatra={rec.get('pos_sumatra')!r}")
        comprobar(not rec.get('oculto'), 'el quitar deshecho (con duplicado en cola) acabó aplicando oculto=true')
        comprobar(LIBRO in _rutas_visibles(w), 'el libro deshecho no está visible')
    finally:
        soltar.set()
        indice._refrescar_archivo = original
        _cerrar_ventana(w, soltar)


@prueba
def deshacer_en_cola_tras_fallo_restaura_quitados():
    _preparar('bm:1:0:0')
    w = ventana.Ventana()
    original_calibre = indice.leer_calibre
    entrado, soltar = threading.Event(), threading.Event()
    try:
        comprobar(w.actual() and w.actual()['ruta'] == LIBRO, 'la ventana debe mostrar el libro del escenario')
        w.quitar(w.actual())  # en parado: aplicado al momento, como siempre
        comprobar(_rec_en_disco().get('oculto') is True, 'el quitar en parado no aplicó oculto=true')
        comprobar(LIBRO not in _rutas_visibles(w), 'el libro quitado sigue visible')

        def calibre_fallando():
            entrado.set()
            soltar.wait(15)
            raise RuntimeError('fallo simulado de indexación')

        indice.leer_calibre = calibre_fallando
        w.indexador.start()
        comprobar(entrado.wait(10), 'el indexador no llegó al punto bloqueado')
        w.deshacer()  # en cola, contra el quitar ya aplicado
        comprobar(not w.quitados, 'deshacer en cola debió vaciar quitados al encolar')
        soltar.set()
        comprobar(_esperar(lambda: not w.indexador.isRunning(), 10), 'el indexador fallido no terminó')
        comprobar(_esperar(lambda: 'última guardada' in w.aviso.texto.text(), 10),
                  'no llegó el aviso de fallo de la indexación')
        comprobar(w.quitados and {r.get('ruta') for r in w.quitados} == {LIBRO},
                  f'el fallo descartó el deshacer en cola sin restaurar quitados: {w.quitados!r}')
        w.deshacer()  # en parado otra vez: debe funcionar
        comprobar(not _rec_en_disco().get('oculto'), 'el Ctrl+Z restaurado no quitó el oculto')
        comprobar(LIBRO in _rutas_visibles(w), 'el Ctrl+Z restaurado no devolvió el libro a la lista')
    finally:
        soltar.set()
        indice.leer_calibre = original_calibre
        _cerrar_ventana(w, soltar)


@prueba
def aplicar_mutaciones_recarga_bajo_bloqueo_conserva_update_externo():
    _preparar('bm:1:0:0')
    w = ventana.Ventana()
    original_refrescar, entrado, soltar = _instalar_bloqueo()
    original_actualizar = indice.actualizar
    liberado, externo_hecho = threading.Event(), threading.Event()

    def actualizar_pausada(cancelar=None):
        # Pausa tras soltar el mutex de actualizar() y antes de que run() emita listo:
        # la ventana en la que otro proceso/proceso completa su update sobre lecturas.json.
        datos = original_actualizar(cancelar=cancelar)
        liberado.set()
        externo_hecho.wait(15)
        return datos

    indice.actualizar = actualizar_pausada
    try:
        _escribir_ajustes('bm:1:9:0')
        w.indexador.start()
        comprobar(entrado.wait(10), 'el indexador no llegó al punto bloqueado')
        w.quitar(w.actual())  # en cola
        soltar.set()
        comprobar(liberado.wait(10), 'actualizar no volvió (mutex no liberado antes de listo)')
        # Otro escritor completa una actualización más fresca ANTES de que la UI aplique la cola.
        externo = indice.cargar()
        rec_externo = externo['libros'][indice.clave(LIBRO)]
        rec_externo['pos_sumatra'] = 'bm:3:3:3'
        rec_externo['marcador_externo'] = 'conservado'
        indice.guardar(externo)
        externo_hecho.set()
        comprobar(_esperar(lambda: not w.indexador.isRunning(), 10), 'el indexador no terminó tras la pausa')
        comprobar(_esperar(lambda: _rec_en_disco().get('oculto') is True, 10),
                  'el quitar en cola no se aplicó tras la recarga')
        rec = _rec_en_disco()
        comprobar(rec.get('marcador_externo') == 'conservado',
                  f"la actualización externa se pisó al aplicar la cola: {rec!r}")
        comprobar(rec.get('pos_sumatra') == 'bm:3:3:3',
                  f"la posición externa se pisó al aplicar la cola: pos_sumatra={rec.get('pos_sumatra')!r}")
        comprobar(w.datos['libros'][indice.clave(LIBRO)].get('marcador_externo') == 'conservado',
                  'la ventana no muestra los datos recargados bajo el bloqueo')
    finally:
        soltar.set()
        externo_hecho.set()
        indice._refrescar_archivo = original_refrescar
        indice.actualizar = original_actualizar
        _cerrar_ventana(w, soltar)


@prueba
def quitar_en_parado_conserva_cambio_externo_tras_cargar():
    _preparar('bm:1:0:0')
    visible = indice.cargar()  # la prueba anterior puede dejarlo oculto en el mismo segundo
    visible['libros'][indice.clave(LIBRO)]['oculto'] = False
    visible['libros'][indice.clave(LIBRO)].pop('marcador_externo', None)
    indice.guardar(visible)
    w = ventana.Ventana()
    try:
        comprobar(w.actual() and w.actual()['ruta'] == LIBRO, 'la ventana debe mostrar el libro del escenario')
        # Otro escritor cambia lecturas.json DESPUÉS de que la ventana cargó su foto en memoria:
        # un quitar/deshacer en parado no debe pisar ese cambio con la foto vieja.
        externo = indice.cargar()
        rec_externo = externo['libros'][indice.clave(LIBRO)]
        rec_externo['pos_sumatra'] = 'bm:5:5:5'
        rec_externo['marcador_externo'] = 'conservado'
        indice.guardar(externo)
        comprobar(w.datos['libros'][indice.clave(LIBRO)].get('marcador_externo') is None,
                  'la ventana debió quedar con la foto vieja antes del quitar')
        w.quitar(w.actual())  # en parado: sin indexador en marcha
        rec = _rec_en_disco()
        comprobar(rec.get('oculto') is True, 'el quitar en parado no dejó oculto=true')
        comprobar(rec.get('marcador_externo') == 'conservado',
                  f"el cambio externo se pisó al quitar en parado: {rec!r}")
        comprobar(rec.get('pos_sumatra') == 'bm:5:5:5',
                  f"la posición externa se pisó al quitar en parado: pos_sumatra={rec.get('pos_sumatra')!r}")
        comprobar(LIBRO not in _rutas_visibles(w), 'el libro quitado sigue visible en la lista')
        # Deshacer también en parado: conserva el cambio externo y quita el oculto.
        w.deshacer()
        rec = _rec_en_disco()
        comprobar(not rec.get('oculto'), 'deshacer en parado no quitó el oculto')
        comprobar(rec.get('marcador_externo') == 'conservado',
                  f"el cambio externo se pisó al deshacer en parado: {rec!r}")
        comprobar(rec.get('pos_sumatra') == 'bm:5:5:5',
                  f"la posición externa se pisó al deshacer en parado: pos_sumatra={rec.get('pos_sumatra')!r}")
        comprobar(LIBRO in _rutas_visibles(w), 'deshacer en parado no devolvió el libro a la lista')
    finally:
        _cerrar_ventana(w)


@prueba
def ui_no_se_bloquea_si_lecturas_ocupado_y_encola():
    # La interfaz nunca espera INFINITE: con el mutex tomado por otro hilo,
    # quitar debe volver en ~decenas-cientos de ms encolando la mutación (y
    # reindexar: el trabajador bloqueará sin molestar), no congelar la UI
    # hasta que el indexador largamente ocupado suelte.
    comprobar(hasattr(indice, 'BloqueoLecturasTimeout'),
              'falta la excepción distinguible BloqueoLecturasTimeout para la espera acotada')
    comprobar(getattr(indice.bloqueo_lecturas, '__defaults__', None) == (None,),
              'bloqueo_lecturas debe aceptar timeout_ms con default None (= INFINITE para trabajador/CLI)')
    _preparar('bm:1:0:0')
    visible = indice.cargar()
    visible['libros'][indice.clave(LIBRO)]['oculto'] = False
    indice.guardar(visible)
    w = ventana.Ventana()
    soltar, entrado, errores = threading.Event(), threading.Event(), []

    def sostener():
        try:
            with indice.bloqueo_lecturas():
                entrado.set()
                soltar.wait(15)
        except BaseException as e:
            errores.append(e)

    hilo = threading.Thread(target=sostener, daemon=True)
    # Perro guardián: si el quitar se bloqueara INFINITE, soltar a los 5 s
    # para que la prueba FALLA en vez de colgar la suite para siempre.
    guardian = threading.Timer(5, soltar.set)
    try:
        comprobar(w.actual() and w.actual()['ruta'] == LIBRO, 'la ventana debe mostrar el libro del escenario')
        hilo.start()
        comprobar(entrado.wait(10), 'el hilo que sostiene el bloqueo no arrancó')
        guardian.start()
        t0 = time.monotonic()
        w.quitar(w.actual())
        transcurrido = time.monotonic() - t0
        guardian.cancel()
        comprobar(transcurrido < 3,
                  f'quitar en la UI tardó {transcurrido:.2f} s con lecturas ocupado: debió cortar por timeout y encolar')
        comprobar(any(m.get('accion') == 'quitar' for m in w.mutaciones_pendientes),
                  f'quitar con lecturas ocupado no encoló la mutación: {w.mutaciones_pendientes!r}')
        comprobar(not _rec_en_disco().get('oculto'), 'la mutación encolada se aplicó antes de soltar el bloqueo')
        # Y la adquisición acotada directa también corta y se distingue.
        t0 = time.monotonic()
        try:
            with indice.bloqueo_lecturas(timeout_ms=150):
                comprobar(False, 'la adquisición acotada debió expirar con el mutex ocupado')
        except indice.BloqueoLecturasTimeout:
            pass
        comprobar(time.monotonic() - t0 < 3, 'la adquisición acotada no cortó a tiempo')
        soltar.set()
        hilo.join(10)
        comprobar(not hilo.is_alive(), 'el hilo que sostenía el bloqueo no terminó')
        comprobar(not errores, repr(errores))
        comprobar(_esperar(lambda: _rec_en_disco().get('oculto') is True, 10),
                  'la mutación encolada desde la UI no se aplicó al liberar el bloqueo')
        comprobar(LIBRO not in _rutas_visibles(w), 'el libro quitado encolado sigue visible tras aplicarse')
    finally:
        guardian.cancel()
        soltar.set()
        if hilo.is_alive():
            hilo.join(10)
        _cerrar_ventana(w, soltar)


# ------------------------------------------------------------------ cierre (última: pide quit a la aplicación)

@prueba
def cierre_durante_indexacion_termina_sin_destruir_el_hilo():
    _preparar('bm:1:0:0')
    w = ventana.Ventana()
    original, entrado, soltar = _instalar_bloqueo()
    avisos = []

    def al_salir():
        avisos.append(1)

    app.aboutToQuit.connect(al_salir)
    try:
        _escribir_ajustes('bm:1:9:0')
        w.indexador.start()
        comprobar(entrado.wait(10), 'el indexador no llegó al punto bloqueado')
        w.close()
        comprobar(w.indexador.isRunning(), 'el cierre destruyó o paró el hilo en vez de esperar a finished')
        comprobar(getattr(w, '_cerrando', False) is True, 'el cierre debido no quedó registrado como en curso')
        soltar.set()
        # exec() real y acotado: quit() solo emite aboutToQuit saliendo de un bucle. Si finished
        # no pide salir, el guarda (10 s) corta el bucle y la comprobación de abajo falla.
        guarda = []

        def vigia():
            guarda.append(1)
            app.quit()

        QTimer.singleShot(10000, vigia)
        app.exec()
        comprobar(not guarda, 'finished no pidió salir en 10 s: la aplicación se quedaría oculta para siempre')
        comprobar(not w.indexador.isRunning(), 'el indexador seguía corriendo al salir del bucle')
        comprobar(bool(avisos), 'el bucle salió sin aboutToQuit')
    finally:
        soltar.set()
        indice._refrescar_archivo = original
        try:
            app.aboutToQuit.disconnect(al_salir)
        except (RuntimeError, TypeError):
            pass
        _cerrar_ventana(w, soltar)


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
