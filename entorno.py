"""Dónde están SumatraPDF, su configuración y calibre en este equipo.

Cada ruta se puede forzar con una variable de entorno (SUMATRA_EXE, SUMATRA_AJUSTES, CALIBRE_CONFIG,
CALIBRE_BIN); si no, se busca en el registro de Windows y en las ubicaciones habituales.
"""
import ctypes, os, shutil, sys
from ctypes import wintypes

try:
    import winreg
except ImportError:  # fuera de Windows: solo funcionan las variables de entorno
    winreg = None

AQUI = os.path.dirname(os.path.abspath(__file__))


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


def sumatra_exe():
    if os.environ.get('SUMATRA_EXE'):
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
    print('SumatraPDF:', exe, version_de(exe))
    print('Configuración de Sumatra:', sumatra_ajustes(exe))
    print('Configuración de calibre:', calibre_config())
    print('pdfinfo/pdftoppm:', calibre_bin())
