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
    comprobar('CmdChangeEbookSettings' not in t and 'pagina.vbs" letra\n' in t and 'pagina.vbs" pagina\n' in t,
              'los botones Letra y Página abren el panel del kit')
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
    comprobar(pagina.archivo_del_titulo('Historia - [Tomo 1].epub - [Título] - SumatraPDF') == 'Historia - [Tomo 1].epub')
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
def letra_solo_cambia_lo_tocado_y_hereda_bien():
    import pagina
    t = _ajustes('C:\\libros\\uno.epub', 'C:\\libros\\dos.epub')
    t = pagina.escribir_valores(t, {'tamano': 12, 'fuente': 'Georgia', 'margen': 80}, 'uno.epub')
    uno = pagina.escribir_valores(t, {'tamano': 15.0}, 'uno.epub', solo_libro=True)
    v = pagina.leer_letra(uno, 'uno.epub')
    comprobar((v['tamano'], v['fuente'], v['propio']) == (15, 'Georgia', True), v)
    comprobar(pagina.valores_propios(uno, 'uno.epub') == {'tamano'}, pagina.valores_propios(uno, 'uno.epub'))
    comprobar(pagina.leer_letra(uno, 'dos.epub')['tamano'] == 12, 'el otro libro sigue con el general')
    # Margin = 0 en un libro es «sin margen», no «heredar»: al pasar a todos, la línea se quita.
    con = pagina.escribir_valores(uno, {'margen': 30}, 'uno.epub', solo_libro=True)
    todos = pagina.escribir_valores(con, {'margen': 50}, 'uno.epub')
    comprobar('\t\t\tMargin' not in todos, todos)
    comprobar(pagina.leer_pagina(todos, 'uno.epub')['margen'] == 50)
    comprobar(pagina.leer_letra(todos, 'uno.epub')['tamano'] == 15, 'cambiar el margen no toca el tamaño propio')
    # Margin con varios valores no se confunde con «sin margen».
    comprobar(pagina.leer_pagina(todos.replace('\tMargin = 50\n', '\tMargin = 10 72\n'), None)['margen'] == 72)


@prueba
def letra_quita_el_css_del_dialogo_y_respeta_el_del_usuario():
    import pagina
    t = _ajustes('C:\\libros\\uno.epub')
    css = pagina.CSS_DEL_DIALOGO + ' font { font-family: "Palatino Linotype" !important; }$n@page { margin: 80pt !important; }$n'
    con = pagina.escribir_valores(t, {'tamano': 15}, 'uno.epub', solo_libro=True).replace(
        '\t\t\tFontSize = 15\n', '\t\t\tFontSize = 15\n\t\t\tCustomCSS = ' + css + '\n')
    comprobar(pagina.leer_letra(con, 'uno.epub')['fuente'] == 'Palatino Linotype')
    comprobar(pagina.leer_pagina(con, 'uno.epub')['margen'] == 80)
    nuevo = pagina.escribir_valores(con, {'fuente': 'Georgia'}, 'uno.epub', solo_libro=True)
    comprobar(css not in nuevo and pagina.leer_letra(nuevo, 'uno.epub')['fuente'] == 'Georgia', nuevo)
    comprobar(pagina.leer_pagina(nuevo, 'uno.epub')['margen'] == 80, 'el margen que fijaba el CSS se conserva')
    suyo = con.replace(css, 'p { color: red }')
    comprobar(pagina.leer_letra(suyo, 'uno.epub')['css_propio'])
    comprobar('p { color: red }' in pagina.escribir_valores(suyo, {'tamano': 18}, 'uno.epub', solo_libro=True))


