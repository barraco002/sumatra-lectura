"""Prueba EN VIVO del anticlick con un Sumatra de verdad, en varios formatos.

No es parte de la suite (abre ventanas y necesita escritorio interactivo). Para cada libro:
abre Sumatra, lee las filas del lateral con el mismo código que usa el clic derecho, comprueba
que cada fila casa con su entrada y que copiar ese capítulo trae SU texto (y no el de otro);
y una vez por libro recorre el menú «Copiar capítulo» con el teclado.

    python pruebas\\vivo_sumatra.py [libro ...]      (sin argumentos: genera libros de ejemplo)

Hace falta el Python del sistema (con PyMuPDF). No mueve el ratón.
"""
import ctypes
import os
import subprocess
import sys
import tempfile
import threading
import time
import zipfile
from ctypes import wintypes

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, RAIZ)
import copiar_indice as ci  # noqa: E402

u = ctypes.windll.user32
SUMATRA = os.path.join(RAIZ, 'sumatra', 'SumatraPDF.exe')
CB = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
CAPS = 4


def centinela(n):
    return f'SENTINELA-CAPITULO-{n}'


def cuerpo(n):
    return ' '.join(f'Frase {k} del capítulo {n}. {centinela(n)}.' for k in range(1, 40))


def crear_libros(carpeta):
    rutas = []
    # Markdown
    p = os.path.join(carpeta, 'Libro de prueba md.md')
    open(p, 'w', encoding='utf-8').write(''.join(f'# Capítulo {n}\n\n{cuerpo(n)}\n\n' for n in range(1, CAPS + 1)))
    rutas.append(p)
    # Texto plano
    p = os.path.join(carpeta, 'Libro de prueba txt.txt')
    open(p, 'w', encoding='utf-8').write(''.join(f'Capítulo {n}\n\n{cuerpo(n)}\n\n' for n in range(1, CAPS + 1)))
    rutas.append(p)
    # HTML
    p = os.path.join(carpeta, 'Libro de prueba html.html')
    open(p, 'w', encoding='utf-8').write('<html><head><title>Prueba</title></head><body>' + ''.join(
        f'<h1>Capítulo {n}</h1><p>{cuerpo(n)}</p>' for n in range(1, CAPS + 1)) + '</body></html>')
    rutas.append(p)
    # EPUB con nav
    p = os.path.join(carpeta, 'Libro de prueba epub.epub')
    with zipfile.ZipFile(p, 'w') as z:
        z.writestr('mimetype', 'application/epub+zip', zipfile.ZIP_STORED)
        z.writestr('META-INF/container.xml',
                   '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
                   '<rootfiles><rootfile full-path="OEBPS/c.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
        items = ''.join(f'<item id="c{n}" href="c{n}.xhtml" media-type="application/xhtml+xml"/>' for n in range(1, CAPS + 1))
        refs = ''.join(f'<itemref idref="c{n}"/>' for n in range(1, CAPS + 1))
        z.writestr('OEBPS/c.opf',
                   '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="i">'
                   '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="i">x</dc:identifier>'
                   '<dc:title>Prueba</dc:title><dc:language>es</dc:language></metadata><manifest>'
                   '<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>'
                   f'{items}</manifest><spine>{refs}</spine></package>')
        lis = ''.join(f'<li><a href="c{n}.xhtml">Capítulo {n}</a></li>' for n in range(1, CAPS + 1))
        z.writestr('OEBPS/nav.xhtml',
                   '<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">'
                   f'<body><nav epub:type="toc"><ol>{lis}</ol></nav></body></html>')
        for n in range(1, CAPS + 1):
            z.writestr(f'OEBPS/c{n}.xhtml',
                       '<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head>'
                       f'<body><h1>Capítulo {n}</h1><p>{cuerpo(n)}</p></body></html>')
    rutas.append(p)
    # PDF con marcadores
    import pymupdf
    p = os.path.join(carpeta, 'Libro de prueba pdf.pdf')
    doc = pymupdf.open()
    toc = []
    for n in range(1, CAPS + 1):
        pagina = doc.new_page()
        pagina.insert_text((72, 90), f'Capítulo {n}', fontsize=24)
        pagina.insert_textbox(pymupdf.Rect(72, 120, 520, 760), cuerpo(n), fontsize=11)
        toc.append([1, f'Capítulo {n}', n])
    doc.set_toc(toc)
    doc.save(p)
    rutas.append(p)
    return rutas


def ventanas_sumatra():
    encontradas = []

    def alto(h, _l):
        c = ctypes.create_unicode_buffer(64)
        u.GetClassNameW(h, c, 64)
        if c.value == 'SUMATRA_PDF_FRAME' and u.IsWindowVisible(h):
            encontradas.append(h)
        return True
    u.EnumWindows(CB(alto), 0)
    return encontradas


def arbol_visible(raiz):
    arboles = []

    def hijo(h, _l):
        c = ctypes.create_unicode_buffer(64)
        u.GetClassNameW(h, c, 64)
        if c.value == 'SysTreeView32' and u.IsWindowVisible(h):
            arboles.append(h)
        return True
    u.EnumChildWindows(raiz, CB(hijo), 0)
    return arboles[0] if arboles else None


def titulo_de(h):
    t = ctypes.create_unicode_buffer(512)
    u.GetWindowTextW(h, t, 512)
    return t.value


def portapapeles():
    return subprocess.run(['powershell', '-NoProfile', '-Command',
                           '[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Clipboard -Raw'],
                          capture_output=True, text=True, encoding='utf-8').stdout


def filas_visibles(remoto, arbol):
    """(texto, posición, total) de cada fila distinta que se ve, barriendo el lateral de arriba abajo."""
    rc = wintypes.RECT()
    u.GetWindowRect(arbol, ctypes.byref(rc))
    vistas = {}
    for y in range(rc.top + 4, rc.bottom - 2, 5):
        fila = remoto.fila_en(rc.left + 70, y)
        if fila:
            vistas.setdefault(fila[1], fila)
    return list(vistas.values()), rc


def probar_libro(ruta):
    nombre = os.path.basename(ruta)
    fallos = []
    entradas = ci.entradas_de(ruta)
    titulos = [e['titulo'] for e in entradas]
    proc = subprocess.Popen([SUMATRA, ruta])
    try:
        raiz = arbol = None
        for _ in range(60):
            time.sleep(0.5)
            for h in ventanas_sumatra():
                a = arbol_visible(h)
                if a and os.path.splitext(nombre)[0][:12] in titulo_de(h):
                    raiz, arbol = h, a
            if arbol:
                break
        if not arbol:
            if nombre.lower().endswith('.txt'):
                print(f'  {nombre}: Sumatra no da índice en texto plano (nada que pulsar), se omite')
                return []
            return [f'{nombre}: Sumatra no muestra el lateral del índice']
        time.sleep(1)
        remoto = ci._ArbolRemoto(arbol)
        try:
            filas, rc = filas_visibles(remoto, arbol)
        finally:
            remoto.cerrar()
        if not filas:
            return [f'{nombre}: no se lee ninguna fila del árbol']
        print(f'  {nombre}: {len(entradas)} entradas, {len(filas)} filas visibles')
        for texto, pos, total in filas:
            idx = ci.emparejar_fila(texto, pos, total, titulos)
            if idx is None and ci._normalizar_para_ocr(texto) == ci._normalizar_para_ocr(nombre):
                continue  # la fila raíz con el nombre del archivo (MD/HTML): no es un capítulo
            if idx is None or ci._normalizar_para_ocr(titulos[idx]) != ci._normalizar_para_ocr(texto):
                fallos.append(f'{nombre}: la fila «{texto}» (pos {pos}) casó con {None if idx is None else titulos[idx]!r}')
                continue
            ci.avisar = lambda *a, **k: None  # sin ventanitas durante la prueba
            if not ci.copiar_capitulo(ruta, idx, entradas):
                fallos.append(f'{nombre}: no copió «{texto}»')
                continue
            copiado = portapapeles()
            n = idx + 1
            if centinela(n) not in copiado:
                fallos.append(f'{nombre}: «{texto}» no trae su texto ({len(copiado)} car.)')
            otros = [m for m in range(1, CAPS + 1) if m != n and centinela(m) in copiado]
            if otros and 'Libro de prueba' in nombre and len(titulos) == CAPS:
                fallos.append(f'{nombre}: «{texto}» trae texto de los capítulos {otros}')
        # El menú completo, con teclado, sobre la segunda fila.
        objetivo = next(f for f in filas[1:] if ci.emparejar_fila(f[0], f[1], f[2], titulos) is not None)
        esperado = ci.emparejar_fila(objetivo[0], objetivo[1], objetivo[2], titulos) + 1
        # Punto sobre esa fila: el primero del barrido que dio esa posición.
        remoto = ci._ArbolRemoto(arbol)
        punto = None
        try:
            for y in range(rc.top + 4, rc.bottom - 2, 5):
                f = remoto.fila_en(rc.left + 70, y)
                if f and f[1] == objetivo[1]:
                    punto = (rc.left + 70, y)
                    break
        finally:
            remoto.cerrar()
        ci.al_portapapeles('SIN-COPIAR')
        ci._menu_abierto.set()
        hilo = threading.Thread(target=ci._anticlick_en_hilo, args=(punto[0], punto[1], arbol, titulo_de(raiz)))
        hilo.start()
        menu = None
        for _ in range(40):
            time.sleep(0.25)
            lista = []

            def alto(h, _l):
                c = ctypes.create_unicode_buffer(64)
                u.GetClassNameW(h, c, 64)
                if c.value == '#32768' and u.IsWindowVisible(h):
                    lista.append(h)
                return True
            u.EnumWindows(CB(alto), 0)
            if lista:
                menu = lista[0]
                break
        if not menu:
            fallos.append(f'{nombre}: el menú «Copiar capítulo» no apareció')
        else:
            for vk in (0x28, 0x28, 0x0D):
                u.PostMessageW(menu, 0x0100, vk, 0)
                u.PostMessageW(menu, 0x0101, vk, 0)
                time.sleep(0.3)
        hilo.join(20)
        if menu and centinela(esperado) not in portapapeles() and len(titulos) == CAPS:
            fallos.append(f'{nombre}: el menú no copió el capítulo de «{objetivo[0]}»')
    finally:
        proc.kill()
    return fallos


def main(argv):
    libros = argv
    if not libros:
        carpeta = tempfile.mkdtemp(prefix='vivo-sumatra-')
        libros = crear_libros(carpeta)
    todos = []
    for libro in libros:
        try:
            todos += probar_libro(libro)
        except Exception as e:
            todos.append(f'{os.path.basename(libro)}: excepción {e!r}')
        time.sleep(1)
    if todos:
        print('FALLOS:')
        for f in todos:
            print('  -', f)
        return 1
    print('ok en vivo: todos los libros')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
