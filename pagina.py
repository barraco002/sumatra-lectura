"""Panel «Letra y página»: la letra (fuente, tamaño, interlineado) y la hoja (ancho, alto, márgenes) de los libros
(EPUB, MOBI, FB2…) en Sumatra, en dos pestañas de la misma ventana.

Cada cambio se guarda en la configuración de Sumatra (EBookUI: FontName, FontSize, LineSpacing, LayoutDx, LayoutDy,
Margin…) y se le pide a Sumatra que recargue el libro (WM_COMMAND CmdReloadDocument = 214, de
src/shared/Commands.h), que conserva el punto de lectura. Sirve para todos los libros o solo para el que está abierto.

Se ejecuta con el Python de calibre:  calibre-debug -e pagina.py -- letra   (los botones «Letra» y «Página» lo
hacen con pagina.vbs).
"""
import ctypes, html, os, re, sys, time, zipfile
from ctypes import wintypes

AQUI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, AQUI)
import entorno
import tema_sumatra
from tokens import contraste, luminancia, mezclar

PT_POR_CM = 72 / 2.54
CMD_RECARGAR = 214  # CmdReloadDocument
WM_COMMAND = 0x0111
WM_PESTANA = 0x8000 + 21  # WM_APP + 21: un segundo clic en la barra cambia de pestaña en el panel abierto
TITULO = 'Letra y página · Sumatra'
PESTANAS = ('letra', 'pagina')
LIBROS = ('.epub', '.mobi', '.azw', '.azw3', '.fb2', '.fbz', '.pdb', '.prc', '.chm', '.txt', '.html', '.htm', '.xhtml')
FORMATOS = [('A4', 21.0, 29.7), ('A5', 14.8, 21.0), ('Carta', 21.6, 27.9), ('Libro (15 × 23 cm)', 15.2, 22.9),
            ('Bolsillo (11 × 18 cm)', 11.0, 17.8), ('Cuadrada', 20.0, 20.0), ('Apaisada (A4 tumbada)', 29.7, 21.0)]
POR_DEFECTO = (595, 842, 72)  # A4 con márgenes de 2,54 cm, como un documento de Word
TAMANOS = (10, 11, 12, 13, 14, 15, 16, 18, 20, 24)
LIMITES_PT = (6, 48)
TAMANO_DE_FABRICA = 8  # lo que usa Sumatra con FontSize = 0
INTERLINEADOS = ((0, 'Del libro'), (1.2, '1,2'), (1.4, '1,4'), (1.5, '1,5'), (1.6, '1,6'), (1.8, '1,8'))
# Las que se leen bien en páginas largas van primero en la lista, si están instaladas.
PARA_LEER = ('Palatino Linotype', 'Sitka Text', 'Literata', 'Georgia', 'Constantia', 'Cambria', 'Book Antiqua', 'EB Garamond',
             'Crimson Pro', 'Source Serif 4', 'Merriweather', 'Lora', 'Atkinson Hyperlegible', 'Aptos', 'Segoe UI', 'Verdana')
MUESTRA = ('En un lugar de la Mancha, de cuyo nombre no quiero acordarme, no ha mucho tiempo que vivía un hidalgo de los '
           'de lanza en astillero, adarga antigua, rocín flaco y galgo corredor.')
# Nombre de cada valor del panel -> clave de EBookUI
CLAVES = {'ancho': 'LayoutDx', 'alto': 'LayoutDy', 'margen': 'Margin', 'tamano': 'FontSize', 'fuente': 'FontName',
          'interlineado': 'LineSpacing', 'ignorar_css': 'IgnoreDocumentCSS'}
LIMITES_CM = {'ancho': (8.0, 40.0), 'alto': (8.0, 50.0), 'margen': (0.3, 6.0)}


# ------------------------------------------------------------------ la ventana de Sumatra

def _user32():
    u = ctypes.windll.user32
    u.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    u.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    u.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
    u.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
    u.FindWindowW.restype = wintypes.HWND
    return u


def ventanas_sumatra():
    """Ventanas principales de Sumatra visibles, de la más cercana al frente a la más lejana."""
    u = _user32()
    halladas = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def cada(hwnd, _):
        clase = ctypes.create_unicode_buffer(64)
        u.GetClassNameW(hwnd, clase, 64)
        if clase.value == 'SUMATRA_PDF_FRAME' and u.IsWindowVisible(hwnd):
            halladas.append(hwnd)
        return True

    u.EnumWindows(cada, 0)
    return halladas


def titulo_de(hwnd):
    buf = ctypes.create_unicode_buffer(1024)
    _user32().GetWindowTextW(hwnd, buf, 1024)
    return buf.value


def archivo_del_titulo(titulo):
    """«Libro.epub - [Título] - SumatraPDF» → «Libro.epub». En la pestaña de inicio no hay archivo: None."""
    t = titulo or ''
    if t.endswith(' - SumatraPDF'):
        t = t[:-len(' - SumatraPDF')]
    elif t == 'SumatraPDF':
        return None
    # El propio nombre puede llevar « - [»: vale el corte que deja delante un archivo con extensión.
    cortes = [t[:m.start()] for m in re.finditer(re.escape(' - ['), t)]
    if cortes:
        t = next((c for c in cortes if re.search(r'\.[A-Za-z0-9]{2,5}$', c.strip())), cortes[0])
    return t.strip() or None


def exe_de_ventana(hwnd):
    pid = wintypes.DWORD()
    _user32().GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    k = ctypes.windll.kernel32
    k.OpenProcess.restype = wintypes.HANDLE
    h = k.OpenProcess(0x1000, False, pid.value)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not h:
        return None
    try:
        buf = ctypes.create_unicode_buffer(1024)
        n = wintypes.DWORD(1024)
        return buf.value if k.QueryFullProcessImageNameW(h, 0, buf, ctypes.byref(n)) else None
    finally:
        k.CloseHandle(h)


def ajustes_de_ventana(hwnd):
    """La configuración que usa esa ventana: la portátil si está junto a su ejecutable; si no, la de %LOCALAPPDATA%
    (Sumatra Libra abre su clon con -appdata apuntando a esa misma carpeta)."""
    if os.environ.get('SUMATRA_AJUSTES'):
        return os.environ['SUMATRA_AJUSTES']
    exe = exe_de_ventana(hwnd)
    if exe:
        portatil = os.path.join(os.path.dirname(exe), 'SumatraPDF-settings.txt')
        if os.path.isfile(portatil):
            return portatil
    return os.path.join(os.environ.get('LOCALAPPDATA', ''), 'SumatraPDF', 'SumatraPDF-settings.txt')


def recargar(hwnd):
    """Sumatra vuelve a maquetar el libro con la configuración nueva y conserva el punto de lectura."""
    return bool(_user32().PostMessageW(hwnd, WM_COMMAND, CMD_RECARGAR, 0))


# ------------------------------------------------------------------ la configuración

def _num(cuerpo, clave, indent):
    m = re.search(r'^' + indent + re.escape(clave) + r' = (.*)$', cuerpo, re.M)
    try:
        # Margin admite 1, 2 o 4 valores («10 72»): se muestra el mayor
        return max(float(v) for v in m.group(1).split()) if m and m.group(1).strip() else 0.0
    except ValueError:
        return 0.0