@prueba
def letra_panel_escala_pasos_y_deshacer():
    import pagina
    ruta = os.path.join(TMP, 'letra-ajustes.txt')
    tema_sumatra.escribir(ruta, pagina.escribir_valores(_ajustes('C:\\libros\\uno.epub'), {'tamano': 12}))
    original = tema_sumatra.leer(ruta)
    os.environ['PAGINA_LIBRO'] = 'uno.epub'
    try:
        panel = pagina.construir(0, ruta, 'letra')
    finally:
        os.environ.pop('PAGINA_LIBRO')
    comprobar(panel.escala.checkedId() == 12 and panel.hojas.currentIndex() == 0)
    panel.escala.button(18).click()
    panel.reloj.stop()
    panel.aplicar()
    comprobar(pagina.leer_letra(tema_sumatra.leer(ruta), 'uno.epub')['tamano'] == 18)
    panel.paso(1)
    comprobar(panel.tamano == 19 and panel.escala.checkedButton() is None, 'un tamaño fuera de la escala no marca otra A')
    panel.solo.setChecked(True)
    panel.tramos.button(4).click()
    panel.reloj.stop()
    panel.aplicar()
    v = pagina.leer_letra(tema_sumatra.leer(ruta), 'uno.epub')
    comprobar((v['tamano'], v['interlineado'], v['propio']) == (19, 1.6, True), v)
    panel.volver()
    comprobar(tema_sumatra.leer(ruta) == original, 'deshacer deja la configuración como estaba')
    comprobar(panel.escala.checkedId() == 12)
    panel.hide()


@prueba
def lecturas_usa_sumatra_libra_si_esta():
    import entorno
    kit = os.path.join(TMP, 'kit-libra')
    os.makedirs(os.path.join(kit, 'sumatra'))
    for nombre in ('SumatraLibra.exe', os.path.join('sumatra', 'SumatraPDF.exe'), os.path.join('sumatra', 'SumatraPDF-settings.txt')):
        open(os.path.join(kit, nombre), 'wb').close()
    libra, aparte = os.path.join(kit, 'SumatraLibra.exe'), os.path.join(kit, 'sumatra', 'SumatraPDF.exe')
    antes, entorno.APARTE = entorno.APARTE, os.path.join(kit, 'sumatra')
    forzado = os.environ.pop('SUMATRA_AJUSTES')
    try:
        comprobar(entorno.sumatra_exe() == aparte, 'sin su lanzador, Sumatra Libra no está completa')
        lanzador = os.path.join(kit, 'sumatra-libra.exe')
        open(lanzador, 'wb').close()
        comprobar(entorno.sumatra_exe() == libra, entorno.sumatra_exe())
        comprobar(entorno.sumatra_ajustes(libra) == os.path.join(os.environ['LOCALAPPDATA'], 'SumatraPDF', 'SumatraPDF-settings.txt'),
                  'el historial es el del perfil que usa Sumatra Libra')
        comprobar(entorno.orden_de_abrir(libra, 'a b.epub', 7) == [lanzador, 'lanzar', 'a b.epub', '-page', '7'])
        comprobar(entorno.orden_de_abrir(aparte, 'a b.epub') == [aparte, '-reuse-instance', 'a b.epub'])
    finally:
        entorno.APARTE = antes
        os.environ['SUMATRA_AJUSTES'] = forzado


@prueba
def avisos_de_sumatra_legibles():
    tok = tk.generar('#0078d7')
    for e in (tok['claro'], tok['oscuro']):
        t = tema_sumatra.tema('x', e)
        for color in ('TextColor', 'LinkColor'):  # Sumatra no deja elegir otro color para el texto del aviso
            r = tk.contraste(t[color], t['NotificationBackgroundColor'])
            comprobar(r >= 4.5, f'{color} sobre el aviso: {r:.2f}')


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


# ------------------------------------------------------------------ protección de ajustes (1.7)

@prueba
def respaldos_mismo_segundo_no_colisionan():
    ruta = os.path.join(TMP, 'respaldar.txt')
    tema_sumatra.escribir(ruta, 'uno\n')
    guardado = tema_sumatra.RESPALDOS
    tema_sumatra.RESPALDOS = os.path.join(TMP, 'respaldos-mismo-segundo')
    llamadas = []

    class FechaFija:
        @staticmethod
        def now():  # el mismo segundo, otro microsegundo en cada llamada
            llamadas.append(1)
            return datetime(2026, 1, 2, 3, 4, 5, 111111 * len(llamadas))

    fecha_real = tema_sumatra.datetime
    tema_sumatra.datetime = FechaFija
    try:
        primero = tema_sumatra.respaldar(ruta)
        tema_sumatra.escribir(ruta, 'dos\n')
        segundo = tema_sumatra.respaldar(ruta)
    finally:
        tema_sumatra.datetime = fecha_real
        tema_sumatra.RESPALDOS = guardado
    comprobar(primero != segundo, f'con el mismo segundo los respaldos colisionan: {primero} y {segundo}')
    comprobar(os.path.isfile(primero) and os.path.isfile(segundo), 'faltan respaldos en disco')
    comprobar(tema_sumatra.leer(primero) == 'uno\n' and tema_sumatra.leer(segundo) == 'dos\n',
              'cada respaldo guarda su versión')


