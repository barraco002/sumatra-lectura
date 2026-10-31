"""Pruebas del kit. Se ejecutan con el Python de calibre:

    calibre-debug -e pruebas\\pruebas.py

Usan datos de prueba en una carpeta temporal: no tocan la configuración real de Sumatra ni de calibre.
"""
import hashlib, json, os, random, shutil, subprocess, sys, tempfile, time, traceback, zipfile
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
    comprobar('color: ' + tok['paletas']['primary']['50'] in t)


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
