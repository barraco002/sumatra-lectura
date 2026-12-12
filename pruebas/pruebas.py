"""Pruebas del kit. Se ejecutan con el Python de calibre:

    calibre-debug -e pruebas\\pruebas.py

Usan datos de prueba en una carpeta temporal: no tocan la configuración real de Sumatra ni de calibre.
"""
import glob, hashlib, json, os, random, shutil, struct, subprocess, sys, tempfile, time, traceback, zipfile
from datetime import datetime, timezone

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TMP = tempfile.mkdtemp(prefix='sumatra-lectura-pruebas-')
for carpeta in ('datos', 'calibre', 'sumatra', 'libros'):
    os.makedirs(os.path.join(TMP, carpeta))
# Antes de importar el índice: todas sus rutas apuntan a la carpeta temporal.
os.environ.update(LECTURAS_DATOS=os.path.join(TMP, 'datos'), CALIBRE_CONFIG=os.path.join(TMP, 'calibre'),
                  SUMATRA_AJUSTES=os.path.join(TMP, 'sumatra', 'SumatraPDF-settings.txt'))
sys.path[:0] = [RAIZ, os.path.join(RAIZ, 'lecturas')]

from qt.core import (QApplication, QColor, QContextMenuEvent, QImage, QMenu, QPainter, QPageSize, QPdfWriter, QPoint,
                     QShortcut, QSize)
app = QApplication.instance() or QApplication([])
import indice, inicio, tema_sumatra, tokens as tk

PRUEBAS = []


def prueba(f):
    PRUEBAS.append(f)
    return f


def comprobar(condicion, mensaje=''):
    """calibre-debug ejecuta Python con -OO, que elimina los assert: las pruebas comprueban con esto."""
    if not condicion:
        raise AssertionError(mensaje)


# ------------------------------------------------------------------ material de prueba

def epub(ruta, titulo, autor, capitulos):
    opf = (f'<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">'
           f'<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">{titulo}</dc:identifier>'
           f'<dc:title>{titulo}</dc:title><dc:creator>{autor}</dc:creator><dc:language>es</dc:language></metadata><manifest>'
           + ''.join(f'<item id="c{i}" href="c{i}.xhtml" media-type="application/xhtml+xml"/>' for i in range(len(capitulos)))
           + '</manifest><spine>' + ''.join(f'<itemref idref="c{i}"/>' for i in range(len(capitulos))) + '</spine></package>')
    with zipfile.ZipFile(ruta, 'w') as z:
        z.writestr(zipfile.ZipInfo('mimetype'), 'application/epub+zip')
        z.writestr('META-INF/container.xml', '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:'
                   'opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" '
                   'media-type="application/oebps-package+xml"/></rootfiles></container>')
        z.writestr('OEBPS/content.opf', opf)
        for i, texto in enumerate(capitulos):
            z.writestr(f'OEBPS/c{i}.xhtml', f'<html xmlns="http://www.w3.org/1999/xhtml"><body><p>{texto}</p></body></html>',
                       compress_type=zipfile.ZIP_DEFLATED)
    return ruta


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


AJUSTES_37 = '''# For documentation, see https://www.sumatrapdfreader.org/settings/settings3-7.html

Theme = Mío
FixedPageUI [
\tTextColor = #123456
\tBackgroundColor = #fedcba
\tInvertColors = false
]
EBookUI [
\tFontSize = 12
\tCustomCSS = body { color: red }
]
Annotations [
\tHighlightColor = #ffff00
]
ExternalViewers [
]
SelectionHandlers [
]
Shortcuts [
]
Themes [
\t[
\t\tName = Mío
\t\tTextColor = #000000
\t]
\t[
\t\tName = Lapislázuli
\t\tTextColor = #e6dcc6
\t]
]
FileStates [
\t[
\t\tFilePath = {epub}
\t\tPageNo = bm:2:3:4
\t\tPageCount = 0
\t]
\t[
\t\tFilePath = {pdf}
\t\tPageNo = 2
\t\tPageCount = 3
\t]
]
UiLanguage = es
'''


# ------------------------------------------------------------------ tokens

@prueba
def tokens_cumplen_wcag_con_cualquier_semilla():
    for semilla in ('#0078d7', '#e81123', '#107c10', '#ffb900', '#5c2d91', '#767676', '#000000', '#ffffff'):
        tok = tk.generar(semilla)
        for nombre in ('claro', 'oscuro'):
            for a, b, minimo in tk.PARES:
                r = tk.contraste(tok[nombre][a], tok[nombre][b])
                comprobar(r >= minimo, f'{semilla} {nombre}: {a} sobre {b} = {r:.2f} < {minimo}')


@prueba
def tono_respeta_la_luminosidad():
    azar = random.Random(7)
    for _ in range(300):
        h, c, L = azar.uniform(0, 360), azar.uniform(0, 80), azar.uniform(1, 99)
        obtenido = tk.rgb_a_lch(tk.hex_a_rgb(tk.tono(h, c, L)))[0]
        comprobar(abs(obtenido - L) < 0.7, f'tono({h:.0f}, {c:.0f}, {L:.1f}) dio L*={obtenido:.2f}')


# ------------------------------------------------------------------ instalador del tema

def _ajustes(ruta_epub='C:\\libros\\uno.epub', ruta_pdf='C:\\libros\\dos.pdf'):
    return AJUSTES_37.replace('{epub}', ruta_epub).replace('{pdf}', ruta_pdf)


@prueba
def tema_aplica_lo_esencial_y_respeta_lo_demas():
    tok = tk.generar('#0078d7')
    t = tema_sumatra.aplicar(_ajustes(), tok, 'C:\\kit\\lecturas\\abrir.vbs')
    comprobar('Theme = Material claro' in t and 'DocumentColorsFollowTheme = smart' in t)
    comprobar('\tTextColor = #000000\n\tBackgroundColor = #ffffff' in t, 'las páginas deben quedar en negro sobre blanco de fábrica')
    nombres = [e['Name'] for e in tema_sumatra.leer_lista(t, 'Themes')]
    comprobar(nombres == ['Material claro', 'Material oscuro', 'Mío'], nombres)
    comprobar('\t\tFilePath = C:\\libros\\uno.epub\n\t\tPageNo = bm:2:3:4' in t, 'el historial no se toca')
    comprobar('ToolbarText = Noche' in t and 'CmdToggleLightDarkTheme' in t)
    comprobar('wscript.exe "C:\\kit\\lecturas\\abrir.vbs"' in t)
    comprobar('CmdChangeEbookSettings' in t and 'ToolbarText = Letra' in t, 'falta el botón Letra')
    comprobar('CustomCSS = body { color: red }' in t, 'el CSS propio del usuario se queda')
    # El CSS de versiones anteriores del kit se quita: con él Sumatra apaga la lista «Fuente».
    viejo = tema_sumatra.poner_en(_ajustes(), 'EBookUI', 'CustomCSS',
                                  tema_sumatra.CSS_ANTERIOR_DEL_KIT + ", serif !important; } h1 { color: #0178d7; }")
    sin = tema_sumatra.aplicar(viejo, tok, 'C:\\kit\\lecturas\\abrir.vbs')
    comprobar('CustomCSS' not in sin and 'FontSize = 12' in sin, 'el CSS anterior del kit debe irse')
    comprobar('LastLightTheme = Material claro' in t and 'LastDarkTheme = Material oscuro' in t,
              'Noche alterna entre los dos temas del kit, aunque antes se hubiera elegido otro')


@prueba
def tema_es_idempotente_y_conserva_el_formato():
    tok = tk.generar('#0078d7')
    una = tema_sumatra.aplicar(_ajustes(), tok, 'C:\\kit\\abrir.vbs')
    dos = tema_sumatra.aplicar(una, tok, 'C:\\kit\\abrir.vbs')
    comprobar(una == dos, 'aplicar dos veces debe dar lo mismo')
    ruta = os.path.join(TMP, 'formato.txt')
    tema_sumatra.escribir(ruta, una)
    crudo = open(ruta, 'rb').read()
    comprobar(crudo.startswith(b'\xef\xbb\xbf') and b'\r\n' in crudo and b'\n\n' not in crudo.replace(b'\r\n', b''))
    comprobar(tema_sumatra.leer(ruta) == una)


