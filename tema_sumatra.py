"""Aplica a SumatraPDF 3.7 el tema de lectura Material 3 (claro y noche), con respaldo, o lo deshace.
También deja «Lecturas recientes» en el menú Inicio de Windows.

Uso (con el Python de calibre o con cualquier Python 3 de Windows):
    calibre-debug -e tema_sumatra.py                  aplica el tema
    calibre-debug -e tema_sumatra.py -- --aparte      crea «Sumatra Lectura»: una copia de Sumatra con el tema,
                                                      aparte del Sumatra instalado, que no se toca
    calibre-debug -e tema_sumatra.py -- --deshacer    restaura el último respaldo, o quita Sumatra Lectura
    python tema_sumatra.py --oscuro                   aplica el tema empezando en el esquema oscuro

calibre-debug solo le pasa al script lo que va después de «--».
Si Sumatra Lectura ya existe, volver a ejecutarlo sin opciones le aplica el tema a ella, no al instalado.
Sumatra relee su configuración al instante, así que no hace falta cerrarlo; para que un libro ya abierto
tome la nueva tipografía, hay que volver a abrirlo.
"""
import ctypes, glob, os, re, shutil, subprocess, sys
from datetime import datetime

AQUI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, AQUI)
import entorno, icono
import tokens as tk

RESPALDOS = os.path.join(AQUI, 'respaldos')
LANZADOR = os.path.join(AQUI, 'sumatra_lectura.vbs')  # abre Sumatra Lectura y antes lo pone al día
TEMAS_DEL_KIT = ('Material claro', 'Material oscuro', 'Lapislázuli')  # Lapislázuli: versión anterior del kit
VERSION_MINIMA = (3, 7)
# El mismo named mutex y los mismos reintentos que el Rust de Sumatra Libra (tarea 1.6):
# entre los dos, nadie cambia los ajustes «a pelo» a la vez que el otro.
MUTEX_AJUSTES = r'Local\SumatraLibraAjustes'
INTENTOS_MAXIMOS = 3


# ------------------------------------------------------------------ el formato de configuración de Sumatra
# Texto con pares «Clave = valor» y bloques «Nombre [ … ]» indentados con tabuladores.

def leer(ruta):
    return entorno.leer_ajustes(ruta)  # UTF-8 con BOM; un byte ANSI suelto no estropea el resto


def _decodificar(datos):
    """Los bytes crudos de unos ajustes como texto con saltos \n, igual que entorno.leer_ajustes pero desde
    bytes ya leídos: la comparación entre escritores se hace sobre los bytes, no sobre el texto."""
    if datos[:2] in (b'\xff\xfe', b'\xfe\xff'):
        texto = datos.decode('utf-16', errors='replace')
    else:
        texto = datos.decode('utf-8-sig', errors='sumatra_cp1252')
    return texto.replace('\r\n', '\n')


def _codificar(texto):
    """El texto como lo escribe Sumatra (BOM UTF-8 y CRLF): los bytes que escribir() dejaría en disco."""
    return b'\xef\xbb\xbf' + texto.replace('\r\n', '\n').replace('\n', '\r\n').encode('utf-8')


def _escribir_bytes(ruta, datos):
    temporal = f'{ruta}.{os.getpid()}.tmp'
    try:
        with open(temporal, 'wb') as f:
            f.write(datos)
            f.flush()
            os.fsync(f.fileno())
        os.replace(temporal, ruta)
    finally:
        if os.path.exists(temporal):
            os.unlink(temporal)


def escribir(ruta, texto):
    """Como lo escribe Sumatra (BOM y CRLF), pero sin dejar nunca el archivo a medias: se escribe al lado y se
    sustituye de una vez. Un corte entre el vaciado y el final ya no deja la configuración truncada."""
    _escribir_bytes(ruta, _codificar(texto))