@prueba
def cambio_externo_de_pagina_sobrevive_a_tema_y_a_pagina():
    import pagina
    tok = tk.generar('#0078d7')
    # El tema: otro escritor cambia PageNo entre la transformación y la escritura.
    ruta = os.path.join(TMP, 'externo-tema.txt')
    tema_sumatra.escribir(ruta, _ajustes())
    intentos = []

    def transformar_tema(t):
        intentos.append(1)
        if len(intentos) == 1:
            tema_sumatra.escribir(ruta, t.replace('PageNo = bm:2:3:4', 'PageNo = bm:9:9:9'))
        return tema_sumatra.aplicar(t, tok, 'C:\\kit\\abrir.vbs')

    tema_sumatra.modificar_ajustes(ruta, transformar_tema)
    final = tema_sumatra.leer(ruta)
    comprobar(len(intentos) == 2, f'con un cambio externo debe haber un segundo intento ({len(intentos)})')
    comprobar('PageNo = bm:9:9:9' in final, 'el PageNo externo se perdió al aplicar el tema')
    comprobar('Theme = Material claro' in final, 'el tema no se aplicó sobre la versión fresca')
    # La página: lo mismo, con «Solo este libro».
    ruta2 = os.path.join(TMP, 'externo-pagina.txt')
    tema_sumatra.escribir(ruta2, _ajustes())
    intentos2 = []

    def transformar_pagina(t):
        intentos2.append(1)
        if len(intentos2) == 1:
            tema_sumatra.escribir(ruta2, t.replace('PageNo = bm:2:3:4', 'PageNo = bm:7:7:7'))
        return pagina.escribir_pagina(t, 400, 400, 30, 'uno.epub', solo_libro=True)

    tema_sumatra.modificar_ajustes(ruta2, transformar_pagina)
    final2 = tema_sumatra.leer(ruta2)
    comprobar(len(intentos2) == 2, f'con un cambio externo debe haber un segundo intento ({len(intentos2)})')
    comprobar('PageNo = bm:7:7:7' in final2, 'el PageNo externo se perdió al aplicar la página')
    comprobar(pagina.leer_pagina(final2, 'uno.epub') == {'ancho': 400, 'alto': 400, 'margen': 30, 'propio': True},
              pagina.leer_pagina(final2, 'uno.epub'))
    # Si cambia en los tres intentos: error, sin reemplazar y sin respaldo de una versión no escrita.
    ruta3 = os.path.join(TMP, 'externo-agotado.txt')
    tema_sumatra.escribir(ruta3, _ajustes())
    intentos3, respaldos3 = [], []

    def transformar_siempre_tarde(t):
        intentos3.append(1)
        cabecera, resto = t.split('PageNo = ', 1)  # el primer PageNo: el del libro de prueba
        fin = resto.find('\n')
        ajeno = cabecera + f'PageNo = bm:{len(intentos3)}:0:0' + resto[fin:]
        tema_sumatra.escribir(ruta3, ajeno)
        return tema_sumatra.aplicar(t, tok, 'C:\\kit\\abrir.vbs')

    try:
        tema_sumatra.modificar_ajustes(ruta3, transformar_siempre_tarde,
                                       antes_de_escribir=lambda: respaldos3.append(1))
        comprobar(False, 'con cambios en los tres intentos tiene que avisar sin reemplazar')
    except OSError:
        pass
    comprobar(len(intentos3) == 3, f'son tres intentos totales, no {len(intentos3)}')
    comprobar(not respaldos3, 'sin escritura no hay respaldo')
    agotado = tema_sumatra.leer(ruta3)
    comprobar('PageNo = bm:3:0:0' in agotado and 'Theme = Material claro' not in agotado,
              'queda la última versión ajena, sin el tema')