@prueba
def tema_conserva_atajos_y_buscadores_propios_y_lee_bytes_ansi():
    tok = tk.generar('#0078d7')
    t = tema_sumatra.aplicar(_ajustes(), tok, 'C:\\kit\\abrir.vbs')
    # El usuario añade su atajo, un visor y un buscador; volver a aplicar el tema no se los lleva.
    t = tema_sumatra.poner_lista(t, 'Shortcuts', tema_sumatra.leer_lista(t, 'Shortcuts') + [
        {'Cmd': 'CmdZoomIn', 'Key': 'Ctrl + Alt + Z', 'Name': 'Mi zoom'}])
    t = tema_sumatra.poner_lista(t, 'ExternalViewers', tema_sumatra.leer_lista(t, 'ExternalViewers') + [
        {'CommandLine': 'C:\\mio\\visor.exe "%1"', 'Name': 'Mi visor', 'Filter': '*.pdf'}])
    t = tema_sumatra.poner_lista(t, 'SelectionHandlers', tema_sumatra.leer_lista(t, 'SelectionHandlers') + [
        {'URL': 'https://www.wordreference.com/es/en/translation.asp?spen=$${selection}', 'Name': 'WordReference'}])
    otra = tema_sumatra.aplicar(t, tok, 'C:\\kit\\abrir.vbs')
    comprobar('Mi zoom' in otra and 'Mi visor' in otra and 'WordReference' in otra, 'lo del usuario se queda')
    comprobar(otra.count('CmdToggleBookmarks') == 1 and otra.count('abrir.vbs') == 1, 'lo del kit no se duplica')
    comprobar(tema_sumatra.aplicar(otra, tok, 'C:\\kit\\abrir.vbs') == otra, 'sigue siendo idempotente')
    # Un byte ANSI suelto (0xF3 = «ó» en cp1252) no convierte el resto en mojibake.
    ruta = os.path.join(TMP, 'mezcla.txt')
    with open(ruta, 'wb') as f:
        f.write('\ufeffFilePath = D:\\Un libro según la autora.epub\r\nX = '.encode('utf-8') + b'\xf3\r\n')
    leido = tema_sumatra.leer(ruta)
    comprobar('según la autora' in leido and 'Ã' not in leido and leido.endswith('X = ó\n'), repr(leido))
    tema_sumatra.escribir(ruta, leido)
    comprobar(not [n for n in os.listdir(TMP) if n.startswith('mezcla.txt.') and n.endswith('.tmp')], 'sin temporales')


@prueba
def tema_oscuro_y_deshacer():
    tok = tk.generar('#0078d7')
    t = tema_sumatra.aplicar(_ajustes(), tok, 'x', oscuro=True)
    comprobar('Theme = Material oscuro' in t)
    comprobar(tema_sumatra.empezar_en_oscuro(t), 'volver a aplicarlo conserva el esquema que eligió con Noche')
    comprobar(not tema_sumatra.empezar_en_oscuro(t.replace('Theme = Material oscuro', 'Theme = Material claro')))
    comprobar(tema_sumatra.empezar_en_oscuro(t.replace('Theme = Material oscuro', 'Theme = Material claro'), forzar=True))
    ruta = os.path.join(TMP, 'sumatra', 'deshacer.txt')
    tema_sumatra.escribir(ruta, 'original\n')
    original = tema_sumatra.RESPALDOS
    tema_sumatra.RESPALDOS = os.path.join(TMP, 'respaldos')
    try:
        tema_sumatra.respaldar(ruta)
        tema_sumatra.escribir(ruta, 'cambiado\n')
        comprobar(tema_sumatra.deshacer(ruta) == 0 and tema_sumatra.leer(ruta) == 'original\n')
    finally:
        tema_sumatra.RESPALDOS = original


@prueba
def sumatra_lectura_aparte_sin_tocar_el_instalado():
    import entorno, icono
    base = os.path.join(TMP, 'aparte')
    instalado = os.path.join(base, 'instalado')
    os.makedirs(os.path.join(instalado, 'sumatrapdfcache'))
    exe = os.path.join(instalado, 'SumatraPDF.exe')
    with open(exe, 'wb') as f:
        f.write(b'MZ' + bytes(64))  # sin versión legible: se copia igual
    original = os.path.join(instalado, 'SumatraPDF-settings.txt')  # junto al ejecutable, como un Sumatra portátil
    tema_sumatra.escribir(original, _ajustes())
    with open(os.path.join(instalado, 'sumatrapdfcache', 'tapa.png'), 'wb') as f:
        f.write(b'tapa')
    antes = open(original, 'rb').read()
    guardado = (entorno.APARTE, tema_sumatra.RESPALDOS, icono.CARPETA,
                {k: os.environ.get(k) for k in ('SUMATRA_EXE', 'SUMATRA_AJUSTES', 'APPDATA')})
    entorno.APARTE = os.path.join(base, 'kit', 'sumatra')
    tema_sumatra.RESPALDOS = os.path.join(base, 'kit', 'respaldos')
    icono.CARPETA = os.path.join(base, 'kit', 'iconos')
    os.environ.update(SUMATRA_EXE=exe, APPDATA=os.path.join(base, 'AppData'))
    os.environ.pop('SUMATRA_AJUSTES')
    try:
        comprobar(tema_sumatra.main(['--aparte']) == 0)
        copia = os.path.join(entorno.APARTE, 'SumatraPDF.exe')
        ajustes = os.path.join(entorno.APARTE, 'SumatraPDF-settings.txt')
        comprobar(open(copia, 'rb').read() == open(exe, 'rb').read(), 'la copia es el mismo programa')
        comprobar(open(original, 'rb').read() == antes, 'la configuración del instalado no cambia')
        t = tema_sumatra.leer(ajustes)
        comprobar('Theme = Material' in t and 'LastLightTheme = Material claro' in t)
        comprobar('\t\tFilePath = C:\\libros\\uno.epub' in t, 'la copia empieza con el historial del instalado')
        comprobar(os.path.getmtime(ajustes) == os.path.getmtime(original),
                  'conserva la hora del original: lo leído antes no debe aparecer como leído hoy')
        comprobar(os.path.isfile(os.path.join(entorno.APARTE, 'sumatrapdfcache', 'tapa.png')), 'y con sus tapas')
        comprobar(open(os.path.join(entorno.APARTE, 'origen.txt'), encoding='utf-16').read() == exe)
        comprobar(entorno.sumatra_exe() == copia and entorno.sumatra_ajustes(copia) == ajustes, 'el kit lee con la copia')
        for nombre in ('Sumatra Lectura', 'Lecturas recientes'):
            comprobar(os.path.getsize(tema_sumatra.menu_inicio(nombre)) > 200, f'sin acceso {nombre}')
        # Volver a ejecutarlo sin opciones trabaja sobre la copia y respeta el esquema elegido con Noche.
        tema_sumatra.escribir(ajustes, t.replace('Theme = Material claro', 'Theme = Material oscuro'))
        comprobar(tema_sumatra.main([]) == 0)
        comprobar('Theme = Material oscuro' in tema_sumatra.leer(ajustes))
        comprobar(glob.glob(os.path.join(tema_sumatra.RESPALDOS, 'SumatraLectura-settings-*.txt')), 'sin respaldo de la copia')
        comprobar(not glob.glob(os.path.join(tema_sumatra.RESPALDOS, 'SumatraPDF-settings-*.txt')), 'no debe tocar el instalado')
        comprobar(open(original, 'rb').read() == antes)
        # Deshacer quita el acceso y guarda la carpeta entera, con su historial; el instalado sigue igual.
        comprobar(tema_sumatra.main(['--deshacer']) == 0)
        comprobar(not os.path.exists(entorno.APARTE) and not os.path.exists(tema_sumatra.menu_inicio('Sumatra Lectura')))
        comprobar(glob.glob(os.path.join(tema_sumatra.RESPALDOS, 'sumatra-lectura-*', 'SumatraPDF-settings.txt')))
        comprobar(entorno.sumatra_exe() == exe and open(original, 'rb').read() == antes)
    finally:
        entorno.APARTE, tema_sumatra.RESPALDOS, icono.CARPETA = guardado[:3]
        for k, v in guardado[3].items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v


