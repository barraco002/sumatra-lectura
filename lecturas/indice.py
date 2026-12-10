"""Índice de lecturas recientes.

Reúne lo leído en SumatraPDF (su historial de archivos) y en el visor de calibre
(historial y última posición), con título, autor, portada, progreso y fechas.
Guarda el resultado en lecturas.json, junto a este archivo.
Se ejecuta dentro de calibre-debug para aprovechar sus lectores de metadatos.
Lo costoso (metadatos, portada, estructura del EPUB) se calcula una sola vez por versión de cada archivo.
"""
import hashlib, html, json, os, re, shutil, sqlite3, subprocess, sys, tempfile, unicodedata, zipfile
from datetime import datetime, timezone

AQUI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(AQUI))
import entorno

# Los datos (historial y portadas) viven junto a este archivo; LECTURAS_DATOS permite usar otra carpeta.
DATOS_DIR = os.environ.get('LECTURAS_DATOS') or AQUI
DATOS = os.path.join(DATOS_DIR, 'lecturas.json')
PORTADAS = os.path.join(DATOS_DIR, 'portadas')
SUMATRA_EXE = entorno.sumatra_exe() or 'SumatraPDF.exe'
SUMATRA_AJUSTES = entorno.sumatra_ajustes(SUMATRA_EXE)
CALIBRE = entorno.calibre_config()
POPPLER = entorno.calibre_bin()
# Caracteres por página de Sumatra 3.7 con el CSS de lectura (medido: 853 264 caracteres ocupan 600 páginas).
CARACTERES_POR_PAGINA = 1420
SIN_VENTANA = 0x08000000  # CREATE_NO_WINDOW: que pdftoppm no abra consolas
ETIQUETA = re.compile(r'<[^>]+>')
ESPACIOS = re.compile(r'\s+')


def ahora():
    return datetime.now(timezone.utc).isoformat(timespec='seconds')


def fecha_de_archivo(ruta):
    return datetime.fromtimestamp(os.path.getmtime(ruta), timezone.utc).isoformat(timespec='seconds')


def normalizar_fecha(texto):
    if not texto:
        return None
    try:
        return datetime.fromisoformat(texto.replace('Z', '+00:00')).astimezone(timezone.utc).isoformat(timespec='seconds')
    except ValueError:
        return None


def clave(ruta):
    return os.path.normcase(os.path.abspath(ruta))


def sin_tildes(texto):
    return ''.join(c for c in unicodedata.normalize('NFD', texto or '') if unicodedata.category(c) != 'Mn').lower()


# ---------------------------------------------------------------- fuentes de historial

def leer_sumatra():
    """Archivos del historial de Sumatra, del más reciente al más antiguo, y la fecha de sus ajustes."""
    try:
        texto = entorno.leer_ajustes(SUMATRA_AJUSTES)
    except OSError:
        return [], None
    bloque = re.search(r'^FileStates \[\n(.*?)^\]', texto, re.M | re.S)
    libros = []
    for entrada in re.findall(r'^\t\[\n(.*?)^\t\]', bloque.group(1) if bloque else '', re.M | re.S):
        campos = dict(re.findall(r'^\t\t(\w+) = (.*)$', entrada, re.M))
        if campos.get('FilePath'):
            # Desde Sumatra 3.7, en los EPUB PageNo es una posición «bm:<documento>:…» que no cambia con la
            # tipografía, y PageCount (total de páginas) solo viene lleno en documentos de página fija (PDF).
            posicion = (campos.get('PageNo') or '1').strip()
            total = (campos.get('PageCount') or '0').strip()
            libros.append({'ruta': campos['FilePath'], 'posicion': posicion,
                           'pagina': int(posicion) if posicion.isdigit() else None,
                           'total': int(total) if total.isdigit() else 0})
    return libros, fecha_de_archivo(SUMATRA_AJUSTES)