@prueba
def homonimos_impiden_solo_este_libro():
    import pagina
    t = _ajustes('C:\\libros\\uno.epub', 'C:\\libros\\dos.pdf')
    homonimos = t.replace('\t]\n]\nUiLanguage = es\n',
                          '\t]\n\t[\n\t\tFilePath = D:\\copia\\UNO.EPUB\n\t\tPageNo = 5\n\t\tPageCount = 1\n'
                          '\t]\n]\nUiLanguage = es\n')
    comprobar(homonimos != t, 'la configuración de prueba no lleva el homónimo')
    try:
        pagina.escribir_pagina(homonimos, 400, 400, 30, 'uno.epub', solo_libro=True)
        comprobar(False, 'con dos rutas del mismo nombre, «Solo este libro» tiene que avisar')
    except KeyError:
        pass
    # Por la vía de escritura tampoco se toca el archivo.
    ruta = os.path.join(TMP, 'homonimos.txt')
    tema_sumatra.escribir(ruta, homonimos)
    try:
        tema_sumatra.modificar_ajustes(
            ruta, lambda txt: pagina.escribir_pagina(txt, 400, 400, 30, 'uno.epub', solo_libro=True))
        comprobar(False, 'con homónimos, modificar_ajustes tiene que avisar')
    except KeyError:
        pass
    comprobar(tema_sumatra.leer(ruta) == homonimos, 'con homónimos no se escribió nada')
    # La misma ruta repetida no es un homónimo: es el mismo libro dos veces y manda la primera entrada.
    duplicada = t.replace('\t]\n]\nUiLanguage = es\n',
                          '\t]\n\t[\n\t\tFilePath = C:\\libros\\uno.epub\n\t\tPageNo = 99\n\t\tPageCount = 1\n'
                          '\t]\n]\nUiLanguage = es\n')
    escrita = pagina.escribir_pagina(duplicada, 400, 400, 30, 'uno.epub', solo_libro=True)
    comprobar(pagina.leer_pagina(escrita, 'uno.epub')['propio'], 'la ruta repetida se trata como el mismo libro')
    # Y el panel, al abrir con homónimos, no se rompe: avisa, parte de lo general y apaga «Solo este libro».
    os.environ['PAGINA_LIBRO'] = 'uno.epub'
    try:
        panel = pagina.construir(0, ruta)
    finally:
        os.environ.pop('PAGINA_LIBRO')
    comprobar(panel.homonimos, 'el panel debe notar los homónimos')
    comprobar(not panel.solo.isEnabled() and panel.todos.isChecked(), 'con homónimos manda «Todos los libros»')
    comprobar('dos libros llamados' in panel.nota.text(), panel.nota.text())
    panel.hide()
    panel.deleteLater()