# ------------------------------------------------------------------ panel «Página»

@prueba
def pagina_para_todos_para_un_libro_y_deshacer():
    import pagina
    t = _ajustes('C:\\libros\\uno.epub', 'C:\\libros\\dos.pdf')
    comprobar(pagina.leer_pagina(t, 'uno.epub') == {'ancho': 595, 'alto': 842, 'margen': 72, 'propio': False},
              'sin ajustes: A4 con márgenes de 2,54 cm')
    comprobar(pagina.archivo_del_titulo('Libro.epub - [Un título] - SumatraPDF') == 'Libro.epub')
    comprobar(pagina.archivo_del_titulo('Libro.epub - SumatraPDF') == 'Libro.epub')
    comprobar(pagina.archivo_del_titulo('SumatraPDF') is None, 'la pestaña de inicio no tiene libro')
    # Para todos: el bloque general; el historial no se toca.
    una = pagina.escribir_pagina(t, pagina.pt(11), pagina.pt(17.8), pagina.pt(1.5), 'uno.epub')
    comprobar('\tLayoutDx = 312\n\tLayoutDy = 505\n\tMargin = 43\n' in una, una)
    comprobar(una.split('FileStates [')[1] == t.split('FileStates [')[1], 'para todos no toca el historial')
    # Solo un libro: su propio EBookUI, antes de FilePath; los demás siguen con el general.
    dos = pagina.escribir_pagina(una, 400, 400, 30, 'C:\\otra\\carpeta\\UNO.EPUB', solo_libro=True)
    comprobar('\t\tEBookUI [\n\t\t\tFontSize = 0\n' in dos and dos.index('\t\tEBookUI [') < dos.index('FilePath = C:\\libros\\uno'))
    comprobar(pagina.leer_pagina(dos, 'uno.epub') == {'ancho': 400, 'alto': 400, 'margen': 30, 'propio': True})
    comprobar(pagina.leer_pagina(dos, 'dos.pdf')['ancho'] == 312, 'el otro libro sigue con el general')
    comprobar(tema_sumatra.aplicar(dos, tk.generar('#0078d7'), 'C:\\kit\\abrir.vbs').count('\t\tEBookUI [') == 1,
              'el tema no rompe el bloque del libro')
    # Para todos otra vez: el libro abierto deja de tener página propia, si no el cambio no se vería.
    tres = pagina.escribir_pagina(dos, 595, 842, 72, 'uno.epub')
    comprobar(pagina.leer_pagina(tres, 'uno.epub') == {'ancho': 595, 'alto': 842, 'margen': 72, 'propio': False})
    # Deshacer deja exactamente lo de antes, también el libro sin bloque propio.
    comprobar(pagina.restaurar_bloques(tres, pagina.bloques_de_pagina(una, 'uno.epub'), 'uno.epub') == una)
    comprobar(pagina.restaurar_bloques(una, pagina.bloques_de_pagina(dos, 'uno.epub'), 'uno.epub') == dos)
    try:
        pagina.escribir_pagina(t, 1, 1, 1, 'no-esta.epub', solo_libro=True)
        comprobar(False, 'un libro que no está en el historial tiene que avisar')
    except KeyError:
        pass


@prueba
def pagina_panel_aplica_y_deshace():
    import pagina
    ruta = os.path.join(TMP, 'pagina-ajustes.txt')
    tema_sumatra.escribir(ruta, _ajustes('C:\\libros\\uno.epub'))
    original = tema_sumatra.leer(ruta)
    os.environ['PAGINA_LIBRO'] = 'uno.epub'
    try:
        panel = pagina.construir(0, ruta)  # sin ventana de Sumatra: no se recarga nada
    finally:
        os.environ.pop('PAGINA_LIBRO')
    comprobar(panel.formato.currentText() == 'A4' and panel.todos.isChecked())
    panel.formato.setCurrentIndex(4)
    comprobar(panel.reloj.isActive(), 'el cambio espera un momento antes de guardarse')
    panel.reloj.stop()
    panel.aplicar()
    comprobar(pagina.leer_pagina(tema_sumatra.leer(ruta), 'uno.epub')['ancho'] == 312)
    panel.solo.setChecked(True)
    panel.controles['margen'].setValue(3.0)
    panel.reloj.stop()
    panel.aplicar()
    v = pagina.leer_pagina(tema_sumatra.leer(ruta), 'uno.epub')
    comprobar(v['propio'] and v['margen'] == 85, v)
    comprobar(panel.deshacer.isEnabled())
    panel.volver()
    comprobar(tema_sumatra.leer(ruta) == original, 'deshacer deja la configuración como estaba')
    comprobar(not panel.grab().isNull())
    panel.hide()
    panel.deleteLater()


@prueba
def iconos_validos_y_del_color_del_tema():
    import icono
    tok = tk.generar('#0078d7')
    carpeta = os.path.join(TMP, 'iconos')
    rutas = icono.escribir_iconos(tok, carpeta)
    for ruta in rutas.values():
        datos = open(ruta, 'rb').read()
        comprobar(struct.unpack('<HHH', datos[:6]) == (0, 1, len(icono.TAMANOS)), ruta)
        lados = []
        for i in range(len(icono.TAMANOS)):
            ancho, _, _, _, planos, bits, largo, desde = struct.unpack('<BBBBHHII', datos[6 + 16 * i:22 + 16 * i])
            lados.append(ancho or 256)
            trozo = datos[desde:desde + largo]
            comprobar(planos == 1 and bits == 32 and len(trozo) == largo)
            comprobar(trozo.startswith(b'\x89PNG') if ancho == 0 else struct.unpack('<I', trozo[:4])[0] == 40)
        comprobar(lados == list(icono.TAMANOS), lados)
    e = tok['claro']
    filas = icono.pintar(32, icono.libro(32, e['primary'], e['onPrimary'], tok['paletas']['primary']['70']))
    pixel = lambda x, y: tuple(filas[y][4 * x:4 * x + 4])
    comprobar(pixel(0, 0)[3] == 0, 'las esquinas quedan transparentes')
    comprobar('#%02x%02x%02x' % pixel(16, 4)[:3] == e['primary'] and pixel(16, 4)[3] == 255, pixel(16, 4))
    comprobar(pixel(10, 16) == (255, 255, 255, 255), f'la página es blanca: {pixel(10, 16)}')
    hechos = os.path.getmtime(rutas['sumatra'])
    time.sleep(0.05)
    icono.escribir_iconos(tok, carpeta)
    comprobar(os.path.getmtime(rutas['sumatra']) == hechos, 'con el mismo color no se vuelven a dibujar')


# ------------------------------------------------------------------ índice

@prueba
def progreso_desde_posiciones():
    pesos = [100, 300, 600]
    comprobar(indice.progreso_cfi(pesos, 'epubcfi(/2/4)') == 0.0)          # primer documento
    comprobar(indice.progreso_cfi(pesos, 'epubcfi(/6/2/1:0)') == 0.4)      # inicio del tercero
    comprobar(indice.progreso_bm(pesos, 'bm:2:13:58') == 0.25)             # mitad del segundo
    comprobar(indice.progreso_bm(pesos, 'bm:9:0:0') is None)               # fuera de rango
    comprobar(indice.progreso_bm([], 'bm:1:0:0') is None and indice.progreso_cfi(None, 'x') is None)


@prueba
def estructura_de_un_epub():
    ruta = epub(os.path.join(TMP, 'libros', 'estructura.epub'), 'Estructura', 'Autora', ['a' * 3000, 'b' * 9000, 'c' * 6000])
    pesos, por_byte = indice.estructura_epub(ruta)
    comprobar(len(pesos) == 3 and pesos[1] > pesos[2] > pesos[0], pesos)
    comprobar(0.5 < por_byte <= 1.0, por_byte)