def _poner(cuerpo, clave, valor, indent):
    patron = re.compile(r'^' + indent + re.escape(clave) + r' = .*$', re.M)
    linea = f'{indent}{clave} = {valor}'
    return patron.sub(lambda _: linea, cuerpo, count=1) if patron.search(cuerpo) else cuerpo + linea + '\n'


def _texto(cuerpo, clave, indent):
    m = re.search(r'^' + indent + re.escape(clave) + r' = (.*)$', cuerpo, re.M)
    return m.group(1).strip() if m else ''


def _quitar(cuerpo, clave, indent):
    """Sin la línea, el libro hereda el valor general. Poner 0 no vale para todas: Margin = 0 es «sin margen»."""
    return re.sub(r'^' + indent + re.escape(clave) + r' = .*\n', '', cuerpo, count=1, flags=re.M)


def _entrada(t, archivo):
    """(inicio, fin) del cuerpo del FileState cuyo archivo se llama `archivo`, y su ruta. El primero que aparece
    es el más reciente. Acepta un nombre suelto o una ruta completa. Si hay más de una ruta distinta con el
    mismo nombre (Windows no distingue mayúsculas ni barras al comparar), no se adivina cuál es: KeyError.
    La misma ruta repetida sí vale: es el mismo libro y manda su primera entrada."""
    if not archivo:
        return None
    try:
        fs = tema_sumatra._bloque(t, 'FileStates')
    except KeyError:
        return None
    buscado = os.path.normcase(os.path.basename(archivo))
    halladas = []
    for m in re.finditer(r'^\t\[\n(.*?)^\t\]$', fs.group(1), re.M | re.S):
        ruta = re.search(r'^\t\tFilePath = (.*)$', m.group(1), re.M)
        if ruta and os.path.normcase(os.path.basename(ruta.group(1).strip())) == buscado:
            halladas.append((fs.start(1) + m.start(1), fs.start(1) + m.end(1), ruta.group(1).strip()))
    rutas = []
    for _, _, ruta in halladas:
        if os.path.normcase(ruta) not in {os.path.normcase(r) for r in rutas}:
            rutas.append(ruta)
    if len(rutas) > 1:
        raise KeyError(f'hay más de un libro llamado «{os.path.basename(archivo)}» en el historial de Sumatra '
                       f'({", ".join(rutas)}): no sé cuál es el abierto')
    return halladas[0] if halladas else None


_SUB = re.compile(r'^\t\tEBookUI \[\n(.*?)^\t\t\]\n', re.M | re.S)


def leer_pagina(t, archivo=None):
    """Ancho, alto y margen en puntos que verá ese libro, y si los tiene propios (solo para él)."""
    try:
        g = tema_sumatra._bloque(t, 'EBookUI').group(1)
    except KeyError:
        g = ''
    ancho, alto, margen = (_num(g, 'LayoutDx', '\t'), _num(g, 'LayoutDy', '\t'), _num(g, 'Margin', '\t'))
    propio = False
    e = _entrada(t, archivo)
    if e:
        sub = _SUB.search(t[e[0]:e[1]])
        if sub:
            pa, pl, pm = (_num(_sin_css_del_dialogo(sub.group(1), '\t\t\t'), k, '\t\t\t')
                          for k in ('LayoutDx', 'LayoutDy', 'Margin'))
            propio = any((pa, pl, pm))
            ancho, alto, margen = pa or ancho, pl or alto, pm or margen
    return {'ancho': ancho or POR_DEFECTO[0], 'alto': alto or POR_DEFECTO[1], 'margen': margen or POR_DEFECTO[2],
            'propio': propio}


CSS_DEL_DIALOGO = 'body, p, div, span, a, em, strong,'  # así empieza el CSS que genera el diálogo de Sumatra


def css_del_dialogo(css):
    """Lo que fija el CSS que el diálogo «Configuración de eBook» guarda al marcar «CSS personalizado», o None si el
    CSS lo escribió el usuario. Ese CSS lleva !important y taparía la fuente, el margen y el interlineado del panel."""
    if not css.startswith(CSS_DEL_DIALOGO):
        return None
    fuera = {}
    for clave, patron in (('FontName', r'font-family:\s*"([^"]+)"'), ('Margin', r'@page\s*\{\s*margin:\s*([\d.]+)pt'),
                          ('LineSpacing', r'line-height:\s*([\d.]+)')):
        m = re.search(patron, css)
        if m:
            fuera[clave] = m.group(1)
    return fuera


def leer_letra(t, archivo=None):
    """Fuente, tamaño (pt), interlineado y si se ignora el estilo del libro, con lo propio del libro por delante.
    `css_propio`: hay CSS escrito a mano, que puede mandar sobre el panel."""
    try:
        g = tema_sumatra._bloque(t, 'EBookUI').group(1)
    except KeyError:
        g = ''
    v = {'fuente': '', 'tamano': 0.0, 'interlineado': 0.0, 'ignorar_css': False, 'propio': False, 'css_propio': False}

    def sumar(cuerpo, indent):
        css = _texto(cuerpo, 'CustomCSS', indent)
        fijo = css_del_dialogo(css) or {}
        v['css_propio'] = v['css_propio'] or bool(css and not fijo)
        fuente = fijo.get('FontName') or _texto(cuerpo, 'FontName', indent)
        tamano = _num(cuerpo, 'FontSize', indent)
        inter = float(fijo.get('LineSpacing') or 0) or _num(cuerpo, 'LineSpacing', indent)
        ignorar = _texto(cuerpo, 'IgnoreDocumentCSS', indent).lower()
        v['fuente'], v['tamano'] = fuente or v['fuente'], tamano or v['tamano']
        v['interlineado'] = inter or v['interlineado']
        if ignorar:
            v['ignorar_css'] = ignorar == 'true'
        return any((fuente, tamano, inter, ignorar))

    sumar(g, '\t')
    e = _entrada(t, archivo)
    sub = _SUB.search(t[e[0]:e[1]]) if e else None
    if sub:
        v['propio'] = sumar(sub.group(1), '\t\t\t')
    v['tamano'] = v['tamano'] or TAMANO_DE_FABRICA
    return v


def _valor(nombre, v):
    if nombre == 'fuente':
        return v
    if nombre == 'ignorar_css':
        return 'true' if v else 'false'
    return f'{v:g}' if nombre in ('tamano', 'interlineado') else round(v)


def _sin_css_del_dialogo(cuerpo, indent):
    """Pasa lo que fijaba el CSS del diálogo a sus claves normales y quita ese CSS."""
    fijo = css_del_dialogo(_texto(cuerpo, 'CustomCSS', indent))
    if fijo is None:
        return cuerpo
    for k, v in fijo.items():
        cuerpo = _poner(cuerpo, k, v, indent)
    return _quitar(cuerpo, 'CustomCSS', indent)