class _BloqueoAjustes:
    """El named mutex de los ajustes, con el mismo contrato que el Rust (1.6): se crea (o se abre si ya
    existe) con CreateMutexW y se espera sin límite; WAIT_OBJECT_0 (0) y WAIT_ABANDONED (0x80, el dueño
    anterior murió teniéndolo) cuentan como adquirido. Cualquier otro resultado es un error y jamás se
    escribe sin exclusión. Al salir siempre se suelta (ReleaseMutex) y se cierra el mango (CloseHandle)."""

    def __init__(self):
        self.mango = None

    def __enter__(self):
        if not hasattr(ctypes, 'windll'):
            raise OSError(f'no pude crear el bloqueo de ajustes ({MUTEX_AJUSTES}): esto solo funciona en Windows')
        kernel32 = ctypes.windll.kernel32
        kernel32.CreateMutexW.argtypes = [ctypes.c_void_p, ctypes.c_bool, ctypes.c_wchar_p]
        kernel32.CreateMutexW.restype = ctypes.c_void_p
        kernel32.WaitForSingleObject.argtypes = [ctypes.c_void_p, ctypes.c_uint]
        kernel32.WaitForSingleObject.restype = ctypes.c_uint
        kernel32.ReleaseMutex.argtypes = [ctypes.c_void_p]
        kernel32.ReleaseMutex.restype = ctypes.c_bool
        kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
        kernel32.CloseHandle.restype = ctypes.c_bool
        mango = kernel32.CreateMutexW(None, False, MUTEX_AJUSTES)
        if not mango:
            raise OSError(f'no pude crear el bloqueo de ajustes ({MUTEX_AJUSTES}): error {ctypes.get_last_error()}')
        self.mango = mango
        espera = kernel32.WaitForSingleObject(mango, 0xFFFFFFFF)  # INFINITE
        if espera not in (0, 0x80):  # WAIT_OBJECT_0, WAIT_ABANDONED
            error = ctypes.get_last_error()
            kernel32.CloseHandle(mango)
            self.mango = None
            raise OSError(f'no pude esperar el bloqueo de ajustes ({MUTEX_AJUSTES}) '
                          f'(resultado {espera}, error {error})')
        return self

    def __exit__(self, *exc):
        if self.mango:
            kernel32 = ctypes.windll.kernel32
            kernel32.ReleaseMutex(self.mango)
            kernel32.CloseHandle(self.mango)
            self.mango = None
        return False


def bloqueo_ajustes():
    """Contexto con el bloqueo de ajustes tomado durante todo el `with`: captura, lectura, escritura."""
    return _BloqueoAjustes()


def modificar_ajustes(ruta, transformar, antes_de_escribir=None):
    """Cambia unos ajustes bajo el bloqueo, igual que el Rust (1.6): se leen los bytes crudos, se transforma
    su texto y, justo antes de escribir, se releen los bytes y se comparan. Si el archivo cambió entre
    medias (Sumatra no toma este bloqueo), se retransforma sobre la versión fresca: INTENTOS_MAXIMOS
    intentos totales y, al agotar, OSError sin reemplazar nada. `antes_de_escribir`, si se da, se llama una
    sola vez, con el bloqueo tomado y la comparación ya superada, solo cuando el contenido va a cambiar:
    ahí se respalda exactamente la versión que se va a reemplazar. Devuelve (texto_final, escribio).
    Sin cambio no se escribe ni se respalda, sea el cambio byte a byte (transformación en bytes) o solo
    semántico (transformación en texto que, con los saltos normalizados, da lo mismo que ya había: un
    archivo LF, sin BOM o en UTF-16 no canónico no se recodifica por nada). La comparación con el archivo
    fresco es siempre sobre los bytes crudos, cambie quien mueva el archivo entre medias.
    Un archivo que aún no existe cuenta como crudos None y texto '': sirve para crear o restaurar sin
    pisar a nadie que lo haya creado entre medias."""
    with bloqueo_ajustes():
        for intento in range(1, INTENTOS_MAXIMOS + 1):
            try:
                with open(ruta, 'rb') as f:
                    crudos = f.read()
            except FileNotFoundError:
                crudos = None
            texto = _decodificar(crudos) if crudos is not None else ''
            nuevo = transformar(texto)
            if isinstance(nuevo, (bytes, bytearray)):
                datos, normalizado = bytes(nuevo), None
            else:
                normalizado = nuevo.replace('\r\n', '\n')
                datos = _codificar(normalizado)
            try:
                with open(ruta, 'rb') as f:
                    frescos = f.read()
            except FileNotFoundError:
                frescos = None
            if frescos != crudos:
                if intento == INTENTOS_MAXIMOS:
                    raise OSError(f'la configuración cambió mientras se modificaba '
                                  f'({INTENTOS_MAXIMOS} intentos); no se reemplazó {ruta}')
                continue
            if crudos is not None and ((normalizado is not None and normalizado == texto) or datos == crudos):
                return texto, False
            if antes_de_escribir:
                antes_de_escribir()
            _escribir_bytes(ruta, datos)
            return (normalizado if normalizado is not None else _decodificar(datos)), True


