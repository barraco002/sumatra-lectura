"""Copia al portapapeles el texto del capítulo que elijas del libro abierto en Sumatra.

Para consulta rápida: con Sumatra abierto en cualquier libro (EPUB, PDF, Markdown,
texto u HTML), este script averigua qué libro está en pantalla, lee su índice
completo (aunque en el lateral esté contraída) y te deja elegir un capítulo:
su texto entero acaba en el portapapeles, listo para pegar en Obsidian, Word o
cualquier editor. Con --indice copia solo los títulos, si alguna vez lo necesitas.

Uso:
    python copiar_indice.py [ruta-del-libro]   Abre el índice para elegir un capítulo (por defecto: el libro abierto).
    python copiar_indice.py --elegir [ruta]    Lo mismo, explícito.
    python copiar_indice.py --indice [ruta]    Copia solo los títulos del índice.
    python copiar_indice.py --capitulo N [ruta] Copia el texto del capítulo N del índice (1-based, sin ventana).
    python copiar_indice.py --esperar          Se queda en segundo plano: clic derecho sobre un capítulo en el
                                               índice de Sumatra abre un menú «Copiar capítulo»; Ctrl+Alt+C abre
                                               el índice para elegir. (Sumatra no ofrece índice en .txt plano.)

Los accesos directos del escritorio apuntan al pythonw real («Copiar capítulo» abre el índice
para elegir y «Copiar índice» copia solo los títulos). El atajo Ctrl+Alt+C lo escucha el proceso
en segundo plano (--esperar, acceso en la carpeta de inicio), no el acceso directo: así el atajo
funciona al instante sin depender de que Explorer lo registre.

No modifica Sumatra: solo lee el título de su ventana, su configuración
(rutas recientes) y el archivo del libro.
"""
import ctypes
import difflib
import html as html_mod
import os
import re
import sys
import threading
import time
import unicodedata
import zipfile
from ctypes import wintypes
from html.parser import HTMLParser
from urllib.parse import unquote
from xml.etree import ElementTree as ET

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import entorno  # noqa: E402

user32 = ctypes.windll.user32
kernel32 = ctypes.windll.kernel32
# Sin esto ctypes trata los punteros como int de 32 bits y en x64 petan GlobalLock y compañía.
kernel32.GlobalAlloc.argtypes = [wintypes.UINT, ctypes.c_size_t]
kernel32.GlobalAlloc.restype = ctypes.c_void_p
kernel32.GlobalLock.argtypes = [ctypes.c_void_p]
kernel32.GlobalLock.restype = ctypes.c_void_p
kernel32.GlobalUnlock.argtypes = [ctypes.c_void_p]
user32.SetClipboardData.argtypes = [wintypes.UINT, ctypes.c_void_p]
user32.SetClipboardData.restype = ctypes.c_void_p
user32.OpenClipboard.argtypes = [wintypes.HWND]
# Lo mismo con las ventanas: sin argtypes, un HWND de 64 bits no cabe en un int de 32.
user32.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
user32.FindWindowW.restype = wintypes.HWND
user32.GetForegroundWindow.restype = wintypes.HWND
user32.GetWindowTextLengthW.argtypes = [wintypes.HWND]
user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.SetForegroundWindow.argtypes = [wintypes.HWND]
user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
user32.BringWindowToTop.argtypes = [wintypes.HWND]
user32.GetForegroundWindow.restype = wintypes.HWND
user32.SetWindowsHookExW.argtypes = [ctypes.c_int, ctypes.c_void_p, wintypes.HINSTANCE, wintypes.DWORD]
user32.SetWindowsHookExW.restype = wintypes.HHOOK
user32.CallNextHookEx.argtypes = [wintypes.HHOOK, ctypes.c_int, wintypes.WPARAM, wintypes.LPARAM]
user32.CallNextHookEx.restype = ctypes.c_ssize_t
user32.UnhookWindowsHookEx.argtypes = [wintypes.HHOOK]
user32.WindowFromPoint.argtypes = [wintypes.POINT]
user32.WindowFromPoint.restype = wintypes.HWND
user32.GetAncestor.argtypes = [wintypes.HWND, wintypes.UINT]
user32.GetAncestor.restype = wintypes.HWND
user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
kernel32.GetModuleHandleW.argtypes = [wintypes.LPCWSTR]
kernel32.GetModuleHandleW.restype = wintypes.HMODULE
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
kernel32.CreateMutexW.restype = wintypes.HANDLE
kernel32.GlobalFree.argtypes = [ctypes.c_void_p]

_MUTEX_SELECTOR = None


# ------------------------------------------------------------------ libro abierto

def titulo_ventana_sumatra():
    """El título de la ventana de Sumatra («Autora - ….epub - [Título] - SumatraPDF»), o None.

    Si hay varias ventanas de Sumatra, manda la que está en primer plano (la que
    se está mirando); si el foco está en otra aplicación, la primera que haya."""
    hwnd = user32.GetForegroundWindow()
    clase = ctypes.create_unicode_buffer(64)
    if not hwnd or not user32.GetClassNameW(hwnd, clase, 64) or clase.value != 'SUMATRA_PDF_FRAME':
        hwnd = user32.FindWindowW('SUMATRA_PDF_FRAME', None)
    if not hwnd:
        return None
    largo = user32.GetWindowTextLengthW(hwnd)
    if largo <= 0:
        return None
    buf = ctypes.create_unicode_buffer(largo + 1)
    user32.GetWindowTextW(hwnd, buf, largo + 1)
    return buf.value or None


def nombre_en_titulo(titulo):
    """El nombre de archivo tal como lo muestra Sumatra al principio del título de la ventana."""
    if not titulo:
        return None
    nombre = titulo
    for corte in (' - [', ' - SumatraPDF'):
        i = nombre.find(corte)
        if i > 0:
            nombre = nombre[:i]
            break
    nombre = nombre.strip()
    return nombre or None


def rutas_en_ajustes(texto):
    """Todos los FilePath de la configuración de Sumatra, en orden."""
    return re.findall(r'^\s*FilePath\s*=\s*(.+?)\s*$', texto, re.M)


def leer_ajustes(ruta):
    datos = open(ruta, 'rb').read()
    for codificacion in ('utf-8-sig', 'cp1252'):
        try:
            return datos.decode(codificacion)
        except UnicodeDecodeError:
            continue
    return datos.decode('utf-8', 'replace')


def ajustes_candidatos():
    """Configuraciones donde Sumatra pudo guardar la ruta: la copia aparte
    («Sumatra Lectura», junto a su exe) y la instalación normal (%LOCALAPPDATA%).
    En este equipo conviven las dos y puede estar corriendo cualquiera."""
    rutas = []
    for ruta in (entorno.sumatra_ajustes(), os.path.join(entorno.APARTE, 'SumatraPDF-settings.txt'),
                 os.path.join(os.environ.get('LOCALAPPDATA', ''), 'SumatraPDF', 'SumatraPDF-settings.txt')):
        if ruta and ruta not in rutas:
            rutas.append(ruta)
    return rutas


def ruta_del_titulo(titulo, rutas):
    """De qué archivo de `rutas` es el título de ventana de Sumatra, o None.

    Sumatra titula «nombre.ext - [título del libro] - SumatraPDF», así que se
    compara el principio del título con el nombre de cada archivo: funciona
    aunque el nombre contenga guiones o corchetes."""
    if not titulo:
        return None
    nombre = nombre_en_titulo(titulo)
    plano = titulo.casefold()
    for ruta in rutas:
        base = os.path.basename(ruta)
        if (nombre and base.casefold() == nombre.casefold()) or plano.startswith(base.casefold() + ' - '):
            return ruta
    return None


def libro_abierto(ajustes=None, titulo=None):
    """La ruta del libro que Sumatra tiene en pantalla ahora, o None si no se puede saber.

    Con `titulo` dado se usa ese (la ventana bajo el cursor), no el de la ventana activa."""
    rutas = []
    for ruta_ajustes in ([ajustes] if ajustes else ajustes_candidatos()):
        if not ruta_ajustes or not os.path.isfile(ruta_ajustes):
            continue
        for ruta in rutas_en_ajustes(leer_ajustes(ruta_ajustes)):
            if os.path.isfile(ruta) and ruta not in rutas:
                rutas.append(ruta)
    return ruta_del_titulo(titulo or titulo_ventana_sumatra(), rutas)


def _sidebar_dx(ruta_libro):
    """El ancho en píxeles del lateral de Sumatra para este libro, según sus ajustes."""
    for ruta_ajustes in ajustes_candidatos():
        if not ruta_ajustes or not os.path.isfile(ruta_ajustes):
            continue
        for bloque in leer_ajustes(ruta_ajustes).split('\n\t[\n'):
            if f'FilePath = {ruta_libro}' in bloque:
                m = re.search(r'SidebarDx\s*=\s*(\d+)', bloque)
                if m:
                    return int(m.group(1))
    return None


# ------------------------------------------------------------------ índice de un libro

def _local(etiqueta):
    return etiqueta.rsplit('}', 1)[-1]


_ENTIDAD_XML = re.compile(r'&([A-Za-z][A-Za-z0-9]*);')
_ENTIDADES_XML = {'amp', 'lt', 'gt', 'quot', 'apos'}