def escribir_valores(t, cambios, archivo=None, solo_libro=False):
    """Devuelve la configuración con `cambios` ({nombre de CLAVES: valor}); lo que no está ahí no se toca. Para
    todos: el bloque general, y el libro abierto deja de tener esos valores propios (si no, no se vería el cambio).
    Solo para el libro: su propio bloque EBookUI."""
    valores = {CLAVES[k]: _valor(k, v) for k, v in cambios.items()}
    if solo_libro:
        e = _entrada(t, archivo)  # con homónimos, el KeyError de _entrada: aquí no se puede adivinar
        if not e:
            raise KeyError(f'no encuentro «{archivo}» en el historial de Sumatra')
        cuerpo = t[e[0]:e[1]]
        sub = _SUB.search(cuerpo)
        if not sub:
            nuevo = '\t\tEBookUI [\n\t\t\tFontSize = 0\n\t\t\tLineSpacing = 0\n\t\t\tLayoutDx = 0\n\t\t\tLayoutDy = 0\n\t\t]\n'
            i = cuerpo.find('\t\tFilePath = ')
            cuerpo = cuerpo[:i] + nuevo + cuerpo[i:]
            sub = _SUB.search(cuerpo)
        dentro = _sin_css_del_dialogo(sub.group(1), '\t\t\t')
        for k, v in valores.items():
            dentro = _poner(dentro, k, v, '\t\t\t')
        cuerpo = cuerpo[:sub.start(1)] + dentro + cuerpo[sub.end(1):]
        return t[:e[0]] + cuerpo + t[e[1]:]
    m = tema_sumatra._bloque(t, 'EBookUI')
    general = _sin_css_del_dialogo(m.group(1), '\t')
    for k, v in valores.items():
        general = _poner(general, k, v, '\t')
    t = t[:m.start(1)] + general + t[m.end(1):]
    try:
        e = _entrada(t, archivo)
    except KeyError:
        e = None  # homónimos: el cambio general sí va; no se toca el bloque propio de ninguno de los dos
    if e:
        cuerpo = t[e[0]:e[1]]
        sub = _SUB.search(cuerpo)
        if sub:
            dentro = _sin_css_del_dialogo(sub.group(1), '\t\t\t')
            for k in valores:
                dentro = _quitar(dentro, k, '\t\t\t')
            cuerpo = cuerpo[:sub.start(1)] + dentro + cuerpo[sub.end(1):]
            t = t[:e[0]] + cuerpo + t[e[1]:]
    return t


def escribir_pagina(t, ancho, alto, margen, archivo=None, solo_libro=False):
    return escribir_valores(t, {'ancho': ancho, 'alto': alto, 'margen': margen}, archivo, solo_libro)


def valores_propios(t, archivo):
    """Los nombres de CLAVES que el libro tiene fijados solo para él."""
    e = _entrada(t, archivo)
    sub = _SUB.search(t[e[0]:e[1]]) if e else None
    if not sub:
        return set()
    dentro = _sin_css_del_dialogo(sub.group(1), '\t\t\t')
    return {n for n, k in CLAVES.items()
            if _texto(dentro, k, '\t\t\t') and (k == 'Margin' or _texto(dentro, k, '\t\t\t') != '0')}


def bloques_de_pagina(t, archivo=None):
    """Copia de lo que «Deshacer» tiene que restaurar: el bloque EBookUI general y el del libro."""
    try:
        g = tema_sumatra._bloque(t, 'EBookUI').group(1)
    except KeyError:
        g = None
    e = _entrada(t, archivo)
    sub = _SUB.search(t[e[0]:e[1]]) if e else None
    return g, (sub.group(0) if sub else None)


def restaurar_bloques(t, copia, archivo=None):
    g, libro = copia
    if g is not None:
        m = tema_sumatra._bloque(t, 'EBookUI')
        t = t[:m.start(1)] + g + t[m.end(1):]
    try:
        e = _entrada(t, archivo)
    except KeyError:
        e = None  # homónimos: el bloque general ya quedó restaurado; el propio de cada libro no se toca
    if e:
        cuerpo = t[e[0]:e[1]]
        sub = _SUB.search(cuerpo)
        if sub:
            cuerpo = cuerpo[:sub.start()] + (libro or '') + cuerpo[sub.end():]
        elif libro:
            i = cuerpo.find('\t\tFilePath = ')
            cuerpo = cuerpo[:i] + libro + cuerpo[i:]
        t = t[:e[0]] + cuerpo + t[e[1]:]
    return t


def parrafo_del_libro(ruta):
    """Un párrafo del EPUB abierto para la muestra, o None. Se mira el capítulo de más peso y nada más."""
    try:
        with zipfile.ZipFile(ruta) as z:
            textos = [i for i in z.infolist() if i.filename.lower().endswith(('.xhtml', '.html', '.htm'))
                      and i.file_size < 3_000_000]
            crudo = z.read(max(textos, key=lambda i: i.file_size)).decode('utf-8')
    except (OSError, ValueError, KeyError, RuntimeError, zipfile.BadZipFile):
        return None
    for m in re.finditer(r'<p\b[^>]*>(.*?)</p>', crudo, re.S | re.I):
        p = ' '.join(html.unescape(re.sub(r'<[^>]+>', '', m.group(1))).split())
        if 160 <= len(p) <= 900 and p[0].isupper():
            return p
    return None


def colores(t):
    """Los colores del tema de Sumatra que está puesto, para que el panel parezca parte del lector."""
    nombre = tema_sumatra._valor_top(t, 'Theme')
    de_fabrica = {
        'Dark': {'TextColor': '#f3f3f3', 'BackgroundColor': '#1a1a1a', 'ControlBackgroundColor': '#262626', 'LinkColor': '#7aa7e6'},
        'Light Warm': {'TextColor': '#2b2620', 'BackgroundColor': '#fbf6ea', 'ControlBackgroundColor': '#f1eadb', 'LinkColor': '#7a4a12'}}
    e = next((x for x in tema_sumatra.leer_lista(t, 'Themes') if x.get('Name') == nombre), None) or de_fabrica.get(
        nombre, {'TextColor': '#242424', 'BackgroundColor': '#ffffff', 'ControlBackgroundColor': '#f3f3f3', 'LinkColor': '#185abd'})

    def valido(clave, reserva):
        v = e.get(clave, '')
        return v if re.fullmatch(r'#[0-9a-fA-F]{6}', v) else reserva

    texto, papel = valido('TextColor', '#242424'), valido('BackgroundColor', '#ffffff')
    fondo, acento = valido('ControlBackgroundColor', papel), valido('LinkColor', '#185abd')
    if contraste(acento, fondo) < 3:
        acento = texto
    hoja = (papel, texto)
    if tema_sumatra._valor_top(t, 'DocumentColorsFollowTheme') in ('off', 'false'):
        hoja = ('#ffffff', '#000000')
    return {'fondo': fondo, 'campo': papel, 'texto': texto, 'suave': mezclar(fondo, texto, 0.72),
            'borde': mezclar(fondo, texto, 0.45), 'filo': mezclar(fondo, texto, 0.16), 'encima': mezclar(fondo, texto, 0.08),
            'apagado': mezclar(fondo, texto, 0.45), 'acento': acento,
            'sobre_acento': max(('#ffffff', '#101010'), key=lambda c: contraste(c, acento)),
            'hoja': hoja[0], 'tinta': hoja[1], 'oscuro': luminancia(fondo) < 0.18}