@prueba
def pagina_panel_homonimos_aplica_todos_y_deshace():
    import pagina
    t = _ajustes('C:\\libros\\uno.epub', 'C:\\libros\\dos.pdf')
    homonimos = t.replace('\t]\n]\nUiLanguage = es\n',
                          '\t]\n\t[\n\t\tFilePath = D:\\copia\\UNO.EPUB\n\t\tPageNo = 5\n\t\tPageCount = 1\n'
                          '\t]\n]\nUiLanguage = es\n')
    comprobar(homonimos != t, 'la configuración de prueba no lleva el homónimo')
    ruta = os.path.join(TMP, 'pagina-homonimos.txt')
    tema_sumatra.escribir(ruta, homonimos)
    os.environ['PAGINA_LIBRO'] = 'uno.epub'
    try:
        panel = pagina.construir(0, ruta)
    finally:
        os.environ.pop('PAGINA_LIBRO')
    try:
        comprobar(panel.homonimos and panel.todos.isChecked() and not panel.solo.isEnabled(),
                  'con homónimos el panel abre en «Todos los libros» y sin «Solo este libro»')
        comprobar(pagina.leer_pagina(tema_sumatra.leer(ruta), None) ==
                  {'ancho': 595, 'alto': 842, 'margen': 72, 'propio': False}, 'parte del bloque general')
        panel.formato.setCurrentIndex(4)  # Bolsillo: cambia el bloque general («Todos»)
        panel.reloj.stop()
        panel.aplicar()
        comprobar(pagina.leer_pagina(tema_sumatra.leer(ruta), None)['ancho'] == 312,
                  'aplicar «Todos» con homónimos debió cambiar el bloque general')
        comprobar('dos libros llamados' in panel.nota.text(), panel.nota.text())
        panel.volver()  # no debe lanzar: restaura el bloque general aunque no se sepa el libro exacto
        comprobar(tema_sumatra.leer(ruta) == homonimos,
                  'deshacer con homónimos debió restaurar la configuración original')
        comprobar(pagina.leer_pagina(tema_sumatra.leer(ruta), None) ==
                  {'ancho': 595, 'alto': 842, 'margen': 72, 'propio': False},
                  'deshacer debió devolver el bloque general a sus valores originales')
        comprobar('dos libros llamados' in panel.nota.text(), panel.nota.text())
        comprobar(not panel.deshacer.isEnabled(), 'tras deshacer no queda nada que deshacer')
    finally:
        panel.hide()
        panel.deleteLater()


@prueba
def fallo_de_acceso_directo_devuelve_1():
    import contextlib, entorno, icono, io
    base = os.path.join(TMP, 'acceso-fallo')
    instalado = os.path.join(base, 'instalado')
    os.makedirs(instalado)
    exe = os.path.join(instalado, 'SumatraPDF.exe')
    with open(exe, 'wb') as f:
        f.write(b'MZ' + bytes(64))
    original = os.path.join(instalado, 'SumatraPDF-settings.txt')
    tema_sumatra.escribir(original, _ajustes())
    guardado = (entorno.APARTE, tema_sumatra.RESPALDOS, icono.CARPETA, tema_sumatra.acceso_directo,
                {k: os.environ.get(k) for k in ('SUMATRA_EXE', 'SUMATRA_AJUSTES', 'APPDATA')})
    entorno.APARTE = os.path.join(base, 'no-existe')  # sin Sumatra Lectura: la ruta normal
    tema_sumatra.RESPALDOS = os.path.join(base, 'respaldos')
    icono.CARPETA = os.path.join(base, 'iconos')
    os.environ.update(SUMATRA_EXE=exe, APPDATA=os.path.join(base, 'AppData'))
    os.environ.pop('SUMATRA_AJUSTES', None)
    tema_sumatra.acceso_directo = lambda *a, **k: False
    salida = io.StringIO()
    try:
        with contextlib.redirect_stdout(salida):
            comprobar(tema_sumatra._poner_acceso(os.path.join(base, 'x.lnk'), 'x.vbs', 'x.ico') is False,
                      'el ayudante del acceso tiene que decir que falló')
        comprobar('FALLO' in salida.getvalue(), salida.getvalue())
        salida.seek(0)
        salida.truncate(0)
        with contextlib.redirect_stdout(salida):
            codigo = tema_sumatra.main([])
        comprobar(codigo == 1, f'con el acceso fallido main debe devolver 1 y dio {codigo}')
        comprobar('FALLO' in salida.getvalue(), salida.getvalue())
        comprobar('Tema aplicado a' in salida.getvalue(), 'el éxito parcial debe verse para diagnosticar')
        comprobar('Theme = Material claro' in tema_sumatra.leer(original), 'el tema sí se aplicó')
    finally:
        entorno.APARTE, tema_sumatra.RESPALDOS, icono.CARPETA, tema_sumatra.acceso_directo = guardado[:4]
        for k, v in guardado[4].items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v


