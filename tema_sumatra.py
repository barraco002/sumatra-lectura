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
import glob, os, re, shutil, subprocess, sys
from datetime import datetime

AQUI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, AQUI)
import entorno, icono
import tokens as tk

RESPALDOS = os.path.join(AQUI, 'respaldos')
LANZADOR = os.path.join(AQUI, 'sumatra_lectura.vbs')  # abre Sumatra Lectura y antes lo pone al día
TEMAS_DEL_KIT = ('Material claro', 'Material oscuro', 'Lapislázuli')  # Lapislázuli: versión anterior del kit
VERSION_MINIMA = (3, 7)


# ------------------------------------------------------------------ el formato de configuración de Sumatra
# Texto con pares «Clave = valor» y bloques «Nombre [ … ]» indentados con tabuladores.

def leer(ruta):
    return entorno.leer_ajustes(ruta)  # UTF-8 con BOM; un byte ANSI suelto no estropea el resto


def escribir(ruta, texto):
    """Como lo escribe Sumatra (BOM y CRLF), pero sin dejar nunca el archivo a medias: se escribe al lado y se
    sustituye de una vez. Un corte entre el vaciado y el final ya no deja la configuración truncada."""
    temporal = f'{ruta}.{os.getpid()}.tmp'
    try:
        with open(temporal, 'w', encoding='utf-8-sig', newline='\r\n') as f:
            f.write(texto)
            f.flush()
            os.fsync(f.fileno())
        os.replace(temporal, ruta)
    finally:
        if os.path.exists(temporal):
            os.unlink(temporal)


def _bloque(t, nombre):
    m = re.search(r'^' + re.escape(nombre) + r' \[\n(.*?)^\]', t, re.M | re.S)
    if not m:
        raise KeyError(f'falta el bloque {nombre} en la configuración de Sumatra')
    return m


def poner(t, clave, valor):
    patron = re.compile(r'^' + re.escape(clave) + r' = .*$', re.M)
    if patron.search(t):
        return patron.sub(lambda _: f'{clave} = {valor}', t, count=1)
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
        'NotificationBackgroundColor': e['inverseSurface'], 'NotificationHighlightColor': e['inversePrimary'],
        'NotificationHighlightTextColor': e['inverseOnSurface'],
    }


def css(encabezado):
    """CSS de lectura para EPUB: Sitka, párrafos separados (WCAG 1.4.8) y encabezados de texto grande."""
    return ('html, body { background-color: #ffffff !important; color: #000000 !important; } '
            "body { font-family: 'Sitka Text', serif !important; line-height: 1.6 !important; text-align: left !important; } "
            'p { margin: 0 0 0.85em 0 !important; text-indent: 0 !important; } '
            # Encabezados en tamaño de «texto grande» (>= 18 pt, o >= 14 pt en negrita): con 3:1 basta en ambos esquemas.
            "h1, h2, h3, h4, h5, h6 { font-family: 'Segoe UI', sans-serif !important; font-weight: 700 !important; "
            f'color: {encabezado} !important; line-height: 1.25 !important; text-align: left !important; }} '
            'h1 { font-size: 1.75em !important; font-weight: 600 !important; margin: 1.2em 0 0.8em !important; } '
            'h2 { font-size: 1.4em !important; margin: 1.4em 0 0.5em !important; } '
            'h3, h4, h5, h6 { font-size: 1.2em !important; margin: 1.2em 0 0.4em !important; } '
            f'blockquote {{ margin: 1em 0 !important; padding-left: 1em !important; border-left: 3px solid {encabezado}; '
            'font-style: italic !important; } '
            # Sumatra 3.7 pinta los enlaces con el LinkColor del tema; esto es solo el respaldo.
            'a { color: #000000 !important; text-decoration: underline !important; } '
            'pre, code, tt, kbd { font-family: Consolas, monospace !important; font-size: 0.9em !important; } '
            'img { max-width: 100% !important; }')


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
    t = poner_en(t, 'EBookUI', 'CustomCSS', css(P['primary']['50']))  # tono 50: ~4,2:1 sobre claro y sobre oscuro
    t = poner_en(t, 'EBookUI', 'FontName', 'Sitka Text')
    for clave, valor in (('HighlightColor', '#ffd966'), ('UnderlineColor', P['primary']['50']),
                         ('SquigglyColor', P['tertiary']['50']), ('StrikeOutColor', P['error']['50'])):
        t = poner_en(t, 'Annotations', clave, valor)
    # Atajos, visores externos y buscadores: los del kit se ponen al día y los que añadió el usuario se quedan.
    atajos = [
        {'Cmd': 'CmdToggleBookmarks', 'Key': 'F12', 'Name': 'Mostrar u ocultar el índice', 'ToolbarText': 'Índice'},
        {'Cmd': 'CmdToggleLightDarkTheme', 'Key': 'Shift + I', 'Name': 'Cambiar entre claro y noche', 'ToolbarText': 'Noche'},
        {'Cmd': 'CmdCommandPalette #', 'Key': 'Alt + H', 'Name': 'Historial de documentos'}]
    t = fusionar_lista(t, 'Shortcuts', atajos, lambda e: e.get('Cmd') in {a['Cmd'] for a in atajos})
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