def _bloque(t, nombre):
    m = re.search(r'^' + re.escape(nombre) + r' \[\n(.*?)^\]', t, re.M | re.S)
    if not m:
        raise KeyError(f'falta el bloque {nombre} en la configuración de Sumatra')
    return m


def _valor_top(t, clave):
    m = re.search(r'^' + re.escape(clave) + r' = (.*)$', t, re.M)
    return m.group(1).strip() if m else ''


def poner(t, clave, valor):
    patron = re.compile(r'^' + re.escape(clave) + r' = .*$', re.M)
    if patron.search(t):
        return patron.sub(lambda _: f'{clave} = {valor}', t, count=1)
    marca = re.search(r'^# Settings below are not recognized', t, re.M)  # Sumatra ignora lo que va detrás
    if marca:
        return t[:marca.start()] + f'{clave} = {valor}\n' + t[marca.start():]
    return t.rstrip('\n') + f'\n{clave} = {valor}\n'


def poner_en(t, bloque, clave, valor):
    m = _bloque(t, bloque)
    cuerpo = m.group(1)
    patron = re.compile(r'^\t' + re.escape(clave) + r' = .*$', re.M)
    cuerpo = patron.sub(lambda _: f'\t{clave} = {valor}', cuerpo, count=1) if patron.search(cuerpo) \
        else cuerpo + f'\t{clave} = {valor}\n'
    return t[:m.start(1)] + cuerpo + t[m.end(1):]


def poner_lista(t, bloque, entradas):
    m = _bloque(t, bloque)
    cuerpo = ''.join('\t[\n' + ''.join(f'\t\t{k} = {v}\n' for k, v in e.items()) + '\t]\n' for e in entradas)
    return t[:m.start(1)] + cuerpo + t[m.end(1):]


def fusionar_lista(t, bloque, del_kit, es_del_kit):
    """Pone las entradas del kit en `bloque` sin borrar las que añadió el usuario: se descartan solo las que
    `es_del_kit` reconoce (versiones viejas del kit) o las que chocan con una tecla del kit."""
    teclas = {e['Key'].replace(' ', '').lower() for e in del_kit if e.get('Key')}
    propias = [e for e in leer_lista(t, bloque)
               if not es_del_kit(e) and e.get('Key', '').replace(' ', '').lower() not in teclas]
    return poner_lista(t, bloque, del_kit + propias)


def leer_lista(t, bloque):
    try:
        cuerpo = _bloque(t, bloque).group(1)
    except KeyError:
        return []
    return [dict(re.findall(r'^\t\t(\w+) = (.*)$', e, re.M)) for e in re.findall(r'^\t\[\n(.*?)^\t\]', cuerpo, re.M | re.S)]


# ------------------------------------------------------------------ el tema

