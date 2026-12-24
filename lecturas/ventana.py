"""Ventana «Lecturas recientes» (Material 3): portada, autor, progreso y fechas; abre el libro en Sumatra.

Colores por roles a partir del acento de Windows (tokens.py), esquema claro u oscuro según Windows,
contraste WCAG 2.2 AA, foco visible, objetivos de 24 px o más y movimiento que respeta el ajuste del sistema.
"""
import ctypes, os, subprocess, sys, time
from datetime import datetime

T0 = time.perf_counter()
AQUI = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [AQUI, os.path.dirname(AQUI)]
import indice
import tokens as tk
from qt.core import (QAbstractItemView, QAction, QApplication, QColor, QEasingCurve, QFileIconProvider, QFileInfo,
                     QFileSystemWatcher, QFont,
                     QFontMetrics, QGraphicsOpacityEffect, QGuiApplication, QHBoxLayout, QIcon, QKeySequence, QLabel,
                     QLineEdit, QListView, QMenu, QPainter, QPainterPath, QPen, QPixmap, QPropertyAnimation, QPushButton,
                     QRect, QRectF, QSettings, QShortcut, QSize, QSortFilterProxyModel, QStandardItem, QStandardItemModel,
                     QStyle, QStyledItemDelegate, Qt, QThread, QTimer, QVariantAnimation, QVBoxLayout, QWidget, pyqtSignal)

ROL = Qt.ItemDataRole.UserRole + 1
CLAVE_BUSQUEDA = ROL + 1  # título+autores sin tildes, calculado una vez al mostrar cada fila
MESES = ('ene', 'feb', 'mar', 'abr', 'may', 'jun', 'jul', 'ago', 'sep', 'oct', 'nov', 'dic')
# Espera acotada del mutex de lecturas desde la interfaz: si el indexador (que lo
# tiene durante toda la pasada, lecturas de Poppler incluidas, minutos en libros
# enormes) no lo suelta en este plazo, la mutación se encola y la aplica el
# trabajador al terminar su pasada, que sí espera INFINITE sin congelar la UI.
ESPERA_BLOQUEO_UI_MS = 150


def movimiento_reducido():
    activo = ctypes.c_bool(True)
    ctypes.windll.user32.SystemParametersInfoW(0x1042, 0, ctypes.byref(activo), 0)  # SPI_GETCLIENTAREAANIMATION
    return not activo.value


class Tema:
    """Tokens de Material 3 del esquema activo. El color sale del acento de Windows en cada arranque."""

    def __init__(self):
        self.tokens = tk.generar(tk.acento_de_windows())
        self._fuentes, self._metricas = {}, {}
        self.usar(self.esquema_de_windows())

    @staticmethod
    def esquema_de_windows():
        forzado = os.environ.get('LECTURAS_ESQUEMA')
        if forzado in ('claro', 'oscuro'):
            return forzado
        try:
            oscuro = QGuiApplication.styleHints().colorScheme() == Qt.ColorScheme.Dark
        except AttributeError:
            oscuro = False
        return 'oscuro' if oscuro else 'claro'

    def usar(self, esquema):
        self.esquema = esquema
        self.c = {k: QColor(v) for k, v in self.tokens[esquema].items()}
        self._fuentes, self._metricas = {}, {}  # al cambiar de esquema, las fuentes cacheadas ya no valen

    def __getitem__(self, rol):
        return self.c[rol]

    def fuente(self, rol):
        if rol not in self._fuentes:
            px, _, peso = self.tokens['tipo'][rol]
            f = QFont()
            f.setFamilies([self.tokens['tipo']['familia'], 'Segoe UI Variable Text', 'Segoe UI'])  # Inter no viene con Windows
            f.setPixelSize(px)
            f.setWeight(QFont.Weight(peso))
            f.setHintingPreference(QFont.HintingPreference.PreferVerticalHinting)
            self._fuentes[rol] = f
        return self._fuentes[rol]

    def metricas(self, rol):
        if rol not in self._metricas:
            self._metricas[rol] = QFontMetrics(self.fuente(rol))
        return self._metricas[rol]

    def alfa(self, rol, a):
        c = QColor(self.c[rol])
        c.setAlphaF(a)
        return c


def dia(iso):
    d = datetime.fromisoformat(iso).astimezone()
    hoy = datetime.now().astimezone().date()
    if d.date() == hoy:
        return 'hoy'
    if (hoy - d.date()).days == 1:
        return 'ayer'
    return f'{d.day} {MESES[d.month - 1]} {d.year}'


def rango(rec):
    a, b = dia(rec.get('inicio') or rec['ultima']), dia(rec.get('fin') or rec['ultima'])
    return a if a == b else f'{a} – {b}'


def porcentaje(p):
    if p is None:
        return ''
    return '<1 %' if 0 < p < 0.01 else f'{round(p * 100)} %'


def resumen(rec):
    """Lo que anuncia un lector de pantalla para cada libro."""
    partes = [rec.get('titulo') or '', ', '.join(rec.get('autores') or [])]
    if rec.get('falta'):
        partes.append('el archivo ya no está')
    else:
        if rec.get('progreso') is not None:
            partes.append(f'{porcentaje(rec["progreso"])} leído')
        partes.append(f'última lectura {dia(rec["ultima"])}')
    return '. '.join(p for p in partes if p)


def clave_busqueda(rec):
    """Clave normalizada (sin tildes) de título y autores con la que filtra Filtro, una vez por fila."""
    return indice.sin_tildes(f"{rec.get('titulo', '')} {' '.join(rec.get('autores') or [])}")


def camino_redondeado(r, arriba, abajo):
    """Rectángulo con radios distintos arriba y abajo (lista segmentada de Material 3 Expressive)."""
    p = QPainterPath()
    p.moveTo(r.left() + arriba, r.top())
    p.lineTo(r.right() - arriba, r.top())
    p.arcTo(r.right() - 2 * arriba, r.top(), 2 * arriba, 2 * arriba, 90, -90)
    p.lineTo(r.right(), r.bottom() - abajo)
    p.arcTo(r.right() - 2 * abajo, r.bottom() - 2 * abajo, 2 * abajo, 2 * abajo, 0, -90)
    p.lineTo(r.left() + abajo, r.bottom())
    p.arcTo(r.left(), r.bottom() - 2 * abajo, 2 * abajo, 2 * abajo, 270, -90)
    p.lineTo(r.left(), r.top() + arriba)
    p.arcTo(r.left(), r.top(), 2 * arriba, 2 * arriba, 180, -90)
    p.closeSubpath()
    return p


def icono_lupa(color, tam=20):
    pm = QPixmap(tam * 2, tam * 2)
    pm.fill(Qt.GlobalColor.transparent)
    p = QPainter(pm)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setPen(QPen(color, 4, Qt.PenStyle.SolidLine, Qt.PenCapStyle.RoundCap))
    p.drawEllipse(QRectF(6, 6, 20, 20))
    p.drawLine(23, 23, 33, 33)
    p.end()
    pm.setDevicePixelRatio(2)
    return QIcon(pm)