def _prefijo(ruta):
    """Los respaldos de Sumatra Lectura llevan otro nombre: --deshacer nunca cruza una configuración con la otra."""
    aparte = os.path.normcase(os.path.abspath(entorno.APARTE)) + os.sep
    return 'SumatraLectura-settings' if os.path.normcase(os.path.abspath(ruta)).startswith(aparte) else 'SumatraPDF-settings'


def respaldar(ruta):
    os.makedirs(RESPALDOS, exist_ok=True)
    destino = os.path.join(RESPALDOS, f'{_prefijo(ruta)}-{datetime.now():%Y%m%d-%H%M%S}.txt')
    shutil.copy2(ruta, destino)
    return destino


def deshacer(ruta):
    respaldos = sorted(glob.glob(os.path.join(RESPALDOS, _prefijo(ruta) + '-*.txt')))
    if not respaldos:
        print('No hay respaldos en', RESPALDOS)
        return 1
    ultimo = respaldos[-1]
    if os.path.isfile(ruta):
        # Lo de ahora también se guarda: deshacer por error no debe perder el historial reciente.
        shutil.copy2(ruta, os.path.join(RESPALDOS, f'{_prefijo(ruta)}-antes-de-deshacer-{datetime.now():%Y%m%d-%H%M%S}.bak'))
    shutil.copy2(ultimo, ruta)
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
    if os.path.isfile(ajustes):
        respaldo, texto, tapas = respaldar(ajustes), leer(ajustes), 0
    else:
        original = entorno.sumatra_ajustes(instalado)
        respaldo, texto = None, leer(original)
        tapas = copiar_miniaturas(os.path.dirname(original), carpeta)
    escribir(ajustes, aplicar(texto, tok, abrir_vbs, oscuro=empezar_en_oscuro(texto, oscuro)))
    if original:
        # El índice fecha cada cambio de página con la hora de este archivo: la copia recién hecha conserva la
        # del original, o lo leído en el Sumatra instalado aparecería como leído hoy.
        os.utime(ajustes, (os.path.getatime(original), os.path.getmtime(original)))
    return {'copia': copia, 'ajustes': ajustes, 'respaldo': respaldo, 'al_dia': al_dia, 'tapas': tapas}


def quitar_aparte():
    """Deshace --aparte: quita el acceso y guarda la carpeta de Sumatra Lectura, con su historial, en respaldos."""
    os.makedirs(RESPALDOS, exist_ok=True)
    destino = os.path.join(RESPALDOS, f'sumatra-lectura-{datetime.now():%Y%m%d-%H%M%S}')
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
    if aparte:
        r = crear_aparte(instalado, tok, abrir_vbs, oscuro='--oscuro' in argv)
        print(f'Sumatra Lectura: {r["copia"]}')
        print(f'Tema aplicado a {r["ajustes"]}. El Sumatra instalado y su configuración no cambiaron.')
        if r['tapas']:
            print(f'Tapas del Inicio copiadas del Sumatra instalado: {r["tapas"]}')
        if not r['al_dia']:
            print('Sumatra Lectura está abierto: se pondrá al día la próxima vez que lo abras desde el menú Inicio.')
        if r['respaldo']:
            print(f'Respaldo: {r["respaldo"]}')
        if acceso_directo(menu_inicio('Sumatra Lectura'), LANZADOR, iconos['sumatra'],
                          'SumatraPDF con el tema de lectura, aparte del Sumatra instalado'):
            print('Sumatra Lectura: en el menú Inicio de Windows. '
                  'Para quitarlo: calibre-debug -e tema_sumatra.py -- --deshacer')
    else:
        respaldo = respaldar(original)
        texto = leer(original)
        escribir(original, aplicar(texto, tok, abrir_vbs, oscuro=empezar_en_oscuro(texto, '--oscuro' in argv)))
        print(f'Tema aplicado a {original}')
        print(f'Respaldo: {respaldo}  (para volver atrás: calibre-debug -e tema_sumatra.py -- --deshacer)')
    print(f'Semilla {tok["semilla"]}; pares de contraste WCAG AA que no cumplen: {fallos}')
    if acceso_directo(menu_inicio(), abrir_vbs, iconos['lecturas']):
        print('Lecturas recientes: en el menú Inicio de Windows, o Alt+R en Sumatra con un libro abierto.')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