def cm(pt):
    return pt / PT_POR_CM


def pt(cm_):
    return cm_ * PT_POR_CM


# ------------------------------------------------------------------ el panel

def construir(hwnd, ruta_ajustes, pestana='pagina'):
    """El panel para la ventana de Sumatra `hwnd` (0 en las pruebas: no se recarga nada). Requiere QApplication."""
    from qt.core import (QAbstractItemView, QApplication, QButtonGroup, QCheckBox, QColor, QComboBox, QDoubleSpinBox,
                         QFont, QFontDatabase, QFontMetricsF, QGridLayout, QHBoxLayout, QKeySequence, QLabel, QLocale,
                         QPainter, QPen, QPointF, QPushButton, QRadioButton, QRectF, QShortcut, QSize, QSizePolicy, QSlider,
                         QStackedWidget, QStyle, QStyledItemDelegate, Qt, QTextLayout, QTextOption, QTimer, QVBoxLayout,
                         QWidget)

    C = colores(tema_sumatra.leer(ruta_ajustes))
    ROL_FUENTE = Qt.ItemDataRole.UserRole

    class Vista(QWidget):
        """La hoja a escala, con el bloque de texto dentro de los márgenes."""

        def __init__(self):
            super().__init__()
            self.ancho, self.alto, self.margen = POR_DEFECTO
            self.setMinimumHeight(200)
            self.setAccessibleName('Vista previa de la página')

        def poner(self, ancho, alto, margen):
            self.ancho, self.alto, self.margen = ancho, alto, margen
            self.update()

        def paintEvent(self, _):
            p = QPainter(self)
            p.setRenderHint(QPainter.RenderHint.Antialiasing)
            r = QRectF(self.rect())
            p.fillRect(r, QColor(C['encima']))
            # Escala fija hasta 24 × 34 cm, para que se note si la hoja crece o encoge; las más grandes se ajustan.
            esc = min((r.width() - 32) / max(self.ancho, pt(24)), (r.height() - 24) / max(self.alto, pt(34)))
            w, h = self.ancho * esc, self.alto * esc
            hoja = QRectF(r.center().x() - w / 2, r.center().y() - h / 2, w, h)
            p.setPen(QPen(QColor(C['borde']), 1.0))
            p.setBrush(QColor(C['hoja']))
            p.drawRect(hoja)
            m = min(self.margen * esc, w / 2 - 2, h / 2 - 2)
            texto = hoja.adjusted(m, m, -m, -m)
            p.setPen(QPen(QColor(mezclar(C['hoja'], C['tinta'], 0.5)), 1.0))
            paso = max(3.0, 17 * esc)  # una línea de texto de 12 pt con interlineado normal
            y = texto.top() + paso / 2
            n = 0
            while y < texto.bottom():
                fin = texto.right() - (texto.width() * 0.35 if n % 7 == 6 else 0)
                p.drawLine(int(texto.left()), int(y), int(fin), int(y))
                y += paso
                n += 1
            p.end()

    class Muestra(QWidget):
        """Un párrafo del libro abierto con la letra elegida, a su tamaño real en pantalla al 100 %."""

        def __init__(self, texto):
            super().__init__()
            self.texto, self.fuente, self.tamano, self.interlineado = texto, '', 12.0, 0.0
            self.setFixedHeight(168)
            self.setAccessibleName('Muestra de la letra')

        def poner(self, fuente, tamano, interlineado):
            self.fuente, self.tamano, self.interlineado = fuente, tamano, interlineado
            self.update()

        def paintEvent(self, _):
            p = QPainter(self)
            p.fillRect(self.rect(), QColor(C['hoja']))
            p.setPen(QColor(C['tinta']))
            f = QFont(self.fuente or 'Times New Roman')
            f.setPointSizeF(self.tamano)
            f.setHintingPreference(QFont.HintingPreference.PreferNoHinting)
            alto = f.pointSizeF() * self.logicalDpiY() / 72 * (self.interlineado or 1.2)
            caja = QRectF(self.rect()).adjusted(18, 14, -18, -14)
            maqueta = QTextLayout(self.texto, f)
            opcion = QTextOption()
            opcion.setWrapMode(QTextOption.WrapMode.WordWrap)
            maqueta.setTextOption(opcion)
            maqueta.beginLayout()
            y = 0.0
            while y + alto <= caja.height() + 1:  # solo renglones enteros
                linea = maqueta.createLine()
                if not linea.isValid():
                    break
                linea.setLineWidth(caja.width())
                linea.setPosition(QPointF(0, y + (alto - linea.height()) / 2))
                y += alto
            maqueta.endLayout()
            maqueta.draw(p, caja.topLeft())
            p.end()

    class LetraA(QPushButton):
        """Una «A» de la escala: su tamaño dibujado es proporcional al que elige, todas sobre la misma línea base."""

        def __init__(self, tamano):
            super().__init__()
            self.tamano, self.familia = tamano, ''
            self.setCheckable(True)
            self.setFixedHeight(56)
            self.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Fixed)
            self.setCursor(Qt.CursorShape.PointingHandCursor)
            self.setToolTip(f'{tamano} pt')
            self.setAccessibleName(f'{tamano} puntos')

        def sizeHint(self):
            return QSize(28, 56)

        def minimumSizeHint(self):
            return QSize(24, 56)

        def paintEvent(self, _):
            p = QPainter(self)
            p.setRenderHint(QPainter.RenderHint.Antialiasing)
            r = QRectF(self.rect()).adjusted(1, 1, -1, -1)
            p.setPen(Qt.PenStyle.NoPen)
            if self.isChecked():
                p.setBrush(QColor(C['acento']))
                p.drawRoundedRect(r, 6, 6)
            elif self.underMouse():
                p.setBrush(QColor(C['encima']))
                p.drawRoundedRect(r, 6, 6)
            if self.hasFocus() and foco_visible():
                p.setBrush(Qt.BrushStyle.NoBrush)
                p.setPen(QPen(QColor(C['texto']), 2))
                p.drawRoundedRect(r, 6, 6)
            f = QFont(self.familia or 'Times New Roman')
            f.setPixelSize(round(self.tamano * 1.5))
            p.setFont(f)
            p.setPen(QColor(C['sobre_acento'] if self.isChecked() else C['texto']))
            ancho = QFontMetricsF(f).horizontalAdvance('A')
            p.drawText(QPointF(r.center().x() - ancho / 2, self.height() - 14), 'A')
            p.end()

    class Lista(QComboBox):
        """QComboBox con su flecha dibujada: con hoja de estilo, Qt pinta la del sistema antiguo."""

        def paintEvent(self, ev):
            super().paintEvent(ev)
            p = QPainter(self)
            p.setRenderHint(QPainter.RenderHint.Antialiasing)
            p.setPen(QPen(QColor(C['texto'] if self.isEnabled() else C['apagado']), 1.6, Qt.PenStyle.SolidLine,
                          Qt.PenCapStyle.RoundCap, Qt.PenJoinStyle.RoundJoin))
            x, y = self.width() - 18, self.height() / 2
            p.drawPolyline([QPointF(x - 4.5, y - 2), QPointF(x, y + 2.5), QPointF(x + 4.5, y - 2)])
            p.end()

        def wheelEvent(self, ev):
            ev.ignore()  # la rueda sobre la lista cerrada cambiaba el valor sin querer

    def _indicador(boton, redondo):
        """El círculo o la casilla con los colores del tema: los del sistema no se distinguen de noche."""
        p = QPainter(boton)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        si, vivo = boton.isChecked(), boton.isEnabled()
        caja = QRectF(1, boton.height() / 2 - 8, 16, 16)
        p.fillRect(QRectF(0, 0, 20, boton.height()), QColor(C['fondo']))
        p.setPen(QPen(QColor(C['apagado'] if not vivo else C['acento'] if si else C['borde']), 1.5))
        p.setBrush(QColor(C['acento'] if si and not redondo else C['campo']))
        p.drawEllipse(caja) if redondo else p.drawRoundedRect(caja, 3, 3)
        if si and redondo:
            p.setPen(Qt.PenStyle.NoPen)
            p.setBrush(QColor(C['acento'] if vivo else C['apagado']))
            p.drawEllipse(caja.adjusted(4, 4, -4, -4))
        elif si:
            p.setPen(QPen(QColor(C['sobre_acento']), 2, Qt.PenStyle.SolidLine, Qt.PenCapStyle.RoundCap))
            x, y = caja.left(), caja.top()
            p.drawPolyline([QPointF(x + 4, y + 8.5), QPointF(x + 7, y + 11.5), QPointF(x + 12, y + 5)])
        p.end()

    class Opcion(QRadioButton):
        def paintEvent(self, ev):
            super().paintEvent(ev)
            _indicador(self, True)

    class Casilla(QCheckBox):
        def paintEvent(self, ev):
            super().paintEvent(ev)
            _indicador(self, False)

    class FilaFuente(QStyledItemDelegate):
        """Cada fuente, escrita con ella misma."""

        def sizeHint(self, opt, idx):
            return QSize(opt.rect.width(), 34)

        def paint(self, p, opt, idx):
            elegida = bool(opt.state & QStyle.StateFlag.State_Selected)
            p.save()
            p.fillRect(opt.rect, QColor(C['acento'] if elegida else C['campo']))
            p.setPen(QColor(C['sobre_acento'] if elegida else C['texto']))
            familia = idx.data(ROL_FUENTE)
            f = QFont(opt.font)
            if familia and QFontDatabase.writingSystems(familia) and \
                    QFontDatabase.WritingSystem.Latin in QFontDatabase.writingSystems(familia):
                f = QFont(familia)
            f.setPointSizeF(12)
            p.setFont(f)
            p.drawText(opt.rect.adjusted(12, 0, -8, 0), Qt.AlignmentFlag.AlignVCenter | Qt.AlignmentFlag.AlignLeft,
                       idx.data() or '')
            p.restore()

    por_teclado = [False]

    def foco_visible():
        return por_teclado[0]

    class Panel(QWidget):
        def __init__(self):
            super().__init__(None, Qt.WindowType.Tool | Qt.WindowType.WindowStaysOnTopHint)
            self.setWindowTitle(TITULO)
            self.cargando = True
            self.tocadas, self.esperas = set(), 0
            self.archivo = archivo_del_titulo(titulo_de(hwnd)) if hwnd else os.environ.get('PAGINA_LIBRO')
            t = tema_sumatra.leer(ruta_ajustes)
            self.homonimos, ruta_libro = False, None
            try:
                self.copia = bloques_de_pagina(t, self.archivo)
                e = _entrada(t, self.archivo)
                ruta_libro = e[2] if e else None
            except KeyError:
                # Dos libros con el mismo nombre: no se adivina cuál está abierto. El panel abre con lo
                # general y lo explica en la nota; «Solo este libro» queda apagado hasta que se aclare.
                self.homonimos = True
                try:
                    general = tema_sumatra._bloque(t, 'EBookUI').group(1)
                except KeyError:
                    general = None
                self.copia = (general, None)
            actual = self.leer(t)

            fuente = QFont()
            fuente.setFamilies(['Segoe UI Variable Text', 'Segoe UI'])
            fuente.setPointSizeF(10)
            self.setFont(fuente)
            self.setStyleSheet(f'''
                QWidget {{ background: {C['fondo']}; color: {C['texto']}; }}
                QLabel#nota {{ color: {C['suave']}; }}
                QLabel#valor {{ font-size: 13pt; font-weight: 600; }}
                QComboBox, QDoubleSpinBox {{ background: {C['campo']}; border: 1px solid {C['borde']};
                    border-radius: 6px; padding: 5px 10px; min-height: 22px; }}
                QComboBox::drop-down {{ border: none; width: 30px; }}
                QComboBox::down-arrow {{ image: none; }}
                QComboBox:focus, QDoubleSpinBox:focus {{ border: 2px solid {C['acento']}; padding: 4px 9px; }}
                QComboBox QAbstractItemView {{ background: {C['campo']}; border: 1px solid {C['borde']}; outline: none;
                    selection-background-color: {C['acento']}; selection-color: {C['sobre_acento']}; }}
                QSlider::groove:horizontal {{ height: 4px; background: {C['borde']}; border-radius: 2px; }}
                QSlider::sub-page:horizontal {{ background: {C['acento']}; border-radius: 2px; }}
                QSlider::handle:horizontal {{ background: {C['acento']}; width: 16px; height: 16px; margin: -8px 0;
                    border-radius: 10px; border: 2px solid {C['campo']}; }}
                QSlider::handle:horizontal:focus {{ border: 2px solid {C['texto']}; }}
                QPushButton {{ background: {C['campo']}; border: 1px solid {C['borde']}; border-radius: 6px;
                    padding: 5px 14px; min-height: 22px; }}
                QPushButton:hover {{ background: {C['encima']}; }}
                QPushButton:focus {{ border: 2px solid {C['acento']}; padding: 4px 13px; }}
                QPushButton:disabled {{ color: {C['apagado']}; border-color: {C['filo']}; background: {C['fondo']}; }}
                QPushButton#principal {{ background: {C['acento']}; color: {C['sobre_acento']}; border: 1px solid {C['acento']}; }}
                QPushButton#principal:focus {{ border: 2px solid {C['texto']}; }}
                QPushButton#paso {{ padding: 0; font-size: 14pt; }}
                QPushButton#tramo {{ padding: 5px 0; }}
                QPushButton#tramo:checked {{ background: {C['acento']}; color: {C['sobre_acento']}; border-color: {C['acento']}; }}
                QPushButton#tramo:checked:focus {{ border: 2px solid {C['texto']}; }}
                QPushButton#pestana {{ background: transparent; border: none; border-bottom: 3px solid transparent;
                    border-radius: 0; padding: 6px 2px; margin-right: 18px; font-size: 13pt; color: {C['suave']}; }}
                QPushButton#pestana:hover {{ color: {C['texto']}; }}
                QPushButton#pestana:checked {{ color: {C['texto']}; font-weight: 600; border-bottom-color: {C['acento']}; }}
                QPushButton#pestana:focus {{ color: {C['acento']}; }}
                QRadioButton, QCheckBox {{ spacing: 8px; min-height: 24px; }}
                QRadioButton::indicator, QCheckBox::indicator {{ width: 16px; height: 16px; }}
                QRadioButton:focus, QCheckBox:focus {{ color: {C['acento']}; }}
                QRadioButton:disabled {{ color: {C['apagado']}; }}
                QScrollBar:vertical {{ background: {C['campo']}; width: 12px; margin: 0; }}
                QScrollBar::handle:vertical {{ background: {C['borde']}; border-radius: 4px; min-height: 32px; margin: 2px; }}
                QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical {{ height: 0; }}
                QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical {{ background: none; }}
            ''')

            raiz = QVBoxLayout(self)
            raiz.setContentsMargins(18, 10, 18, 16)
            raiz.setSpacing(12)
            fila = QHBoxLayout()
            fila.setSpacing(0)
            self.pestanas = QButtonGroup(self)
            for i, nombre in enumerate(('Letra', 'Página')):
                b = QPushButton(nombre)
                b.setObjectName('pestana')
                b.setCheckable(True)
                b.setCursor(Qt.CursorShape.PointingHandCursor)
                self.pestanas.addButton(b, i)
                fila.addWidget(b)
            fila.addStretch()
            raiz.addLayout(fila)
            self.hojas = QStackedWidget()
            self.hojas.addWidget(self.hoja_letra(ruta_libro))
            self.hojas.addWidget(self.hoja_pagina())
            raiz.addWidget(self.hojas, 1)
            self.pestanas.idToggled.connect(lambda i, si: si and self.hojas.setCurrentIndex(i))
            self.ir_a(pestana)

            self.todos = Opcion('Todos los libros')
            self.solo = Opcion('Solo este libro')
            grupo = QButtonGroup(self)
            grupo.addButton(self.todos)
            grupo.addButton(self.solo)
            (self.solo if actual['propio'] else self.todos).setChecked(True)
            self.todos.toggled.connect(self.cambio_alcance)
            fila = QHBoxLayout()
            fila.setSpacing(18)
            fila.addWidget(self.todos)
            fila.addWidget(self.solo)
            fila.addStretch()
            raiz.addLayout(fila)
            self.nota = QLabel()
            self.nota.setObjectName('nota')
            self.nota.setWordWrap(True)
            raiz.addWidget(self.nota)

            botones = QHBoxLayout()
            self.deshacer = QPushButton('Deshacer cambios')
            self.deshacer.setEnabled(False)
            self.deshacer.clicked.connect(self.volver)
            cerrar = QPushButton('Listo')
            cerrar.setObjectName('principal')
            cerrar.setDefault(True)
            cerrar.clicked.connect(self.close)
            botones.addWidget(self.deshacer)
            botones.addStretch()
            botones.addWidget(cerrar)
            raiz.addLayout(botones)
            QShortcut(QKeySequence('Esc'), self, self.close)
            for teclas in ('Ctrl++', 'Ctrl+='):
                QShortcut(QKeySequence(teclas), self, lambda: self.paso(1))
            QShortcut(QKeySequence('Ctrl+-'), self, lambda: self.paso(-1))

            self.reloj = QTimer(self)
            self.reloj.setSingleShot(True)
            self.reloj.setInterval(450)
            self.reloj.timeout.connect(self.aplicar)
            self.aviso = QTimer(self)  # le da tiempo a Sumatra a releer su configuración antes de recargar el libro
            self.aviso.setSingleShot(True)
            self.aviso.setInterval(250)
            self.aviso.timeout.connect(lambda: recargar(hwnd))
            self.mostrar(actual)
            self.setFixedWidth(420)
            self.adjustSize()
            self.colocar()

        # ---------------------------------------------------------- las dos hojas

        def hoja_letra(self, ruta_libro):
            hoja = QWidget()
            col = QVBoxLayout(hoja)
            col.setContentsMargins(0, 0, 0, 0)
            col.setSpacing(10)
            propio = parrafo_del_libro(ruta_libro) if ruta_libro and ruta_libro.lower().endswith('.epub') else None
            self.muestra = Muestra(propio or MUESTRA)
            col.addWidget(self.muestra)

            fila = QHBoxLayout()
            etiqueta = QLabel('Tamaño')
            self.numero = QLabel()
            self.numero.setObjectName('valor')
            self.numero.setAlignment(Qt.AlignmentFlag.AlignCenter)
            self.numero.setFixedWidth(72)
            menos, mas = QPushButton('−'), QPushButton('+')
            for b, d, nombre in ((menos, -1, 'Letra más pequeña'), (mas, 1, 'Letra más grande')):
                b.setObjectName('paso')
                b.setFixedSize(36, 32)
                b.setAutoRepeat(True)
                b.setAccessibleName(nombre)
                b.setToolTip(f'{nombre} (Ctrl {"+" if d > 0 else "−"})')
                b.clicked.connect(lambda _=False, d=d: self.paso(d))
            self.menos, self.mas = menos, mas
            fila.addWidget(etiqueta)
            fila.addStretch()
            fila.addWidget(menos)
            fila.addWidget(self.numero)
            fila.addWidget(mas)
            col.addLayout(fila)

            fila = QHBoxLayout()
            fila.setSpacing(2)
            self.escala = QButtonGroup(self)
            for tam in TAMANOS:
                b = LetraA(tam)
                self.escala.addButton(b, tam)
                fila.addWidget(b)
            self.escala.idClicked.connect(lambda tam: self.poner_tamano(float(tam)))
            col.addLayout(fila)

            etiqueta = QLabel('Fuente')
            self.fuentes = Lista()
            self.fuentes.setAccessibleName('Fuente')
            self.fuentes.setItemDelegate(FilaFuente(self.fuentes))
            self.fuentes.setMaxVisibleItems(11)
            self.fuentes.view().setVerticalScrollMode(QAbstractItemView.ScrollMode.ScrollPerPixel)
            self.fuentes.addItem('La del libro', '')
            instaladas = [f for f in QFontDatabase.families()
                          if not f.startswith('@') and not QFontDatabase.isPrivateFamily(f)]
            primeras = [f for f in PARA_LEER if f in instaladas]
            for f in primeras:
                self.fuentes.addItem(f, f)
            if primeras:
                self.fuentes.insertSeparator(self.fuentes.count())
            for f in sorted(set(instaladas) - set(primeras), key=str.lower):
                self.fuentes.addItem(f, f)
            self.fuentes.currentIndexChanged.connect(lambda _: self.cambio('fuente'))
            etiqueta.setBuddy(self.fuentes)
            fila = QHBoxLayout()
            fila.setSpacing(12)
            fila.addWidget(etiqueta)
            fila.addWidget(self.fuentes, 1)
            col.addLayout(fila)

            col.addWidget(QLabel('Interlineado'))
            fila = QHBoxLayout()
            fila.setSpacing(4)
            self.tramos = QButtonGroup(self)
            for i, (valor, nombre) in enumerate(INTERLINEADOS):
                b = QPushButton(nombre)
                b.setObjectName('tramo')
                b.setCheckable(True)
                b.setAccessibleName(f'Interlineado {nombre.lower()}')
                self.tramos.addButton(b, i)
                fila.addWidget(b, 2 if i == 0 else 1)
            self.tramos.idClicked.connect(self.poner_interlineado)
            col.addLayout(fila)

            self.ignorar = Casilla('Ignorar el diseño propio del libro')
            self.ignorar.setToolTip('Para los libros que fijan su propia letra y no obedecen a estos ajustes.')
            self.ignorar.toggled.connect(lambda _: self.cambio('ignorar_css'))
            col.addWidget(self.ignorar)
            col.addStretch()
            return hoja

        def hoja_pagina(self):
            hoja = QWidget()
            col = QVBoxLayout(hoja)
            col.setContentsMargins(0, 0, 0, 0)
            col.setSpacing(12)
            self.vista = Vista()
            col.addWidget(self.vista, 1)
            rejilla = QGridLayout()
            rejilla.setHorizontalSpacing(12)
            rejilla.setVerticalSpacing(10)
            rejilla.addWidget(QLabel('Formato'), 0, 0)
            self.formato = Lista()
            self.formato.addItems([f[0] for f in FORMATOS] + ['Personalizado'])
            self.formato.setAccessibleName('Formato de la página')
            self.formato.currentIndexChanged.connect(self.elegir_formato)
            rejilla.addWidget(self.formato, 0, 1, 1, 2)
            self.controles = {}
            for n, (clave, nombre) in enumerate((('ancho', 'Ancho'), ('alto', 'Alto'), ('margen', 'Márgenes')), 1):
                lo, hi = LIMITES_CM[clave]
                etiqueta = QLabel(nombre)
                deslizador = QSlider(Qt.Orientation.Horizontal)
                deslizador.setRange(int(lo * 10), int(hi * 10))
                deslizador.setSingleStep(1)
                deslizador.setPageStep(10)
                deslizador.setAccessibleName(nombre)
                caja = QDoubleSpinBox()
                caja.setButtonSymbols(QDoubleSpinBox.ButtonSymbols.NoButtons)
                caja.setRange(lo, hi)
                caja.setDecimals(1)
                caja.setSingleStep(0.1)
                caja.setSuffix(' cm')
                caja.setAlignment(Qt.AlignmentFlag.AlignRight)
                caja.setLocale(QLocale(QLocale.Language.Spanish, QLocale.Country.Spain))
                caja.setAccessibleName(nombre + ' en centímetros')
                caja.setFixedWidth(88)
                etiqueta.setBuddy(caja)
                deslizador.valueChanged.connect(lambda v, c=caja: c.setValue(v / 10))
                caja.valueChanged.connect(lambda v, d=deslizador: d.setValue(round(v * 10)))
                caja.valueChanged.connect(lambda _, c=clave: self.cambio(c))
                rejilla.addWidget(etiqueta, n, 0)
                rejilla.addWidget(deslizador, n, 1)
                rejilla.addWidget(caja, n, 2)
                self.controles[clave] = caja
            col.addLayout(rejilla)
            return hoja

        def ir_a(self, cual):
            self.pestanas.button(PESTANAS.index(cual) if cual in PESTANAS else 0).setChecked(True)

        def nativeEvent(self, tipo, mensaje):
            if tipo == b'windows_generic_MSG':
                m = wintypes.MSG.from_address(int(mensaje))
                if m.message == WM_PESTANA:
                    self.ir_a(PESTANAS[1 if m.wParam else 0])
                    return True, 0
            return False, 0

        def event(self, ev):
            if ev.type() == ev.Type.KeyPress or ev.type() == ev.Type.ShortcutOverride:
                por_teclado[0] = True
            elif ev.type() == ev.Type.MouseButtonPress:
                por_teclado[0] = False
            return super().event(ev)

        def colocar(self):
            r = wintypes.RECT()
            if not (hwnd and _user32().GetWindowRect(hwnd, ctypes.byref(r))):
                return
            k = self.devicePixelRatioF() or 1
            x, y = int(r.right / k) - self.width() - 40, int(r.top / k) + 84
            zona = (self.screen() or QApplication.primaryScreen()).availableGeometry()
            alto = self.sizeHint().height() + 34  # la barra de título
            self.move(max(zona.left(), min(x, zona.right() - self.width())),
                      max(zona.top(), min(y, zona.bottom() - alto)))

        # ---------------------------------------------------------- valores

        def leer(self, t):
            libro = None if self.homonimos else self.archivo
            pag, letra = leer_pagina(t, libro), leer_letra(t, libro)
            return {**letra, **pag, 'propio': pag['propio'] or letra['propio']}

        def mostrar(self, v):
            self.cargando = True
            self.medidas = {k: v[k] for k in ('ancho', 'alto', 'margen')}
            for clave in ('ancho', 'alto', 'margen'):
                self.controles[clave].setValue(round(cm(v[clave]), 1))
            self.tamano, self.interlineado, self.css_propio = v['tamano'], v['interlineado'], v['css_propio']
            self.ignorar.setChecked(v['ignorar_css'])
            i = next((n for n in range(self.fuentes.count())
                      if (self.fuentes.itemData(n) or '').lower() == v['fuente'].lower()
                      and self.fuentes.itemText(n)), -1)
            if i < 0:  # una fuente que ya no está instalada: se dice, no se cambia por otra
                self.fuentes.addItem(f'{v["fuente"]} (no instalada)', v['fuente'])
                i = self.fuentes.count() - 1
            self.fuentes.setCurrentIndex(i)
            self.cargando = False
            self.repintar()

        def valores(self):
            # Los controles muestran un decimal: lo que no se ha tocado conserva sus puntos exactos
            # (si no, un margen de 72 pt pasaría a 71 al cambiar cualquier otra cosa).
            v = {k: self.medidas[k] if self.controles[k].value() == round(cm(self.medidas[k]), 1)
                 else pt(self.controles[k].value()) for k in ('ancho', 'alto', 'margen')}
            v.update(tamano=self.tamano, interlineado=self.interlineado, fuente=self.fuentes.currentData() or '',
                     ignorar_css=self.ignorar.isChecked())
            return v

        def repintar(self):
            v = self.valores()
            self.vista.poner(v['ancho'], v['alto'], v['margen'])
            a, h = (self.controles[k].value() for k in ('ancho', 'alto'))
            indice = next((i for i, f in enumerate(FORMATOS) if abs(f[1] - a) < 0.05 and abs(f[2] - h) < 0.05),
                          len(FORMATOS))
            self.formato.blockSignals(True)
            self.formato.setCurrentIndex(indice)
            self.formato.blockSignals(False)

            self.muestra.poner(v['fuente'], v['tamano'], v['interlineado'])
            self.numero.setText(f'{v["tamano"]:g} pt'.replace('.', ','))
            self.menos.setEnabled(v['tamano'] > LIMITES_PT[0])
            self.mas.setEnabled(v['tamano'] < LIMITES_PT[1])
            self._marcar(self.escala, next((b for b in self.escala.buttons() if b.tamano == v['tamano']), None))
            for b in self.escala.buttons():
                b.familia = v['fuente']
                b.update()
            self._marcar(self.tramos, next((self.tramos.button(i) for i, (x, _) in enumerate(INTERLINEADOS)
                                            if abs(x - v['interlineado']) < 0.01), None))

            libro = self.archivo or ''
            if not libro:
                self.nota.setText('No hay un libro abierto: los cambios valdrán para los libros que abras.')
            elif self.homonimos:
                self.nota.setText(f'Hay dos libros llamados «{libro}» en el historial: los cambios valdrán '
                                  'para todos salvo los que tengan ajustes propios.')
            elif not libro.lower().endswith(LIBROS):
                self.nota.setText('Este documento tiene páginas fijas (PDF u otro): solo cambian los libros '
                                  'EPUB, MOBI, FB2 y parecidos.')
            elif self.css_propio:
                self.nota.setText('Este libro usa CSS personalizado, que puede mandar sobre estos ajustes.')
            else:
                self.nota.setText(self.fontMetrics().elidedText(libro, Qt.TextElideMode.ElideMiddle, 380))
                self.nota.setToolTip(libro)
            self.solo.setEnabled(bool(libro) and not self.homonimos)

        @staticmethod
        def _marcar(grupo, boton):
            grupo.setExclusive(False)  # así puede no quedar ninguno marcado, con un valor fuera de la escala
            for b in grupo.buttons():
                b.setChecked(b is boton)
            grupo.setExclusive(True)

        def poner_tamano(self, tamano):
            self.tamano = min(LIMITES_PT[1], max(LIMITES_PT[0], tamano))
            self.cambio('tamano')

        def paso(self, d):
            self.poner_tamano(float(round(self.tamano) + d))

        def poner_interlineado(self, i):
            self.interlineado = float(INTERLINEADOS[i][0])
            self.cambio('interlineado')

        def elegir_formato(self, i):
            if i < len(FORMATOS):
                _, a, h = FORMATOS[i]
                self.cargando = True
                self.controles['ancho'].setValue(a)
                self.controles['alto'].setValue(h)
                self.cargando = False
                self.cambio('ancho', 'alto')

        def cambio(self, *claves):
            if self.cargando:
                return
            self.tocadas.update(claves)
            self.repintar()
            self.reloj.start()

        def cambio_alcance(self, _=None):
            if self.cargando:
                return
            if self.todos.isChecked() and self.archivo and not self.homonimos:
                # Lo que el libro tenía solo para él pasa a valer para todos: es lo que se está viendo.
                self.tocadas |= valores_propios(tema_sumatra.leer(ruta_ajustes), self.archivo)
            if self.tocadas:
                self.reloj.start()

        def aplicar(self):
            if not self.tocadas:
                return
            if self.solo.isChecked() and hwnd and self.esperas < 8 and \
                    not _entrada(tema_sumatra.leer(ruta_ajustes), self.archivo):
                # Sumatra no apunta en su historial un libro recién abierto hasta que guarda; recargarlo lo provoca.
                if not self.esperas:
                    recargar(hwnd)
                self.esperas += 1
                self.reloj.start()
                return
            self.esperas = 0
            v = self.valores()
            cambios = {k: v[k] for k in CLAVES if k in self.tocadas}
            try:
                def transformar(t):
                    return escribir_valores(t, cambios, self.archivo,
                                            solo_libro=self.solo.isChecked() and bool(self.archivo))

                tema_sumatra.modificar_ajustes(ruta_ajustes, transformar)
            except (OSError, KeyError) as e:
                self.nota.setText(f'No pude guardar el cambio: {e.args[-1] if e.args else e}')
                return
            self.tocadas.clear()
            if hwnd:
                self.aviso.start()
            self.deshacer.setEnabled(True)

        def volver(self):
            self.reloj.stop()
            self.tocadas.clear()
            try:
                def transformar(t):
                    return restaurar_bloques(t, self.copia, self.archivo)

                t, _escribio = tema_sumatra.modificar_ajustes(ruta_ajustes, transformar)
            except (OSError, KeyError) as e:
                self.nota.setText(f'No pude deshacer: {e.args[-1] if e.args else e}')
                return
            if hwnd:
                self.aviso.start()
            # Con homónimos no se sabe qué libro propio mostrar: vale lo general (sin KeyError).
            # Aplicar/deshacer solo toca los bloques EBookUI, no el historial: los homónimos
            # siguen siéndolo, así que el estado no se recalcula.
            actual = self.leer(t)
            self.cargando = True
            (self.solo if actual['propio'] else self.todos).setChecked(True)
            self.cargando = False
            self.mostrar(actual)
            self.deshacer.setEnabled(False)

        def closeEvent(self, ev):
            while self.reloj.isActive():  # un cambio a medio esperar se aplica antes de cerrar
                self.reloj.stop()
                self.aplicar()
                if self.reloj.isActive():  # aún falta que Sumatra apunte el libro en su historial
                    time.sleep(0.3)
            if self.aviso.isActive():  # el proceso termina ahora: la recarga no puede esperar al temporizador
                self.aviso.stop()
                time.sleep(0.25)
                recargar(hwnd)
            super().closeEvent(ev)
            # Una ventana de herramientas no cuenta como «última ventana»: sin esto el proceso seguiría vivo.
            QApplication.instance().quit()

    return Panel()