def tema(nombre, e):
    """Un tema de Sumatra 3.7 a partir de los roles de Material 3 de un esquema."""
    return {
        # Con DocumentColorsFollowTheme = smart la página toma BackgroundColor: página y fondo son una superficie.
        'Name': nombre, 'TextColor': e['onSurface'], 'BackgroundColor': e['surface'],
        'ControlBackgroundColor': e['surfaceContainer'], 'LinkColor': e['primary'], 'ColorizeControls': 'true',
        'ActiveTabBackgroundColor': e['secondaryContainer'], 'InactiveTabBackgroundColor': e['surface'],
        'DisabledTextColor': e['disabledOnSurface'], 'DarkerTextColor': e['onSurfaceVariant'],
        'HotBackgroundColor': e['hoverOnSurface'], 'EdgeColor': e['outlineVariant'], 'HotEdgeColor': e['outline'],
        'DisabledEdgeColor': e['outlineVariant'], 'ErrorBackgroundColor': e['errorContainer'],
        # Sumatra escribe los avisos con TextColor y LinkColor, sin color propio: el fondo tiene que contrastar con ellos.
        'NotificationBackgroundColor': e['surfaceContainerHighest'], 'NotificationHighlightColor': e['tertiaryContainer'],
        'NotificationHighlightTextColor': e['onTertiaryContainer'],
    }


# El CSS que ponían las versiones anteriores del kit. Sumatra 3.7 apaga la lista «Fuente» de su diálogo
# «Configuración de eBook» mientras haya CSS personalizado, así que el kit ya no lo pone y quita el suyo.
CSS_ANTERIOR_DEL_KIT = "html, body { background-color: #ffffff !important; color: #000000 !important; } body { font-family: 'Sitka Text'"


def quitar_en(t, bloque, clave, si=lambda valor: True):
    m = _bloque(t, bloque)
    patron = re.compile(r'^\t' + re.escape(clave) + r' = (.*)\n', re.M)
    cuerpo = patron.sub(lambda c: '' if si(c.group(1)) else c.group(0), m.group(1), count=1)
    return t[:m.start(1)] + cuerpo + t[m.end(1):]


def _abrir_panel(pestana):
    return rf'CmdExec "C:\Windows\System32\wscript.exe" "{os.path.join(AQUI, "pagina.vbs")}" {pestana}'


