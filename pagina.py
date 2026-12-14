"""Panel «Página»: el ancho, el alto y los márgenes de la hoja de los libros (EPUB, MOBI, FB2…) en Sumatra.

Cada cambio se guarda en la configuración de Sumatra (EBookUI: LayoutDx, LayoutDy y Margin, en puntos) y se le
pide a Sumatra que recargue el libro (WM_COMMAND CmdReloadDocument = 214, de src/shared/Commands.h), que
conserva el punto de lectura. Sirve para todos los libros o solo para el que está abierto.

Se ejecuta con el Python de calibre:  calibre-debug -e pagina.py   (el botón «Página» lo hace con pagina.vbs).
"""
import ctypes, os, re, sys
from ctypes import wintypes

AQUI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, AQUI)
import entorno
import tema_sumatra

PT_POR_CM = 72 / 2.54
CMD_RECARGAR = 214  # CmdReloadDocument
WM_COMMAND = 0x0111
TITULO = 'Página · Sumatra'
LIBROS = ('.epub', '.mobi', '.azw', '.azw3', '.fb2', '.fbz', '.pdb', '.prc', '.chm', '.txt', '.html', '.htm', '.xhtml')
FORMATOS = [('A4', 21.0, 29.7), ('A5', 14.8, 21.0), ('Carta', 21.6, 27.9), ('Libro (15 × 23 cm)', 15.2, 22.9),
            ('Bolsillo (11 × 18 cm)', 11.0, 17.8), ('Cuadrada', 20.0, 20.0), ('Apaisada (A4 tumbada)', 29.7, 21.0)]
POR_DEFECTO = (595, 842, 72)  # A4 con márgenes de 2,54 cm, como un documento de Word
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
    i = t.find(' - [')
    if i >= 0:
        t = t[:i]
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
        return float(m.group(1)) if m else 0.0
    except ValueError:
        return 0.0


def _poner(cuerpo, clave, valor, indent):
    patron = re.compile(r'^' + indent + re.escape(clave) + r' = .*$', re.M)
    linea = f'{indent}{clave} = {valor}'
    return patron.sub(lambda _: linea, cuerpo, count=1) if patron.search(cuerpo) else cuerpo + linea + '\n'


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
            pa, pl, pm = (_num(sub.group(1), k, '\t\t\t') for k in ('LayoutDx', 'LayoutDy', 'Margin'))
            propio = any((pa, pl, pm))
            ancho, alto, margen = pa or ancho, pl or alto, pm or margen
    return {'ancho': ancho or POR_DEFECTO[0], 'alto': alto or POR_DEFECTO[1], 'margen': margen or POR_DEFECTO[2],
            'propio': propio}


def escribir_pagina(t, ancho, alto, margen, archivo=None, solo_libro=False):
    """Devuelve la configuración con la página nueva. Para todos: el bloque general, y el libro abierto deja de
    tener página propia (si no, no se vería el cambio). Solo para el libro: su propio bloque EBookUI."""
    valores = {'LayoutDx': round(ancho), 'LayoutDy': round(alto), 'Margin': round(margen)}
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
        dentro = sub.group(1)
        for k, v in valores.items():
            dentro = _poner(dentro, k, v, '\t\t\t')
        cuerpo = cuerpo[:sub.start(1)] + dentro + cuerpo[sub.end(1):]
        return t[:e[0]] + cuerpo + t[e[1]:]
    for k, v in valores.items():
        t = tema_sumatra.poner_en(t, 'EBookUI', k, v)
    try:
        e = _entrada(t, archivo)
    except KeyError:
        e = None  # homónimos: el cambio general sí va; no se toca el bloque propio de ninguno de los dos
    if e:
        cuerpo = t[e[0]:e[1]]
        sub = _SUB.search(cuerpo)
        if sub:
            dentro = sub.group(1)
            for k in valores:
                if re.search(r'^\t\t\t' + k + r' = ', dentro, re.M):
                    dentro = _poner(dentro, k, 0, '\t\t\t')
            cuerpo = cuerpo[:sub.start(1)] + dentro + cuerpo[sub.end(1):]
            t = t[:e[0]] + cuerpo + t[e[1]:]
    return t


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


def cm(pt):
    return pt / PT_POR_CM


def pt(cm_):
    return cm_ * PT_POR_CM


# ------------------------------------------------------------------ el panel