@prueba
def visibles_una_fila_por_libro():
    datos = {'libros': {
        'a': {'ruta': 'a', 'titulo': 'Niebla', 'autores': ['Unamuno'], 'ultima': '2026-10-01', 'falta': True},
        'b': {'ruta': 'b', 'titulo': 'NIEBLA', 'autores': ['Unamuno'], 'ultima': '2026-09-01', 'falta': False},
        'c': {'ruta': 'c', 'titulo': 'Rimas', 'autores': ['Bécquer'], 'ultima': '2026-10-05'},
        'd': {'ruta': 'd', 'titulo': 'Oculto', 'autores': [], 'ultima': '2026-10-06', 'oculto': True},
    }}
    filas = indice.visibles(datos)
    comprobar([f['ruta'] for f in filas] == ['c', 'b'], 'se prefiere la copia que existe, y se ordena por fecha')


@prueba
def actualizar_de_punta_a_punta():
    libro = epub(os.path.join(TMP, 'libros', 'Niebla - Miguel de Unamuno.epub'), 'Niebla', 'Miguel de Unamuno',
                 ['Augusto ' * 400, 'Eugenia ' * 900, 'Orfeo ' * 300])
    documento = pdf(os.path.join(TMP, 'libros', 'Rimas.pdf'), 'Rimas', 3)
    tema_sumatra.escribir(indice.SUMATRA_AJUSTES, _ajustes(libro, documento))
    t0 = time.perf_counter()
    datos = indice.actualizar()
    primera = time.perf_counter() - t0
    filas = {os.path.basename(r['ruta']): r for r in indice.visibles(datos)}
    e, p = filas['Niebla - Miguel de Unamuno.epub'], filas['Rimas.pdf']
    comprobar(e['titulo'] == 'Niebla' and e['autores'] == ['Miguel de Unamuno'], e)
    comprobar(e['pagina'] is None and 0 < e['progreso'] < 1, 'la posición bm da un avance aproximado')
    comprobar(p['paginas'] == 3 and p['paginas_exactas'] and abs(p['progreso'] - 2 / 3) < 1e-3, p)
    comprobar(p['portada'] and os.path.isfile(os.path.join(indice.DATOS_DIR, p['portada'])), 'portada del PDF')
    t0 = time.perf_counter()
    otra = indice.actualizar()
    segunda = time.perf_counter() - t0
    comprobar(segunda < 0.5, f'la segunda pasada usa la caché ({segunda:.2f} s)')
    comprobar({k: v['progreso'] for k, v in otra['libros'].items()} == {k: v['progreso'] for k, v in datos['libros'].items()})
    print(f'      (primera pasada {primera:.2f} s, segunda {segunda * 1000:.0f} ms)')


@prueba
def actualizar_sin_configuraciones():
    os.remove(indice.SUMATRA_AJUSTES)
    datos = indice.actualizar()  # sin Sumatra ni calibre: no falla, conserva lo que había
    comprobar(isinstance(datos['libros'], dict))


# ------------------------------------------------------------------ Inicio de Sumatra

@prueba
def miniatura_con_la_tapa_entera():
    tapa = os.path.join(TMP, 'tapa.png')
    img = QImage(280, 420, QImage.Format.Format_RGB32)
    img.fill(QColor('#7a2e1f'))
    img.save(tapa)
    carpeta = os.path.join(TMP, 'miniaturas')
    comprobar(inicio.miniatura(tapa, 'C:\\libros\\uno.epub', carpeta))
    mini = QImage(os.path.join(carpeta, hashlib.md5(b'C:\\libros\\uno.epub').hexdigest() + '.png'))
    comprobar((mini.width(), mini.height()) == (212, 150), mini.size())
    comprobar(mini.pixelColor(106, 1).name() == mini.pixelColor(106, 148).name() == '#7a2e1f', 'la tapa ocupa toda la altura')
    comprobar(mini.pixelColor(8, 75).lightness() < QColor('#7a2e1f').lightness(), 'a los lados, sus colores en más oscuro')


@prueba
def inicio_suma_lo_leido_en_calibre_por_fecha():
    libros = os.path.join(TMP, 'libros')
    marianela = epub(os.path.join(libros, 'Marianela.epub'), 'Marianela', 'Benito Pérez Galdós', ['Pablo ' * 500])
    pepita = epub(os.path.join(libros, 'Pepita Jiménez.epub'), 'Pepita Jiménez', 'Juan Valera', ['Luis ' * 500])
    sombrero = epub(os.path.join(libros, 'El sombrero de tres picos.epub'), 'El sombrero de tres picos',
                    'Pedro Antonio de Alarcón', ['Lucas ' * 500])
    entrada = f'\t[\n\t\tFilePath = {marianela}\n\t\tFavorites [\n\t\t]\n\t\tPageNo = bm:1:0:0\n\t\tPageCount = 0\n\t]\n'
    ajustes = _ajustes('C:\\no-existe\\viejo.epub', 'C:\\no-existe\\viejo.pdf')
    tema_sumatra.escribir(indice.SUMATRA_AJUSTES, ajustes.replace('FileStates [\n', 'FileStates [\n' + entrada, 1))
    en_2020 = datetime(2020, 1, 1, tzinfo=timezone.utc).timestamp()
    os.utime(indice.SUMATRA_AJUSTES, (en_2020, en_2020))  # lo de Sumatra se abrió por última vez en 2020
    with open(os.path.join(TMP, 'calibre', 'viewer-webengine.json'), 'w', encoding='utf-8') as f:
        json.dump({'session_data': {'standalone_recently_opened': [
            {'pathtoebook': pepita, 'title': 'Pepita Jiménez', 'authors': ['Juan Valera'], 'timestamp': '2024-05-01T10:00:00Z'},
            {'pathtoebook': sombrero, 'title': 'El sombrero de tres picos', 'authors': ['Pedro Antonio de Alarcón'],
             'timestamp': '2001-01-01T10:00:00Z'}]}}, f)
    original = tema_sumatra.RESPALDOS
    tema_sumatra.RESPALDOS = os.path.join(TMP, 'respaldos-inicio')
    try:
        comprobar(inicio.main() == 0)
        t = tema_sumatra.leer(indice.SUMATRA_AJUSTES)
        comprobar(entrada in t, 'las entradas de Sumatra quedan intactas, con sus sublistas')
        rutas = [e['FilePath'] for e in tema_sumatra.leer_lista(t, 'FileStates')]
        comprobar(rutas == [pepita, marianela, 'C:\\no-existe\\viejo.epub', 'C:\\no-existe\\viejo.pdf', sombrero], rutas)
        comprobar('NoHomeTab = false' in t and 'ShowStartPage = true' in t)
        comprobar(len(os.listdir(tema_sumatra.RESPALDOS)) == 1, 'un respaldo antes de escribir')
        comprobar(inicio.main() == 0 and tema_sumatra.leer(indice.SUMATRA_AJUSTES) == t, 'repetirlo no cambia nada')
        comprobar(len(os.listdir(tema_sumatra.RESPALDOS)) == 1, 'sin cambios no hay respaldo nuevo')
        ultima = indice.cargar()['libros'][indice.clave(pepita)]['ultima']
        comprobar(ultima.startswith('2024-05-01'), f'pasarlo al historial de Sumatra no lo vuelve una lectura de hoy ({ultima})')
    finally:
        tema_sumatra.RESPALDOS = original


@prueba
def un_libro_quitado_vuelve_si_se_lee_otra_vez():
    libro = epub(os.path.join(TMP, 'libros', 'Doña Perfecta.epub'), 'Doña Perfecta', 'Benito Pérez Galdós', ['Pepe Rey ' * 400])
    entrada = f'\t[\n\t\tFilePath = {libro}\n\t\tPageNo = bm:1:0:0\n\t\tPageCount = 0\n\t]\n'
    ajustes = _ajustes('C:\\no-existe\\a.epub', 'C:\\no-existe\\b.pdf').replace('FileStates [\n', 'FileStates [\n' + entrada, 1)

    def sumatra_guarda(posicion, cuando):
        tema_sumatra.escribir(indice.SUMATRA_AJUSTES, ajustes.replace('bm:1:0:0', posicion))
        os.utime(indice.SUMATRA_AJUSTES, (cuando, cuando))

    sumatra_guarda('bm:1:0:0', time.time() - 600)
    datos = indice.actualizar()
    datos['libros'][indice.clave(libro)]['oculto'] = True  # «Quitar de la lista»
    indice.guardar(datos)
    sumatra_guarda('bm:1:0:0', time.time() - 300)  # Sumatra reescribe su archivo por otro libro
    comprobar(indice.actualizar()['libros'][indice.clave(libro)]['oculto'], 'sigue quitado mientras no se vuelva a leer')
    sumatra_guarda('bm:1:9:0', time.time())
    comprobar(not indice.actualizar()['libros'][indice.clave(libro)]['oculto'], 'vuelve a la lista al leerlo otra vez')


