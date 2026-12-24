"""Dónde están SumatraPDF, su configuración y calibre en este equipo.

Cada ruta se puede forzar con una variable de entorno (SUMATRA_EXE, SUMATRA_AJUSTES, CALIBRE_CONFIG,
CALIBRE_BIN); si no, se busca en el registro de Windows y en las ubicaciones habituales.

Si está «Sumatra Libra» (SumatraLibra.exe y sumatra-libra.exe junto al kit), se lee con ella y con el perfil del
Sumatra instalado, que es el que usa. Si no, y existe «Sumatra Lectura» (la copia aparte que crea «tema_sumatra.py --aparte» en la carpeta sumatra\\
del kit), el kit lee y abre los libros con ella y deja en paz el Sumatra instalado.
"""
import codecs, ctypes, os, shutil, sys
from ctypes import wintypes

try:
    import winreg
except ImportError:  # fuera de Windows: solo funcionan las variables de entorno
    winreg = None

AQUI = os.path.dirname(os.path.abspath(__file__))
# «Sumatra Lectura»: copia del Sumatra instalado con su propia configuración (modo portátil de Sumatra).
# Una copia en otra ruta es otro programa para Sumatra: con el mismo ejecutable y -appdata, un libro
# enviado a un perfil termina abierto en la ventana del otro.
APARTE = os.path.join(AQUI, 'sumatra')


def _registro(raiz, ruta, valor=''):
    if not winreg:
        return None
    for vista in (0, winreg.KEY_WOW64_64KEY, winreg.KEY_WOW64_32KEY):
        try:
            with winreg.OpenKey(raiz, ruta, 0, winreg.KEY_READ | vista) as k:
                return winreg.QueryValueEx(k, valor)[0]
        except OSError:
            continue
    return None


def _cp1252_suelto(error):
    """Bytes sueltos que no son UTF-8, leídos como cp1252; lo que sí es UTF-8 se conserva tal cual."""
    return error.object[error.start:error.end].decode('cp1252', errors='replace'), error.end


codecs.register_error('sumatra_cp1252', _cp1252_suelto)


def leer_ajustes(ruta):
    """El texto de un SumatraPDF-settings.txt con saltos \n. Tolera un byte ANSI suelto sin reinterpretar el
    resto: releerlo todo como cp1252 convertía «ú» en «Ãº» y Sumatra creaba entradas duplicadas."""
    with open(ruta, 'rb') as f:
        datos = f.read()
    if datos[:2] in (b'\xff\xfe', b'\xfe\xff'):
        texto = datos.decode('utf-16', errors='replace')  # un archivo cortado a medio escribir no tumba la lectura
    else:
        texto = datos.decode('utf-8-sig', errors='sumatra_cp1252')
    return texto.replace('\r\n', '\n')


def sumatra_libra():
    """SumatraLibra.exe, el lector del icono verde, si está completo en la carpeta del kit."""
    kit = os.path.dirname(APARTE)
    exe = os.path.join(kit, 'SumatraLibra.exe')
    return exe if os.path.isfile(exe) and os.path.isfile(os.path.join(kit, 'sumatra-libra.exe')) else None


def sumatra_exe():
    """El Sumatra con el que se lee: Sumatra Libra; si no está, «Sumatra Lectura»; si tampoco, el instalado."""
    return sumatra_libra() or sumatra_aparte() or sumatra_instalado()


def orden_de_abrir(exe, ruta, pagina=None):
    """La línea de órdenes que abre `ruta` con `exe`. Sumatra Libra se abre con su lanzador: pone en marcha el
    asistente del índice y le pasa su perfil (sin él, el clon crearía uno vacío junto al ejecutable)."""
    en_pagina = ['-page', str(pagina)] if pagina else []
    if os.path.basename(exe).lower() == 'sumatralibra.exe':
        return [os.path.join(os.path.dirname(exe), 'sumatra-libra.exe'), 'lanzar', ruta, *en_pagina]
    return [exe, *en_pagina, '-reuse-instance', ruta]


def libra_exe():
    """sumatra-libra.exe (la parte en Rust del kit), si está: SUMATRA_LIBRA_EXE o junto a este archivo."""
    for ruta in (os.environ.get('SUMATRA_LIBRA_EXE'), os.path.join(AQUI, 'sumatra-libra.exe')):
        if ruta and os.path.isfile(ruta):
            return ruta
    return None