def aplicar(t, tok, abrir_vbs, oscuro=False):
    claro, noche, P = tok['claro'], tok['oscuro'], tok['paletas']
    otros = [e for e in leer_lista(t, 'Themes') if e.get('Name') not in TEMAS_DEL_KIT]
    t = poner_lista(t, 'Themes', [tema('Material claro', claro), tema('Material oscuro', noche)] + otros)
    for clave, valor in (
            # Noche alterna entre LastLightTheme y LastDarkTheme: los dos tienen que ser del kit.
            ('Theme', 'Material oscuro' if oscuro else 'Material claro'), ('LastDarkTheme', 'Material oscuro'),
            ('LastLightTheme', 'Material claro'),
            ('DocumentColorsFollowTheme', 'smart'), ('MainWindowBackground', claro['surface']),
            ('TreeFontName', 'Segoe UI'), ('FullPathInTitle', 'false'),
            # Inicio con portadas al abrir Sumatra
            ('NoHomeTab', 'false'), ('ShowStartPage', 'true'), ('RestoreSession', 'false'),
            ('HomePageSortByFrequentlyRead', 'false'), ('HomePageViewMode', 'thumbnails'),
            ('ShowHomePageReadingProgress', 'true'), ('ShowTips', 'false'), ('SelectionToolbar', 'false')):
        t = poner(t, clave, valor)
    # Las páginas siguen al tema solo si estos colores quedan en el negro sobre blanco de fábrica.
    for clave, valor in (('TextColor', '#000000'), ('BackgroundColor', '#ffffff'), ('SelectionColor', P['primary']['70']),
                         ('InvertColors', 'false'), ('WindowMargin', '10 72 10 72'), ('PageSpacing', '12 12')):
        t = poner_en(t, 'FixedPageUI', clave, valor)
    # Sin CSS propio del kit: así la fuente, el tamaño y el interlineado se eligen con el botón «Letra».
    t = quitar_en(t, 'EBookUI', 'CustomCSS', lambda v: v.startswith(CSS_ANTERIOR_DEL_KIT))
    t = poner_en(t, 'EBookUI', 'FontName', 'Sitka Text')
    for clave, valor in (('HighlightColor', '#ffd966'), ('UnderlineColor', P['primary']['50']),
                         ('SquigglyColor', P['tertiary']['50']), ('StrikeOutColor', P['error']['50'])):
        t = poner_en(t, 'Annotations', clave, valor)
    # Atajos, visores externos y buscadores: los del kit se ponen al día y los que añadió el usuario se quedan.
    atajos = [
        {'Cmd': 'CmdToggleBookmarks', 'Key': 'F12', 'Name': 'Mostrar u ocultar el índice', 'ToolbarText': 'Índice'},
        {'Cmd': 'CmdToggleLightDarkTheme', 'Key': 'Shift + I', 'Name': 'Cambiar entre claro y noche', 'ToolbarText': 'Noche'},
        {'Cmd': 'CmdCommandPalette #', 'Key': 'Alt + H', 'Name': 'Historial de documentos'},
        {'Cmd': _abrir_panel('letra'), 'Key': 'Ctrl + Shift + L', 'Name': 'Letra y tamaño del libro', 'ToolbarText': 'Letra'},
        {'Cmd': _abrir_panel('pagina'), 'Key': 'Ctrl + Shift + P', 'Name': 'Ancho, alto y márgenes de la página',
         'ToolbarText': 'Página'}]
    t = fusionar_lista(t, 'Shortcuts', atajos, lambda e: e.get('Cmd') in {a['Cmd'] for a in atajos}
                       or 'pagina.vbs' in e.get('Cmd', '').lower() or e.get('Cmd') == 'CmdChangeEbookSettings')
    t = fusionar_lista(t, 'ExternalViewers', [{'CommandLine': rf'C:\Windows\System32\wscript.exe "{abrir_vbs}"',
                                               'Name': '&Lecturas recientes', 'Filter': '*', 'Key': 'Alt + R'}],
                       lambda e: 'abrir.vbs' in e.get('CommandLine', '').lower()
                       or e.get('Name', '').replace('&', '') == 'Lecturas recientes')
    # Sumatra escribe «$» como «$$» en sus valores
    buscadores = [
        {'URL': 'https://dle.rae.es/$${selection}', 'Name': 'Buscar en la &RAE'},
        {'URL': 'https://es.wikipedia.org/w/index.php?search=$${selection}', 'Name': 'Buscar en &Wikipedia'}]
    t = fusionar_lista(t, 'SelectionHandlers', buscadores,
                       lambda e: e.get('URL', '').replace('$$', '$') in {b['URL'].replace('$$', '$') for b in buscadores})
    return t


def empezar_en_oscuro(t, forzar=False):
    """Al volver a aplicar el tema se respeta el esquema que elegiste con Noche; la primera vez, el de Windows."""
    actual = re.search(r'^Theme = (.*)$', t, re.M)
    actual = actual.group(1).strip() if actual else ''
    if forzar:
        return True
    if actual in ('Material claro', 'Material oscuro'):
        return actual == 'Material oscuro'
    # Con otro tema puesto, lo dice el par claro/oscuro que recuerda Sumatra.
    if actual and actual == _valor_top(t, 'LastDarkTheme'):
        return True
    if actual and actual == _valor_top(t, 'LastLightTheme'):
        return False
    return windows_en_oscuro()


def windows_en_oscuro():
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r'Software\Microsoft\Windows\CurrentVersion\Themes\Personalize') as k:
            return winreg.QueryValueEx(k, 'AppsUseLightTheme')[0] == 0
    except OSError:
        return False


def menu_inicio(nombre='Lecturas recientes'):
    return os.path.join(os.environ.get('APPDATA', ''), 'Microsoft', 'Windows', 'Start Menu', 'Programs', nombre + '.lnk')