class Fila(QStyledItemDelegate):
    ALTO = 140  # 136 de la tarjeta + 4 de separación entre segmentos

    def __init__(self, ventana):
        super().__init__(ventana.lista)
        self.v = ventana
        self.portadas = {}
        self.escaladas = {}

    def sizeHint(self, opt, idx):
        return QSize(opt.rect.width(), self.ALTO)

    def portada(self, rec):
        ruta = rec.get('portada')
        if ruta not in self.portadas:
            pm = QPixmap(os.path.join(indice.DATOS_DIR, ruta)) if ruta else QPixmap()
            self.portadas[ruta] = None if pm.isNull() else pm
        return self.portadas[ruta]

    def portada_escalada(self, rec):
        """El QPixmap ya escalado para pintar (72x108 a doble densidad), calculado una vez por portada."""
        ruta = rec.get('portada')
        if ruta not in self.escaladas:
            pm = self.portada(rec)
            self.escaladas[ruta] = None if pm is None else pm.scaled(
                QSize(72, 108) * 2, Qt.AspectRatioMode.KeepAspectRatioByExpanding,
                Qt.TransformationMode.SmoothTransformation)
        return self.escaladas[ruta]

    def invalidar(self):
        self.portadas.clear()
        self.escaladas.clear()

    def paint(self, p, opt, idx):
        t, rec = self.v.tema, idx.data(ROL)
        fila, total = idx.row(), idx.model().rowCount()
        r = QRectF(opt.rect).adjusted(24, 2, -24, -2)
        forma = camino_redondeado(r, 24 if fila == 0 else 6, 24 if fila == total - 1 else 6)
        elegida = bool(opt.state & QStyle.StateFlag.State_Selected)
        encima = bool(opt.state & QStyle.StateFlag.State_MouseOver)
        p.save()
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        p.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
        p.fillPath(forma, t['secondaryContainer'] if elegida else t['surfaceContainerLow'])
        if encima:
            p.fillPath(forma, t.alfa('onSurface', 0.08))  # capa de estado: hover
        if elegida and self.v.foco_visible and self.v.lista.hasFocus():
            p.setPen(QPen(t['primary'], 3))
            p.drawPath(camino_redondeado(r.adjusted(1.5, 1.5, -1.5, -1.5), 22 if fila == 0 else 5, 22 if fila == total - 1 else 5))
        if rec.get('falta'):
            p.setOpacity(0.38)

        # Portada: 72 x 108 (2:3), esquinas de 8 px y un filo para las tapas claras
        caja = QRectF(r.left() + 16, r.top() + (r.height() - 108) / 2, 72, 108)
        borde = QPainterPath()
        borde.addRoundedRect(caja, 8, 8)
        escalada = self.portada_escalada(rec)
        if escalada:
            p.setClipPath(borde)
            p.drawPixmap(caja.toRect(), escalada, QRect((escalada.width() - 144) // 2, 0, 144, 216))
            p.setClipping(False)
        else:
            p.fillPath(borde, t['primaryContainer'])
            p.setPen(t['onPrimaryContainer'])
            p.setFont(t.fuente('headlineMedium'))
            p.drawText(caja, Qt.AlignmentFlag.AlignCenter, (rec.get('titulo') or '?')[:1].upper())
        p.setPen(QPen(t['outlineVariant'], 1))
        p.setBrush(Qt.BrushStyle.NoBrush)
        p.drawPath(borde)

        x = caja.right() + 20
        ancho = r.right() - 16 - x
        texto = t['onSecondaryContainer'] if elegida else t['onSurface']
        apoyo = t['onSurfaceVariant']

        def linea(rol, color, y, s, elision=Qt.TextElideMode.ElideRight, w=ancho, xx=x, alinear=Qt.AlignmentFlag.AlignLeft):
            f = t.fuente(rol)
            p.setFont(f)
            p.setPen(color)
            p.drawText(QRectF(xx, y, w, t.tokens['tipo'][rol][1]), alinear | Qt.AlignmentFlag.AlignVCenter,
                       t.metricas(rol).elidedText(s, elision, int(w)))

        linea('titleLarge', texto, r.top() + 14, rec.get('titulo') or '')
        linea('bodyLarge', apoyo, r.top() + 44, ', '.join(rec.get('autores') or []))

        # Indicador lineal de Material 3: activo, separación de 4 px, pista y punto final
        progreso = rec.get('progreso')
        if progreso is not None and not rec.get('falta'):
            bx, by, bw = x, r.top() + 84, ancho - 64
            activo = bw * min(1.0, max(0.0, progreso))
            pista = t['outlineVariant'] if elegida else t['secondaryContainer']
            p.setPen(Qt.PenStyle.NoPen)
            if activo >= 4:
                p.setBrush(t['primary'])
                p.drawRoundedRect(QRectF(bx, by, activo, 4), 2, 2)
            if progreso < 1:
                inicio = bx + (activo + 4 if activo >= 4 else 0)
                p.setBrush(pista)
                p.drawRoundedRect(QRectF(inicio, by, bx + bw - inicio, 4), 2, 2)
                p.setBrush(t['primary'])
                p.drawEllipse(QRectF(bx + bw - 4, by, 4, 4))
            linea('labelLarge', apoyo, by - 8, porcentaje(progreso), w=56, xx=r.right() - 16 - 56,
                  alinear=Qt.AlignmentFlag.AlignRight)
        if rec.get('falta'):
            p.setOpacity(1.0)
            linea('bodyMedium', t['error'], r.top() + 98, f'El archivo ya no está en {os.path.dirname(rec["ruta"])}',
                  Qt.TextElideMode.ElideMiddle)
        else:
            fechas = rango(rec)
            linea('bodyMedium', apoyo, r.top() + 98, fechas)
            if 'sumatra' in rec.get('fuentes', []) and rec.get('pagina') and rec.get('paginas'):
                de = rec['paginas'] if rec.get('paginas_exactas') else f'unas {rec["paginas"]}'
                dx = t.metricas('bodyMedium').horizontalAdvance(fechas) + 24
                linea('bodyMedium', apoyo, r.top() + 98, f'Página {rec["pagina"]} de {de}', w=ancho - dx, xx=x + dx)
        p.restore()


class Filtro(QSortFilterProxyModel):
    def __init__(self):
        super().__init__()
        self.texto = ''

    def buscar(self, texto):
        self.texto = indice.sin_tildes(texto.strip())
        self.invalidateFilter()

    def filterAcceptsRow(self, fila, padre):
        item = self.sourceModel().item(fila)
        clave = item.data(CLAVE_BUSQUEDA)
        if clave is None:  # fila que no pasó por mostrar(): se calcula como antes, solo para ella
            clave = clave_busqueda(item.data(ROL))
        return not self.texto or self.texto in clave


class Carga(QWidget):
    """Indicador lineal indeterminado (estado de carga). Con movimiento reducido queda fijo."""

    def __init__(self, ventana):
        super().__init__(ventana)
        self.v, self.fase = ventana, 0.0
        self.setFixedHeight(4)
        self.anim = QVariantAnimation(self, startValue=0.0, endValue=1.0, duration=1400, loopCount=-1)
        self.anim.valueChanged.connect(self._mover)
        self.hide()

    def _mover(self, valor):
        self.fase = valor
        self.update()

    def correr(self, si):
        self.setVisible(si)
        if si and not self.v.reducido:
            self.anim.start()
        else:
            self.anim.stop()

    def paintEvent(self, ev):
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        w, t = self.width(), self.v.tema
        p.fillRect(self.rect(), t['secondaryContainer'])
        largo = w * 0.3
        x = (w + largo) * self.fase - largo if not self.v.reducido else 0
        p.setBrush(t['primary'])
        p.setPen(Qt.PenStyle.NoPen)
        p.drawRoundedRect(QRectF(x, 0, largo, 4), 2, 2)


class Aviso(QWidget):
    """Snackbar de Material 3: superficie inversa, texto y una acción opcional."""
    accion = pyqtSignal()

    def __init__(self, ventana):
        super().__init__(ventana)
        self.v = ventana
        fila = QHBoxLayout(self)
        fila.setContentsMargins(16, 6, 8, 6)
        fila.setSpacing(8)
        self.texto = QLabel(wordWrap=True)
        self.boton = QPushButton()
        self.boton.setCursor(Qt.CursorShape.PointingHandCursor)
        self.boton.clicked.connect(self._accion)
        fila.addWidget(self.texto, 1)
        fila.addWidget(self.boton)
        self.efecto = QGraphicsOpacityEffect(self, opacity=0.0)
        self.setGraphicsEffect(self.efecto)
        self.fundido = QPropertyAnimation(self.efecto, b'opacity', self, duration=250,
                                          easingCurve=QEasingCurve(QEasingCurve.Type.OutCubic))
        self.reloj = QTimer(self, singleShot=True, timeout=self.ocultar)
        self.hide()

    def estilo(self):
        t = self.v.tema
        self.texto.setFont(t.fuente('bodyMedium'))
        self.boton.setFont(t.fuente('labelLarge'))
        self.texto.setStyleSheet(f"color: {t['inverseOnSurface'].name()};")
        self.boton.setStyleSheet(f"QPushButton {{ color: {t['inversePrimary'].name()}; background: transparent; border: none;"
                                 f" padding: 10px 12px; min-height: 24px; border-radius: 20px; }}"
                                 f" QPushButton:hover {{ background: {t.alfa('inversePrimary', 0.12).name(QColor.NameFormat.HexArgb)}; }}"
                                 f" QPushButton:focus {{ outline: none; border: 2px solid {t['inversePrimary'].name()}; }}")

    def mostrar(self, texto, accion=None):
        self.estilo()
        self.texto.setText(texto)
        self.boton.setVisible(bool(accion))
        self.boton.setText(accion or '')
        ancho = min(560, self.v.width() - 48)
        self.setFixedWidth(ancho)
        self.setFixedHeight(max(48, self.layout().heightForWidth(ancho)))
        self.move(24, self.v.height() - self.height() - 24)
        self.show()
        self.raise_()
        self._fundir(1.0)
        self.reloj.start(6000)

    def ocultar(self):
        self._fundir(0.0, al_final=self.hide)

    def _fundir(self, hasta, al_final=None):
        self.fundido.stop()
        try:
            self.fundido.finished.disconnect()
        except TypeError:
            pass
        if self.v.reducido:
            self.efecto.setOpacity(hasta)
            if al_final:
                al_final()
            return
        self.fundido.setStartValue(self.efecto.opacity())
        self.fundido.setEndValue(hasta)
        if al_final:
            self.fundido.finished.connect(al_final)
        self.fundido.start()

    def _accion(self):
        self.accion.emit()
        self.ocultar()

    def paintEvent(self, ev):
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(self.v.tema['inverseSurface'])
        p.drawRoundedRect(QRectF(self.rect()), 8, 8)


class Vacio(QWidget):
    """Estado vacío y «sin resultados»: explican qué pasa y ofrecen la acción que lo resuelve."""

    def __init__(self, ventana):
        super().__init__(ventana)
        self.v = ventana
        caja = QVBoxLayout(self)
        caja.addStretch(1)
        self.titulo = QLabel(alignment=Qt.AlignmentFlag.AlignCenter)
        self.cuerpo = QLabel(alignment=Qt.AlignmentFlag.AlignCenter, wordWrap=True)
        self.boton = QPushButton('Borrar la búsqueda')
        self.boton.setCursor(Qt.CursorShape.PointingHandCursor)
        self.boton.setFocusPolicy(Qt.FocusPolicy.TabFocus)  # el anillo de foco solo aparece al llegar con el teclado
        self.boton.clicked.connect(lambda: self.v.busqueda.clear())
        caja.addSpacing(88)  # lugar para la ilustración
        caja.addWidget(self.titulo)
        caja.addSpacing(8)
        caja.addWidget(self.cuerpo)
        caja.addSpacing(16)
        caja.addWidget(self.boton, 0, Qt.AlignmentFlag.AlignHCenter)
        caja.addStretch(2)

    def mostrar(self, consulta):
        t = self.v.tema
        self.titulo.setFont(t.fuente('headlineSmall'))
        self.cuerpo.setFont(t.fuente('bodyLarge'))
        self.boton.setFont(t.fuente('labelLarge'))
        self.titulo.setStyleSheet(f"color: {t['onSurface'].name()};")
        self.cuerpo.setStyleSheet(f"color: {t['onSurfaceVariant'].name()};")
        self.boton.setStyleSheet(f"QPushButton {{ color: {t['primary'].name()}; background: transparent; border: none;"
                                 f" padding: 10px 16px; min-height: 24px; border-radius: 20px; }}"
                                 f" QPushButton:hover {{ background: {t.alfa('primary', 0.08).name(QColor.NameFormat.HexArgb)}; }}"
                                 f" QPushButton:focus {{ border: 2px solid {t['primary'].name()}; }}")
        if consulta:
            self.titulo.setText('Sin resultados')
            self.cuerpo.setText(f'Ningún título ni autor coincide con «{consulta}».')
        else:
            self.titulo.setText('Aún no hay lecturas')
            self.cuerpo.setText('Cuando abras un libro en Sumatra, aparecerá aquí.')
        self.boton.setVisible(bool(consulta))

    def paintEvent(self, ev):  # ilustración: un libro abierto en los colores del tema
        t = self.v.tema
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        cx, cy = self.width() / 2, self.titulo.geometry().top() - 56
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(t['primaryContainer'])
        p.drawEllipse(QRectF(cx - 40, cy - 40, 80, 80))
        p.setPen(QPen(t['onPrimaryContainer'], 3, Qt.PenStyle.SolidLine, Qt.PenCapStyle.RoundCap, Qt.PenJoinStyle.RoundJoin))
        hoja = QPainterPath()
        hoja.moveTo(cx, cy - 10)
        hoja.cubicTo(cx - 8, cy - 15, cx - 20, cy - 15, cx - 22, cy - 13)
        hoja.lineTo(cx - 22, cy + 14)
        hoja.cubicTo(cx - 20, cy + 12, cx - 8, cy + 12, cx, cy + 17)
        hoja.cubicTo(cx + 8, cy + 12, cx + 20, cy + 12, cx + 22, cy + 14)
        hoja.lineTo(cx + 22, cy - 13)
        hoja.cubicTo(cx + 20, cy - 15, cx + 8, cy - 15, cx, cy - 10)
        hoja.lineTo(cx, cy + 17)
        p.setBrush(Qt.BrushStyle.NoBrush)
        p.drawPath(hoja)


class Indexador(QThread):
    listo = pyqtSignal(object)
    fallo = pyqtSignal(str)

    def cancelar(self):
        self.requestInterruption()

    def run(self):
        try:
            datos = indice.actualizar(cancelar=self.isInterruptionRequested)
        except indice.ActualizacionCancelada:
            return  # cierre en curso: ni foto a medias ni aviso; finished hará salir a la aplicación
        except Exception as e:  # el índice anterior sigue sirviendo
            if not self.isInterruptionRequested():
                self.fallo.emit(str(e))
            return
        if not self.isInterruptionRequested():
            self.listo.emit(datos)


class Ventana(QWidget):
    def __init__(self):
        super().__init__()
        self.tema = Tema()
        self.reducido = movimiento_reducido()
        self.foco_visible = False
        self.datos = indice.cargar()
        self.quitados = []
        self.mutaciones_pendientes = []  # quitar/deshacer pedidos durante la indexación, en orden
        self._cerrando = False
        self.setWindowTitle('Lecturas recientes')
        propio = os.path.join(os.path.dirname(AQUI), 'iconos', 'lecturas-recientes.ico')  # lo hace tema_sumatra.py
        self.setWindowIcon(QIcon(propio) if os.path.isfile(propio) else QFileIconProvider().icon(QFileInfo(indice.SUMATRA_EXE)))
        self.setMinimumSize(640, 480)
        self.setObjectName('raiz')

        cabecera = QWidget(objectName='cabecera')
        fila = QHBoxLayout(cabecera)
        fila.setContentsMargins(24, 24, 24, 16)
        fila.setSpacing(24)
        self.titulo = QLabel('Lecturas recientes')
        self.busqueda = QLineEdit(placeholderText='Buscar por título o autor')
        self.busqueda.setAccessibleName('Buscar por título o autor')
        self.busqueda.setMinimumWidth(320)
        self.busqueda.setMaximumWidth(440)
        self.busqueda.setFixedHeight(56)
        self.lupa = QAction(self.busqueda)
        self.busqueda.addAction(self.lupa, QLineEdit.ActionPosition.LeadingPosition)
        self.busqueda.returnPressed.connect(lambda: self.abrir(self.lista.currentIndex()))
        fila.addWidget(self.titulo)
        fila.addStretch(1)
        fila.addWidget(self.busqueda, 1)

        self.carga = Carga(self)
        self.modelo = QStandardItemModel()
        self.filtro = Filtro()
        self.filtro.setSourceModel(self.modelo)
        self.lista = QListView()
        self.lista.setAccessibleName('Lecturas recientes')
        self.lista.setModel(self.filtro)
        self.lista.setItemDelegate(Fila(self))
        self.lista.setMouseTracking(True)
        self.lista.setUniformItemSizes(True)
        self.lista.setSpacing(0)
        self.lista.setVerticalScrollMode(QAbstractItemView.ScrollMode.ScrollPerPixel)
        self.lista.verticalScrollBar().setSingleStep(28)
        self.lista.setSelectionMode(QAbstractItemView.SelectionMode.SingleSelection)
        self.lista.setContextMenuPolicy(Qt.ContextMenuPolicy.CustomContextMenu)
        self.lista.setCursor(Qt.CursorShape.PointingHandCursor)
        self.lista.clicked.connect(self.abrir)
        self.lista.customContextMenuRequested.connect(self.menu)
        self.lista.installEventFilter(self)
        self.lista.viewport().installEventFilter(self)
        self.vacio = Vacio(self)
        self.ultima_apertura = ('', 0.0)

        caja = QVBoxLayout(self)
        caja.setContentsMargins(0, 0, 0, 0)
        caja.setSpacing(0)
        caja.addWidget(cabecera)
        caja.addWidget(self.carga)
        caja.addSpacing(8)
        caja.addWidget(self.lista, 1)
        caja.addWidget(self.vacio, 1)
        caja.addSpacing(16)

        self.aviso = Aviso(self)
        self.aviso.accion.connect(self.deshacer)
        self.busqueda.textChanged.connect(self.buscar)
        # Cada acción del menú tiene su atajo; Supr y Ctrl+Z solo en la lista, para no quitárselos al buscador.
        en_lista = Qt.ShortcutContext.WidgetShortcut
        for tecla in ('Ctrl+Return', 'Ctrl+Enter'):
            QShortcut(QKeySequence(tecla), self, lambda: self.carpeta(self.actual()))
        QShortcut(QKeySequence(QKeySequence.StandardKey.Delete), self.lista, lambda: self.quitar(self.actual()), context=en_lista)
        QShortcut(QKeySequence(QKeySequence.StandardKey.Undo), self.lista, self.deshacer, context=en_lista)
        QShortcut(QKeySequence(QKeySequence.StandardKey.Refresh), self, self.reindexar)
        if os.environ.get('LECTURAS_VACIO'):  # modo de prueba: dibujar la lista sin lecturas
            self.datos = {'libros': {}}
        self.indexador = Indexador()
        self.indexador.listo.connect(self.al_indexar)
        self.indexador.fallo.connect(self._al_fallar_indexacion)
        self.indexador.finished.connect(self._al_terminar_indexador)
        # Sumatra guarda su historial al cerrar un libro: si cambia, la lista se actualiza sola.
        self.vigia = QFileSystemWatcher([p for p in (indice.SUMATRA_AJUSTES,) if os.path.exists(p)], self)
        self.vigia.fileChanged.connect(self.ajustes_cambiaron)
        self.pausa = QTimer(self, singleShot=True, interval=600, timeout=self.reindexar)
        try:
            QGuiApplication.styleHints().colorSchemeChanged.connect(self.cambio_de_esquema)
        except AttributeError:
            pass
        self.aplicar_tema()
        self.mostrar(self.datos)

    # ------------------------------------------------------------ apariencia
    def aplicar_tema(self):
        t = self.tema
        self.titulo.setFont(t.fuente('headlineMedium'))
        self.busqueda.setFont(t.fuente('bodyLarge'))
        self.lupa.setIcon(icono_lupa(t['onSurfaceVariant']))
        argb = QColor.NameFormat.HexArgb
        self.setStyleSheet(f'''
            QWidget#raiz, QWidget#cabecera {{ background: {t['surface'].name()}; }}
            QLabel {{ color: {t['onSurface'].name()}; background: transparent; }}
            QLineEdit {{ background: {t['surfaceContainerHigh'].name()}; color: {t['onSurface'].name()};
                         border: 2px solid transparent; border-radius: 28px; padding: 0 20px 0 8px;
                         selection-background-color: {t['primaryContainer'].name()}; selection-color: {t['onPrimaryContainer'].name()}; }}
            QLineEdit:hover {{ background: {t['hoverOnSurface'].name()}; }}
            QLineEdit:focus {{ border: 2px solid {t['primary'].name()}; }}
            QListView {{ background: {t['surface'].name()}; border: none; outline: none; }}
            QScrollBar:vertical {{ background: transparent; width: 12px; margin: 4px 2px; }}
            QScrollBar::handle:vertical {{ background: {t.alfa('onSurfaceVariant', 0.35).name(argb)}; border-radius: 4px; min-height: 48px; }}
            QScrollBar::handle:vertical:hover {{ background: {t.alfa('onSurfaceVariant', 0.6).name(argb)}; }}
            QScrollBar::add-line, QScrollBar::sub-line, QScrollBar::add-page, QScrollBar::sub-page {{ background: none; height: 0; }}
        ''')
        ctypes.windll.dwmapi.DwmSetWindowAttribute(ctypes.c_void_p(int(self.winId())), 20, ctypes.byref(ctypes.c_int(t.esquema == 'oscuro')), 4)
        if self.aviso.isVisible():
            self.aviso.estilo()
        self.vacio.mostrar(self.busqueda.text().strip())
        self.lista.viewport().update()

    def cambio_de_esquema(self, *_):
        self.tema.usar(self.tema.esquema_de_windows())
        self.aplicar_tema()

    # ------------------------------------------------------------ datos
    def mostrar(self, datos):
        elegido, anterior = self.lista.currentIndex().data(ROL), self.lista.currentIndex().row()
        self.datos = datos
        self.modelo.clear()
        for rec in indice.visibles(datos):
            item = QStandardItem(resumen(rec))
            item.setData(rec, ROL)
            item.setData(clave_busqueda(rec), CLAVE_BUSQUEDA)
            item.setEditable(False)
            self.modelo.appendRow(item)
        self.lista.itemDelegate().invalidar()
        # El mismo libro; si ya no está (lo quitaron), el que ocupó su lugar.
        fila = next((i for i in range(self.filtro.rowCount())
                     if elegido and self.filtro.index(i, 0).data(ROL)['ruta'] == elegido['ruta']),
                    min(max(anterior, 0), self.filtro.rowCount() - 1))
        if self.filtro.rowCount():
            self.lista.setCurrentIndex(self.filtro.index(fila, 0))
        self.actualizar_vacio()

    def al_indexar(self, datos):
        self.carga.correr(False)
        datos, elegir = self._aplicar_mutaciones(datos)
        self.mostrar(datos)
        if elegir:
            fila = next((i for i in range(self.filtro.rowCount())
                         if self.filtro.index(i, 0).data(ROL)['ruta'] in elegir), None)
            if fila is not None:
                self.lista.setCurrentIndex(self.filtro.index(fila, 0))
        self._reindexar_si_pendiente()
        if os.environ.get('LECTURAS_TIEMPOS'):
            print(f'índice listo: {(time.perf_counter() - T0) * 1000:.0f} ms desde el arranque', file=sys.stderr)

    def _al_fallar_indexacion(self, _error):
        self.carga.correr(False)
        self.aviso.mostrar('No pude actualizar la lista. Muestro la última guardada.')
        # Sin datos frescos no se aplica la cola a la foto vieja: se descarta antes de que un
        # quitar/deshacer posterior la guarde sobre datos rancios. Pero un deshacer en cola de un
        # quitar YA aplicado había vaciado quitados al encolarse: se reconstruye contra self.datos
        # (sus registros, aún ocultos) para que Ctrl+Z siga funcionando tras el fallo.
        descartadas, self.mutaciones_pendientes = self.mutaciones_pendientes, []
        restaurados = []
        for mutacion in descartadas:
            if mutacion['accion'] != 'deshacer':
                continue
            rutas, clave = mutacion.get('rutas') or [], mutacion.get('clave')
            restaurados = [r for r in self.datos.get('libros', {}).values()
                           if r.get('ruta') in rutas or (clave and self._clave_fila(r) == clave)]
        if restaurados:
            self.quitados = restaurados
        elif self.quitados and all('titulo' not in r for r in self.quitados):
            self.quitados = []  # marcadores de un quitar en cola: no son registros de self.datos
        self._reindexar_si_pendiente()

    def _al_terminar_indexador(self):
        if getattr(self, '_cerrando', False):
            self.carga.correr(False)
            app = QApplication.instance()
            if app is not None:
                app.quit()  # salir solo desde finished: el hilo ya no corre y nada queda destruido en marcha
            else:
                self.close()

    def ajustes_cambiaron(self, ruta):
        if ruta not in self.vigia.files() and os.path.exists(ruta):  # Sumatra reemplaza el archivo al guardar
            self.vigia.addPath(ruta)
        self.pausa.start()  # espera a que termine de escribirlo

    def reindexar(self):
        if getattr(self, '_cerrando', False):
            return
        if self.indexador.isRunning():
            # Sumatra guardó mientras se indexaba: se repite al terminar, o la lista quedaría con la foto vieja.
            self.pendiente = True
            return
        self.pendiente = False
        self.indexador.start()
        QTimer.singleShot(300, lambda: self.carga.correr(True) if self.indexador.isRunning() else None)

    def _reindexar_si_pendiente(self):
        if getattr(self, '_cerrando', False):
            return
        if getattr(self, 'pendiente', False):
            QTimer.singleShot(0, self.reindexar)

    def actualizar_vacio(self):
        hay = self.filtro.rowCount() > 0
        self.lista.setVisible(hay)
        self.vacio.setVisible(not hay)
        if not hay:
            self.vacio.mostrar(self.busqueda.text().strip())

    def buscar(self, texto):
        self.filtro.buscar(texto)
        if self.filtro.rowCount():
            self.lista.setCurrentIndex(self.filtro.index(0, 0))
        self.actualizar_vacio()

    # ------------------------------------------------------------ acciones
    def abrir(self, idx):
        rec = idx.data(ROL)
        if not rec:
            return
        if rec.get('falta'):
            self.aviso.mostrar(f'No encuentro «{rec["titulo"]}»: se movió o se borró.')
            return
        if self.ultima_apertura[0] == rec['ruta'] and time.monotonic() - self.ultima_apertura[1] < 1.5:
            return  # segundo clic de un doble clic
        self.ultima_apertura = (rec['ruta'], time.monotonic())
        # Un EPUB enorme cuelga Sumatra: Sumatra Libra pregunta antes (PDF hermano, calibre o abrir igual).
        # Su lanzador ya lo pregunta; preguntarlo también aquí sacaría el aviso dos veces.
        con_libra = indice.SUMATRA_EXE == indice.entorno.sumatra_libra()
        ruta = rec['ruta'] if con_libra else indice.entorno.revisar_libro(rec['ruta'])
        if not ruta:
            return
        if ruta != rec['ruta']:
            rec = {'ruta': ruta, 'fuentes': ['sumatra']}  # el PDF elegido no hereda la página de calibre
        pagina = None
        if 'sumatra' not in rec.get('fuentes', []) and rec.get('progreso') and rec.get('paginas'):
            pagina = max(1, round(rec['progreso'] * rec['paginas']))  # cerca de donde quedó en calibre
        try:
            subprocess.Popen(indice.entorno.orden_de_abrir(indice.SUMATRA_EXE, ruta, pagina))
        except OSError:
            self.aviso.mostrar('No encuentro SumatraPDF. Vuelve a ejecutar tema_sumatra.py para repararlo.')

    def actual(self):
        return self.lista.currentIndex().data(ROL)

    def menu(self, punto=None):
        """Clic derecho sobre una fila, o la tecla de menú (o Mayús+F10) sobre la fila actual."""
        idx = self.lista.indexAt(punto) if punto is not None else self.lista.currentIndex()
        rec = idx.data(ROL)
        if not rec:
            return
        self.lista.setCurrentIndex(idx)
        punto = punto if punto is not None else self.lista.visualRect(idx).center()
        m = QMenu()  # sin padre ni hoja de estilo: el menú nativo de Windows
        abrir = m.addAction('&Abrir en Sumatra\tEntrar')
        carpeta = m.addAction('&Mostrar en la carpeta\tCtrl+Entrar')
        m.addSeparator()
        quitar = m.addAction('&Quitar de la lista\tSupr')
        abrir.setEnabled(not rec.get('falta'))
        carpeta.setEnabled(not rec.get('falta'))
        elegida = m.exec(self.lista.viewport().mapToGlobal(punto))
        if elegida == abrir:
            self.abrir(idx)
        elif elegida == carpeta:
            self.carpeta(rec)
        elif elegida == quitar:
            self.quitar(rec)

    def carpeta(self, rec):
        if rec and not rec.get('falta'):
            try:
                subprocess.Popen(['explorer', '/select,', rec['ruta']])
            except OSError:
                self.aviso.mostrar('No pude abrir el Explorador de Windows.')

    @staticmethod
    def _clave_fila(r):
        # La misma clave que agrupa las filas en indice.visibles (título + primer autor): dos libros homónimos
        # de autores distintos ya no desaparecen juntos.
        return indice.sin_tildes(r.get('titulo')), indice.sin_tildes((r.get('autores') or [''])[0])

    def _guardar_en(self, datos):
        try:
            indice.guardar(datos)
            return True
        except OSError:
            self.aviso.mostrar('No pude guardar el cambio en lecturas.json (¿carpeta de solo lectura?).')
            return False

    def _encolar_quitar(self, rutas, clave, titulo):
        # Con el indexador en marcha (o al vencer la espera acotada del mutex),
        # self.datos es una foto vieja: guardar eso pisaría la posición fresca.
        # Se encola la mutación (por rutas y clave de fila) y al_indexar la
        # aplica a los datos frescos antes de mostrar y guardar.
        # La fila sigue visible hasta aplicar la cola: un segundo quitar del mismo
        # libro no debe encolar un duplicado (si luego se deshace, sobraría un
        # quitar por aplicar).
        if not any(m['accion'] == 'quitar' and
                   (m.get('clave') == clave or set(m.get('rutas') or []) == set(rutas))
                   for m in self.mutaciones_pendientes):
            self.mutaciones_pendientes.append({'accion': 'quitar', 'rutas': rutas, 'clave': clave})
        self.quitados = [{'ruta': ruta} for ruta in rutas]  # marcadores para deshacer en cola
        self.aviso.mostrar(f'Quitaste «{titulo}» de la lista.', 'Deshacer')
        if not self.indexador.isRunning():
            self.reindexar()

    def _encolar_deshacer(self, rutas, clave):
        self.mutaciones_pendientes.append(
            {'accion': 'deshacer', 'rutas': rutas, 'clave': clave})
        self.quitados = []
        self.aviso.ocultar()
        if not self.indexador.isRunning():
            self.reindexar()

    def _aplicar_oculto_fresco(self, rutas, clave, oculto):
        """Aplica solo el cambio de «oculto» pedido sobre lecturas.json recargado bajo bloqueo.

        Devuelve (registros coincidentes en lo fresco, si se guardó). self.datos queda con lo
        recargado; si el guardado falla, el oculto se revierte a su valor previo en esos registros
        (guardar() vuelve a tomar el bloqueo en este hilo: recursivo en Windows)."""
        rutas = set(rutas or [])
        try:
            # Espera acotada: este es hilo de interfaz y el mutex puede estar
            # en manos del indexador durante minutos. Si vence, se propaga
            # BloqueoLecturasTimeout y quien llama encola la mutación.
            with indice.bloqueo_lecturas(timeout_ms=ESPERA_BLOQUEO_UI_MS):
                frescos = indice.cargar()
                coincidentes = [r for r in frescos.get('libros', {}).values()
                                if r.get('ruta') in rutas or (clave and self._clave_fila(r) == clave)]
                previos = [r.get('oculto', False) for r in coincidentes]
                for r in coincidentes:
                    r['oculto'] = oculto
                if self._guardar_en(frescos):
                    self.datos = frescos
                    return coincidentes, True
                for r, previo in zip(coincidentes, previos):
                    r['oculto'] = previo
                self.datos = frescos
                return coincidentes, False
        except indice.BloqueoLecturasTimeout:
            raise  # no es un fallo de guardado: quien llama encola la mutación
        except OSError:
            self.aviso.mostrar('No pude guardar el cambio en lecturas.json (¿carpeta de solo lectura?).')
            return [], False

    def _aplicar_mutaciones(self, datos):
        """Aplica en orden los quitar/deshacer pedidos durante la indexación y devuelve
        (datos a mostrar, rutas a dejar elegidas o None). Los datos emitidos ya no están bajo
        el mutex (actualizar lo soltó al volver): se recarga lecturas.json CON el bloqueo
        tomado, se aplica la cola sobre lo recargado y se guarda ahí mismo, para no pisar
        una actualización que otro escritor haya completado entre la emisión y este slot.
        guardar() vuelve a tomar el bloqueo en este hilo (recursivo en Windows)."""
        if not self.mutaciones_pendientes:
            return datos, None
        pendientes, self.mutaciones_pendientes = self.mutaciones_pendientes, []
        elegir = None
        try:
            # Espera acotada también aquí (hilo de interfaz): otro proceso
            # puede tener el mutex. Si vence, la cola vuelve tal cual y se
            # reindexa: el trabajador bloqueará INFINITE sin molestar y
            # aplicará la cola al terminar su pasada.
            with indice.bloqueo_lecturas(timeout_ms=ESPERA_BLOQUEO_UI_MS):
                frescos = indice.cargar()
                for mutacion in pendientes:
                    rutas = mutacion.get('rutas') or []
                    clave = mutacion.get('clave')
                    coincidentes = [r for r in frescos.get('libros', {}).values()
                                    if r.get('ruta') in rutas or (clave and self._clave_fila(r) == clave)]
                    if mutacion['accion'] == 'quitar':
                        for r in coincidentes:
                            r['oculto'] = True
                        if not self._guardar_en(frescos):  # no se guardó: que la lista no finja lo contrario
                            for r in coincidentes:
                                r['oculto'] = False
                            self.quitados = []
                        else:
                            self.quitados = coincidentes
                    else:  # deshacer de un quitar ya aplicado antes de esta indexación
                        for r in coincidentes:
                            r['oculto'] = False
                        if self._guardar_en(frescos):
                            self.quitados = []
                            elegir = rutas
                        else:
                            for r in coincidentes:
                                r['oculto'] = True
                            self.quitados = coincidentes
                return frescos, elegir
        except indice.BloqueoLecturasTimeout:
            self.mutaciones_pendientes = pendientes + self.mutaciones_pendientes
            self.reindexar()
            return datos, None
        except OSError:
            # Sin exclusión no se aplica nada sobre la foto emitida: fail-closed, como el mutex.
            self.aviso.mostrar('No pude guardar el cambio en lecturas.json (¿carpeta de solo lectura?).')
            if self.quitados and all('titulo' not in r for r in self.quitados):
                self.quitados = []
            return datos, None

    def quitar(self, rec):
        if not rec:
            return
        if self.indexador.isRunning() or self.mutaciones_pendientes:
            rutas = [r['ruta'] for r in self.datos.get('libros', {}).values()
                     if self._clave_fila(r) == self._clave_fila(rec)]
            self._encolar_quitar(rutas, self._clave_fila(rec), rec["titulo"])
            return
        # En parado también se recarga bajo bloqueo: self.datos puede ser una foto vieja y
        # guardarla pisaría lo que otro escritor haya puesto entretanto (solo va el oculto).
        rutas = [r['ruta'] for r in self.datos.get('libros', {}).values()
                 if self._clave_fila(r) == self._clave_fila(rec)]
        clave = self._clave_fila(rec)
        try:
            coincidentes, guardado = self._aplicar_oculto_fresco(rutas, clave, True)
        except indice.BloqueoLecturasTimeout:
            # Mutex ocupado largamente (indexador u otro proceso tiene
            # lecturas.json): la UI no espera; encola y reindexa, como si
            # hubiera un indexador en marcha.
            self._encolar_quitar(rutas, clave, rec["titulo"])
            return
        if not guardado:  # ya revertido el oculto en self.datos: que la lista no finja lo contrario
            self.quitados = []
            return
        self.quitados = coincidentes
        self.mostrar(self.datos)
        self.aviso.mostrar(f'Quitaste «{rec["titulo"]}» de la lista.', 'Deshacer')

    def deshacer(self):
        if not self.quitados:
            return
        if self.indexador.isRunning() or self.mutaciones_pendientes:
            # En cola: deshacer un quitar aún no aplicado lo cancela; deshacer uno ya aplicado
            # se encola contra los datos frescos. En ningún caso se toca ni se guarda self.datos.
            rutas = {r.get('ruta') for r in self.quitados}
            # Se cancelan TODOS los quitar en cola que solapen (duplicados incluidos): deshacer
            # es la última palabra del usuario sobre ese libro, no solo sobre la última copia.
            restantes = [m for m in self.mutaciones_pendientes
                         if not (m['accion'] == 'quitar' and
                                 (not rutas or set(m.get('rutas') or []) & rutas))]
            if len(restantes) != len(self.mutaciones_pendientes):
                self.mutaciones_pendientes = restantes
                self.quitados = []
                self.aviso.ocultar()
                return
            clave = self._clave_fila(self.quitados[0]) if self.quitados[0].get('titulo') else None
            self._encolar_deshacer(
                [r['ruta'] for r in self.quitados if r.get('ruta')], clave)
            return
        rutas = {r['ruta'] for r in self.quitados if r.get('ruta')}
        clave = self._clave_fila(self.quitados[0]) if self.quitados[0].get('titulo') else None
        try:
            coincidentes, guardado = self._aplicar_oculto_fresco(sorted(rutas), clave, False)
        except indice.BloqueoLecturasTimeout:
            # Igual que quitar: encolado y reindexado en vez de congelar la UI.
            self._encolar_deshacer([r['ruta'] for r in self.quitados if r.get('ruta')], clave)
            return
        # Si no se guardó, el oculto ya quedó revertido en self.datos y el quitar sigue deshacible.
        self.quitados = [] if guardado else (coincidentes or self.quitados)
        self.mostrar(self.datos)
        if guardado:
            self.aviso.ocultar()  # si falló, queda a la vista el aviso de que no se pudo guardar
        fila = next((i for i in range(self.filtro.rowCount()) if self.filtro.index(i, 0).data(ROL)['ruta'] in rutas), None)
        if fila is not None:  # el libro recuperado queda elegido, como antes de quitarlo
            self.lista.setCurrentIndex(self.filtro.index(fila, 0))

    # ------------------------------------------------------------ teclado y foco
    def eventFilter(self, obj, ev):
        tipo = ev.type()
        if obj is self.lista and tipo == ev.Type.ContextMenu and ev.reason() == ev.Reason.Keyboard:
            self.menu()  # tecla de menú o Mayús+F10: sobre la fila actual, no donde esté el puntero
            return True
        if obj is self.lista.viewport() and tipo == ev.Type.MouseButtonPress:
            self.foco_visible = False  # el anillo de foco es para quien navega con teclado
        if obj is self.lista and tipo == ev.Type.KeyPress:
            self.foco_visible = True
            self.lista.viewport().update()
            if ev.key() == Qt.Key.Key_Escape:
                self.keyPressEvent(ev)
                return True
            if ev.key() in (Qt.Key.Key_Return, Qt.Key.Key_Enter):
                self.abrir(self.lista.currentIndex())
                return True
            if ev.text() and ev.text().isprintable() and not ev.modifiers() & Qt.KeyboardModifier.ControlModifier:
                self.busqueda.setFocus()
                self.busqueda.insert(ev.text())
                return True
        if obj is self.lista and tipo in (ev.Type.FocusIn, ev.Type.FocusOut):
            self.lista.viewport().update()
        return super().eventFilter(obj, ev)

    def keyPressEvent(self, ev):
        if ev.key() == Qt.Key.Key_Escape:
            if self.busqueda.text():
                self.busqueda.clear()
                self.lista.setFocus()
            else:
                self.close()
        elif ev.key() in (Qt.Key.Key_Down, Qt.Key.Key_Up) and self.busqueda.hasFocus():
            self.foco_visible = True
            self.lista.setFocus()
            QApplication.sendEvent(self.lista, ev)
        elif ev.matches(QKeySequence.StandardKey.Find):
            self.busqueda.setFocus()
        else:
            super().keyPressEvent(ev)

    # ------------------------------------------------------------ tamaño y posición entre sesiones
    @staticmethod
    def preferencias():
        return QSettings(os.path.join(indice.DATOS_DIR, 'ventana.ini'), QSettings.Format.IniFormat)

    def restaurar_geometria(self):
        geometria = self.preferencias().value('geometria')
        return bool(geometria) and self.restoreGeometry(geometria)  # Qt la recoloca si esa pantalla ya no está

    def _guardar_geometria(self):
        if not os.environ.get('LECTURAS_CAPTURA'):
            preferencias = self.preferencias()
            preferencias.setValue('geometria', self.saveGeometry())
            preferencias.sync()

    def closeEvent(self, ev):
        if getattr(self, 'indexador', None) is not None and self.indexador.isRunning():
            # Cierre seguro: nunca se destruye un QThread en marcha. Se oculta la ventana, se ignora
            # el evento y se pide la interrupción; _al_terminar_indexador (finished) hará el quit.
            if not getattr(self, '_cerrando', False):
                self._cerrando = True
                self._guardar_geometria()
                self.hide()
                cancelar = getattr(self.indexador, 'cancelar', None)
                if cancelar:
                    cancelar()
                else:
                    self.indexador.requestInterruption()
            else:
                self.hide()
            ev.ignore()
            return
        self._guardar_geometria()
        super().closeEvent(ev)

    def resizeEvent(self, ev):
        super().resizeEvent(ev)
        if self.aviso.isVisible():
            self.aviso.move(24, self.height() - self.aviso.height() - 24)

    def showEvent(self, ev):
        super().showEvent(ev)
        self.aplicar_tema()
        # LECTURAS_SIN_INDICE: mostrar los datos tal cual (demostración y pruebas), sin leer Sumatra ni calibre
        if not getattr(self, '_indexado', False) and not (os.environ.get('LECTURAS_VACIO') or os.environ.get('LECTURAS_SIN_INDICE')):
            self._indexado = True
            self.reindexar()  # el indicador de carga solo aparece si tarda más de 300 ms


def main():
    # Los HWND pueden pasar de 2³¹: sin restype ctypes los trunca a int y sin
    # c_void_p al pasarlos lanza OverflowError (la ventana caía al abrirse).
    ctypes.windll.user32.FindWindowW.restype = ctypes.c_void_p
    abierta = ctypes.windll.user32.FindWindowW(None, 'Lecturas recientes')
    if abierta and not os.environ.get('LECTURAS_CAPTURA'):  # ya hay una ventana: la traigo al frente
        ctypes.windll.user32.ShowWindow(ctypes.c_void_p(abierta), 9)
        ctypes.windll.user32.SetForegroundWindow(ctypes.c_void_p(abierta))
        return
    app = QApplication.instance() or QApplication(sys.argv)
    app.setApplicationName('Lecturas recientes')
    w = Ventana()
    captura = os.environ.get('LECTURAS_CAPTURA')
    if captura or not w.restaurar_geometria():  # las capturas siempre con el tamaño de fábrica
        pantalla = app.primaryScreen().availableGeometry()
        w.resize(min(1040, pantalla.width() - 80), min(880, pantalla.height() - 60))
        w.move(pantalla.center() - w.rect().center())
    if captura:  # modo de prueba: dibuja un estado y guarda la imagen
        indice.guardar = lambda datos: None  # sin tocar los datos guardados
        w.lista.viewport().setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents)  # sin hover del puntero real
        if os.environ.get('LECTURAS_BUSCAR'):
            w.busqueda.setText(os.environ['LECTURAS_BUSCAR'])
        w.show()
        if os.environ.get('LECTURAS_FILA'):
            w.lista.setCurrentIndex(w.filtro.index(int(os.environ['LECTURAS_FILA']), 0))
        if os.environ.get('LECTURAS_FOCO'):
            w.foco_visible = True
            w.lista.setFocus()
        if os.environ.get('LECTURAS_QUITAR'):  # la acción real del menú sobre la fila elegida
            w.quitar(w.lista.currentIndex().data(ROL))
        if os.environ.get('LECTURAS_AVISO'):
            w.aviso.mostrar(os.environ['LECTURAS_AVISO'], 'Deshacer')
        if os.environ.get('LECTURAS_TIEMPOS'):
            print(f'ventana visible: {(time.perf_counter() - T0) * 1000:.0f} ms desde el arranque', file=sys.stderr)
        if os.environ.get('LECTURAS_PROBAR_VIGIA'):  # toca el archivo de Sumatra: la lista debe reindexarse sola
            QTimer.singleShot(400, lambda: os.utime(indice.SUMATRA_AJUSTES))
        if os.environ.get('LECTURAS_CARGANDO'):
            QTimer.singleShot(500, lambda: w.carga.correr(True))
        espera = 1600
        QTimer.singleShot(espera, lambda: (w.grab().save(captura), app.quit()))
        app.exec()
        return
    w.show()
    # Si nos lanzaron con la consola oculta, Windows aplica ese «oculto» al primer ShowWindow: lo corrijo.
    ctypes.windll.user32.ShowWindow(ctypes.c_void_p(int(w.winId())), 3 if w.isMaximized() else 9)  # SW_SHOWMAXIMIZED / SW_RESTORE
    ctypes.windll.user32.SetForegroundWindow(ctypes.c_void_p(int(w.winId())))
    app.exec()


if __name__ == '__main__':
    main()