@prueba
def acceso_directo_en_el_menu_inicio():
    lnk = os.path.join(TMP, 'Menú Inicio', 'Lecturas recientes.lnk')  # con tilde, como muchas carpetas de usuario
    comprobar(tema_sumatra.acceso_directo(lnk, os.path.join(RAIZ, 'lecturas', 'abrir.vbs'), sys.executable), 'sin acceso directo')
    comprobar(os.path.getsize(lnk) > 200)


# ------------------------------------------------------------------ ventana

@prueba
def ventana_atajos_menu_y_tamano():
    import ventana
    w = ventana.Ventana()
    comprobar(w.filtro.rowCount() >= 3, w.filtro.rowCount())
    teclas = {s.key().toString(): s for s in w.findChildren(QShortcut)}
    comprobar({'Ctrl+Return', 'Del', 'Ctrl+Z', 'F5'} <= set(teclas), sorted(teclas))
    rutas = lambda: [w.filtro.index(i, 0).data(ventana.ROL)['ruta'] for i in range(w.filtro.rowCount())]
    w.lista.setCurrentIndex(w.filtro.index(1, 0))
    segundo = w.actual()['ruta']
    teclas['Del'].activated.emit()
    comprobar(segundo not in rutas() and w.lista.currentIndex().row() == 1, 'Supr lo quita y elige el que ocupó su lugar')
    teclas['Ctrl+Z'].activated.emit()
    comprobar(w.actual()['ruta'] == segundo, 'Ctrl+Z lo devuelve y lo deja elegido')

    posiciones = []

    class MenuDePrueba(QMenu):
        def exec(self, *args):
            posiciones.append(args[0] if args else None)

    original, ventana.QMenu = ventana.QMenu, MenuDePrueba
    try:  # la tecla de menú abre el menú sobre la fila actual, no donde esté el puntero
        QApplication.sendEvent(w.lista, QContextMenuEvent(QContextMenuEvent.Reason.Keyboard, QPoint(0, 0)))
    finally:
        ventana.QMenu = original
    centro = w.lista.viewport().mapToGlobal(w.lista.visualRect(w.lista.currentIndex()).center())
    comprobar(posiciones == [centro], f'{posiciones} != {centro}')

    w.resize(900, 700)
    w.close()  # guarda tamaño y posición
    otra = ventana.Ventana()
    comprobar(otra.restaurar_geometria() and otra.size() == QSize(900, 700), f'no recuerda el tamaño: {otra.size()}')


@prueba
def ventana_dibuja_cada_estado():
    salida = os.path.join(TMP, 'capturas')
    os.makedirs(salida)
    estados = {'lista': {'LECTURAS_FILA': '0', 'LECTURAS_FOCO': '1'}, 'oscuro': {'LECTURAS_ESQUEMA': 'oscuro'},
               'busqueda': {'LECTURAS_BUSCAR': 'niebla'}, 'sin-resultados': {'LECTURAS_BUSCAR': 'zzz'},
               'vacia': {'LECTURAS_VACIO': '1'}, 'quitar': {'LECTURAS_FILA': '0', 'LECTURAS_QUITAR': '1'},
               'aviso': {'LECTURAS_AVISO': 'No pude actualizar la lista. Muestro la última guardada.'}}
    antes = open(indice.DATOS, 'rb').read()
    for nombre, extra in estados.items():
        entorno = dict(os.environ, LECTURAS_CAPTURA=os.path.join(salida, nombre + '.png'), LECTURAS_SIN_INDICE='1',
                       LECTURAS_ESQUEMA='claro')
        entorno.update(extra)
        r = subprocess.run([sys.executable, '-e', os.path.join(RAIZ, 'lecturas', 'ventana.py')], env=entorno,
                           capture_output=True, text=True, timeout=60)
        imagen = os.path.join(salida, nombre + '.png')
        comprobar(os.path.isfile(imagen) and os.path.getsize(imagen) > 8000, f'{nombre}: sin captura. {r.stderr[-400:]}')
    comprobar(open(indice.DATOS, 'rb').read() == antes, 'el modo de captura no cambia los datos guardados')