@prueba
def deshacer_restaura_los_bytes_del_respaldo():
    ruta = os.path.join(TMP, 'sumatra', 'deshacer-bytes.txt')
    guardado = tema_sumatra.RESPALDOS
    tema_sumatra.RESPALDOS = os.path.join(TMP, 'respaldos-bytes')
    os.makedirs(tema_sumatra.RESPALDOS, exist_ok=True)
    respaldo = os.path.join(tema_sumatra.RESPALDOS, 'SumatraPDF-settings-20260101-000000-000000.txt')
    try:
        for nombre, crudos_respaldo in (
                # ANSI suelto (0xFA = «ú» en cp1252), LF y sin BOM: un viaje de ida y vuelta por el texto lo recodifica.
                ('ansi', b'FilePath = D:\\Un libro seg\xfan.epub\nPageNo = 3\n'),
                # UTF-16 con BOM: lo mismo, pero al revés.
                ('utf16', b'\xff\xfe' + 'FilePath = D:\\Un libro según.epub\r\nPageNo = 4\r\n'.encode('utf-16-le'))):
            with open(respaldo, 'wb') as f:
                f.write(crudos_respaldo)
            tema_sumatra.escribir(ruta, 'actual\n')
            previos = set(glob.glob(os.path.join(tema_sumatra.RESPALDOS, '*-antes-de-deshacer-*.bak')))
            comprobar(tema_sumatra.deshacer(ruta) == 0)
            comprobar(open(ruta, 'rb').read() == crudos_respaldo,
                      f'{nombre}: deshacer no restauró los bytes del respaldo tal cual')
            nuevos = set(glob.glob(os.path.join(tema_sumatra.RESPALDOS, '*-antes-de-deshacer-*.bak'))) - previos
            comprobar(len(nuevos) == 1, f'{nombre}: al reemplazar se guarda una copia de lo anterior')
            # Segunda vez segida: ya están los bytes del respaldo, así que no se reescribe ni se guarda otra copia.
            comprobar(tema_sumatra.deshacer(ruta) == 0)
            comprobar(open(ruta, 'rb').read() == crudos_respaldo)
            comprobar(not (set(glob.glob(os.path.join(tema_sumatra.RESPALDOS, '*-antes-de-deshacer-*.bak'))) - previos - nuevos),
                      f'{nombre}: sin reemplazo no debe haber copia nueva')
    finally:
        tema_sumatra.RESPALDOS = guardado


@prueba
def sin_cambio_semantico_no_escribe_ni_respalda():
    ruta_lf = os.path.join(TMP, 'sin-cambio-lf.txt')
    crudos_lf = b'Theme = M\xedo\nUiLanguage = es\n'  # LF, sin BOM y con un byte ANSI (0xED = «í»)
    ruta_utf16 = os.path.join(TMP, 'sin-cambio-utf16.txt')
    crudos_utf16 = b'\xff\xfe' + 'Theme = Mío\nUiLanguage = es\n'.encode('utf-16-le')
    for ruta, crudos in ((ruta_lf, crudos_lf), (ruta_utf16, crudos_utf16)):
        with open(ruta, 'wb') as f:
            f.write(crudos)
        respaldos = []
        _final, escribio = tema_sumatra.modificar_ajustes(
            ruta, lambda t: t, antes_de_escribir=lambda: respaldos.append(1))
        comprobar(escribio is False, 'sin cambio semántico no se escribe, aunque el archivo no sea canónico')
        comprobar(not respaldos, 'sin cambio semántico no hay respaldo')
        comprobar(open(ruta, 'rb').read() == crudos, 'sin cambio semántico los bytes quedan tal cual')
    # Cambiar solo los saltos de línea tampoco es un cambio semántico.
    respaldos = []
    _final, escribio = tema_sumatra.modificar_ajustes(
        ruta_lf, lambda t: t.replace('\n', '\r\n'), antes_de_escribir=lambda: respaldos.append(1))
    comprobar(escribio is False and not respaldos and open(ruta_lf, 'rb').read() == crudos_lf,
              'pasar LF a CRLF en el texto no cuenta como cambio')
    # Control: un cambio semántico sobre el archivo LF sí escribe (ya canónico) y respalda una sola vez.
    respaldos = []
    _final, escribio = tema_sumatra.modificar_ajustes(
        ruta_lf, lambda t: t.replace('UiLanguage = es', 'UiLanguage = en'),
        antes_de_escribir=lambda: respaldos.append(1))
    comprobar(escribio is True and respaldos == [1], 'con cambio semántico se escribe una vez, con su respaldo')
    comprobar(tema_sumatra.leer(ruta_lf) == 'Theme = Mío\nUiLanguage = en\n')
    comprobar(open(ruta_lf, 'rb').read() == tema_sumatra._codificar('Theme = Mío\nUiLanguage = en\n'))