def _parse_xml(datos):
    """Parsea un XML de EPUB tolerando entidades HTML que el XML no define.

    Muchos EPUB válidos usan el DTD de XHTML y escriben &nbsp;, &mdash; o &hellip;.
    ElementTree no carga ese DTD y abortaría con «undefined entity»: se sustituyen
    por su carácter antes de parsear. Las cinco entidades propias de XML se dejan."""
    if isinstance(datos, (bytes, bytearray)):
        if datos[:2] in (b'\xff\xfe', b'\xfe\xff'):
            texto = datos.decode('utf-16', 'replace')
        else:
            declarada = re.search(rb'encoding\s*=\s*["\']([\w.-]+)["\']', bytes(datos[:300]))
            codificacion = declarada.group(1).decode('ascii', 'replace') if declarada else 'utf-8'
            try:
                texto = bytes(datos).decode(codificacion)
            except (LookupError, UnicodeDecodeError):
                texto = bytes(datos).decode('utf-8', 'replace')
    else:
        texto = datos

    def cambio(m):
        nombre = m.group(1)
        if nombre in _ENTIDADES_XML:
            return m.group(0)
        valor = html_mod.unescape(m.group(0))
        return valor if valor != m.group(0) else ' '

    return ET.fromstring(_ENTIDAD_XML.sub(cambio, texto))


def _texto(elemento):
    return ' '.join(''.join(elemento.itertext()).split())


def _hijos(elemento, nombre):
    return [h for h in elemento if _local(h.tag) == nombre]


def _primer_hijo(elemento, nombre):
    for h in elemento:
        if _local(h.tag) == nombre:
            return h
    return None


def _ruta_zip(base_opf, href):
    href = unquote(href).split('#', 1)[0]
    return os.path.normpath(os.path.join(base_opf, href)).replace(os.sep, '/')


def a_texto(pares):
    """El índice como texto plano: una entrada por línea, 2 espacios por nivel."""
    lineas = []
    for nivel, titulo in pares:
        titulo = ' '.join(str(titulo).split())
        if titulo:
            lineas.append('  ' * nivel + titulo)
    return '\n'.join(lineas)


# ------------------------------------------------------------------ texto completo de un capítulo

def _entradas_nav(raiz_xml):
    """[(nivel, título, href)] desde el <nav> de índice de un EPUB 3."""
    navs = [e for e in raiz_xml.iter() if _local(e.tag) == 'nav']
    if not navs:
        return []
    elegido = None
    for nav in navs:
        tipo = ''
        for clave, valor in nav.attrib.items():
            if _local(clave) == 'type':
                tipo = valor
        if 'toc' in tipo.split():
            elegido = nav
            break
    ol = _primer_hijo(elegido if elegido is not None else navs[0], 'ol')
    if ol is None:
        return []
    entradas = []

    def recorrer(lista, nivel):
        for li in _hijos(lista, 'li'):
            enlace = next((h for h in li if _local(h.tag) in ('a', 'span')), None)
            titulo = _texto(enlace) if enlace is not None else ''
            href = (enlace.get('href') or '') if enlace is not None else ''
            if titulo:
                entradas.append((nivel, titulo, href))
            sub = _primer_hijo(li, 'ol')
            if sub is not None:
                recorrer(sub, nivel + 1)

    recorrer(ol, 0)
    return entradas


def _entradas_ncx(raiz_xml):
    """[(nivel, título, href)] desde el navMap de un NCX (EPUB 2)."""
    mapa = next((e for e in raiz_xml.iter() if _local(e.tag) == 'navMap'), None)
    if mapa is None:
        return []
    entradas = []

    def recorrer(padre, nivel):
        for punto in _hijos(padre, 'navPoint'):
            etiqueta = _primer_hijo(punto, 'navLabel')
            titulo = _texto(etiqueta) if etiqueta is not None else ''
            contenido = _primer_hijo(punto, 'content')
            href = (contenido.get('src') or '') if contenido is not None else ''
            if titulo:
                entradas.append((nivel, titulo, href))
            recorrer(punto, nivel + 1)

    recorrer(mapa, 0)
    return entradas


def _manifiesto_y_spine(z):
    """(base_opf, manifiesto, spine_ids, id_ncx) de un EPUB abierto."""
    contenedor = _parse_xml(z.read('META-INF/container.xml'))
    ruta_opf = next(e.get('full-path') for e in contenedor.iter() if _local(e.tag) == 'rootfile')
    opf = _parse_xml(z.read(ruta_opf))
    manifiesto = {}
    for e in opf.iter():
        if _local(e.tag) == 'item' and e.get('id'):
            manifiesto[e.get('id')] = (e.get('href') or '', e.get('properties') or '')
    spine_ids, id_ncx = [], None
    for e in opf.iter():
        if _local(e.tag) == 'spine':
            id_ncx = e.get('toc')
            spine_ids = [r.get('idref') for r in _hijos(e, 'itemref')]
    return os.path.dirname(ruta_opf), manifiesto, spine_ids, id_ncx


def _tiene_drm(z):
    """¿El EPUB cifra capítulos (DRM)? La ofuscación de fuentes también usa
    encryption.xml y es normal: solo cuenta si el cifrado afecta a XHTML/HTML."""
    if 'META-INF/encryption.xml' not in z.namelist():
        return False
    try:
        raiz = _parse_xml(z.read('META-INF/encryption.xml'))
    except Exception:
        return False
    return any((e.get('URI') or '').casefold().endswith(('.xhtml', '.html', '.htm'))
               for e in raiz.iter())


def _resolver(base, href):
    ruta, _, fragmento = unquote(href).partition('#')
    return _ruta_zip(base, ruta) if ruta else '', fragmento


def entradas_epub(ruta):
    """Entradas del índice con su sitio en el libro: nivel, título, documento del lomo y ancla."""
    with zipfile.ZipFile(ruta) as z:
        if _tiene_drm(z):
            raise ValueError('el EPUB está protegido con DRM y no deja leer su texto')
        nombres = set(z.namelist())
        base, manifiesto, spine_ids, id_ncx = _manifiesto_y_spine(z)
        por_ruta = {}
        for i, idref in enumerate(spine_ids):
            if idref in manifiesto:
                por_ruta[_ruta_zip(base, manifiesto[idref][0])] = i
        crudas, base_indice = [], base
        for href, props in manifiesto.values():
            if 'nav' in props.split():
                ruta_nav = _ruta_zip(base, href)
                crudas = _entradas_nav(_parse_xml(z.read(ruta_nav)))
                if crudas:
                    base_indice = os.path.dirname(ruta_nav)  # los href se resuelven desde el nav
                    break
        if not crudas and id_ncx in manifiesto:
            ruta_ncx = _ruta_zip(base, manifiesto[id_ncx][0])
            crudas = _entradas_ncx(_parse_xml(z.read(ruta_ncx)))
            if crudas:
                base_indice = os.path.dirname(ruta_ncx)
        if crudas:
            entradas = []
            for nivel, titulo, href in crudas:
                interna, fragmento = _resolver(base_indice, href)
                entradas.append({'nivel': nivel, 'titulo': titulo, 'spine': por_ruta.get(interna, -1),
                                 'fragmento': fragmento})
            return entradas
        entradas = []
        for i, idref in enumerate(spine_ids):
            if idref not in manifiesto:
                continue
            interna = _ruta_zip(base, manifiesto[idref][0])
            if interna not in nombres:
                continue
            doc = _parse_xml(z.read(interna))
            titulo = ''
            for e in doc.iter():  # primero los encabezados del cuerpo; <title> solo si no hay
                if _local(e.tag) in ('h1', 'h2', 'h3', 'h4', 'h5', 'h6'):
                    titulo = _texto(e)
                    if titulo:
                        break
            if not titulo:
                for e in doc.iter():
                    if _local(e.tag) == 'title':
                        titulo = _texto(e)
                        break
            entradas.append({'nivel': 0, 'titulo': titulo or f'Sección {i + 1}', 'spine': i, 'fragmento': ''})
        return entradas


def entradas_pdf(ruta):
    """Entradas de un PDF con su página (0-based). Los marcadores sin destino
    (página 0, -1 o fuera del documento) se descartan: no llevan a ningún sitio."""
    import pymupdf
    with pymupdf.open(ruta) as doc:
        total = len(doc)
        return [{'nivel': max(nivel - 1, 0), 'titulo': titulo, 'pagina': pagina - 1}
                for nivel, titulo, pagina in doc.get_toc() if 1 <= pagina <= total]


_ENCABEZADO_MD = re.compile(r'^(#{1,6})\s+(.+?)\s*#*\s*$')
_ENCABEZADO_TEXTO = re.compile(r'^\s*(cap[ií]tulo|parte|secci[oó]n|libro|pr[oó]logo|ep[ií]logo|introducci[oó]n|'
                               r'conclusi[oó]n|ap[eé]ndice)\b', re.I)


