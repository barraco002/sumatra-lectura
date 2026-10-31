"""Aplica a SumatraPDF 3.7 el tema de lectura Material 3 (claro y noche), con respaldo, o lo deshace.
También deja «Lecturas recientes» en el menú Inicio de Windows.

Uso (con el Python de calibre o con cualquier Python 3 de Windows):
    calibre-debug -e tema_sumatra.py               aplica el tema
    calibre-debug -e tema_sumatra.py --deshacer    restaura el último respaldo
    python tema_sumatra.py --oscuro                aplica el tema empezando en el esquema oscuro

Sumatra relee su configuración al instante, así que no hace falta cerrarlo; para que un libro ya abierto
tome la nueva tipografía, hay que volver a abrirlo.
"""
import glob, os, re, shutil, subprocess, sys
from datetime import datetime

AQUI = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, AQUI)
import entorno
import tokens as tk

RESPALDOS = os.path.join(AQUI, 'respaldos')
TEMAS_DEL_KIT = ('Material claro', 'Material oscuro', 'Lapislázuli')  # Lapislázuli: versión anterior del kit
VERSION_MINIMA = (3, 7)


# ------------------------------------------------------------------ el formato de configuración de Sumatra
# Texto con pares «Clave = valor» y bloques «Nombre [ … ]» indentados con tabuladores.

def leer(ruta):
    with open(ruta, encoding='utf-8-sig') as f:
        return f.read().replace('\r\n', '\n')


def escribir(ruta, texto):
    with open(ruta, 'w', encoding='utf-8-sig', newline='\r\n') as f:  # como lo escribe Sumatra: BOM y CRLF
        f.write(texto)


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
            ('Theme', 'Material oscuro' if oscuro else 'Material claro'), ('LastDarkTheme', 'Material oscuro'),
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
    t = poner_lista(t, 'Shortcuts', [
        {'Cmd': 'CmdToggleBookmarks', 'Key': 'F12', 'Name': 'Mostrar u ocultar el índice', 'ToolbarText': 'Índice'},
        {'Cmd': 'CmdToggleLightDarkTheme', 'Key': 'Shift + I', 'Name': 'Cambiar entre claro y noche', 'ToolbarText': 'Noche'},
        {'Cmd': 'CmdCommandPalette #', 'Key': 'Alt + H', 'Name': 'Historial de documentos'}])
    t = poner_lista(t, 'ExternalViewers', [{'CommandLine': rf'C:\Windows\System32\wscript.exe "{abrir_vbs}"',
                                            'Name': '&Lecturas recientes', 'Filter': '*', 'Key': 'Alt + R'}])
    # Sumatra escribe «$» como «$$» en sus valores
    t = poner_lista(t, 'SelectionHandlers', [
        {'URL': 'https://dle.rae.es/$${selection}', 'Name': 'Buscar en la &RAE'},
        {'URL': 'https://es.wikipedia.org/w/index.php?search=$${selection}', 'Name': 'Buscar en &Wikipedia'}])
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


def menu_inicio():
    return os.path.join(os.environ.get('APPDATA', ''), 'Microsoft', 'Windows', 'Start Menu', 'Programs', 'Lecturas recientes.lnk')


def acceso_directo(lnk, abrir_vbs, icono):
    """La ventana en el menú Inicio de Windows: Sumatra solo atiende Alt+R con un libro abierto, no en su Inicio."""
    script = ('$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:LNK); '
              '$s.TargetPath = Join-Path $env:windir "System32\\wscript.exe"; '
              '$s.Arguments = \'"\' + $env:VBS + \'"\'; $s.WorkingDirectory = Split-Path $env:VBS; '
              '$s.IconLocation = $env:ICONO + ",0"; $s.Description = "Lecturas recientes de Sumatra y calibre"; $s.Save()')
    os.makedirs(os.path.dirname(lnk), exist_ok=True)
    r = subprocess.run(['powershell', '-NoProfile', '-NonInteractive', '-Command', script], capture_output=True,
                       env=dict(os.environ, LNK=lnk, VBS=abrir_vbs, ICONO=icono), creationflags=0x08000000)
    return r.returncode == 0 and os.path.isfile(lnk)


def respaldar(ruta):
    os.makedirs(RESPALDOS, exist_ok=True)
    destino = os.path.join(RESPALDOS, f'SumatraPDF-settings-{datetime.now():%Y%m%d-%H%M%S}.txt')
    shutil.copy2(ruta, destino)
    return destino


def deshacer(ruta):
    respaldos = sorted(glob.glob(os.path.join(RESPALDOS, 'SumatraPDF-settings-*.txt')))
    if not respaldos:
        print('No hay respaldos en', RESPALDOS)
        return 1
    shutil.copy2(respaldos[-1], ruta)
    print('Restaurado', os.path.basename(respaldos[-1]))
    return 0


def main(argv):
    exe = entorno.sumatra_exe()
    ajustes = entorno.sumatra_ajustes(exe)
    if '--deshacer' in argv:
        if os.path.isfile(menu_inicio()):
            os.remove(menu_inicio())
        return deshacer(ajustes)
    version = entorno.version_de(exe)
    if not exe:
        print('No encuentro SumatraPDF. Instálalo o define SUMATRA_EXE con la ruta de SumatraPDF.exe.')
        return 1
    if version and version[:2] < VERSION_MINIMA and '--forzar' not in argv:
        print(f'Este tema necesita SumatraPDF {".".join(map(str, VERSION_MINIMA))} o posterior; tienes '
              f'{".".join(map(str, version))}. La 3.7 está en las versiones preliminares de sumatrapdfreader.org.')
        return 2
    if not os.path.isfile(ajustes):
        print('Todavía no existe la configuración de Sumatra. Ábrelo y ciérralo una vez, y vuelve a ejecutar esto.')
        return 1
    tok = tk.generar(tk.acento_de_windows())
    fallos = tk.verificar(tok) if '--detalle' in argv else sum(
        tk.contraste(e[a], e[b]) < m for e in (tok['claro'], tok['oscuro']) for a, b, m in tk.PARES)
    copia = respaldar(ajustes)
    abrir_vbs = os.path.join(AQUI, 'lecturas', 'abrir.vbs')
    texto = leer(ajustes)
    escribir(ajustes, aplicar(texto, tok, abrir_vbs, oscuro=empezar_en_oscuro(texto, '--oscuro' in argv)))
    print(f'Tema aplicado a {ajustes}')
    print(f'Semilla {tok["semilla"]}; pares de contraste WCAG AA que no cumplen: {fallos}')
    print(f'Respaldo: {copia}  (para volver atrás: tema_sumatra.py --deshacer)')
    if acceso_directo(menu_inicio(), abrir_vbs, exe):
        print('Lecturas recientes: en el menú Inicio de Windows, o Alt+R en Sumatra con un libro abierto.')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