def acceso_directo(lnk, vbs, icono, descripcion='Lecturas recientes de Sumatra y calibre'):
    """Un acceso del menú Inicio que abre un .vbs del kit sin consola: la ventana de Lecturas recientes
    (Sumatra solo atiende Alt+R con un libro abierto, no en su Inicio) o Sumatra Lectura."""
    script = ('$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:LNK); '
              '$s.TargetPath = Join-Path $env:windir "System32\\wscript.exe"; '
              '$s.Arguments = \'"\' + $env:VBS + \'"\'; $s.WorkingDirectory = Split-Path $env:VBS; '
              '$s.IconLocation = $env:ICONO + ",0"; $s.Description = $env:DESCRIPCION; $s.Save()')
    os.makedirs(os.path.dirname(lnk), exist_ok=True)
    r = subprocess.run(['powershell', '-NoProfile', '-NonInteractive', '-Command', script], capture_output=True,
                       env=dict(os.environ, LNK=lnk, VBS=vbs, ICONO=icono, DESCRIPCION=descripcion),
                       creationflags=0x08000000)
    return r.returncode == 0 and os.path.isfile(lnk)


def _poner_acceso(lnk, vbs, icono_ruta, descripcion='Lecturas recientes de Sumatra y calibre', mensaje_ok=None):
    """Crea un acceso del menú Inicio y lo dice en voz alta: si sale bien, `mensaje_ok`; si no, un FALLO y
    False, para que quien llama devuelva 1 sin esconder lo demás que sí salió bien."""
    if acceso_directo(lnk, vbs, icono_ruta, descripcion):
        if mensaje_ok:
            print(mensaje_ok)
        return True
    print(f'FALLO: no pude crear el acceso directo {lnk}')
    return False


def _prefijo(ruta):
    """Los respaldos de Sumatra Lectura llevan otro nombre: --deshacer nunca cruza una configuración con la otra."""
    aparte = os.path.normcase(os.path.abspath(entorno.APARTE)) + os.sep
    return 'SumatraLectura-settings' if os.path.normcase(os.path.abspath(ruta)).startswith(aparte) else 'SumatraPDF-settings'


def respaldar(ruta):
    os.makedirs(RESPALDOS, exist_ok=True)
    destino = os.path.join(RESPALDOS, f'{_prefijo(ruta)}-{datetime.now():%Y%m%d-%H%M%S-%f}.txt')
    shutil.copy2(ruta, destino)
    return destino


def deshacer(ruta):
    respaldos = sorted(glob.glob(os.path.join(RESPALDOS, _prefijo(ruta) + '-*.txt')))
    if not respaldos:
        print('No hay respaldos en', RESPALDOS)
        return 1
    ultimo = respaldos[-1]

    def antes():
        if os.path.isfile(ruta):
            # Lo de ahora también se guarda, y solo si de verdad se va a reemplazar: deshacer por error
            # no debe perder el historial reciente.
            shutil.copy2(ruta, os.path.join(RESPALDOS, f'{_prefijo(ruta)}-antes-de-deshacer-'
                                                      f'{datetime.now():%Y%m%d-%H%M%S-%f}.bak'))

    def restaurar(_t):
        # Los bytes del respaldo tal cual, sin pasar por el texto: un respaldo ANSI o en UTF-16 se
        # restauraría recodificado (o estropeado si el texto viene cortado), no byte a byte.
        with open(ultimo, 'rb') as f:
            return f.read()

    try:
        modificar_ajustes(ruta, restaurar, antes_de_escribir=antes)
    except OSError as e:
        print(f'No pude restaurar el respaldo: {e}')
        return 1
    print('Restaurado', os.path.basename(ultimo))
    return 0


# ------------------------------------------------------------------ Sumatra Lectura, aparte del instalado

def poner_al_dia(instalado, copia):
    """Copia el Sumatra instalado si la copia falta o es más vieja. False si no se pudo porque está abierta."""
    if os.path.isfile(copia):
        nueva, vieja = entorno.version_de(instalado), entorno.version_de(copia)
        if vieja and (not nueva or vieja >= nueva):
            return True
    try:
        shutil.copy2(instalado, copia)
    except PermissionError:
        return False
    return True