def leer_texto(ruta):
    datos = open(ruta, 'rb').read()
    if datos[:2] in (b'\xff\xfe', b'\xfe\xff'):  # el «Unicode» del Bloc de notas
        return datos.decode('utf-16', 'replace').lstrip('\ufeff')
    for codificacion in ('utf-8-sig', 'utf-8', 'cp1252'):
        try:
            return datos.decode(codificacion)
        except UnicodeDecodeError:
            continue
    return datos.decode('utf-8', 'replace')


def entradas_texto(ruta):
    """Capítulos de un Markdown o texto plano: sus encabezados (#, ##…) o líneas
    tipo «Capítulo N». Si no hay ninguno, el documento entero como una entrada."""
    lineas = leer_texto(ruta).splitlines()
    marcas, en_codigo = [], False
    for n, linea in enumerate(lineas):
        if linea.lstrip().startswith(('```', '~~~')):
            en_codigo = not en_codigo
            continue
        if en_codigo:
            continue
        m = _ENCABEZADO_MD.match(linea)
        if m:
            marcas.append((len(m.group(1)) - 1, m.group(2).strip(), n))
    if not marcas:
        for n, linea in enumerate(lineas):
            if _parece_encabezado(linea):
                marcas.append((0, linea.strip(), n))
    if not marcas:
        titulo = os.path.splitext(os.path.basename(ruta))[0]
        return [{'nivel': 0, 'titulo': titulo, 'linea': 0}]
    return [{'nivel': nivel, 'titulo': titulo, 'linea': n} for nivel, titulo, n in marcas]


def _parece_encabezado(linea):
    """«CAPÍTULO 1», «Parte I», «Libro segundo»… pero no prosa como «parte de la casa».

    Tras la palabra clave debe venir, en menos de 8 palabras y sin punto final de
    frase: nada, un número, un ordinal (primero, segunda, I, IV…) o texto en mayúsculas."""
    if len(linea) >= 120 or linea.rstrip().endswith('.'):
        return False
    m = _ENCABEZADO_TEXTO.match(linea)
    if not m:
        return False
    resto = linea[m.end():].strip(' .:-–—')
    if len(linea.split()) > 8:
        return False
    if not resto:
        return True
    primero = resto.split()[0].strip('.,:;')
    ordinales = {'i', 'ii', 'iii', 'iv', 'v', 'vi', 'vii', 'viii', 'ix', 'x',
                 'primero', 'primera', 'segundo', 'segunda', 'tercero', 'tercera',
                 'cuarto', 'cuarta', 'quinto', 'quinta', 'sexto', 'sexta', 'séptimo',
                 'séptima', 'octavo', 'octava', 'noveno', 'novena', 'décimo', 'décima'}
    return primero[0].isdigit() or _sin_tildes(primero).casefold() in ordinales or resto.isupper()


def texto_capitulo_texto(ruta, entradas, i):
    lineas = leer_texto(ruta).splitlines()
    ini, fin = entradas[i], _siguiente_tras(entradas, i)
    hasta = fin['linea'] if fin is not None else len(lineas)
    cuerpo, en_codigo = [], False
    for linea in lineas[ini['linea']:hasta]:
        if linea.lstrip().startswith(('```', '~~~')):
            en_codigo = not en_codigo
            cuerpo.append(linea)
            continue
        marca = _ENCABEZADO_MD.match(linea) if not en_codigo else None
        cuerpo.append(marca.group(2) if marca else linea)  # sin los # del Markdown
    return _con_titulo(ini['titulo'], '\n'.join(cuerpo).strip())


class _BloquesHTML(HTMLParser):
    """Convierte un HTML suelto (no necesariamente XML) en bloques de texto y encabezados."""

    _BLOQUES = {'p', 'div', 'li', 'blockquote', 'pre', 'tr', 'td', 'th', 'figcaption', 'dt', 'dd',
                'caption', 'br', 'section', 'article', 'header', 'footer', 'table'}
    _ENCABEZADOS = {'h1', 'h2', 'h3', 'h4', 'h5', 'h6'}

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.bloques = []  # (tipo, nivel, texto)
        self.actual = []
        self.encabezado = None
        self.saltar = 0

    def _cerrar(self):
        texto = ' '.join(''.join(self.actual).split())
        if texto:
            self.bloques.append(('p', 0, texto))
        self.actual = []

    def handle_starttag(self, tag, attrs):
        tag = tag.lower()
        if tag in ('script', 'style', 'head'):
            self.saltar += 1
            return
        if self.saltar:
            return
        if tag == 'br':
            if self.encabezado is not None:
                self.actual.append(' ')
            else:
                self._cerrar()
            return
        if tag in self._ENCABEZADOS and self.encabezado is None:
            self._cerrar()
            self.encabezado = tag
        elif tag in self._BLOQUES and self.encabezado is None:
            self._cerrar()

    def handle_endtag(self, tag):
        tag = tag.lower()
        if tag in ('script', 'style', 'head'):
            self.saltar = max(0, self.saltar - 1)
            return
        if self.saltar:
            return
        if tag == self.encabezado:
            texto = ' '.join(''.join(self.actual).split())
            if texto:
                self.bloques.append(('h', int(tag[1]), texto))
            self.actual = []
            self.encabezado = None
        elif tag in self._BLOQUES and tag != 'br' and self.encabezado is None:
            self._cerrar()

    def handle_data(self, data):
        if not self.saltar:
            self.actual.append(data)

    def close(self):
        super().close()
        self._cerrar()


def _bloques_html(ruta):
    lector = _BloquesHTML()
    lector.feed(leer_texto(ruta))
    lector.close()
    return lector.bloques


def entradas_html(ruta):
    """Capítulos de un HTML: sus encabezados; si no hay, el documento entero."""
    bloques = _bloques_html(ruta)
    entradas = [{'nivel': nivel - 1, 'titulo': texto, 'bloque': k}
                for k, (tipo, nivel, texto) in enumerate(bloques) if tipo == 'h']
    if not entradas:
        entradas = [{'nivel': 0, 'titulo': os.path.splitext(os.path.basename(ruta))[0], 'bloque': 0}]
    return entradas


def texto_capitulo_html(ruta, entradas, i):
    bloques = _bloques_html(ruta)
    ini, fin = entradas[i], _siguiente_tras(entradas, i)
    hasta = fin['bloque'] if fin is not None else len(bloques)
    textos = [texto for _tipo, _nivel, texto in bloques[ini['bloque']:hasta]]
    return _con_titulo(ini['titulo'], '\n\n'.join(textos))


def entradas_de(ruta):
    extension = os.path.splitext(ruta)[1].casefold()
    if extension == '.epub':
        return entradas_epub(ruta)
    if extension == '.pdf':
        return entradas_pdf(ruta)
    if extension in ('.html', '.htm', '.xhtml'):
        return entradas_html(ruta)
    if extension in ('.md', '.markdown', '.txt', '.text'):
        return entradas_texto(ruta)
    raise ValueError(f'Este copiador lee EPUB, PDF, Markdown, texto y HTML; '
                     f'«{os.path.basename(ruta)}» es «{extension or "sin extensión"}».')


def _siguiente_tras(entradas, i, valida=None):
    """La primera entrada posterior que cierra el capítulo: misma jerarquía o más arriba.
    Así, elegir un capítulo padre incluye sus secciones; elegir una sección para en su siguiente.
    Con `valida` se saltan las entradas sin sitio real en el libro (no deben cortar el capítulo)."""
    for e in entradas[i + 1:]:
        if e['nivel'] <= entradas[i]['nivel'] and (valida is None or valida(e)):
            return e
    return None


_BLOQUES = {'p', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'li', 'blockquote', 'pre', 'tr', 'td', 'th',
            'figcaption', 'dt', 'dd', 'caption', 'div', 'section', 'article'}
_SALTAR = {'script', 'style', 'head'}


def _buscar_ancla(raiz, fragmento):
    if not fragmento:
        return None
    for e in raiz.iter():
        if e.get('id') == fragmento or e.get('name') == fragmento:
            return e
    return None


def _extraer_texto(raiz, ancla_ini, ancla_fin):
    """Texto entre dos anclas (inclusive/exclusive) de un documento XHTML, por bloques."""
    trozos, actual = [], []
    activo, parar = ancla_ini is None, False

    def cerrar():
        texto = ' '.join(''.join(actual).split())
        if texto:
            trozos.append(texto)
        actual.clear()

    def recorrer(nodo):
        nonlocal activo, parar
        if parar or not isinstance(nodo.tag, str):
            return
        if ancla_fin is not None and nodo is ancla_fin:
            activo, parar = False, True
            return
        if ancla_ini is not None and nodo is ancla_ini:
            activo = True
        tag = _local(nodo.tag)
        if tag in _SALTAR:
            return
        if tag == 'br':
            if activo:
                cerrar()
            return
        es_bloque = tag in _BLOQUES
        if es_bloque and activo:
            cerrar()
        if activo and nodo.text:
            actual.append(nodo.text)
        for hijo in nodo:
            recorrer(hijo)
            if parar:
                break
            if activo and hijo.tail:
                actual.append(hijo.tail)
        if es_bloque and activo:
            cerrar()

    recorrer(raiz)
    cerrar()
    return '\n\n'.join(trozos)