@prueba
def mutex_de_ajustes_compartido_espera_y_suelta():
    import threading
    comprobar(tema_sumatra.MUTEX_AJUSTES == r'Local\SumatraLibraAjustes',
              f'el mutex debe ser el compartido con el Rust y es {tema_sumatra.MUTEX_AJUSTES!r}')
    comprobar(tema_sumatra.INTENTOS_MAXIMOS == 3, 'tres intentos totales, como el Rust')
    ruta = os.path.join(TMP, 'mutex.txt')
    tema_sumatra.escribir(ruta, 'base\n')
    # Contención entre hilos: mientras este hilo tiene el bloqueo, modificar_ajustes en otro hilo espera.
    empezado, hecho, errores = threading.Event(), [], []

    def trabajador():
        empezado.set()
        try:
            tema_sumatra.modificar_ajustes(ruta, lambda t: t.replace('base', 'esperado'))
            hecho.append(1)
        except BaseException as e:  # al hilo de pruebas llega cualquier cosa que pase allí
            errores.append(e)

    with tema_sumatra.bloqueo_ajustes():
        hilo = threading.Thread(target=trabajador, daemon=True)
        hilo.start()
        comprobar(empezado.wait(5), 'el hilo trabajador no arrancó')
        hilo.join(0.5)
        comprobar(hilo.is_alive(), 'modificar_ajustes no esperó a que se soltara el bloqueo de otro hilo')
        comprobar(not hecho, 'no debió terminar mientras el bloqueo estaba tomado')
    hilo.join(10)
    comprobar(not hilo.is_alive(), 'el hilo no terminó después de soltar el bloqueo')
    comprobar(not errores, repr(errores))
    comprobar(hecho == [1] and tema_sumatra.leer(ruta) == 'esperado\n', tema_sumatra.leer(ruta))
    # Si la transformación explota, el bloqueo se suelta igual: se prueba cogiéndolo desde otro hilo.
    try:
        tema_sumatra.modificar_ajustes(ruta, lambda t: (_ for _ in ()).throw(ValueError('boom')))
        comprobar(False, 'la excepción de la transformación debe propagar')
    except ValueError:
        pass
    adquirido = []

    def adquiere():
        with tema_sumatra.bloqueo_ajustes():
            adquirido.append(1)

    hilo2 = threading.Thread(target=adquiere, daemon=True)
    hilo2.start()
    hilo2.join(10)
    comprobar(not hilo2.is_alive() and adquirido == [1],
              'el bloqueo quedó tomado tras explotar la transformación')
    # Si el hilo dueño muere sin soltar (WAIT_ABANDONED), el siguiente en esperar lo adquiere igual.
    def abandona():
        tema_sumatra.bloqueo_ajustes().__enter__()  # a propósito, sin salir nunca

    hilo3 = threading.Thread(target=abandona, daemon=True)
    hilo3.start()
    hilo3.join(10)
    comprobar(not hilo3.is_alive(), 'el hilo que abandona el bloqueo no terminó')
    with tema_sumatra.bloqueo_ajustes():
        adquirido.append(2)
    comprobar(adquirido == [1, 2], 'un bloqueo abandonado también cuenta como adquirido')
    # antes_de_escribir: exactamente una vez en un éxito con reintento.
    ruta2 = os.path.join(TMP, 'mutex-reintento.txt')
    tema_sumatra.escribir(ruta2, 'base\n')
    intentos, antes = [], []

    def transformar(t):
        intentos.append(1)
        if len(intentos) == 1:
            tema_sumatra.escribir(ruta2, 'ajeno\n')
        return 'final\n'

    tema_sumatra.modificar_ajustes(ruta2, transformar, antes_de_escribir=lambda: antes.append(1))
    comprobar(len(intentos) == 2 and antes == [1] and tema_sumatra.leer(ruta2) == 'final\n',
              f'con reintento: intentos={len(intentos)} antes={antes}')
    # Destino que aún no existe: se crea desde el texto vacío, con su única llamada a antes_de_escribir.
    ruta3 = os.path.join(TMP, 'mutex-nuevo.txt')
    comprobar(not os.path.exists(ruta3))
    vistos = []

    def crear(t):
        vistos.append(t)
        return 'creado\n'

    _final, escribio = tema_sumatra.modificar_ajustes(ruta3, crear, antes_de_escribir=lambda: antes.append(1))
    comprobar(vistos == [''] and escribio is True and tema_sumatra.leer(ruta3) == 'creado\n' and len(antes) == 2,
              f'al crear: vistos={vistos} escribio={escribio} antes={len(antes)}')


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
def epub_con_href_codificado():
    ruta = os.path.join(TMP, 'codificado.epub')
    with zipfile.ZipFile(ruta, 'w') as z:
        z.writestr('OEBPS/Text/Capítulo 1.xhtml', 'x')
        z.writestr('OEBPS/a%20b.xhtml', 'x')
        z.writestr('portada.jpg', 'x')
        comprobar(indice._en_zip(z, 'OEBPS', 'Text/Cap%C3%ADtulo%201.xhtml') == 'OEBPS/Text/Capítulo 1.xhtml')
        comprobar(indice._en_zip(z, 'OEBPS', 'a%20b.xhtml') == 'OEBPS/a%20b.xhtml', 'si existe tal cual, manda')
        comprobar(indice._en_zip(z, 'OEBPS', '../portada.jpg') == 'portada.jpg')