@prueba
def copiar_indice():
    import copiar_indice as ci
    carpeta = os.path.join(TMP, 'copiador')
    os.makedirs(carpeta)
    contenedor = ('<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
                  '<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
    capitulo = ('<html xmlns="http://www.w3.org/1999/xhtml"><head><title>x</title></head><body>'
                '<h1>Capítulo 1</h1><p>Texto del capítulo uno.</p>'
                '<h2 id="s">Sección 1.1</h2><p>Texto de la sección.</p>'
                '<h3 id="d">Detalle</h3><p>Texto del detalle.</p>'
                '<h1 id="cap2">Capítulo 2</h1><p>Texto del capítulo dos.</p></body></html>')

    def isbn(ruta, opf, extra, cuerpo=None):
        with zipfile.ZipFile(ruta, 'w') as z:
            z.writestr('META-INF/container.xml', contenedor)
            z.writestr('OEBPS/content.opf', opf)
            z.writestr('OEBPS/c1.xhtml', cuerpo or capitulo)
            for nombre, contenido in extra.items():
                z.writestr(nombre, contenido)
        return ruta

    opf_nav = ('<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0">'
               '<metadata xmlns:dc="http://www.idpf.org/2007/opf"><dc:identifier id="id">p</dc:identifier><dc:title>P</dc:title></metadata>'
               '<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>'
               '<item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest>'
               '<spine><itemref idref="c1"/></spine></package>')
    nav = ('<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Nav</title></head>'
           '<body><nav epub:type="toc"><ol>'
           '<li><a href="c1.xhtml">Capítulo 1</a><ol><li><a href="c1.xhtml#s">Sección 1.1</a>'
           '<ol><li><a href="c1.xhtml#d">Detalle</a></li></ol></li></ol></li>'
           '<li><a href="no-existe.xhtml">Fuera</a></li>'
           '<li><a href="c1.xhtml#cap2">Capítulo 2</a></li></ol></nav></body></html>')
    ruta_nav = isbn(os.path.join(carpeta, 'nav.epub'), opf_nav, {'OEBPS/nav.xhtml': nav})
    comprobar(ci.a_texto([(e['nivel'], e['titulo']) for e in ci.entradas_epub(ruta_nav)]) ==
              'Capítulo 1\n  Sección 1.1\n    Detalle\nFuera\nCapítulo 2',
              'índice EPUB 3 (nav) anidado')

    opf_ncx = opf_nav.replace('<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>',
                              '<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>')
    opf_ncx = opf_ncx.replace('<spine>', '<spine toc="ncx">')
    ncx = ('<?xml version="1.0" encoding="utf-8"?><ncx xmlns="http://www.daisy.org/2005/06/08/dtb/"><head></head>'
           '<docTitle><text>P</text></docTitle><navMap>'
           '<navPoint id="n1"><navLabel><text>Uno</text></navLabel><content src="c1.xhtml"/>'
           '<navPoint id="n2"><navLabel><text>Dos</text></navLabel><content src="c1.xhtml"/></navPoint></navPoint>'
           '<navPoint id="n3"><navLabel><text>Tres</text></navLabel><content src="c1.xhtml"/></navPoint>'
           '</navMap></ncx>')
    cuerpo_ncx = ('<html xmlns="http://www.w3.org/1999/xhtml"><body>'
                  '<h1>Uno</h1><p>Texto de Uno.</p>'
                  '<h2>Dos</h2><p>Texto de Dos.</p>'
                  '<h1>Tres</h1><p>Texto de Tres.</p></body></html>')
    ruta_ncx = isbn(os.path.join(carpeta, 'ncx.epub'), opf_ncx, {'OEBPS/toc.ncx': ncx}, cuerpo=cuerpo_ncx)
    comprobar(ci.a_texto([(e['nivel'], e['titulo']) for e in ci.entradas_epub(ruta_ncx)]) == 'Uno\n  Dos\nTres',
              'índice EPUB 2 (NCX) anidado')
    e_ncx = ci.entradas_epub(ruta_ncx)
    texto_uno = ci.texto_capitulo_epub(ruta_ncx, e_ncx, 0)
    comprobar('Texto de Uno.' in texto_uno and 'Texto de Dos.' in texto_uno and 'Texto de Tres.' not in texto_uno,
              'NCX sin fragmentos: el padre incluye sus secciones y para en la siguiente del mismo documento')
    texto_dos = ci.texto_capitulo_epub(ruta_ncx, e_ncx, 1)
    comprobar('Texto de Dos.' in texto_dos and 'Texto de Tres.' not in texto_dos,
              'NCX sin fragmentos: la sección para antes de la entrada siguiente del mismo documento')

    entradas_nav = ci.entradas_epub(ruta_nav)
    texto_cap1 = ci.texto_capitulo_epub(ruta_nav, entradas_nav, 0)
    comprobar('Texto del capítulo uno.' in texto_cap1 and 'Texto del detalle.' in texto_cap1
              and 'Texto del capítulo dos.' not in texto_cap1,
              'el texto del capítulo padre incluye sus secciones y para antes del siguiente capítulo')
    texto_sec = ci.texto_capitulo_epub(ruta_nav, entradas_nav, 1)
    comprobar('Texto de la sección.' in texto_sec and 'Texto del capítulo dos.' not in texto_sec,
              'el texto de una sección para antes del siguiente capítulo')
    comprobar(entradas_nav[3]['spine'] == -1,
              'la entrada que apunta fuera del lomo queda sin sitio')
    comprobar('Texto del capítulo dos.' not in texto_cap1,
              'una entrada fuera del lomo no corta el capítulo anterior')

    comprobar(ci.nombre_en_titulo('Autora - Libro.epub - [Título] - SumatraPDF') == 'Autora - Libro.epub',
              'nombre del libro en el título de la ventana')
    rutas = ['D:\\libros\\raro - [1].epub', 'D:\\libros\\Autora - Libro.epub']
    comprobar(ci.ruta_del_titulo('raro - [1].epub - [Título] - SumatraPDF', rutas) == rutas[0],
              'el título con guiones y corchetes en el nombre se reconoce por el principio')
    comprobar(ci.ruta_del_titulo('Autora - Libro.epub - [Título] - SumatraPDF', rutas) == rutas[1],
              'se reconoce el libro abierto entre varios')
    comprobar(ci.ruta_del_titulo('Otro Libro.epub - [Título] - SumatraPDF', rutas) is None,
              'un libro que no está en la lista no se confunde con otro')
    comprobar(ci.rutas_en_ajustes('\t\tFilePath = D:\\libros\\Autora - Libro.epub\n') == ['D:\\libros\\Autora - Libro.epub'],
              'rutas recientes en los ajustes')

    ruta_md = os.path.join(carpeta, 'capitulos.md')
    with open(ruta_md, 'w', encoding='utf-8') as f:
        f.write('# Uno\n\nTexto uno.\n\n## Uno A\n\nSub.\n\n# Dos\n\nTexto dos.\n')
    e_md = ci.entradas_de(ruta_md)
    comprobar([e['titulo'] for e in e_md] == ['Uno', 'Uno A', 'Dos'], 'encabezados del Markdown')
    comprobar(ci.texto_capitulo(ruta_md, e_md, 0) == 'Uno\n\nTexto uno.\n\nUno A\n\nSub.',
              'texto del capítulo Markdown con sus secciones, sin los #')
    comprobar(ci.texto_capitulo(ruta_md, e_md, 2) == 'Dos\n\nTexto dos.', 'texto del último capítulo Markdown')

    ruta_html = os.path.join(carpeta, 'capitulos.html')
    with open(ruta_html, 'w', encoding='utf-8') as f:
        f.write('<html><body><h1>Uno</h1><p>Texto uno.</p><h1>Dos</h1><p>Texto dos.</p></body></html>')
    e_html = ci.entradas_de(ruta_html)
    comprobar([e['titulo'] for e in e_html] == ['Uno', 'Dos'], 'encabezados del HTML')
    comprobar(ci.texto_capitulo(ruta_html, e_html, 1) == 'Dos\n\nTexto dos.', 'texto del capítulo HTML')

    ruta_txt = os.path.join(carpeta, 'capitulos.txt')
    with open(ruta_txt, 'w', encoding='utf-8') as f:
        f.write('Introducción\n\nAlgo.\n\nCAPÍTULO 1\n\nCuerpo uno.\n\nCAPÍTULO 2\n\nCuerpo dos.\n')
    e_txt = ci.entradas_de(ruta_txt)
    comprobar(ci.texto_capitulo(ruta_txt, e_txt, 1) == 'CAPÍTULO 1\n\nCuerpo uno.',
              'texto de un capítulo en texto plano')

    comprobar(ci._unir_guiones('una pala-\nbra') == 'una palabra', 'une palabras partidas al final de línea')
    comprobar(ci._unir_guiones('texto\n- item') == 'texto\n- item', 'no toca las listas con guion')
    comprobar(ci.limpiar_texto('a\u00adgua\u00a0y\ufeffb') == 'agua yb', 'quita guiones suaves y espacios duros')

    try:
        import pymupdf
    except ImportError:
        pymupdf = None
    if pymupdf is None:
        _probar_pdf_con_python_del_sistema(carpeta)
        return
    ruta_pdf = os.path.join(carpeta, 'con-marcadores.pdf')
    doc = pymupdf.open()
    doc.new_page().insert_text((72, 72), 'Página uno.', fontsize=12)
    pagina2 = doc.new_page()
    pagina2.insert_text((72, 72), 'Texto previo al capítulo dos.', fontsize=12)
    pagina2.insert_text((72, 220), 'Capítulo dos', fontsize=12)
    pagina2.insert_text((72, 320), 'Página dos.', fontsize=12)
    doc.new_page().insert_text((72, 72), 'Página tres.', fontsize=12)
    doc.set_toc([[1, 'Portada', 1], [1, 'Capítulo dos', 2], [2, 'Sección', 3]])
    doc.save(ruta_pdf)
    doc.close()
    comprobar(ci.a_texto([(e['nivel'], e['titulo']) for e in ci.entradas_pdf(ruta_pdf)]) ==
              'Portada\nCapítulo dos\n  Sección', 'marcadores de un PDF')
    entradas_pdf = ci.entradas_pdf(ruta_pdf)
    texto_portada = ci.texto_capitulo_pdf(ruta_pdf, entradas_pdf, 0)
    comprobar('Página uno.' in texto_portada and 'Página dos.' not in texto_portada,
              'el texto de la primera entrada del PDF para en su página')
    texto_cap2_pdf = ci.texto_capitulo_pdf(ruta_pdf, entradas_pdf, 1)
    comprobar('Página dos.' in texto_cap2_pdf and 'Página tres.' in texto_cap2_pdf,
              'el texto del capítulo del PDF incluye la página de su sección')
    comprobar('Texto previo al capítulo dos.' not in texto_cap2_pdf,
              'en PDF se empieza a copiar desde el título, no desde arriba de la página')


def _interprete_con_pymupdf():
    """Un Python del sistema con PyMuPDF (el de calibre no lo trae)."""
    import shutil
    for nombre in ('python', 'python3', 'py'):
        exe = shutil.which(nombre)
        if not exe:
            continue
        try:
            r = subprocess.run([exe, '-c', 'import pymupdf'], capture_output=True, timeout=60)
        except Exception:
            continue
        if r.returncode == 0:
            return exe
    return None


def _probar_pdf_con_python_del_sistema(carpeta):
    """Las pruebas de PDF necesitan PyMuPDF, que calibre no incluye: se ejecutan
    en un Python aparte para que no pasen por «ok» sin comprobar nada."""
    exe = _interprete_con_pymupdf()
    comprobar(exe is not None, 'no hay ningún Python con PyMuPDF: las pruebas de PDF no se pudieron ejecutar')
    guion = os.path.join(RAIZ, 'pruebas', 'pdf_copiar_indice.py')
    r = subprocess.run([exe, guion, carpeta], capture_output=True, text=True, timeout=180,
                       env=dict(os.environ, PYTHONPATH=RAIZ))
    comprobar(r.returncode == 0, f'pruebas de PDF: {r.stderr[-800:]}')


@prueba
def copiar_indice_bordes():
    import copiar_indice as ci
    carpeta = os.path.join(TMP, 'copiador-bordes')
    os.makedirs(carpeta)
    contenedor = ('<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
                  '<rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')

    def epub(nombre, opf, archivos):
        ruta = os.path.join(carpeta, nombre)
        with zipfile.ZipFile(ruta, 'w') as z:
            z.writestr('META-INF/container.xml', contenedor)
            z.writestr('OEBPS/content.opf', opf)
            for n, t in archivos.items():
                z.writestr(n, t)
        return ruta

    # 1) Entidades HTML (&nbsp;, &mdash;, &iacute;) sin DTD: deben parsearse.
    opf = ('<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0">'
           '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>E</dc:title></metadata>'
           '<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>'
           '<item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest>'
           '<spine><itemref idref="c1"/></spine></package>')
    nav = ('<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>'
           '<nav epub:type="toc"><ol><li><a href="c1.xhtml">Cap&iacute;tulo&nbsp;1</a></li></ol></nav></body></html>')
    ruta = epub('entidades.epub', opf, {
        'OEBPS/nav.xhtml': nav,
        'OEBPS/c1.xhtml': '<html><body><h1>Cap&iacute;tulo&nbsp;1</h1><p>Uno&mdash;dos.</p></body></html>'})
    e = ci.entradas_de(ruta)
    comprobar([x['titulo'] for x in e] == ['Capítulo 1'], 'el nav con &nbsp; y &iacute; se lee')
    comprobar('Uno—dos.' in ci.texto_capitulo(ruta, e, 0), 'el XHTML con &mdash; se lee')

    # 2) Nav dentro de una subcarpeta: los href se resuelven desde el nav, no desde el OPF.
    opf2 = opf.replace('href="nav.xhtml"', 'href="nav/nav.xhtml"')
    nav2 = nav.replace('href="c1.xhtml"', 'href="../c1.xhtml"')
    ruta2 = epub('subcarpeta.epub', opf2, {
        'OEBPS/nav/nav.xhtml': nav2, 'OEBPS/c1.xhtml': '<html><body><h1>Capítulo 1</h1><p>Texto.</p></body></html>'})
    e2 = ci.entradas_de(ruta2)
    comprobar(e2 and e2[0]['spine'] == 0, 'los href del nav se resuelven desde su propia carpeta')
    comprobar('Texto.' in ci.texto_capitulo(ruta2, e2, 0), 'y el capítulo se copia')

    # 3) EPUB sin índice: manda el h1 del cuerpo, no el <title> del head.
    opf3 = ('<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0">'
            '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>L</dc:title></metadata>'
            '<manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/></manifest>'
            '<spine><itemref idref="a"/></spine></package>')
    ruta3 = epub('sin-indice.epub', opf3, {
        'OEBPS/a.xhtml': '<html><head><title>El libro</title></head><body><h1>Primero</h1><p>Uno.</p></body></html>'})
    comprobar([x['titulo'] for x in ci.entradas_de(ruta3)] == ['Primero'],
              'sin índice, el h1 del cuerpo gana al <title>')

    # 4) EPUB con DRM: mensaje claro, sin traza.
    ruta4 = epub('drm.epub', opf3, {
        'OEBPS/a.xhtml': '<html><body><h1>Uno</h1></body></html>',
        'META-INF/encryption.xml': '<encryption><EncryptedData><CipherData><CipherReference URI="OEBPS/a.xhtml"/>'
                                   '</CipherData></EncryptedData></encryption>'})
    try:
        ci.entradas_de(ruta4)
        comprobar(False, 'un EPUB con DRM debe avisar')
    except ValueError as ex:
        comprobar('DRM' in str(ex), 'el aviso de DRM lo dice')

    # 5) EPUB con solo fuentes ofuscadas: no es DRM, se lee igual.
    ruta5 = epub('fuentes.epub', opf3, {
        'OEBPS/a.xhtml': '<html><body><h1>Uno</h1></body></html>',
        'META-INF/encryption.xml': '<encryption><EncryptedData><CipherData><CipherReference URI="OEBPS/f.otf"/>'
                                   '</CipherData></EncryptedData></encryption>'})
    comprobar(ci.entradas_de(ruta5)[0]['titulo'] == 'Uno', 'la ofuscación de fuentes no bloquea el libro')

    # 6) HTML suelto: mayúsculas, meta/br sin cerrar y bloques separados.
    ruta6 = os.path.join(carpeta, 'suelto.html')
    with open(ruta6, 'w', encoding='utf-8') as f:
        f.write('<HTML><HEAD><META charset="utf-8"><TITLE>X</TITLE></HEAD><BODY>'
                '<H1>Uno</H1><P>linea uno<BR>linea dos<IMG src="x.png"></P>'
                '<H1>Dos</H1><P>dos</P></BODY></HTML>')
    e6 = ci.entradas_de(ruta6)
    comprobar([x['titulo'] for x in e6] == ['Uno', 'Dos'], 'HTML con mayúsculas y etiquetas sin cerrar')
    comprobar(ci.texto_capitulo(ruta6, e6, 0) == 'Uno\n\nlinea uno\n\nlinea dos', 'y separa los bloques')

    # 7) Texto «Unicode» del Bloc de notas (UTF-16): sin caracteres nulos.
    ruta7 = os.path.join(carpeta, 'unico.txt')
    with open(ruta7, 'w', encoding='utf-16') as f:
        f.write('CAPÍTULO 1\n\nCuerpo.\n')
    e7 = ci.entradas_de(ruta7)
    comprobar(ci.texto_capitulo(ruta7, e7, 0) == 'CAPÍTULO 1\n\nCuerpo.', 'el texto UTF-16 se lee bien')

    # 8) Markdown: un # dentro de ``` no es capítulo; la prosa con «parte» tampoco.
    ruta8 = os.path.join(carpeta, 'codigo.md')
    with open(ruta8, 'w', encoding='utf-8') as f:
        f.write('# Uno\n\n```\n# no es capítulo\n```\n\n# Dos\n')
    comprobar([x['titulo'] for x in ci.entradas_de(ruta8)] == ['Uno', 'Dos'],
              'un # dentro de un bloque de código no crea capítulo')
    ruta9 = os.path.join(carpeta, 'prosa.txt')
    with open(ruta9, 'w', encoding='utf-8') as f:
        f.write('parte de la casa estaba vacía.\n\nCAPÍTULO 1\n\nCuerpo.\n')
    comprobar([x['titulo'] for x in ci.entradas_de(ruta9)] == ['CAPÍTULO 1'],
              'la prosa que empieza por «parte» no es un capítulo')

    # 10) Un «Parte I» sin destino propio (span) se copia con sus capítulos.
    opf10 = ('<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0">'
             '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>P</dc:title></metadata>'
             '<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>'
             '<item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest>'
             '<spine><itemref idref="c1"/></spine></package>')
    nav10 = ('<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>'
             '<nav epub:type="toc"><ol><li><span>Parte I</span><ol>'
             '<li><a href="c1.xhtml">Capítulo 1</a></li></ol></li></ol></nav></body></html>')
    ruta10 = epub('parte.epub', opf10, {
        'OEBPS/nav.xhtml': nav10,
        'OEBPS/c1.xhtml': '<html><body><h1>Capítulo 1</h1><p>Texto del capítulo.</p></body></html>'})
    e10 = ci.entradas_de(ruta10)
    comprobar(e10[0]['spine'] == -1 and e10[1]['spine'] == 0, 'el «Parte I» no tiene destino y su hijo sí')
    comprobar('Parte I' in ci.texto_capitulo(ruta10, e10, 0) and 'Texto del capítulo.' in ci.texto_capitulo(ruta10, e10, 0),
              'elegir «Parte I» copia el texto de sus capítulos')

    # 11) Flujo de copia (sin portapapeles ni aviso reales).
    avisos, copiado = [], []
    originales = ci.avisar, ci.al_portapapeles
    ci.avisar = lambda mensaje, titulo='x': avisos.append(mensaje)
    ci.al_portapapeles = lambda texto: copiado.append(texto)
    try:
        comprobar(ci.copiar_capitulo(ruta8, 0, ci.entradas_de(ruta8)), 'copiar_capitulo copia el capítulo')
        comprobar('```' in copiado[-1] and '# no es capítulo' in copiado[-1], 'con su bloque de código dentro')
        comprobar('Capítulo copiado' in avisos[-1], 'y avisa con el título')
    finally:
        ci.avisar, ci.al_portapapeles = originales

    # 12) Los modos de consola: --indice copia títulos; --capitulo N copia el capítulo.
    avisos, copiado = [], []
    originales = ci.avisar, ci.al_portapapeles
    ci.avisar = lambda mensaje, titulo='x': avisos.append(mensaje)
    ci.al_portapapeles = lambda texto: copiado.append(texto)
    try:
        comprobar(ci.main(['--indice', ruta8]) == 0, '--indice copia sin ventana')
        comprobar(copiado[-1] == 'Uno\nDos', 'solo los títulos, con su jerarquía')
        comprobar(ci.main(['--capitulo', '1', ruta8]) == 0, '--capitulo 1 copia el capítulo 1')
        comprobar(copiado[-1].startswith('Uno'), 'y es el capítulo pedido')
    finally:
        ci.avisar, ci.al_portapapeles = originales

    # 13) El título del índice no coincide con el encabezado del cuerpo («Capítulo 2.»,
    # «2. Capítulo segundo»): aun así debe cortarse bien, sin arrastrar el otro capítulo.
    opf13 = ('<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0">'
             '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>C</dc:title></metadata>'
             '<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>'
             '<item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest>'
             '<spine><itemref idref="c1"/></spine></package>')
    nav13 = ('<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>'
             '<nav epub:type="toc"><ol>'
             '<li><a href="c1.xhtml">Capítulo 1</a></li><li><a href="c1.xhtml">Capítulo 2</a></li>'
             '</ol></nav></body></html>')
    ruta13 = epub('titulos-distintos.epub', opf13, {
        'OEBPS/nav.xhtml': nav13,
        'OEBPS/c1.xhtml': '<html><body><h1>Capítulo 1.</h1><p>Texto uno.</p>'
                          '<h1>2. Capítulo segundo</h1><p>Texto dos.</p></body></html>'})
    e13 = ci.entradas_de(ruta13)
    t13_1 = ci.texto_capitulo(ruta13, e13, 0)
    comprobar('Texto uno.' in t13_1 and 'Texto dos.' not in t13_1,
              'con títulos distintos, el capítulo 1 no incluye el 2')
    t13_2 = ci.texto_capitulo(ruta13, e13, 1)
    comprobar('Texto dos.' in t13_2 and 'Texto uno.' not in t13_2,
              'con títulos distintos, el capítulo 2 no incluye el 1')

    # 14) Bloques div/br/td no deben pegarse.
    ruta14 = os.path.join(carpeta, 'bloques.html')
    with open(ruta14, 'w', encoding='utf-8') as f:
        f.write('<html><body><h1>Uno</h1><div>linea uno</div><div>linea dos</div>'
                '<p>a<br>b</p><table><tr><td>celda a</td><td>celda b</td></tr></table></body></html>')
    e14 = ci.entradas_de(ruta14)
    t14 = ci.texto_capitulo(ruta14, e14, 0)
    comprobar('linea uno\n\nlinea dos' in t14, 'los div son bloques separados')
    comprobar('a\n\nb' in t14, 'el br separa')
    comprobar('celda acelda' not in t14 and 'celda a' in t14 and 'celda b' in t14, 'las celdas no se pegan')
    comprobar('TituloPagina' not in t14, 'el <title> del head no entra en el texto')

    # 15) Encabezados de texto plano y del HTML.
    comprobar(ci._parece_encabezado('Libro segundo'), '«Libro segundo» es encabezado')
    comprobar(ci._parece_encabezado('Capítulo primero'), '«Capítulo primero» es encabezado')
    comprobar(not ci._parece_encabezado('Capítulo 1 fue el mejor.'), 'la prosa con punto final no lo es')
    ruta15 = os.path.join(carpeta, 'con-br.html')
    with open(ruta15, 'w', encoding='utf-8') as f:
        f.write('<html><head><title>TituloPagina</title></head><body><h1>Uno<br>Dos</h1><p>x</p></body></html>')
    comprobar(ci.entradas_de(ruta15)[0]['titulo'] == 'Uno Dos', 'un br dentro del h1 separa con espacio')
    comprobar('TituloPagina' not in ci.texto_capitulo(ruta15, ci.entradas_de(ruta15), 0), 'sin el <title>')

    # 16) XML con codificación declarada distinta de UTF-8.
    raiz16 = ci._parse_xml(b'<?xml version="1.0" encoding="iso-8859-1"?><r>Cap\xedtulo</r>')
    comprobar(raiz16.text == 'Capítulo', 'se respeta el encoding declarado')

    # 17) Emparejar la fila leída por OCR con el título real (anticlick).
    titulos = ['Contenido', '1. La superficie (yo y consciencia)', 'La ubicación del yo',
               '2. El poblado interior (los complejos)', 'La irrupción de los complejos',
               '3. Energía psíquica (teoría de la libido)',
               '4. Las fronteras de la psique (instintos, arquetipos e inconsciente colectivo)']
    i, p = ci._mejor_coincidencia('V 4. Las fronteras de la psique (instintos, arquetipos', titulos)
    comprobar(i == 6, 'la fila truncada del OCR casa con su título')
    i, p = ci._mejor_coincidencia('La irrupcion de los cormplejos', titulos)
    comprobar(i == 4, 'el error de OCR casa con el título real')
    i, p = ci._mejor_coincidencia('zz sin relacion alguna', titulos)
    comprobar(i is None, 'una fila irreconocible no casa con nada')
    # Fila leída del propio árbol de Sumatra (texto exacto + posición): sin OCR.
    rep = ['Introducción', 'Notas', 'Capítulo 1', 'Notas', 'Capítulo 2']
    comprobar(ci.emparejar_fila('Notas', 3, 5, rep) == 3, 'títulos repetidos: manda la posición (segunda «Notas»)')
    comprobar(ci.emparejar_fila('Notas', 1, 5, rep) == 1, 'títulos repetidos: manda la posición (primera «Notas»)')
    comprobar(ci.emparejar_fila('Capítulo 2', 3, 4, rep) == 4, 'sin mismo nº de filas: casa por texto')
    comprobar(ci.emparejar_fila('Favorito cualquiera', 0, 5, rep) is None, 'fila que no es del libro: no casa')


@prueba
def revisar_libro_sigue_la_respuesta_de_sumatra_libra():
    import entorno
    libro = os.path.join(TMP, 'obra.epub')
    pdf_ = os.path.join(TMP, 'obra-con-indice.pdf')
    for r in (libro, pdf_):
        open(r, 'wb').close()

    def falso(nombre, cuerpo):
        ruta = os.path.join(TMP, nombre)
        with open(ruta, 'w', encoding='ascii') as f:
            f.write('@echo off\r\n' + cuerpo + '\r\n')
        return ruta

    comprobar(entorno.revisar_libro(libro, falso('normal.cmd', 'exit /b 0')) == libro, '0 = se abre tal cual')
    comprobar(entorno.revisar_libro(libro, falso('pdf.cmd', f'echo {pdf_}\r\nexit /b 3')) == pdf_, '3 = el PDF elegido')
    comprobar(entorno.revisar_libro(libro, falso('nada.cmd', 'exit /b 1')) is None, '1 = cancelado o resuelto')
    comprobar(entorno.revisar_libro(libro, falso('roto.cmd', 'exit /b 7')) == libro, 'un fallo nunca impide abrir')
    comprobar(entorno.revisar_libro(libro, os.path.join(TMP, 'no-existe.exe')) == libro, 'sin exe se abre igual')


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