def limpiar_texto(texto):
    """Quita caracteres invisibles que ensucian el pegado: guiones suaves (U+00AD),
    marca de orden de byte (U+FEFF) y espacios duros (U+00A0)."""
    return (texto.replace('\u00ad', '').replace('\ufeff', '')
            .replace('\u00a0', ' ').replace('\r\n', '\n').replace('\r', '\n'))


def _con_titulo(titulo, texto):
    if not texto:
        return titulo
    primer_bloque = ' '.join(texto.split('\n\n', 1)[0].split())
    mismo = _sin_tildes(primer_bloque).casefold() == _sin_tildes(' '.join(titulo.split())).casefold()
    return texto if mismo else f'{titulo}\n\n{texto}'


def _normalizar(texto):
    return _sin_tildes(' '.join(texto.split())).casefold()


def _tokens(texto):
    return {t for t in re.split(r'\W+', _sin_tildes(texto).casefold()) if t}


def _ancla_por_titulo(raiz, titulo):
    """El elemento del documento que es el comienzo de esta entrada, buscado por su texto.

    El título del índice y el encabezado del cuerpo no siempre coinciden («Capítulo 2»
    en el índice, «2. Capítulo segundo» en el cuerpo, o el mismo con «.» al final):
    se acepta el elemento cuyos tokens contienen los del título (o al revés), prefiriendo
    encabezados. Si no se encuentra con claridad, None: quien llama decide (nunca copiar
    del capítulo anterior en silencio)."""
    objetivo = _normalizar(titulo)
    tokens_obj = _tokens(titulo)
    if not objetivo or not tokens_obj:
        return None
    mejor, mejor_score = None, 0.0
    for etiquetas in (('h1', 'h2', 'h3', 'h4', 'h5', 'h6'), ('p', 'div', 'strong', 'b')):
        for e in raiz.iter():
            if _local(e.tag) not in etiquetas:
                continue
            texto_e = _normalizar(_texto(e))
            if not texto_e:
                continue
            if texto_e == objetivo:
                return e
            tokens_e = _tokens(texto_e)
            if not tokens_e:
                continue
            comun = len(tokens_obj & tokens_e)
            score = comun / min(len(tokens_obj), len(tokens_e))
            if score > mejor_score:
                mejor, mejor_score = e, score
    return mejor if mejor_score >= 0.6 else None


def _desde_el_principio(entradas, i):
    """Si la entrada no tiene destino propio pero sus hijos sí (un «Parte I» con
    <span>), devuelve el índice del primer hijo con sitio real."""
    for j in range(i + 1, len(entradas)):
        if entradas[j]['nivel'] <= entradas[i]['nivel']:
            break
        if entradas[j].get('spine', -1) >= 0:
            return j
    return None


def _extraer_epub(ruta, ini, fin):
    """Texto entre dos entradas del índice de un EPUB, sin añadir el título."""
    with zipfile.ZipFile(ruta) as z:
        base, manifiesto, spine_ids, _id_ncx = _manifiesto_y_spine(z)
        documentos = [_ruta_zip(base, manifiesto[r][0]) for r in spine_ids if r in manifiesto]
        if fin is None:
            ultimo = len(documentos) - 1
        else:
            # El siguiente capítulo empieza dentro de ese documento: su documento se abre
            # y se corta en su ancla o en su título; si no se encontrara, se descarta.
            ultimo = fin['spine']
        partes = []
        for s in range(ini['spine'], ultimo + 1):
            if s < 0 or s >= len(documentos) or documentos[s] not in z.namelist():
                continue
            raiz = _parse_xml(z.read(documentos[s]))
            ini_el = fin_el = None
            if s == ini['spine']:
                ini_el = _buscar_ancla(raiz, ini['fragmento'])
                if ini_el is None:
                    ini_el = _ancla_por_titulo(raiz, ini['titulo'])
            if fin is not None and s == fin['spine']:
                fin_el = _buscar_ancla(raiz, fin['fragmento'])
                if fin_el is None:
                    fin_el = _ancla_por_titulo(raiz, fin['titulo'])
            if fin is not None and s == fin['spine'] and fin_el is None:
                if s == ini['spine']:
                    raise ValueError('no se puede separar este capítulo del siguiente dentro del mismo '
                                     'documento (los títulos del índice no coinciden con los encabezados)')
                # El siguiente capítulo está en este documento pero no se le encuentra:
                # se copia solo la cola anterior a su primer encabezado, sin arrastrar el suyo.
                fin_el = next((e for e in raiz.iter()
                               if _local(e.tag) in ('h1', 'h2', 'h3', 'h4', 'h5', 'h6')), None)
                if fin_el is None:
                    continue
            if s == ini['spine'] and ini_el is None:
                if ini['fragmento'] or ini['spine'] > 0:
                    raise ValueError('no se encontró el comienzo del capítulo en el documento '
                                     '(su entrada del índice apunta a un ancla que no existe)')
            texto = _extraer_texto(raiz, ini_el, fin_el)
            if texto:
                partes.append(texto)
    return '\n\n'.join(partes)


def texto_capitulo_epub(ruta, entradas, i):
    ini = entradas[i]
    fin = _siguiente_tras(entradas, i, valida=lambda e: e.get('spine', -1) >= 0)
    if ini.get('spine', -1) < 0:
        hijo = _desde_el_principio(entradas, i)
        if hijo is None:
            return ini['titulo']
        texto = _extraer_epub(ruta, entradas[hijo], fin)
        return _con_titulo(ini['titulo'], texto)
    return _con_titulo(ini['titulo'], _extraer_epub(ruta, ini, fin))


