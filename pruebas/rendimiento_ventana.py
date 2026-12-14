"""Rendimiento de la ventana «Lecturas recientes»: caché de recursos de pintado y de búsqueda.

Se ejecuta con el Python de calibre, igual que pruebas.py:

    calibre-debug -e pruebas\\rendimiento_ventana.py

Usa datos de prueba en una carpeta temporal: no toca la configuración real.
Comprueba que el QPixmap escalado de cada portada se calcula una sola vez (no por
frame), que QFont/QFontMetrics se reutilizan por rol y se invalidan al cambiar de
esquema, que 500 repintados en caliente quedan dentro del presupuesto por fila, y
que filtrar no recalcula la clave normalizada de cada fila en cada tecla.
"""
import os, shutil, sys, tempfile, time, traceback
from datetime import datetime, timedelta, timezone

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TMP = tempfile.mkdtemp(prefix='sumatra-lectura-rendimiento-')
for carpeta in ('datos', 'calibre', 'sumatra', 'libros'):
    os.makedirs(os.path.join(TMP, carpeta))
os.makedirs(os.path.join(TMP, 'datos', 'portadas'))
# Antes de importar el índice: todas sus rutas apuntan a la carpeta temporal.
os.environ.update(LECTURAS_DATOS=os.path.join(TMP, 'datos'), CALIBRE_CONFIG=os.path.join(TMP, 'calibre'),
                  SUMATRA_AJUSTES=os.path.join(TMP, 'sumatra', 'SumatraPDF-settings.txt'),
                  LECTURAS_ESQUEMA='claro', LECTURAS_SIN_INDICE='1')
sys.path[:0] = [RAIZ, os.path.join(RAIZ, 'lecturas')]

from qt.core import QApplication, QPainter, QPixmap, QRect, QStyleOptionViewItem
app = QApplication.instance() or QApplication([])
import indice, ventana

PRUEBAS = []


def prueba(f):
    PRUEBAS.append(f)
    return f


def comprobar(condicion, mensaje=''):
    """calibre-debug ejecuta Python con -OO, que elimina los assert: las pruebas comprueban con esto."""
    if not condicion:
        raise AssertionError(mensaje)


# ------------------------------------------------------------------ material de prueba

def _cubierta(nombre, ancho, alto, color):
    pm = QPixmap(ancho, alto)
    pm.fill(ventana.QColor(color))
    ruta = os.path.join(TMP, 'datos', 'portadas', nombre)
    comprobar(pm.save(ruta, 'PNG'), f'no se pudo guardar la portada de prueba {nombre}')
    return os.path.join('portadas', nombre)


# Tres portadas de tamaños distintos (rectangular, grande y cuadrada): la cuadrada
# ejercita el recorte central tras escalar con KeepAspectRatioByExpanding.
CUBIERTAS = [_cubierta('cubierta0.png', 300, 450, '#7a2d1d'),
             _cubierta('cubierta1.png', 600, 400, '#1d4d7a'),
             _cubierta('cubierta2.png', 400, 400, '#2d7a3a')]

BASE = datetime(2026, 12, 1, 10, 0, tzinfo=timezone.utc)


def _datos(n=100):
    """n registros visibles, ordenados por «ultima» descendente: la fila i es el registro i."""
    libros = {}
    for i in range(n):
        ruta = os.path.join(TMP, 'libros', f'libro{i}.epub')
        rec = {'ruta': ruta, 'titulo': f'La niebla áéí {i}', 'autores': [f'Autora{i} Úbeda'],
               'ultima': (BASE - timedelta(days=i)).isoformat(), 'fuentes': ['sumatra'],
               'portada': CUBIERTAS[i % 3] if i != 2 else None, 'progreso': (i % 10) / 10.0}
        if i == 0:
            rec.update(pagina=3, paginas=200, paginas_exactas=True)
        libros[ruta] = rec
    return {'libros': libros}


DATOS = _datos()
_ventana = None


def la_ventana():
    global _ventana
    if _ventana is None:
        _ventana = ventana.Ventana()
        _ventana.mostrar(DATOS)
    return _ventana


class PixmapContador(ventana.QPixmap):
    """Cuenta las llamadas a scaled() de los QPixmap que carga Fila.portada()."""

    llamadas = 0

    def scaled(self, *args, **kwargs):
        PixmapContador.llamadas += 1
        return super().scaled(*args, **kwargs)


ventana.QPixmap = PixmapContador