def main(argv):
    pestana = next((a for a in argv if a in PESTANAS), 'letra')
    u = _user32()
    ya = u.FindWindowW(None, TITULO)
    if ya:  # un solo panel: el segundo clic trae el que ya está abierto, en la pestaña pedida
        u.PostMessageW(ya, WM_PESTANA, PESTANAS.index(pestana), 0)
        u.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
        u.SetForegroundWindow.argtypes = [wintypes.HWND]
        u.ShowWindow(ya, 9)
        u.SetForegroundWindow(ya)
        return 0
    from qt.core import QApplication, QMessageBox, QTimer
    app = QApplication(sys.argv)
    ventanas = ventanas_sumatra()
    if not ventanas:
        QMessageBox.information(None, 'Letra y página', 'Abre un libro en Sumatra y vuelve a pulsar el botón.')
        return 1
    panel = construir(ventanas[0], ajustes_de_ventana(ventanas[0]), pestana)
    panel.show()
    # Lanzado con la ventana oculta, Windows aplica ese «oculto» al primer ShowWindow: se corrige aquí.
    u.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
    u.ShowWindow(int(panel.winId()), 9)
    panel.raise_()
    panel.activateWindow()
    captura = os.environ.get('PAGINA_CAPTURA')  # para revisar el panel sin mirarlo: se dibuja en un PNG y se cierra
    if captura:
        QTimer.singleShot(800, lambda: (panel.grab().save(captura), panel.close()))
    return app.exec()


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