def _rect_titulo(pagina, titulo, desde=None, exigir_todo=False):
    """Dónde está el título en la página.

    El título del marcador y el encabezado del cuerpo no siempre coinciden
    («Capítulo 2» frente a «2. Capítulo segundo», o partido en dos líneas).
    Se buscan candidatos (título completo, su principio, su palabra más larga)
    y se puntúa cada aparición: primero la grafía exacta, después cuántas
    palabras del título contiene y por último el tamaño de letra (los
    encabezados van en letra mayor que el cuerpo). Con `exigir_todo` solo
    valen apariciones que contienen todas las palabras del título: así la
    cabecera del capítulo siguiente no se confunde con la de este.
    Devuelve [rect] o []."""
    candidatos = [titulo]
    if len(titulo) > 40:
        candidatos.append(titulo[:40].rsplit(' ', 1)[0])
    palabras = titulo.split()
    if len(palabras) > 3:
        candidatos.append(' '.join(palabras[:4]))
    largas = [p for p in palabras if len(p) >= 5]
    if largas:
        candidatos.append(max(largas, key=len))
    objetivo = {t for t in re.split(r'\W+', _sin_tildes(titulo).casefold()) if t}
    mejor, mejor_puntos, datos_pagina = None, None, None
    for candidato in candidatos:
        if not candidato.strip():
            continue
        try:
            rects = pagina.search_for(candidato)[:20]
        except Exception:
            continue
        for r in rects:
            if desde is not None and r.y0 < desde:
                continue
            try:
                if datos_pagina is None:
                    datos_pagina = pagina.get_text('dict')
                centro = ((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2)
                linea_elegida = None
                for bloque in datos_pagina['blocks']:
                    for linea in bloque.get('lines', []):
                        lx0, ly0, lx1, ly1 = linea['bbox']
                        if lx0 - 2 <= centro[0] <= lx1 + 2 and ly0 - 2 <= centro[1] <= ly1 + 2:
                            linea_elegida = linea
                            break
                    if linea_elegida is not None:
                        break
                if linea_elegida is not None:
                    tamano = max((span['size'] for span in linea_elegida['spans']), default=0)
                    texto_r = ''.join(span['text'] for span in linea_elegida['spans']).strip()
                else:
                    tamano, texto_r = 0, pagina.get_text(clip=r).strip()
            except Exception:
                tamano, texto_r = 0, ''
            tokens_r = {t for t in re.split(r'\W+', _sin_tildes(texto_r).casefold()) if t}
            solape = len(objetivo & tokens_r) / len(objetivo) if objetivo else 0
            if exigir_todo and solape < 1.0:
                continue
            exacta = 1 if texto_r.strip() == titulo.strip() else 0
            puntos = (exacta, solape, round(tamano, 1))
            if mejor_puntos is None or puntos > mejor_puntos:
                mejor, mejor_puntos = r, puntos
    return [mejor] if mejor is not None else []


def _texto_pagina(doc, p, titulo_ini=None, titulo_fin=None):
    """Texto de una página; si se da el título del capítulo que empieza (o del que
    cierra) en ella, se recorta hasta ese título en vez de copiar la página entera.
    Solo recorta en apariciones que contienen todas las palabras del título:
    la cabecera del capítulo siguiente no debe tomarse por la de este."""
    import pymupdf
    pagina = doc[p]
    arriba, abajo = pagina.rect.y0, pagina.rect.y1
    if titulo_ini:
        rects = _rect_titulo(pagina, titulo_ini, exigir_todo=True)
        if rects:
            arriba = rects[0].y0
    if titulo_fin:
        rects = _rect_titulo(pagina, titulo_fin, desde=arriba + 1, exigir_todo=True)
        if rects and rects[0].y0 > arriba:
            abajo = rects[0].y0
    if arriba <= pagina.rect.y0 and abajo >= pagina.rect.y1:
        return pagina.get_text('text', flags=pymupdf.TEXT_DEHYPHENATE).strip()
    recorte = pymupdf.Rect(pagina.rect.x0, arriba, pagina.rect.x1, abajo)
    return pagina.get_text('text', clip=recorte, flags=pymupdf.TEXT_DEHYPHENATE).strip()


def _unir_guiones(texto):
    """Deshace las palabras partidas al final de línea en un PDF: «pala-» + «bra» → «palabra».
    Solo cuando el guion va pegado a una letra y le sigue una minúscula, para no tocar
    listas ni guiones de diálogo."""
    return re.sub(r'(?<=[a-záéíóúüñ])-[ \t]*\n[ \t]*(?=[a-záéíóúüñ])', '', texto)


def texto_capitulo_pdf(ruta, entradas, i):
    import pymupdf
    ini = entradas[i]
    with pymupdf.open(ruta) as doc:
        fin = _siguiente_tras(entradas, i, valida=lambda e: 0 <= e['pagina'] < len(doc))
        if fin is None:
            hasta = len(doc) - 1
        elif fin['pagina'] == ini['pagina']:
            hasta = ini['pagina']  # el siguiente capítulo empieza en la misma página: se recorta por el título
            pagina_ini = doc[ini['pagina']]
            rect_ini = _rect_titulo(pagina_ini, ini['titulo'], exigir_todo=True)
            desde = rect_ini[0].y0 + 1 if rect_ini else None
            if not _rect_titulo(pagina_ini, fin['titulo'], desde=desde, exigir_todo=True):
                raise ValueError('no se puede separar este capítulo del siguiente en la misma página '
                                 '(los títulos del marcador no coinciden con los encabezados)')
        else:
            # La página donde empieza el siguiente también trae la cola de este:
            # se incluye recortada por su título; si no se encuentra, no se incluye.
            hasta = fin['pagina'] if _rect_titulo(doc[fin['pagina']], fin['titulo'], exigir_todo=True) else fin['pagina'] - 1
        partes = []
        for p in range(ini['pagina'], hasta + 1):
            if 0 <= p < len(doc):
                partes.append(_texto_pagina(doc, p,
                                            ini['titulo'] if p == ini['pagina'] else None,
                                            fin['titulo'] if fin is not None and fin['pagina'] == p else None))
    return _con_titulo(ini['titulo'], _unir_guiones('\n\n'.join(p for p in partes if p)))


def texto_capitulo(ruta, entradas, i):
    if 'pagina' in entradas[i]:
        return texto_capitulo_pdf(ruta, entradas, i)
    if 'linea' in entradas[i]:
        return texto_capitulo_texto(ruta, entradas, i)
    if 'bloque' in entradas[i]:
        return texto_capitulo_html(ruta, entradas, i)
    return texto_capitulo_epub(ruta, entradas, i)


def _entregar_texto(texto, ruta, titulo):
    """Limpia el texto, lo deja en el portapapeles y avisa. Devuelve True si copió."""
    texto = limpiar_texto(texto)
    try:
        al_portapapeles(texto)
    except Exception as e:
        avisar(f'No se pudo copiar al portapapeles:\n{e}')
        return False
    avisar(f'Capítulo copiado: {titulo}\n{len(texto)} caracteres · {os.path.basename(ruta)}')
    return True


def copiar_capitulo(ruta=None, indice=None, entradas=None):
    """Copia el texto completo de la entrada `indice` del índice. Devuelve True si copió."""
    ruta = ruta or libro_abierto()
    if not ruta or not os.path.isfile(ruta):
        avisar('No he podido saber qué libro tienes abierto en Sumatra.\n'
               'Abre el libro y vuelve a pulsar Ctrl+Alt+C.')
        return False
    try:
        entradas = entradas if entradas is not None else entradas_de(ruta)
        if indice is None or not (0 <= indice < len(entradas)):
            avisar(f'El índice de «{os.path.basename(ruta)}» tiene {len(entradas)} entradas: '
                   'elige una de la lista.')
            return False
        posicion = entradas[indice]
        sin_sitio = ('spine' in posicion and posicion['spine'] < 0) or \
                    ('pagina' in posicion and posicion['pagina'] < 0)
        if sin_sitio and ('pagina' in posicion or _desde_el_principio(entradas, indice) is None):
            avisar(f'«{posicion["titulo"]}» no apunta a contenido del libro.\n'
                   'Elige otra entrada del índice.')
            return False
        texto = texto_capitulo(ruta, entradas, indice)
    except Exception as e:
        avisar(f'No se pudo leer el capítulo de «{os.path.basename(ruta)}»:\n{e}')
        return False
    if not texto.strip() or texto.strip() == posicion['titulo'].strip():
        avisar(f'«{posicion["titulo"]}» no trae texto legible.\n'
               'Su entrada del índice no apunta a contenido copiable.')
        return False
    return _entregar_texto(texto, ruta, posicion['titulo'])


def _sin_tildes(texto):
    return ''.join(c for c in unicodedata.normalize('NFD', texto) if unicodedata.category(c) != 'Mn').casefold()


def _ventana_selector():
    """El HWND del selector de capítulos si ya hay uno abierto, para no abrir otro."""
    encontrada = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def revisar(hwnd, _parametro):
        largo = user32.GetWindowTextLengthW(hwnd)
        if largo > 0:
            buf = ctypes.create_unicode_buffer(largo + 1)
            user32.GetWindowTextW(hwnd, buf, largo + 1)
            if buf.value.startswith('Copiar capítulo'):
                encontrada.append(hwnd)
                return False
        return True

    user32.EnumWindows(revisar, 0)
    return encontrada[0] if encontrada else None


def _soltar_mutex_selector():
    global _MUTEX_SELECTOR
    if _MUTEX_SELECTOR:
        kernel32.CloseHandle(_MUTEX_SELECTOR)
        _MUTEX_SELECTOR = None


def elegir_capitulo(ruta=None):
    """Ventana con el índice completo: buscar, elegir una entrada y copiar su capítulo entero."""
    global _MUTEX_SELECTOR
    # Instancia única: si ya hay un selector (aunque aún esté arrancando), se trae al
    # frente en vez de abrir otra ventana. El mutex vive lo que vive este proceso.
    _MUTEX_SELECTOR = kernel32.CreateMutexW(None, False, 'SumatraLecturaSelectorCapitulo')
    if kernel32.GetLastError() == 183:  # ERROR_ALREADY_EXISTS
        for _ in range(30):
            abierto = _ventana_selector()
            if abierto:
                user32.ShowWindow(abierto, 9)  # SW_RESTORE: si estaba minimizado, vuelve
                user32.SetForegroundWindow(abierto)  # y si ya estaba, se pone delante
                break
            time.sleep(0.1)
        _soltar_mutex_selector()
        return True
    ruta = ruta or libro_abierto()
    if not ruta or not os.path.isfile(ruta):
        avisar('No he podido saber qué libro tienes abierto en Sumatra.\n'
               'Abre el libro y vuelve a pulsar Ctrl+Alt+C.')
        _soltar_mutex_selector()
        return False
    try:
        entradas = entradas_de(ruta)
    except Exception as e:
        avisar(f'No se pudo leer el índice de «{os.path.basename(ruta)}»:\n{e}')
        _soltar_mutex_selector()
        return False
    if not entradas:
        avisar(f'«{os.path.basename(ruta)}» no trae índice de capítulos.')
        _soltar_mutex_selector()
        return False
    import tkinter as tk
    ventana = tk.Tk()
    ventana.title(f'Copiar capítulo — {os.path.basename(ruta)}')
    ancho, alto = 560, 440
    x = max(0, (ventana.winfo_screenwidth() - ancho) // 2)
    y = max(0, (ventana.winfo_screenheight() - alto) // 2)
    ventana.geometry(f'{ancho}x{alto}+{x}+{y}')
    ventana.attributes('-topmost', True)
    buscador = tk.Entry(ventana, font=('Segoe UI', 12))
    buscador.pack(fill='x', padx=10, pady=(10, 6))
    lista = tk.Listbox(ventana, font=('Segoe UI', 11), activestyle='none', highlightthickness=0)
    lista.pack(fill='both', expand=True, padx=10, pady=(0, 4))
    tk.Label(ventana, text='Escribe para buscar · ↑↓ para moverte · Enter copia el capítulo · Esc cierra',
             font=('Segoe UI', 9), fg='#666666').pack(pady=(0, 8))
    visibles, elegido, _tocado = [], [], []

    def mostrar(filtro=''):
        lista.delete(0, 'end')
        visibles.clear()
        aguja = _sin_tildes(filtro)
        for i, e in enumerate(entradas):
            if aguja and aguja not in _sin_tildes(e['titulo']):
                continue
            visibles.append(i)
            lista.insert('end', '  ' * e['nivel'] + e['titulo'])
        if visibles:
            lista.selection_set(0)
        else:
            lista.insert('end', '(sin resultados)')

    def aceptar(_evento=None):
        if not visibles:
            return
        sel = lista.curselection()
        indice = visibles[sel[0]] if sel else visibles[0]
        try:
            texto = texto_capitulo(ruta, entradas, indice)
        except Exception as e:
            avisar(f'No se pudo leer el capítulo de «{os.path.basename(ruta)}»:\n{e}')
            return
        if not texto.strip() or texto.strip() == entradas[indice]['titulo'].strip():
            avisar(f'«{entradas[indice]["titulo"]}» no trae texto legible.\n'
                   'Elige otra entrada del índice.')
            return
        elegido.append((indice, texto))
        ventana.destroy()

    def mover(delta):
        if not visibles:
            return
        sel = lista.curselection()
        nuevo = max(0, min(len(visibles) - 1, (sel[0] if sel else 0) + delta))
        lista.selection_clear(0, 'end')
        lista.selection_set(nuevo)
        lista.see(nuevo)  # sin quitarle el foco al buscador: se sigue escribiendo

    buscador.bind('<KeyRelease>', _al_escribir)
    buscador.bind('<Return>', aceptar)
    buscador.bind('<Down>', lambda _e: mover(1))
    buscador.bind('<Up>', lambda _e: mover(-1))
    lista.bind('<Return>', aceptar)
    lista.bind('<Double-Button-1>', aceptar)
    ventana.bind('<Escape>', lambda _e: ventana.destroy())
    ventana.bind('<Button-1>', lambda _e: _tocado.append(True))

    def _tecla_en_la_ventana(evento):
        """Si el foco se quedó en la lista o en la ventana y no en el buscador, lo que
        se escribe se manda al buscador igualmente: escribir siempre busca."""
        _tocado.append(True)
        if evento.widget is buscador:
            return
        if evento.widget is lista and evento.keysym in ('Up', 'Down'):
            return  # la lista ya se mueve sola con ↑/↓
        if evento.keysym in ('Up', 'Down'):
            mover(1 if evento.keysym == 'Down' else -1)
            return 'break'
        if evento.keysym in ('Return', 'KP_Enter'):
            aceptar()
            return 'break'
        if evento.char and evento.char.isprintable():
            buscador.focus_set()
            buscador.insert('end', evento.char)
            mostrar(buscador.get())
            return 'break'

    ventana.bind('<Key>', _tecla_en_la_ventana)
    mostrar()

    def _al_frente(restantes=20):
        # Al abrirse con otra ventana delante, Windows puede dejar la nuestra minimizada
        # o sin el foco de teclado, y Tk tiende a re-minimizarla si la activación falla.
        # Se vigila unos segundos, pero se para en cuanto la ventana está al frente
        # de verdad o el usuario toca algo (nada de pelear con quien ya la usa).
        if _tocado:
            return
        try:
            ventana.state('normal')
            ventana.lift()
            ventana.focus_force()
            hwnd = int(ventana.wm_frame(), 16)  # el HWND de la ventana, no el del lienzo interno
            user32.ShowWindow(hwnd, 9)  # SW_RESTORE
            user32.BringWindowToTop(hwnd)
            user32.SetForegroundWindow(hwnd)
            buscador.focus_force()
            if user32.GetForegroundWindow() == hwnd:
                return
        except Exception:
            pass
        if restantes > 0:
            ventana.after(250, lambda: _al_frente(restantes - 1))

    ventana.after(30, _al_frente)
    ventana.mainloop()
    # Soltar el mutex antes del aviso: así Ctrl+Alt+C vuelve a responder al instante,
    # sin esperar los 2,5 s que el aviso está en pantalla.
    _soltar_mutex_selector()
    if elegido:
        _entregar_texto(elegido[0][1], ruta, entradas[elegido[0][0]]['titulo'])
    return True


# ------------------------------------------------------------------ portapapeles y aviso

CF_UNICODETEXT = 13
GMEM_MOVEABLE = 0x0002


def al_portapapeles(texto, intentos=8):
    """Deja `texto` en el portapapeles. Otros programas lo bloquean a ratos:
    se reintenta un poco antes de rendirse."""
    abierto = False
    for intento in range(intentos):
        if user32.OpenClipboard(None):
            abierto = True
            break
        time.sleep(0.05 * (intento + 1))
    if not abierto:
        raise OSError('Otro programa está usando el portapapeles; prueba otra vez.')
    try:
        user32.EmptyClipboard()
        datos = texto.encode('utf-16-le') + b'\x00\x00'
        memoria = kernel32.GlobalAlloc(GMEM_MOVEABLE, len(datos))
        if not memoria:
            raise OSError('Sin memoria para el portapapeles')
        puntero = kernel32.GlobalLock(memoria)
        ctypes.memmove(puntero, datos, len(datos))
        kernel32.GlobalUnlock(memoria)
        if not user32.SetClipboardData(CF_UNICODETEXT, memoria):
            kernel32.GlobalFree(memoria)
            raise OSError('Windows no aceptó el texto en el portapapeles')
    finally:
        user32.CloseClipboard()


def registrar(mensaje):
    """Una línea en copiar_indice.log (carpeta TEMP): el demonio no tiene consola, así se ve qué pasó."""
    try:
        with open(os.path.join(os.environ.get('TEMP', '.'), 'copiar_indice.log'), 'a', encoding='utf-8') as f:
            f.write(time.strftime('%H:%M:%S ') + str(mensaje) + '\n')
    except Exception:
        pass


def avisar(mensaje, titulo='Sumatra Lectura'):
    registrar('aviso: ' + str(mensaje).replace('\n', ' | '))
    """Una ventanita que se cierra sola a los 2,5 s (MessageBoxTimeout)."""
    user32.MessageBoxTimeoutW(None, mensaje, titulo, 0x40000 | 0x40, 0, 2500)


def copiar(ruta=None):
    """Copia solo los títulos del índice de `ruta` (o del libro abierto). Devuelve True si copió."""
    ruta = ruta or libro_abierto()
    if not ruta or not os.path.isfile(ruta):
        avisar('No he podido saber qué libro tienes abierto en Sumatra.\n'
               'Abre el libro y vuelve a pulsar Ctrl+Alt+T.')
        return False
    try:
        texto = a_texto([(e['nivel'], e['titulo']) for e in entradas_de(ruta)])
    except Exception as e:
        avisar(f'No se pudo leer el índice de «{os.path.basename(ruta)}»:\n{e}')
        return False
    if not texto:
        avisar(f'«{os.path.basename(ruta)}» no trae índice de capítulos.')
        return False
    try:
        al_portapapeles(texto)
    except Exception as e:
        avisar(f'No se pudo copiar al portapapeles:\n{e}')
        return False
    entradas = texto.count('\n') + 1
    avisar(f'Índice copiado: {entradas} entradas\n{os.path.basename(ruta)}')
    return True


# ------------------------------------------------------------------ anticlick en el índice de Sumatra

_GANCHO = None
_HOOK = None


class _MSLLHOOKSTRUCT(ctypes.Structure):
    _fields_ = [('pt', wintypes.POINT), ('mouseData', wintypes.DWORD), ('flags', wintypes.DWORD),
                ('time', wintypes.DWORD), ('dwExtraInfo', ctypes.c_void_p)]


def _normalizar_para_ocr(texto):
    limpio = ''.join(c if (c.isalnum() or c.isspace()) else ' ' for c in _sin_tildes(texto))
    return ' '.join(limpio.split()).casefold()


def _mejor_coincidencia(texto_ocr, titulos):
    """La entrada del índice que mejor casa con el texto leído en la fila pulsada.

    El OCR de la fila es un prefijo truncado del título (el lateral lo corta), así
    que además de la ratio completa se puntúa contra el principio del título."""
    ocr = _normalizar_para_ocr(texto_ocr)
    partes = ocr.split()
    if len(partes) > 1 and len(partes[0]) == 1 and partes[1][:1].isdigit():
        ocr = ' '.join(partes[1:])  # el «V»/«>» del triángulo de despliegue leído como letra
    if len(ocr) < 3:
        return None, 0.0
    mejor, mejor_puntos = None, 0.0
    for i, titulo in enumerate(titulos):
        tn = _normalizar_para_ocr(titulo)
        puntos = difflib.SequenceMatcher(None, ocr, tn).ratio()
        if len(tn) > len(ocr):
            puntos = max(puntos, difflib.SequenceMatcher(None, ocr, tn[:len(ocr)]).ratio())
        if tn.startswith(ocr):
            puntos = max(puntos, 0.92)
        elif ocr in tn:
            puntos = max(puntos, 0.85)
        if puntos > mejor_puntos:
            mejor, mejor_puntos = i, puntos
    return (mejor, mejor_puntos) if mejor_puntos >= 0.62 else (None, mejor_puntos)


def emparejar_fila(texto_fila, posicion, total_filas, titulos):
    """Qué entrada del índice del libro es la fila pulsada en el lateral de Sumatra.

    `texto_fila` es el texto exacto de la fila (leído del propio árbol, sin OCR),
    `posicion` su lugar en el árbol (0, 1, 2… recorriéndolo entero, también lo contraído).
    Si el árbol tiene tantas filas como entradas y el texto coincide, vale la posición
    (así los títulos repetidos no se confunden); si no, se busca por el texto."""
    fila = _normalizar_para_ocr(texto_fila)
    # Sumatra a veces añade filas propias delante (en MD y HTML, una raíz con el nombre del
    # archivo): el desfase se deduce de cuántas filas sobran respecto al índice del libro.
    desfase = total_filas - len(titulos)
    if 0 <= desfase <= 3 and 0 <= posicion - desfase < len(titulos):
        propio = _normalizar_para_ocr(titulos[posicion - desfase])
        if fila and difflib.SequenceMatcher(None, fila, propio).ratio() >= 0.9:
            return posicion - desfase
    indice, _puntos = _mejor_coincidencia(texto_fila, titulos)
    return indice


# ------------------------------------------------------------------ leer el árbol de Sumatra

_k2 = ctypes.WinDLL('kernel32', use_last_error=True)
_u2 = ctypes.WinDLL('user32', use_last_error=True)  # copias propias: sus argtypes no tocan a las globales
_k2.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
_k2.OpenProcess.restype = wintypes.HANDLE
_k2.CloseHandle.argtypes = [wintypes.HANDLE]
_k2.VirtualAllocEx.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_size_t, wintypes.DWORD, wintypes.DWORD]
_k2.VirtualAllocEx.restype = ctypes.c_void_p
_k2.VirtualFreeEx.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_size_t, wintypes.DWORD]
_k2.WriteProcessMemory.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t,
                                   ctypes.POINTER(ctypes.c_size_t)]