def leer_calibre():
    """Historial del visor de calibre con su última posición guardada (si la hay)."""
    try:
        visor = json.load(open(os.path.join(CALIBRE, 'viewer-webengine.json'), encoding='utf-8-sig'))
    except (OSError, ValueError):
        return []
    libros = []
    for e in visor.get('session_data', {}).get('standalone_recently_opened', []):
        ruta = e.get('pathtoebook') or e.get('key')
        if not ruta:
            continue
        autores = e.get('authors') or []
        libro = {'ruta': ruta, 'titulo': e.get('title'), 'cuando': normalizar_fecha(e.get('timestamp')),
                 'autores': autores if isinstance(autores, list) else [a.strip() for a in str(autores).split(',')]}
        try:
            anotaciones = json.load(open(os.path.join(CALIBRE, 'viewer', 'annots',
                                                      hashlib.sha256(ruta.encode('utf-8')).hexdigest() + '.json'), encoding='utf-8'))
            ultima = next((a for a in anotaciones if a.get('type') == 'last-read'), None)
            if ultima:
                libro['cfi'] = ultima.get('pos')
                libro['cuando'] = max(libro['cuando'] or '', normalizar_fecha(ultima.get('timestamp')) or '') or None
        except (OSError, ValueError):
            pass
        libros.append(libro)
    return libros


def biblioteca():
    try:
        return json.load(open(os.path.join(CALIBRE, 'global.py.json'), encoding='utf-8')).get('library_path')
    except (OSError, ValueError):
        return None


def relocalizar(ruta):
    """calibre renombra carpetas al editar metadatos: busca el libro por su número «(id)»."""
    lib = biblioteca()
    m = re.search(r'\((\d+)\)[\\/][^\\/]+$', ruta)
    if not lib or not m or not clave(ruta).startswith(clave(lib)):
        return None
    try:
        con = sqlite3.connect('file:' + os.path.join(lib, 'metadata.db') + '?mode=ro', uri=True)
        filas = con.execute('SELECT b.path, d.name, d.format FROM books b JOIN data d ON d.book = b.id WHERE b.id = ?',
                            (int(m.group(1)),)).fetchall()
        con.close()
    except sqlite3.Error:
        return None
    ext = os.path.splitext(ruta)[1][1:].upper()
    for carpeta, nombre, formato in sorted(filas, key=lambda f: f[2] != ext):
        candidato = os.path.join(lib, carpeta, f'{nombre}.{formato.lower()}')
        if os.path.exists(candidato):
            return candidato
    return None


# ---------------------------------------------------------------- metadatos, portada y páginas

def _desconocido(valor):
    return not valor or sin_tildes(valor) in ('unknown', 'desconocido')


def _desde_nombre(ruta):
    base = os.path.splitext(os.path.basename(ruta))[0]
    titulo, _, autor = base.partition(' - ')
    autor = re.sub(r'\s*\((es|en|es-419)\)\s*$', '', autor).strip()
    return titulo.strip() or base, [autor] if autor else []


def _ruta_corta(ruta):
    """El nombre 8.3 de Windows (ASCII) si el disco los tiene; si no, None."""
    try:
        import ctypes
        buf = ctypes.create_unicode_buffer(1024)
        n = ctypes.windll.kernel32.GetShortPathNameW(ruta, buf, len(buf))
        return buf.value if 0 < n < len(buf) and buf.value.isascii() else None
    except Exception:
        return None


def _pdf_temporal(ruta):
    """Las herramientas de poppler no aceptan rutas con tildes: les paso el nombre corto 8.3 o, si el disco no
    los tiene, una copia con nombre simple (por bloques: un PDF de cientos de MB no pasa entero por memoria)."""
    if ruta.isascii():
        return ruta, None
    corta = _ruta_corta(ruta)
    if corta:
        return corta, None
    base = tempfile.gettempdir()
    carpeta = tempfile.mkdtemp(prefix='lecturas-', dir=base if base.isascii() else DATOS_DIR)
    copia = os.path.join(carpeta, 'libro.pdf')
    try:
        with open(ruta, 'rb') as a, open(copia, 'wb') as b:
            shutil.copyfileobj(a, b, 1 << 20)
    except BaseException:
        _limpiar(carpeta)  # sin dejar en %TEMP% una copia a medias por cada reintento
        raise
    return copia, carpeta


def _poppler(herramienta, *args):
    return subprocess.run([os.path.join(POPPLER, herramienta), *args], capture_output=True, creationflags=SIN_VENTANA)