def copiar_miniaturas(origen, destino):
    """Las tapas del Inicio que ya tenía el Sumatra instalado, para que la copia no empiece sin ellas."""
    desde, hasta = os.path.join(origen, 'sumatrapdfcache'), os.path.join(destino, 'sumatrapdfcache')
    if not os.path.isdir(desde):
        return 0
    os.makedirs(hasta, exist_ok=True)
    copiadas = 0
    for nombre in os.listdir(desde):
        if nombre.lower().endswith('.png') and not os.path.exists(os.path.join(hasta, nombre)):
            shutil.copy2(os.path.join(desde, nombre), os.path.join(hasta, nombre))
            copiadas += 1
    return copiadas


def crear_aparte(instalado, tok, abrir_vbs, oscuro=False):
    """Crea o refresca Sumatra Lectura: el Sumatra instalado copiado en el kit, con el tema en su propia
    configuración. La primera vez parte de la configuración del instalado, con su historial y sus tapas;
    después cada uno guarda lo suyo. El Sumatra instalado y su configuración no se tocan."""
    carpeta = entorno.APARTE
    os.makedirs(carpeta, exist_ok=True)
    copia = os.path.join(carpeta, 'SumatraPDF.exe')
    ajustes = os.path.join(carpeta, 'SumatraPDF-settings.txt')
    al_dia = poner_al_dia(instalado, copia)
    with open(os.path.join(carpeta, 'origen.txt'), 'w', encoding='utf-16') as f:  # el lanzador la pone al día desde ahí
        f.write(instalado)
    original = None
    respaldo, tapas = None, 0
    if os.path.isfile(ajustes):
        def transformar(texto):
            return aplicar(texto, tok, abrir_vbs, oscuro=empezar_en_oscuro(texto, oscuro))

        def antes():
            nonlocal respaldo
            respaldo = respaldar(ajustes)

        modificar_ajustes(ajustes, transformar, antes_de_escribir=antes)
    else:
        original = entorno.sumatra_ajustes(instalado)
        tapas = copiar_miniaturas(os.path.dirname(original), carpeta)
        with bloqueo_ajustes():  # la copia nace del original ya leído: su primera versión no lleva respaldo
            escribir(ajustes, leer(original))

        def transformar(texto):
            return aplicar(texto, tok, abrir_vbs, oscuro=empezar_en_oscuro(texto, oscuro))

        modificar_ajustes(ajustes, transformar)
    if original:
        # El índice fecha cada cambio de página con la hora de este archivo: la copia recién hecha conserva la
        # del original, o lo leído en el Sumatra instalado aparecería como leído hoy.
        os.utime(ajustes, (os.path.getatime(original), os.path.getmtime(original)))
    return {'copia': copia, 'ajustes': ajustes, 'respaldo': respaldo, 'al_dia': al_dia, 'tapas': tapas}


def quitar_aparte():
    """Deshace --aparte: quita el acceso y guarda la carpeta de Sumatra Lectura, con su historial, en respaldos."""
    os.makedirs(RESPALDOS, exist_ok=True)
    destino = os.path.join(RESPALDOS, f'sumatra-lectura-{datetime.now():%Y%m%d-%H%M%S-%f}')
    try:
        os.rename(entorno.APARTE, destino)  # sin copiar y borrar: si la copia está abierta, no se mueve nada
    except OSError:
        print('No pude mover la carpeta de Sumatra Lectura. Ciérralo y vuelve a intentarlo.')
        return 1
    if os.path.isfile(menu_inicio('Sumatra Lectura')):
        os.remove(menu_inicio('Sumatra Lectura'))
    print('Quité Sumatra Lectura del menú Inicio. Su carpeta, con su historial, quedó en', destino)
    print('El SumatraPDF instalado no cambió.')
    return 0