_k2.ReadProcessMemory.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t,
                                  ctypes.POINTER(ctypes.c_size_t)]
_k2.IsWow64Process.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.BOOL)]
_u2.SendMessageTimeoutW.argtypes = [wintypes.HWND, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t,
                                    wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t)]
_u2.SendMessageTimeoutW.restype = ctypes.c_ssize_t
_u2.ScreenToClient.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]
_u2.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
_u2.GetWindowThreadProcessId.restype = wintypes.DWORD

TVM_GETNEXTITEM, TVM_HITTEST, TVM_GETITEMW = 0x110A, 0x1111, 0x113E
TVGN_NEXT, TVGN_PARENT, TVGN_CHILD, TVGN_ROOT = 1, 3, 4, 0
TVIF_TEXT, TVIF_HANDLE = 0x0001, 0x0010


class _TVHITTESTINFO(ctypes.Structure):
    _fields_ = [('pt', wintypes.POINT), ('flags', wintypes.UINT), ('hItem', ctypes.c_void_p)]


class _TVITEMW(ctypes.Structure):
    _fields_ = [('mask', wintypes.UINT), ('hItem', ctypes.c_void_p), ('state', wintypes.UINT),
                ('stateMask', wintypes.UINT), ('pszText', ctypes.c_void_p), ('cchTextMax', ctypes.c_int),
                ('iImage', ctypes.c_int), ('iSelectedImage', ctypes.c_int), ('cChildren', ctypes.c_int),
                ('lParam', ctypes.c_ssize_t)]