@prueba
def ajustes_antes_de_la_marca_y_esquema_propio():
    t = 'Theme = Mi noche\nLastDarkTheme = Mi noche\nLastLightTheme = Mi día\n\n# Settings below are not recognized by the current version\nVieja = 1\n'
    n = tema_sumatra.poner(t, 'NoHomeTab', 'false')
    comprobar(n.index('NoHomeTab') < n.index('# Settings below'), n)
    comprobar(tema_sumatra.empezar_en_oscuro(t) is True)
    comprobar(tema_sumatra.empezar_en_oscuro(t.replace('Theme = Mi noche', 'Theme = Mi día', 1)) is False)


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
def inicio_guardar_posiciones_conserva_cambio_externo():
    # La foto de actualizar() puede quedar vieja durante las miniaturas (lo lento):
    # el guardado final de Inicio recarga bajo bloqueo y solo aplica sus pos_sumatra.
    pepita = os.path.join(TMP, 'libros', 'Pepita Jiménez.epub')
    clave = indice.clave(pepita)
    base = indice.cargar()
    rec_base = base.setdefault('libros', {}).setdefault(
        clave, {'ruta': pepita, 'titulo': 'Pepita Jiménez', 'autores': ['Juan Valera'],
                'ultima': '2024-05-01T10:00:00Z', 'fuentes': ['calibre']})
    rec_base['pos_sumatra'] = 'bm:1:0:0'
    indice.guardar(base)
    foto = indice.cargar()  # la foto que Inicio traía de actualizar()
    foto['libros'][clave]['pos_sumatra'] = '42'  # la mutación de Inicio para el libro nuevo
    # Cambio externo durante las miniaturas: otro escritor actualiza lecturas.json.
    externo = indice.cargar()
    externo['libros'][clave]['pos_sumatra'] = 'bm:9:9:9'
    externo['libros'][clave]['marcador_externo'] = 'conservado'
    externo['campo_externo'] = 'conservado'
    indice.guardar(externo)
    inicio.guardar_posiciones(foto, [clave])  # el paso final factorizado de Inicio
    final = indice.cargar()
    rec = final['libros'][clave]
    comprobar(rec.get('pos_sumatra') == '42',
              f"la pos_sumatra de Inicio no se aplicó sobre lo fresco: {rec!r}")
    comprobar(rec.get('marcador_externo') == 'conservado',
              f"el cambio externo durante las miniaturas se pisó: {rec!r}")
    comprobar(final.get('campo_externo') == 'conservado',
              'el campo externo de nivel superior se pisó al guardar Inicio')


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