def construir(hwnd, ruta_ajustes):
    """El panel para la ventana de Sumatra `hwnd` (0 en las pruebas: no se recarga nada). Requiere QApplication."""
    from qt.core import (QApplication, QButtonGroup, QColor, QComboBox, QDoubleSpinBox, QFont, QGridLayout,
                         QHBoxLayout, QKeySequence, QLabel, QLocale, QPainter, QPen, QPushButton, QRadioButton, QRectF,
                         QShortcut, QSlider, Qt, QTimer, QVBoxLayout, QWidget)

    oscuro = re.search(r'^Theme = Dark', tema_sumatra.leer(ruta_ajustes), re.M) is not None
    C = ({'fondo': '#202020', 'tarjeta': '#2b2b2b', 'texto': '#f3f3f3', 'suave': '#c8c8c8', 'borde': '#454545',
          'acento': '#7aa7e6', 'sobre_acento': '#101010', 'lienzo': '#1a1a1a', 'hoja': '#3a3a3a', 'linea': '#8a8a8a'}
         if oscuro else
         {'fondo': '#f3f3f3', 'tarjeta': '#ffffff', 'texto': '#242424', 'suave': '#5c5c5c', 'borde': '#d1d1d1',
          'acento': '#185abd', 'sobre_acento': '#ffffff', 'lienzo': '#e6e6e6', 'hoja': '#ffffff', 'linea': '#9a9a9a'})

    class Vista(QWidget):
        """La hoja a escala, con su sombra y el bloque de texto dentro de los márgenes."""

        def __init__(self):
            super().__init__()
            self.ancho, self.alto, self.margen = POR_DEFECTO
            self.setMinimumHeight(220)
            self.setAccessibleName('Vista previa de la página')

        def poner(self, ancho, alto, margen):
            self.ancho, self.alto, self.margen = ancho, alto, margen
            self.update()

        def paintEvent(self, _):
            p = QPainter(self)
            p.setRenderHint(QPainter.RenderHint.Antialiasing)
            r = QRectF(self.rect())
            p.fillRect(r, QColor(C['lienzo']))
            # Escala fija hasta 24 × 34 cm, para que se note si la hoja crece o encoge; las más grandes se ajustan.
            esc = min((r.width() - 40) / max(self.ancho, pt(24)), (r.height() - 40) / max(self.alto, pt(34)))
            w, h = self.ancho * esc, self.alto * esc
            hoja = QRectF(r.center().x() - w / 2, r.center().y() - h / 2, w, h)
            for i, a in ((4, 18), (2, 30)):
                p.fillRect(hoja.translated(0, i), QColor(0, 0, 0, a))
            p.fillRect(hoja, QColor(C['hoja']))
            m = min(self.margen * esc, w / 2 - 2, h / 2 - 2)
            texto = hoja.adjusted(m, m, -m, -m)
            p.setPen(QPen(QColor(C['linea']), 1.0))
            paso = max(3.0, 17 * esc)  # una línea de texto de 12 pt con interlineado normal
            y = texto.top() + paso / 2
            n = 0
            while y < texto.bottom():
                fin = texto.right() - (texto.width() * 0.35 if n % 7 == 6 else 0)
                p.drawLine(int(texto.left()), int(y), int(fin), int(y))
                y += paso
                n += 1
            p.end()

    class Panel(QWidget):
        def __init__(self):
            super().__init__(None, Qt.WindowType.Tool | Qt.WindowType.WindowStaysOnTopHint)
            self.setWindowTitle(TITULO)
            self.cargando = True
            self.archivo = archivo_del_titulo(titulo_de(hwnd)) if hwnd else os.environ.get('PAGINA_LIBRO')
            t = tema_sumatra.leer(ruta_ajustes)
            self.homonimos = False
            try:
                self.copia = bloques_de_pagina(t, self.archivo)
                actual = leer_pagina(t, self.archivo)
            except KeyError:
                # Dos libros con el mismo nombre: no se adivina cuál está abierto. El panel abre con lo
                # general y lo explica en la nota; «Solo este libro» queda apagado hasta que se aclare.
                self.homonimos = True
                try:
                    general = tema_sumatra._bloque(t, 'EBookUI').group(1)
                except KeyError:
                    general = None
                self.copia = (general, None)
                actual = leer_pagina(t, None)

            fuente = QFont()
            fuente.setFamilies(['Segoe UI Variable Text', 'Segoe UI'])
            fuente.setPointSizeF(10)
            self.setFont(fuente)
            self.setStyleSheet(f'''
                QWidget {{ background: {C['fondo']}; color: {C['texto']}; }}
                QLabel#titulo {{ font-size: 15pt; font-weight: 600; }}
                QLabel#nota {{ color: {C['suave']}; }}
                QComboBox, QDoubleSpinBox {{ background: {C['tarjeta']}; border: 1px solid {C['borde']};
                    border-radius: 4px; padding: 4px 8px; min-height: 22px; }}
                QComboBox:focus, QDoubleSpinBox:focus {{ border: 2px solid {C['acento']}; }}
                QComboBox QAbstractItemView {{ background: {C['tarjeta']}; selection-background-color: {C['acento']};
                    selection-color: {C['sobre_acento']}; }}
                QSlider::groove:horizontal {{ height: 4px; background: {C['borde']}; border-radius: 2px; }}
                QSlider::sub-page:horizontal {{ background: {C['acento']}; border-radius: 2px; }}
                QSlider::handle:horizontal {{ background: {C['acento']}; width: 18px; height: 18px; margin: -7px 0;
                    border-radius: 9px; border: 2px solid {C['tarjeta']}; }}
                QSlider:focus {{ outline: none; }}
                QSlider::handle:horizontal:focus {{ border: 2px solid {C['texto']}; }}
                QPushButton {{ background: {C['tarjeta']}; border: 1px solid {C['borde']}; border-radius: 4px;
                    padding: 6px 14px; min-height: 22px; }}
                QPushButton:hover {{ border-color: {C['suave']}; }}
                QPushButton:focus {{ border: 2px solid {C['acento']}; }}
                QPushButton#principal {{ background: {C['acento']}; color: {C['sobre_acento']}; border: none; }}
                QRadioButton {{ spacing: 8px; min-height: 24px; }}
            ''')

            raiz = QVBoxLayout(self)
            raiz.setContentsMargins(18, 16, 18, 16)
            raiz.setSpacing(12)
            titulo = QLabel('Página')
            titulo.setObjectName('titulo')
            raiz.addWidget(titulo)
            self.vista = Vista()
            raiz.addWidget(self.vista, 1)
            self.medidas = QLabel()
            self.medidas.setObjectName('nota')
            self.medidas.setAlignment(Qt.AlignmentFlag.AlignCenter)
            raiz.addWidget(self.medidas)

            rejilla = QGridLayout()
            rejilla.setHorizontalSpacing(10)
            rejilla.setVerticalSpacing(10)
            rejilla.addWidget(QLabel('Formato'), 0, 0)
            self.formato = QComboBox()
            self.formato.addItems([f[0] for f in FORMATOS] + ['Personalizado'])
            self.formato.setAccessibleName('Formato de la página')
            rejilla.addWidget(self.formato, 0, 1, 1, 2)
            self.controles = {}
            for fila, (clave, nombre) in enumerate((('ancho', 'Ancho'), ('alto', 'Alto'), ('margen', 'Márgenes')), 1):
                lo, hi = LIMITES_CM[clave]
                etiqueta = QLabel(nombre)
                deslizador = QSlider(Qt.Orientation.Horizontal)
                deslizador.setRange(int(lo * 10), int(hi * 10))
                deslizador.setSingleStep(1)
                deslizador.setPageStep(10)
                deslizador.setAccessibleName(nombre)
                caja = QDoubleSpinBox()
                caja.setRange(lo, hi)
                caja.setDecimals(1)
                caja.setSingleStep(0.1)
                caja.setSuffix(' cm')
                caja.setLocale(QLocale(QLocale.Language.Spanish, QLocale.Country.Spain))
                caja.setAccessibleName(nombre + ' en centímetros')
                caja.setFixedWidth(92)
                etiqueta.setBuddy(caja)
                deslizador.valueChanged.connect(lambda v, c=caja: c.setValue(v / 10))
                caja.valueChanged.connect(lambda v, d=deslizador: d.setValue(round(v * 10)))
                caja.valueChanged.connect(self.cambio)
                rejilla.addWidget(etiqueta, fila, 0)
                rejilla.addWidget(deslizador, fila, 1)
                rejilla.addWidget(caja, fila, 2)
                self.controles[clave] = caja
            raiz.addLayout(rejilla)

            self.todos = QRadioButton('Todos los libros')
            self.solo = QRadioButton('Solo este libro')
            grupo = QButtonGroup(self)
            grupo.addButton(self.todos)
            grupo.addButton(self.solo)
            (self.solo if actual['propio'] else self.todos).setChecked(True)
            self.todos.toggled.connect(self.cambio)
            fila = QHBoxLayout()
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

            self.reloj = QTimer(self)
            self.reloj.setSingleShot(True)
            self.reloj.setInterval(450)
            self.reloj.timeout.connect(self.aplicar)
            self.formato.currentIndexChanged.connect(self.elegir_formato)
            self.mostrar(actual)
            self.cargando = False
            self.resize(380, 600)
            self.colocar()

        def colocar(self):
            r = wintypes.RECT()
            if hwnd and _user32().GetWindowRect(hwnd, ctypes.byref(r)):
                k = self.devicePixelRatioF() or 1
                self.move(int(r.right / k) - self.width() - 40, int(r.top / k) + 110)

        def mostrar(self, v):
            self.cargando = True
            for clave in ('ancho', 'alto', 'margen'):
                self.controles[clave].setValue(round(cm(v[clave]), 1))
            self.cargando = False
            self.repintar()

        def valores(self):
            return {k: pt(self.controles[k].value()) for k in ('ancho', 'alto', 'margen')}

        def repintar(self):
            v = self.valores()
            self.vista.poner(v['ancho'], v['alto'], v['margen'])
            a, h, m = (self.controles[k].value() for k in ('ancho', 'alto', 'margen'))
            self.medidas.setText(f'{a:.1f} × {h:.1f} cm · márgenes de {m:.1f} cm'.replace('.', ','))
            indice = next((i for i, f in enumerate(FORMATOS) if abs(f[1] - a) < 0.05 and abs(f[2] - h) < 0.05),
                          len(FORMATOS))
            self.formato.blockSignals(True)
            self.formato.setCurrentIndex(indice)
            self.formato.blockSignals(False)
            libro = self.archivo or ''
            if not libro:
                self.nota.setText('No hay un libro abierto: los cambios valdrán para los libros que abras.')
            elif self.homonimos:
                self.nota.setText(f'Hay dos libros llamados «{libro}» en el historial: los cambios valdrán '
                                  'para todos salvo los que tengan página propia.')
            elif not libro.lower().endswith(LIBROS):
                self.nota.setText('Este documento tiene páginas fijas (PDF u otro): solo cambian los libros '
                                  'EPUB, MOBI, FB2 y parecidos.')
            else:
                self.nota.setText(f'Abierto: {libro}')
            self.solo.setEnabled(bool(libro) and not self.homonimos)

        def elegir_formato(self, i):
            if i < len(FORMATOS):
                _, a, h = FORMATOS[i]
                self.cargando = True
                self.controles['ancho'].setValue(a)
                self.controles['alto'].setValue(h)
                self.cargando = False
                self.cambio()

        def cambio(self, *_):
            if self.cargando:
                return
            self.repintar()
            self.reloj.start()

        def aplicar(self):
            v = self.valores()
            try:
                def transformar(t):
                    return escribir_pagina(t, v['ancho'], v['alto'], v['margen'], self.archivo,
                                           solo_libro=self.solo.isChecked() and bool(self.archivo))

                tema_sumatra.modificar_ajustes(ruta_ajustes, transformar)
            except (OSError, KeyError) as e:
                self.nota.setText(f'No pude guardar el cambio: {e}')
                return
            if hwnd:  # que Sumatra relea su configuración antes de recargar
                QTimer.singleShot(250, lambda: recargar(hwnd))
            self.deshacer.setEnabled(True)

        def volver(self):
            self.reloj.stop()
            try:
                def transformar(t):
                    return restaurar_bloques(t, self.copia, self.archivo)

                t, _escribio = tema_sumatra.modificar_ajustes(ruta_ajustes, transformar)
            except (OSError, KeyError) as e:
                self.nota.setText(f'No pude deshacer: {e}')
                return
            if hwnd:
                QTimer.singleShot(250, lambda: recargar(hwnd))
            # Con homónimos no se sabe qué libro propio mostrar: vale lo general (sin KeyError).
            # Aplicar/deshacer solo toca los bloques EBookUI, no el historial: los homónimos
            # siguen siéndolo, así que el estado no se recalcula.
            actual = leer_pagina(t, None if self.homonimos else self.archivo)
            self.cargando = True
            (self.solo if actual['propio'] else self.todos).setChecked(True)
            self.cargando = False
            self.mostrar(actual)
            self.deshacer.setEnabled(False)

        def closeEvent(self, ev):
            if self.reloj.isActive():  # un cambio a medio esperar se aplica antes de cerrar
                self.reloj.stop()
                self.aplicar()
            super().closeEvent(ev)
            # Una ventana de herramientas no cuenta como «última ventana»: sin esto el proceso seguiría vivo.
            QApplication.instance().quit()

    return Panel()


def main():
    u = _user32()
    ya = u.FindWindowW(None, TITULO)
    if ya:  # un solo panel: el segundo clic en «Página» trae el que ya está abierto
        u.ShowWindow(ya, 9)
        u.SetForegroundWindow(ya)
        return 0
    from qt.core import QApplication, QMessageBox, QTimer
    app = QApplication(sys.argv)
    ventanas = ventanas_sumatra()
    if not ventanas:
        QMessageBox.information(None, 'Página', 'Abre un libro en Sumatra y vuelve a pulsar «Página».')
        return 1
    panel = construir(ventanas[0], ajustes_de_ventana(ventanas[0]))
    panel.show()
    panel.raise_()
    panel.activateWindow()
    captura = os.environ.get('PAGINA_CAPTURA')  # para revisar el panel sin mirarlo: se dibuja en un PNG y se cierra
    if captura:
        QTimer.singleShot(800, lambda: (panel.grab().save(captura), panel.close()))
    return app.exec()


if __name__ == '__main__':
    sys.exit(main())