def pintar(w, fila, veces=1, antes=None):
    lienzo = QPixmap(960, ventana.Fila.ALTO)
    lienzo.fill(ventana.QColor('#ffffff'))
    opt = QStyleOptionViewItem()
    opt.rect = QRect(0, 0, 960, ventana.Fila.ALTO)
    idx = w.filtro.index(fila, 0)
    comprobar(idx.data(ventana.ROL), 'la fila de prueba no existe en el modelo')
    p = QPainter(lienzo)
    for _ in range(veces):
        if antes:
            antes()
        w.lista.itemDelegate().paint(p, opt, idx)
    p.end()
    return lienzo


# ------------------------------------------------------------------ portada escalada

@prueba
def portada_escalada_una_sola_vez_por_cubierta():
    w = la_ventana()
    w.mostrar(DATOS)  # refresco de datos: la caché de portadas parte de cero
    PixmapContador.llamadas = 0
    pintar(w, 0, veces=50)
    comprobar(PixmapContador.llamadas == 1,
              f'50 pintados de la misma portada escalaron {PixmapContador.llamadas} veces (esperado: 1)')
    pintar(w, 1, veces=10)
    comprobar(PixmapContador.llamadas == 2,
              f'otra portada distinta debería escalar 1 vez más; total = {PixmapContador.llamadas}')
    pintar(w, 2, veces=10)  # sin portada: no hay nada que escalar
    comprobar(PixmapContador.llamadas == 2,
              f'una fila sin portada no debe escalar; total = {PixmapContador.llamadas}')
    # El escalado ya hecho es el mismo de siempre (144x216 si la portada ya es mayor en alto):
    escalada = w.lista.itemDelegate().portada_escalada(w.filtro.index(0, 0).data(ventana.ROL))
    comprobar(escalada is not None and escalada.width() >= 144 and escalada.height() >= 216,
              f'la portada escalada inesperada: {escalada.size() if escalada else None}')
    # Al refrescar datos (mostrar) la caché se invalida y se vuelve a escalar una vez:
    w.mostrar(DATOS)
    antes = PixmapContador.llamadas
    pintar(w, 0, veces=5)
    comprobar(PixmapContador.llamadas == antes + 1,
              f'tras mostrar() debería reescalar 1 vez; delta = {PixmapContador.llamadas - antes}')