def _limpiar(temporal):
    if temporal:
        subprocess.run(['cmd', '/c', 'rmdir', '/s', '/q', temporal], creationflags=SIN_VENTANA)


def info_pdf(ruta):
    """Título, autor y páginas de un PDF en una sola llamada a pdfinfo."""
    origen, temporal = _pdf_temporal(ruta)
    try:
        salida = _poppler('pdfinfo.exe', '-enc', 'UTF-8', origen).stdout.decode('utf-8', 'replace')
    finally:
        _limpiar(temporal)
    campos = dict(re.findall(r'^(\w[\w ]*?):\s+(.*?)\s*$', salida, re.M))
    paginas = campos.get('Pages', '')
    return campos.get('Title') or None, campos.get('Author') or None, int(paginas) if paginas.isdigit() else None


def paginas_pdf(ruta):
    return info_pdf(ruta)[2]


def portada_pdf(ruta):
    origen, temporal = _pdf_temporal(ruta)
    # Carpeta propia por llamada: la ventana e inicio.py pueden indexar a la vez y no deben cruzarse portadas.
    carpeta = tempfile.mkdtemp(prefix='lecturas-portada-')
    salida = os.path.join(carpeta, 'portada')
    try:
        r = _poppler('pdftoppm.exe', '-f', '1', '-l', '1', '-singlefile', '-scale-to', '560', '-jpeg', origen, salida)
        if r.returncode == 0 and os.path.exists(salida + '.jpg'):
            with open(salida + '.jpg', 'rb') as f:
                return f.read()
    finally:
        _limpiar(carpeta)
        _limpiar(temporal)
    return None