def main(argv):
    if '--deshacer' in argv:
        if os.path.isdir(entorno.APARTE):
            return quitar_aparte()
        if os.path.isfile(menu_inicio()):
            os.remove(menu_inicio())
        return deshacer(entorno.sumatra_ajustes(entorno.sumatra_instalado()))
    aparte = '--aparte' in argv or os.path.isdir(entorno.APARTE)  # una carpeta a medias también se completa
    instalado = entorno.sumatra_instalado()
    if not instalado:
        print('No encuentro SumatraPDF. Instálalo o define SUMATRA_EXE con la ruta de SumatraPDF.exe.')
        return 1
    version = entorno.version_de(instalado)
    if version and version[:2] < VERSION_MINIMA and '--forzar' not in argv:
        print(f'Este tema necesita SumatraPDF {".".join(map(str, VERSION_MINIMA))} o posterior; tienes '
              f'{".".join(map(str, version))}. La 3.7 está en las versiones preliminares de sumatrapdfreader.org.')
        return 2
    original = entorno.sumatra_ajustes(instalado)
    if not os.path.isfile(original) and not (aparte and os.path.isfile(os.path.join(entorno.APARTE, 'SumatraPDF-settings.txt'))):
        print('Todavía no existe la configuración de Sumatra. Ábrelo y ciérralo una vez, y vuelve a ejecutar esto.')
        return 1
    tok = tk.generar(tk.acento_de_windows())
    fallos = tk.verificar(tok) if '--detalle' in argv else sum(
        tk.contraste(e[a], e[b]) < m for e in (tok['claro'], tok['oscuro']) for a, b, m in tk.PARES)
    abrir_vbs = os.path.join(AQUI, 'lecturas', 'abrir.vbs')
    iconos = icono.escribir_iconos(tok)
    fallo_acceso = False
    if aparte:
        try:
            r = crear_aparte(instalado, tok, abrir_vbs, oscuro='--oscuro' in argv)
        except OSError as e:
            print(f'No pude aplicar el tema a Sumatra Lectura: {e}')
            return 1
        print(f'Sumatra Lectura: {r["copia"]}')
        print(f'Tema aplicado a {r["ajustes"]}. El Sumatra instalado y su configuración no cambiaron.')
        if r['tapas']:
            print(f'Tapas del Inicio copiadas del Sumatra instalado: {r["tapas"]}')
        if not r['al_dia']:
            print('Sumatra Lectura está abierto: se pondrá al día la próxima vez que lo abras desde el menú Inicio.')
        if r['respaldo']:
            print(f'Respaldo: {r["respaldo"]}')
        if not _poner_acceso(menu_inicio('Sumatra Lectura'), LANZADOR, iconos['sumatra'],
                             'SumatraPDF con el tema de lectura, aparte del Sumatra instalado',
                             'Sumatra Lectura: en el menú Inicio de Windows. '
                             'Para quitarlo: calibre-debug -e tema_sumatra.py -- --deshacer'):
            fallo_acceso = True
    else:
        respaldo = None

        def transformar(texto):
            return aplicar(texto, tok, abrir_vbs, oscuro=empezar_en_oscuro(texto, '--oscuro' in argv))

        def antes():
            nonlocal respaldo
            respaldo = respaldar(original)

        try:
            modificar_ajustes(original, transformar, antes_de_escribir=antes)
        except OSError as e:
            print(f'No pude aplicar el tema: {e}')
            return 1
        print(f'Tema aplicado a {original}')
        if respaldo:
            print(f'Respaldo: {respaldo}  (para volver atrás: calibre-debug -e tema_sumatra.py -- --deshacer)')
    print(f'Semilla {tok["semilla"]}; pares de contraste WCAG AA que no cumplen: {fallos}')
    if not _poner_acceso(menu_inicio(), abrir_vbs, iconos['lecturas'], mensaje_ok=
                         'Lecturas recientes: en el menú Inicio de Windows, o Alt+R en Sumatra con un libro abierto.'):
        fallo_acceso = True
    return 1 if fallo_acceso else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