class _ArbolRemoto:
    """Habla con el SysTreeView32 (el índice) de Sumatra, que vive en otro proceso:
    reserva un trocito de memoria allí y le manda los mensajes estándar del árbol."""

    _TEXTO, _ITEM, _GOLPE, _CAR = 1024, 256, 0, 2048  # desplazamientos dentro del trozo

    def __init__(self, hwnd):
        if ctypes.sizeof(ctypes.c_void_p) != 8:
            raise OSError('Hace falta un Python de 64 bits.')
        self.hwnd = hwnd
        pid = wintypes.DWORD()
        _u2.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        # VM_OPERATION | VM_READ | VM_WRITE | QUERY_INFORMATION
        self.proceso = _k2.OpenProcess(0x0008 | 0x0010 | 0x0020 | 0x0400, False, pid.value)
        if not self.proceso:
            raise OSError('No puedo hablar con Sumatra (¿está abierto como administrador?).')
        wow = wintypes.BOOL()
        if _k2.IsWow64Process(self.proceso, ctypes.byref(wow)) and wow.value:
            _k2.CloseHandle(self.proceso)
            raise OSError('Este Sumatra es de 32 bits; hace falta el de 64.')
        self.memoria = _k2.VirtualAllocEx(self.proceso, None, 4096, 0x3000, 0x04)  # COMMIT|RESERVE, RW
        if not self.memoria:
            _k2.CloseHandle(self.proceso)
            raise OSError('Sumatra no me deja memoria para leer el índice.')

    def cerrar(self):
        if self.memoria:
            _k2.VirtualFreeEx(self.proceso, self.memoria, 0, 0x8000)  # MEM_RELEASE
            self.memoria = None
        if self.proceso:
            _k2.CloseHandle(self.proceso)
            self.proceso = None

    def _escribir(self, desplazamiento, estructura):
        escritos = ctypes.c_size_t()
        if not _k2.WriteProcessMemory(self.proceso, self.memoria + desplazamiento, ctypes.byref(estructura),
                                      ctypes.sizeof(estructura), ctypes.byref(escritos)):
            raise OSError('No pude escribir en Sumatra.')

    def _leer(self, desplazamiento, destino):
        leidos = ctypes.c_size_t()
        if not _k2.ReadProcessMemory(self.proceso, self.memoria + desplazamiento, ctypes.byref(destino),
                                     ctypes.sizeof(destino), ctypes.byref(leidos)):
            raise OSError('No pude leer de Sumatra.')

    def _mensaje(self, mensaje, wparam, lparam):
        resultado = ctypes.c_size_t()
        # 2 = SMTO_ABORTIFHUNG: si Sumatra no responde en 1,5 s, nos rendimos en vez de colgarnos.
        if not _u2.SendMessageTimeoutW(self.hwnd, mensaje, wparam, lparam, 2, 1500, ctypes.byref(resultado)):
            raise OSError('Sumatra no responde.')
        return resultado.value

    def _siguiente(self, banderas, item):
        return self._mensaje(TVM_GETNEXTITEM, banderas, item or 0) or None

    def filas(self, limite=50000):
        """Todos los items del árbol en el orden en que se ven (con las ramas contraídas)."""
        resultado, item = [], self._siguiente(TVGN_ROOT, None)
        while item and len(resultado) < limite:
            resultado.append(item)
            hijo = self._siguiente(TVGN_CHILD, item)
            if hijo:
                item = hijo
                continue
            while item:
                hermano = self._siguiente(TVGN_NEXT, item)
                if hermano:
                    item = hermano
                    break
                item = self._siguiente(TVGN_PARENT, item)
        return resultado

    def item_en(self, x, y):
        """El item bajo el punto de pantalla (x, y), o None."""
        punto = wintypes.POINT(x, y)
        _u2.ScreenToClient(self.hwnd, ctypes.byref(punto))
        golpe = _TVHITTESTINFO(punto, 0, None)
        self._escribir(self._GOLPE, golpe)
        self._mensaje(TVM_HITTEST, 0, self.memoria + self._GOLPE)
        self._leer(self._GOLPE, golpe)
        return golpe.hItem or None

    def texto(self, item):
        peticion = _TVITEMW(TVIF_TEXT | TVIF_HANDLE, item, 0, 0, self.memoria + self._TEXTO, 512, 0, 0, 0, 0)
        self._escribir(self._ITEM, peticion)
        buffer = (ctypes.c_wchar * 512)()
        self._escribir(self._TEXTO, buffer)  # a ceros, por si Sumatra no escribe nada
        self._mensaje(TVM_GETITEMW, 0, self.memoria + self._ITEM)
        self._leer(self._TEXTO, buffer)
        return buffer.value

    def fila_en(self, x, y):
        """(texto de la fila, su posición en el árbol, nº total de filas) bajo (x, y), o None."""
        item = self.item_en(x, y)
        if item is None:
            return None
        filas = self.filas()
        if item not in filas:
            return None
        return self.texto(item), filas.index(item), len(filas)


# ------------------------------------------------------------------ menú «Copiar capítulo»