def estructura_epub(ruta):
    """Peso de cada documento del EPUB en orden de lectura y caracteres de texto por byte.

    El peso es el tamaño sin comprimir que guarda el índice del zip, así que no hace falta descomprimir
    el libro (con una enciclopedia de 17 tomos, eso costaba decenas de segundos). La proporción de texto
    por byte, para estimar páginas, se mide en una muestra de hasta 8 documentos repartidos por el libro.
    """
    with zipfile.ZipFile(ruta) as z:
        opf_ruta = re.search(r'full-path="([^"]+)"', z.read('META-INF/container.xml').decode('utf-8', 'replace')).group(1)
        opf = z.read(opf_ruta).decode('utf-8', 'replace')
        base = os.path.dirname(opf_ruta)
        items = dict(re.findall(r'<item\b[^>]*?\bid="([^"]+)"[^>]*?\bhref="([^"]+)"', opf))
        items.update({i: h for h, i in re.findall(r'<item\b[^>]*?\bhref="([^"]+)"[^>]*?\bid="([^"]+)"', opf)})
        pesos, presentes = [], []
        for idref in re.findall(r'<itemref\b[^>]*?\bidref="([^"]+)"', opf):
            nombre = (base + '/' if base else '') + html.unescape(items.get(idref, ''))
            try:
                info = z.getinfo(nombre)
            except KeyError:
                pesos.append(0)
                continue
            pesos.append(info.file_size)
            if info.file_size > 2000:
                presentes.append(info)
        muestra = presentes[::max(1, len(presentes) // 8)][:8]
        texto = sum(len(ESPACIOS.sub(' ', ETIQUETA.sub(' ', z.read(i).decode('utf-8', 'replace')))) for i in muestra)
        crudo = sum(i.file_size for i in muestra)
    return pesos, (texto / crudo if crudo else 0.5)


def progreso_cfi(pesos, cfi):
    """Avance aproximado de la posición epubcfi que guarda calibre: el inicio de ese documento del EPUB."""
    m = re.match(r'epubcfi\(/(\d+)', cfi or '')
    total = sum(pesos or [])
    if not m or not total:
        return None
    return round(min(1.0, sum(pesos[:max(int(m.group(1)) // 2 - 1, 0)]) / total), 4)


def progreso_bm(pesos, posicion):
    """Avance aproximado de una posición «bm:<documento>:…» de Sumatra 3.7: la mitad de ese documento."""
    m = re.match(r'bm:(\d+):', posicion or '')
    total = sum(pesos or [])
    if not m or not total or not 0 < int(m.group(1)) <= len(pesos):
        return None
    i = int(m.group(1)) - 1
    return round((sum(pesos[:i]) + pesos[i] / 2) / total, 4)


def metadatos_epub(ruta):
    """Título, autores y portada desde el OPF del EPUB, sin cargar los lectores de calibre (más de 1 s)."""
    with zipfile.ZipFile(ruta) as z:
        opf_ruta = re.search(r'full-path="([^"]+)"', z.read('META-INF/container.xml').decode('utf-8', 'replace')).group(1)
        opf = z.read(opf_ruta).decode('utf-8', 'replace')
        base = os.path.dirname(opf_ruta)
        titulo = re.search(r'<dc:title[^>]*>(.*?)</dc:title>', opf, re.S)
        autores = [html.unescape(re.sub(r'<[^>]+>', '', a)).strip() for a in re.findall(r'<dc:creator[^>]*>(.*?)</dc:creator>', opf, re.S)]
        items = {}
        for etiqueta in re.findall(r'<item\b[^>]*>', opf):
            atributos = dict(re.findall(r'([\w-]+)="([^"]*)"', etiqueta))
            items[atributos.get('id')] = atributos
        portada = next((i for i in items.values() if 'cover-image' in i.get('properties', '')), None)
        if not portada:
            m = re.search(r'<meta\b(?=[^>]*\bname="cover")[^>]*\bcontent="([^"]+)"', opf)
            portada = items.get(m.group(1)) if m else None
        datos = None
        if portada and portada.get('media-type', '').startswith('image/'):
            try:
                datos = z.read((base + '/' if base else '') + html.unescape(portada['href']))
            except KeyError:
                pass
    return (html.unescape(re.sub(r'<[^>]+>', '', titulo.group(1))).strip() if titulo else None), [a for a in autores if a], datos


def leer_metadatos(ruta):
    """Título, autores y bytes de portada; prefiere lo que calibre ya tiene curado en su biblioteca."""
    titulo, autores, portada = None, [], None
    carpeta = os.path.dirname(ruta)
    lib = biblioteca()
    if lib and clave(ruta).startswith(clave(lib)) and os.path.exists(os.path.join(carpeta, 'metadata.opf')):
        opf = open(os.path.join(carpeta, 'metadata.opf'), encoding='utf-8', errors='replace').read()
        t = re.search(r'<dc:title[^>]*>(.*?)</dc:title>', opf, re.S)
        titulo = html.unescape(t.group(1)).strip() if t else None
        autores = [html.unescape(a).strip() for a in re.findall(r'<dc:creator[^>]*>(.*?)</dc:creator>', opf, re.S)]
        if os.path.exists(os.path.join(carpeta, 'cover.jpg')):
            portada = open(os.path.join(carpeta, 'cover.jpg'), 'rb').read()
    ext = os.path.splitext(ruta)[1][1:].lower()
    if _desconocido(titulo) or portada is None:
        try:
            if ext == 'epub':
                t, a, p = metadatos_epub(ruta)
            elif ext == 'pdf':
                t, autor, _ = info_pdf(ruta)
                a, p = ([autor] if autor else []), None
            else:  # MOBI, AZW3, FB2…: los lectores de calibre
                from calibre.ebooks.metadata.meta import get_metadata
                with open(ruta, 'rb') as f:
                    mi = get_metadata(f, ext, force_read_metadata=True)
                t, a, p = mi.title, list(mi.authors or []), (mi.cover_data[1] if mi.cover_data else None)
            if _desconocido(titulo) and not _desconocido(t):
                titulo = t
            if not autores and a and not _desconocido(a[0]):
                autores = a
            if portada is None:
                portada = p
            if portada is None and ext == 'epub':  # portada hecha solo de texto (XHTML): calibre la renderiza
                from calibre.ebooks.metadata.meta import get_metadata
                with open(ruta, 'rb') as f:
                    mi = get_metadata(f, ext, force_read_metadata=True)
                portada = mi.cover_data[1] if mi.cover_data else None
        except Exception:
            pass
    if portada is None and ext == 'pdf':
        portada = portada_pdf(ruta)
    if _desconocido(titulo) or not autores:
        t, a = _desde_nombre(ruta)
        titulo = t if _desconocido(titulo) else titulo
        autores = autores or a
    return titulo, autores, portada


def guardar_portada(datos, destino):
    from qt.core import QImage, Qt
    img = QImage()
    if not datos or not img.loadFromData(datos):
        return False
    img = img.scaled(280, 420, Qt.AspectRatioMode.KeepAspectRatio, Qt.TransformationMode.SmoothTransformation)
    os.makedirs(os.path.dirname(destino), exist_ok=True)
    return img.save(destino, 'JPEG', 90)


# ---------------------------------------------------------------- índice

def cargar():
    try:
        return json.load(open(DATOS, encoding='utf-8'))
    except (OSError, ValueError):
        return {'libros': {}}


def guardar(datos):
    # Temporal único por llamada (no por proceso): la ventana guarda desde su hilo indexador y desde la
    # interfaz, e inicio.py puede coincidir con ambos.
    fd, temporal = tempfile.mkstemp(prefix='lecturas-', suffix='.tmp', dir=os.path.dirname(DATOS))
    try:
        with os.fdopen(fd, 'w', encoding='utf-8') as f:
            json.dump(datos, f, ensure_ascii=False, indent=1)
        os.replace(temporal, DATOS)
    finally:
        if os.path.exists(temporal):
            os.unlink(temporal)


def _registro(libros, ruta):
    return libros.setdefault(clave(ruta), {'ruta': ruta, 'fuentes': [], 'oculto': False})


def _fuente(rec, nombre):
    if nombre not in rec['fuentes']:
        rec['fuentes'].append(nombre)


def _primera(*fechas):
    fechas = [f for f in fechas if f]
    return min(fechas) if fechas else None


def _ultima(*fechas):
    fechas = [f for f in fechas if f]
    return max(fechas) if fechas else None


def _calcular(rec):
    if rec.get('pagina') and rec.get('paginas'):
        rec['progreso'] = round(min(1.0, rec['pagina'] / rec['paginas']), 4)
    elif rec.get('progreso_bm') is not None:
        rec['progreso'] = rec['progreso_bm']
    elif rec.get('progreso_calibre') is not None:
        rec['progreso'] = rec['progreso_calibre']
    if (rec.get('progreso') or 0) >= 0.99 and not rec.get('fin'):
        rec['fin'] = rec.get('ultima')


def _refrescar_archivo(rec):
    """Metadatos, portada y estructura: solo cuando el archivo cambió (o falta la estructura)."""
    st = os.stat(rec['ruta'])
    firma = f'{st.st_size}-{int(st.st_mtime)}'
    es_pdf = rec['ruta'].lower().endswith('.pdf')
    if rec.get('firma') != firma:
        titulo, autores, portada = leer_metadatos(rec['ruta'])
        rec['titulo'], rec['autores'] = titulo, autores
        destino = os.path.join(PORTADAS, hashlib.sha1(clave(rec['ruta']).encode()).hexdigest()[:16] + '.jpg')
        rec['portada'] = os.path.relpath(destino, DATOS_DIR) if guardar_portada(portada, destino) else None
        if es_pdf:
            rec['paginas'], rec['paginas_exactas'] = paginas_pdf(rec['ruta']), True
        rec.pop('pesos', None)
        rec['firma'] = firma
    if not es_pdf and 'pesos' not in rec:
        try:
            pesos, por_byte = estructura_epub(rec['ruta'])
        except Exception:
            pesos, por_byte = None, 0
        rec['pesos'] = pesos
        rec['paginas'] = max(1, round(sum(pesos) * por_byte / CARACTERES_POR_PAGINA)) if pesos else None
        rec['paginas_exactas'] = False


def actualizar():
    datos = cargar()
    libros = datos.setdefault('libros', {})
    previas = {k: rec.get('ultima') for k, rec in libros.items()}
    sumatra, fecha_ajustes = leer_sumatra()

    for i, s in enumerate(sumatra):
        rec = _registro(libros, s['ruta'])
        _fuente(rec, 'sumatra')
        anterior = rec.get('pos_sumatra', str(rec['pagina_sumatra']) if 'pagina_sumatra' in rec else None)
        if anterior is None or s['posicion'] != anterior:
            # Sumatra escribe sus ajustes al cerrar un libro: esa fecha es la de la última lectura.
            if anterior is None and i > 0:
                rec['ultima'] = rec.get('ultima') or fecha_ajustes
            else:
                rec['ultima'] = _ultima(rec.get('ultima'), fecha_ajustes)
            rec['inicio'] = _primera(rec.get('inicio'), rec['ultima'])
        rec['pos_sumatra'] = s['posicion']
        rec.pop('pagina_sumatra', None)
        rec['pagina'] = s['pagina']
        if s['total']:
            rec['paginas'], rec['paginas_exactas'] = s['total'], True

    for c in leer_calibre():
        ruta = c['ruta'] if os.path.exists(c['ruta']) else (relocalizar(c['ruta']) or c['ruta'])
        rec = _registro(libros, ruta)
        _fuente(rec, 'calibre')
        rec['inicio'] = _primera(rec.get('inicio'), c['cuando'])
        rec['ultima'] = _ultima(rec.get('ultima'), c['cuando'])
        rec['cfi_calibre'] = c.get('cfi')
        rec.setdefault('titulo_calibre', c['titulo'])
        rec.setdefault('autores_calibre', c['autores'])

    for k, rec in libros.items():
        if rec.get('oculto') and previas.get(k) and (rec.get('ultima') or '') > previas[k]:
            rec['oculto'] = False  # lo quitaste de la lista, pero lo volviste a leer
        rec['falta'] = not os.path.exists(rec['ruta'])
        if rec['falta']:
            rec.setdefault('titulo', rec.get('titulo_calibre') or _desde_nombre(rec['ruta'])[0])
            rec.setdefault('autores', rec.get('autores_calibre') or _desde_nombre(rec['ruta'])[1])
        else:
            antes = dict(rec)
            try:
                _refrescar_archivo(rec)
                pesos = rec.get('pesos')
                rec['progreso_bm'] = progreso_bm(pesos, rec.get('pos_sumatra')) if rec.get('pagina') is None else None
                rec['progreso_calibre'] = progreso_cfi(pesos, rec.get('cfi_calibre'))
            except Exception as e:
                # Un libro bloqueado (calibre editando su metadata.opf) o ilegible no congela la lista entera:
                # se queda con lo que ya sabíamos y se reintenta en la próxima actualización.
                # Se vuelve a lo de antes: con la huella a medio actualizar, la próxima pasada creería que
                # el libro ya está al día y no reintentaría.
                rec.clear()
                rec.update(antes)
                rec['error'] = f'{type(e).__name__}: {e}'[:200]
                rec.setdefault('titulo', rec.get('titulo_calibre') or _desde_nombre(rec['ruta'])[0])
                rec.setdefault('autores', rec.get('autores_calibre') or _desde_nombre(rec['ruta'])[1])
            else:
                rec.pop('error', None)
        try:
            _calcular(rec)
        except Exception as e:
            rec['error'] = f'{type(e).__name__}: {e}'[:200]

    datos['actualizado'] = ahora()
    guardar(datos)
    return datos


def visibles(datos):
    """Una fila por libro: si hay varias copias (original y traducción, rutas viejas), la que existe y se leyó más tarde."""
    elegidos = {}
    for rec in datos.get('libros', {}).values():
        if rec.get('oculto') or not rec.get('ultima'):
            continue
        k = (sin_tildes(rec.get('titulo')), sin_tildes((rec.get('autores') or [''])[0]))
        actual = elegidos.get(k)
        if actual is None or (not rec.get('falta'), rec['ultima']) > (not actual.get('falta'), actual['ultima']):
            elegidos[k] = rec
    return sorted(elegidos.values(), key=lambda r: r['ultima'], reverse=True)


if __name__ == '__main__':
    for r in visibles(actualizar()):
        print(f"{r['ultima'][:16]}  {round((r.get('progreso') or 0) * 100):>3}%  {r.get('pagina')}/{r.get('paginas')}"
              f"{'' if r.get('paginas_exactas') else '~'}  {r['titulo'][:40]:40}  {', '.join(r.get('autores') or [])[:30]}"
              f"  portada={'si' if r.get('portada') else 'no'}{'  FALTA' if r.get('falta') else ''}")