@prueba
def quinientos_repintados_no_superan_la_linea_base():
    """En caliente no se reescala nada y el repintado no es más caro que sin caché.

    La línea base se mide en el mismo proceso e intercalada con la medición en
    caliente (alternando el orden), replicando el comportamiento anterior a la
    caché: vaciar la portada escalada y las fuentes antes de cada pintado, así
    que cada repintado escala la portada y crea sus QFont/QFontMetrics. Medir
    así —y no con una cifra absoluta— porque el tiempo por fila varía mucho
    entre corridas según la carga de la máquina (visto: 1.6 a 3.7 ms/fila).
    Las 500 pintadas en caliente de la primera corrida (antes de la caché)
    midieron 817 ms en esta máquina: 1.634 ms por fila.
    """
    w = la_ventana()
    delegado, tema = w.lista.itemDelegate(), w.tema

    def sin_cache():
        delegado.escaladas.clear()
        tema._fuentes.clear()
        tema._metricas.clear()

    pintar(w, 0, veces=20)  # calienta ambas vías
    en_caliente, linea_base = [], []
    escalados_en_caliente = 0
    for ronda in range(5):
        tandas = [('caliente', None), ('base', sin_cache)] if ronda % 2 == 0 else [('base', sin_cache), ('caliente', None)]
        for nombre, antes in tandas:
            PixmapContador.llamadas = 0
            t0 = time.perf_counter()
            pintar(w, 0, veces=100, antes=antes)
            ms = (time.perf_counter() - t0) * 1000
            (en_caliente if nombre == 'caliente' else linea_base).append(ms / 100)
            if nombre == 'caliente':
                escalados_en_caliente += PixmapContador.llamadas
    mediana = lambda valores: sorted(valores)[len(valores) // 2]
    ms_caliente, ms_base = mediana(en_caliente), mediana(linea_base)
    print(f'    repintado en caliente: {ms_caliente:.3f} ms/fila (mediana de 5 tandas de 100)')
    print(f'    línea base sin caché:  {ms_base:.3f} ms/fila (mediana de 5 tandas de 100)')
    comprobar(escalados_en_caliente == 0,
              f'en caliente se volvió a escalar {escalados_en_caliente} veces en 500 repintados')
    # Presupuesto: en caliente no debe superar la línea base. Se admite un 25 %
    # de holgura porque el grueso del pintado (elisiones, trazados, blit) es
    # común a ambas vías y el ruido entre tandas supera el ahorro medible de
    # escalar y crear fuentes; lo que esta cota caza es una regresión real.
    comprobar(ms_caliente <= ms_base * 1.25,
              f'en caliente {ms_caliente:.3f} ms/fila supera la línea base {ms_base:.3f} ms/fila (x1.25)')


# ------------------------------------------------------------------ fuentes y métricas

@prueba
def fuentes_y_metricas_se_reutilizan_y_se_invalidan_con_el_esquema():
    w = la_ventana()
    t = w.tema
    comprobar(t.fuente('bodyLarge') is t.fuente('bodyLarge'), 'fuente(bodyLarge) crea un QFont nuevo en cada llamada')
    comprobar(t.metricas('bodyLarge') is t.metricas('bodyLarge'), 'metricas(bodyLarge) crea un QFontMetrics nuevo en cada llamada')
    # La reutilizada es la misma fuente de siempre (misma geometría de pintado):
    px, _, peso = t.tokens['tipo']['bodyLarge']
    f = t.fuente('bodyLarge')
    comprobar(f.pixelSize() == px and int(f.weight()) == peso,
              f'la fuente cacheada difiere: {f.pixelSize()} px, peso {f.weight()}')
    antes_fuente, antes_metricas = f, t.metricas('bodyLarge')
    try:
        t.usar('oscuro')
        comprobar(t.fuente('bodyLarge') is not antes_fuente, 'al cambiar de esquema la fuente cacheada no se invalidó')
        comprobar(t.metricas('bodyLarge') is not antes_metricas, 'al cambiar de esquema las métricas cacheadas no se invalidaron')
    finally:
        t.usar('claro')


# ------------------------------------------------------------------ búsqueda

@prueba
def filtrar_no_recalcula_la_clave_normalizada_por_tecla():
    w = la_ventana()
    original = indice.sin_tildes
    llamadas = [0]

    def contando(texto):
        llamadas[0] += 1
        return original(texto)

    indice.sin_tildes = contando
    try:
        w.mostrar(DATOS)  # aquí se calcula la clave de cada fila, una sola vez
        en_mostrar = llamadas[0]
        llamadas[0] = 0
        consultas = ['n', 'ni', 'nie', 'nieb', 'niebl', 'niebla', 'niebla ', 'niebla a', 'NIEBLA',
                     'ubeda', 'ÚBEDA', 'autora7', 'autora 7', 'zzz', 'áéí 3', 'la niebla áéí 42',
                     'x', 'libro', 'tora1', 'a2']
        comprobar(len(consultas) == 20, 'la prueba debe teclear 20 consultas')
        for consulta in consultas:
            w.buscar(consulta)
            _ = w.filtro.rowCount()  # fuerza el filtrado de las 100 filas
        print(f'    sin_tildes: {en_mostrar} en mostrar() (100 filas), {llamadas[0]} al filtrar 20 veces')
        # Solo debe normalizarse la consulta (1 por tecla): nada por fila ni por repintado.
        comprobar(llamadas[0] <= len(consultas),
                  f'filtrar 100 filas x 20 teclas llamó a sin_tildes {llamadas[0]} veces '
                  f'(esperado: como mucho 1 por tecla = {len(consultas)})')
    finally:
        indice.sin_tildes = original
    # Y el resultado de buscar es el mismo de siempre, con y sin tildes/mayúsculas:
    w.buscar('niebla')
    comprobar(w.filtro.rowCount() == 100, f'sin_tildes: «niebla» debería coincidir con las 100 filas ({w.filtro.rowCount()})')
    w.buscar('ÚBEDA')
    comprobar(w.filtro.rowCount() == 100, f'«ÚBEDA» debería coincidir por autor ({w.filtro.rowCount()})')
    w.buscar('autora7 ')
    comprobar(w.filtro.rowCount() == 11, f'«autora7» debería dar autora7 y autora70-79 ({w.filtro.rowCount()})')
    w.buscar('zzzsinresultados')
    comprobar(w.filtro.rowCount() == 0, 'sin coincidencias debería dar 0 filas')
    w.buscar('')
    comprobar(w.filtro.rowCount() == 100, f'al borrar la búsqueda vuelven las 100 filas ({w.filtro.rowCount()})')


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