def revisar_libro(ruta, exe=None):
    """Antes de abrir un libro en Sumatra: un EPUB enorme lo cuelga (lo maqueta entero en memoria).
    Sumatra Libra lo mide y, si hace falta, pregunta qué hacer. Devuelve la ruta que se debe abrir
    (la misma o el PDF que eligió el usuario) o None si ya se resolvió (calibre) o se canceló.
    Sin sumatra-libra.exe, o si falla, devuelve la ruta tal cual: nunca impide abrir."""
    import subprocess
    exe = exe or libra_exe()
    if not exe:
        return ruta
    try:
        r = subprocess.run([exe, 'revisar', ruta], capture_output=True, text=True, encoding='utf-8',
                           errors='replace', creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
    except OSError:
        return ruta
    if r.returncode == 3 and r.stdout.strip() and os.path.isfile(r.stdout.strip()):
        return r.stdout.strip()
    if r.returncode == 1:
        return None
    return ruta


def sumatra_aparte(carpeta=None):
    """El ejecutable de «Sumatra Lectura», si ya se creó: la copia y su configuración, juntas."""
    carpeta = carpeta or APARTE
    exe = os.path.join(carpeta, 'SumatraPDF.exe')
    return exe if os.path.isfile(exe) and os.path.isfile(os.path.join(carpeta, 'SumatraPDF-settings.txt')) else None


def sumatra_instalado():
    """El SumatraPDF del equipo: el de SUMATRA_EXE, el que dice el registro o el de las carpetas habituales."""
    if os.environ.get('SUMATRA_EXE') and os.path.isfile(os.environ['SUMATRA_EXE']):
        return os.environ['SUMATRA_EXE']
    candidatos = []
    if winreg:
        for raiz in (winreg.HKEY_CURRENT_USER, winreg.HKEY_LOCAL_MACHINE):
            carpeta = _registro(raiz, r'Software\Microsoft\Windows\CurrentVersion\Uninstall\SumatraPDF', 'InstallLocation')
            if carpeta:
                candidatos.append(os.path.join(carpeta, 'SumatraPDF.exe'))
            candidatos.append(_registro(raiz, r'Software\Microsoft\Windows\CurrentVersion\App Paths\SumatraPDF.exe'))
    candidatos += [os.path.join(os.environ.get(v, ''), 'SumatraPDF', 'SumatraPDF.exe')
                   for v in ('ProgramFiles', 'ProgramFiles(x86)', 'LOCALAPPDATA')]
    candidatos.append(shutil.which('SumatraPDF.exe'))
    return next((c for c in candidatos if c and os.path.isfile(c)), None)


def sumatra_ajustes(exe=None):
    """El archivo de configuración: junto al ejecutable si es la versión portátil, si no en %LOCALAPPDATA%."""
    if os.environ.get('SUMATRA_AJUSTES'):
        return os.environ['SUMATRA_AJUSTES']
    exe = exe or sumatra_exe()
    if exe:
        portatil = os.path.join(os.path.dirname(exe), 'SumatraPDF-settings.txt')
        if os.path.isfile(portatil):
            return portatil
    return os.path.join(os.environ.get('LOCALAPPDATA', ''), 'SumatraPDF', 'SumatraPDF-settings.txt')


def version_de(exe):
    """Versión de un ejecutable de Windows como tupla (3, 7, 0, 24414), o None."""
    if not exe or not hasattr(ctypes, 'windll'):
        return None
    ver = ctypes.windll.version
    tam = ver.GetFileVersionInfoSizeW(exe, None)
    if not tam:
        return None
    datos = ctypes.create_string_buffer(tam)
    if not ver.GetFileVersionInfoW(exe, 0, tam, datos):
        return None
    puntero, largo = ctypes.c_void_p(), wintypes.UINT()
    if not ver.VerQueryValueW(datos, '\\', ctypes.byref(puntero), ctypes.byref(largo)):
        return None
    campos = ctypes.cast(puntero, ctypes.POINTER(wintypes.DWORD * 13)).contents  # VS_FIXEDFILEINFO
    alto, bajo = campos[2], campos[3]
    return alto >> 16, alto & 0xFFFF, bajo >> 16, bajo & 0xFFFF


def calibre_config():
    if os.environ.get('CALIBRE_CONFIG'):
        return os.environ['CALIBRE_CONFIG']
    try:
        from calibre.constants import config_dir  # dentro de calibre-debug: la carpeta real, también en la portátil
        return config_dir
    except ImportError:
        return os.path.join(os.environ.get('APPDATA', ''), 'calibre')


def calibre_bin():
    """Carpeta con pdfinfo y pdftoppm, que vienen con calibre."""
    if os.environ.get('CALIBRE_BIN'):
        return os.environ['CALIBRE_BIN']
    candidatos = [os.path.join(os.path.dirname(sys.executable), 'app', 'bin'), os.path.dirname(sys.executable)]
    candidatos += [os.path.join(os.environ.get(v, ''), 'Calibre2', 'app', 'bin') for v in ('ProgramFiles', 'ProgramFiles(x86)')]
    return next((c for c in candidatos if os.path.isfile(os.path.join(c, 'pdfinfo.exe'))), candidatos[0])


if __name__ == '__main__':
    exe = sumatra_exe()
    print('SumatraPDF instalado:', sumatra_instalado(), version_de(sumatra_instalado()))
    print('Sumatra Lectura:', sumatra_aparte() or 'no creado (tema_sumatra.py --aparte)')
    print('Sumatra con el que se lee:', exe, version_de(exe))
    print('Configuración de Sumatra:', sumatra_ajustes(exe))
    print('Configuración de calibre:', calibre_config())
    print('pdfinfo/pdftoppm:', calibre_bin())