_u2.CreatePopupMenu.restype = ctypes.c_void_p
_u2.AppendMenuW.argtypes = [ctypes.c_void_p, wintypes.UINT, ctypes.c_size_t, wintypes.LPCWSTR]
_u2.TrackPopupMenu.argtypes = [ctypes.c_void_p, wintypes.UINT, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                               ctypes.c_void_p, ctypes.c_void_p]
_u2.CreateWindowExW.argtypes = [wintypes.DWORD, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD,
                                ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                                ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
_u2.CreateWindowExW.restype = ctypes.c_void_p
_u2.DestroyWindow.argtypes = [ctypes.c_void_p]
_u2.DestroyMenu.argtypes = [ctypes.c_void_p]
_u2.SetForegroundWindow.argtypes = [ctypes.c_void_p]
_u2.PostMessageW.argtypes = [ctypes.c_void_p, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t]
_u2.GetForegroundWindow.restype = ctypes.c_void_p
_u2.GetWindowThreadProcessId.argtypes = [ctypes.c_void_p, ctypes.POINTER(wintypes.DWORD)]
_u2.AttachThreadInput.argtypes = [wintypes.DWORD, wintypes.DWORD, wintypes.BOOL]
_k2.GetCurrentThreadId.restype = wintypes.DWORD

MF_GRAYED, MF_SEPARATOR = 0x0001, 0x0800
TPM_RIGHTBUTTON, TPM_RETURNCMD = 0x0002, 0x0100
ID_COPIAR = 1

_menu_abierto = threading.Event()


def _titulo_corto(titulo, largo=48):
    titulo = ' '.join(titulo.split())
    return titulo if len(titulo) <= largo else titulo[:largo - 1] + '…'


def _mostrar_menu(x, y, titulo):
    """Menú emergente junto al cursor con «Copiar capítulo». True si lo eligió."""
    ventana = _u2.CreateWindowExW(0x80, 'STATIC', 'Sumatra Lectura', 0, 0, 0, 0, 0, None, None, None, None)
    menu = _u2.CreatePopupMenu()
    if not ventana or not menu:
        raise OSError('No pude crear el menú.')
    # Para que el menú se cierre al pulsar fuera, su ventana tiene que estar en primer plano:
    # Windows solo lo permite compartiendo la cola de entrada con quien lo está ahora.
    primer_plano = _u2.GetForegroundWindow()
    hilo_otro = _u2.GetWindowThreadProcessId(primer_plano, None) if primer_plano else 0
    hilo_propio = _k2.GetCurrentThreadId()
    unido = bool(hilo_otro and hilo_otro != hilo_propio and _u2.AttachThreadInput(hilo_otro, hilo_propio, True))
    try:
        _u2.SetForegroundWindow(ventana)
        _u2.AppendMenuW(menu, MF_GRAYED, 0, _titulo_corto(titulo))
        _u2.AppendMenuW(menu, MF_SEPARATOR, 0, None)
        _u2.AppendMenuW(menu, 0, ID_COPIAR, 'Copiar capítulo')
        eleccion = _u2.TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD, x, y, 0, ventana, None)
        _u2.PostMessageW(ventana, 0, 0, 0)  # WM_NULL: manda de verdad el menú a cerrarse
    finally:
        if unido:
            _u2.AttachThreadInput(hilo_otro, hilo_propio, False)
        _u2.DestroyMenu(menu)
        _u2.DestroyWindow(ventana)
    return eleccion == ID_COPIAR


def _anticlick_en_hilo(x, y, arbol, titulo_ventana):
    """Qué fila es, menú «Copiar capítulo» y, si lo eligen, copia ese capítulo."""
    try:
        ruta = libro_abierto(titulo=titulo_ventana)
        if not ruta:
            avisar('No he podido saber qué libro es este.\nAbre el libro en Sumatra y pulsa de nuevo.')
            return
        entradas = entradas_de(ruta)
        remoto = _ArbolRemoto(arbol)
        try:
            fila = remoto.fila_en(x, y)
        finally:
            remoto.cerrar()
        if fila is None:
            return  # clic en un hueco del lateral: nada que copiar
        texto, posicion, total = fila
        registrar(f'fila «{texto}» posición {posicion}/{total}')
        indice = emparejar_fila(texto, posicion, total, [e['titulo'] for e in entradas])
        if indice is None:
            if _normalizar_para_ocr(texto) == _normalizar_para_ocr(os.path.basename(ruta)):
                avisar('Esa fila es el libro entero.\nPulsa con el botón derecho sobre un capítulo.')
                return
            avisar(f'«{texto}» no es una entrada del índice de este libro.\n'
                   '(¿Tienes abierto Favoritos en vez del índice?)')
            return
        if _mostrar_menu(x, y, entradas[indice]['titulo']):
            copiar_capitulo(ruta, indice, entradas)
    except Exception as e:
        avisar(f'No se pudo copiar el capítulo:\n{e}')
    finally:
        _menu_abierto.clear()


def _arbol_bajo_el_cursor(x, y):
    """(ventana del árbol, título de la ventana de Sumatra) si el punto cae en el índice
    de una ventana de Sumatra; si no, None. Solo consulta, rápido: corre dentro del gancho."""
    try:
        arbol = user32.WindowFromPoint(wintypes.POINT(x, y))
        if not arbol:
            return None
        clase = ctypes.create_unicode_buffer(64)
        if not user32.GetClassNameW(arbol, clase, 64) or clase.value != 'SysTreeView32':
            return None
        raiz = user32.GetAncestor(arbol, 2)
        if not raiz or not user32.GetClassNameW(raiz, clase, 64) or clase.value != 'SUMATRA_PDF_FRAME':
            return None
        titulo = ctypes.create_unicode_buffer(512)
        user32.GetWindowTextW(raiz, titulo, 512)
        return arbol, titulo.value
    except Exception:
        return None


# El clic derecho son dos mensajes (bajar y soltar). Si solo nos tragamos el de bajar, el de
# soltar llega solo a Sumatra y a veces le saca su propio menú: hay que tragarse los dos.
_tragar_subida = False


def _procedimiento_gancho(codigo, wparam, lparam):
    global _tragar_subida
    try:
        if codigo == 0:
            if wparam == 0x0204 and not _menu_abierto.is_set():  # WM_RBUTTONDOWN
                info = ctypes.cast(lparam, ctypes.POINTER(_MSLLHOOKSTRUCT)).contents
                encontrado = _arbol_bajo_el_cursor(info.pt.x, info.pt.y)
                if encontrado:
                    registrar(f'clic derecho en el índice de Sumatra ({info.pt.x},{info.pt.y})')
                    _menu_abierto.set()
                    _tragar_subida = True
                    threading.Thread(target=_anticlick_en_hilo,
                                     args=(info.pt.x, info.pt.y, encontrado[0], encontrado[1]),
                                     daemon=True).start()
                    return 1  # el clic es nuestro: que no salga el menú de Sumatra
            elif wparam == 0x0205 and _tragar_subida:  # WM_RBUTTONUP
                _tragar_subida = False
                return 1
    except Exception as e:
        registrar(f'excepción en el gancho: {e!r}')
    return user32.CallNextHookEx(None, codigo, wparam, lparam)


def _instalar_gancho():
    """(Re)instala el gancho de ratón. Windows lo quita en silencio si alguna vez tarda
    demasiado; por eso el bucle principal lo reinstala cada minuto."""
    global _GANCHO, _HOOK
    if _GANCHO is None:
        _GANCHO = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, ctypes.c_int, wintypes.WPARAM, wintypes.LPARAM)(
            _procedimiento_gancho)
    nuevo = user32.SetWindowsHookExW(14, _GANCHO, kernel32.GetModuleHandleW(None), 0)  # WH_MOUSE_LL
    if nuevo and _HOOK:
        user32.UnhookWindowsHookEx(_HOOK)
    if nuevo:
        _HOOK = nuevo
    return bool(nuevo)

# ------------------------------------------------------------------ arranque

MOD_CONTROL, MOD_ALT, MOD_NOREPEAT = 0x0002, 0x0001, 0x4000
VK_C, WM_HOTKEY, WM_TIMER = 0x43, 0x0312, 0x0113


def esperar():
    """Escucha en segundo plano: clic derecho en el índice de Sumatra (menú «Copiar capítulo»)
    y Ctrl+Alt+C (abre el índice para elegir). Una sola instancia.

    El selector se lanza en un proceso hijo: así hereda el permiso de primer plano
    del atajo y su ventana no pelea con este bucle de mensajes."""
    import subprocess
    kernel32.CreateMutexW(None, False, 'SumatraLecturaCopiarIndice')
    if kernel32.GetLastError() == 183:  # ERROR_ALREADY_EXISTS
        return
    if not user32.RegisterHotKey(None, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_C):
        avisar('Ctrl+Alt+C ya lo usa otro programa; el anticlick sí queda activo.')
    if not _instalar_gancho():
        avisar('No pude vigilar el clic derecho en el índice de Sumatra.')
    registrar(f'demonio en marcha (pid {os.getpid()}), gancho: {bool(_HOOK)}')
    user32.SetTimer(None, 1, 60000, None)  # cada minuto: reinstalar el gancho por si Windows lo quitó
    mensaje = wintypes.MSG()
    guion = os.path.abspath(__file__)
    while user32.GetMessageW(ctypes.byref(mensaje), None, 0, 0) > 0:
        if mensaje.message == WM_HOTKEY:
            subprocess.Popen([sys.executable, guion, '--elegir'], cwd=os.path.dirname(guion))
        elif mensaje.message == WM_TIMER:
            _instalar_gancho()


def main(argv):
    if '--esperar' in argv:
        esperar()
        return 0
    ruta, indice = None, None
    resto = list(argv)
    if '--capitulo' in resto:
        j = resto.index('--capitulo')
        try:
            indice = int(resto[j + 1]) - 1
        except (IndexError, ValueError):
            avisar('Falta el número tras --capitulo (1-based, según el índice).')
            return 1
        del resto[j:j + 2]
    ruta = next((a for a in resto if not a.startswith('--')), None)
    if '--indice' in argv:
        return 0 if copiar(ruta) else 1
    if indice is not None:
        return 0 if copiar_capitulo(ruta, indice) else 1
    # Por defecto, lo que más se usa: elegir un capítulo y copiar su texto.
    return 0 if elegir_capitulo(ruta) else 1

if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
