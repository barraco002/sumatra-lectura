"""Descarga fuentes libres de lectura (Google Fonts, OFL/Apache) y Aptos (Microsoft) y las instala para el usuario.

Uso: python -I instalar_fuentes.py <carpeta_de_descarga>
Instala en %LOCALAPPDATA%\\Microsoft\\Windows\\Fonts y registra en HKCU. No toca las fuentes del sistema.
"""
import ctypes
import io
import os
import re
import struct
import sys
import urllib.request
import winreg
import zipfile

FAMILIAS = [
    # Serif de libro
    'Literata', 'Lora', 'Merriweather', 'EB Garamond', 'Crimson Pro', 'Crimson Text', 'Cormorant Garamond',
    'Source Serif 4', 'PT Serif', 'Gelasio', 'Tinos', 'Caladea', 'Cardo', 'Old Standard TT', 'Libre Caslon Text',
    'Newsreader', 'Petrona', 'Besley', 'Brygada 1918', 'Andada Pro', 'Ibarra Real Nova', 'Sorts Mill Goudy',
    'Charis SIL', 'Noticia Text', 'Alegreya', 'Vollkorn', 'Spectral', 'Gentium Book Plus', 'Noto Serif',
    'Libre Baskerville', 'IBM Plex Serif', 'Bitter', 'Domine', 'Frank Ruhl Libre', 'Playfair Display',
    'Bodoni Moda', 'Rosarivo', 'Cormorant', 'Amiri',
    # Sans
    'Open Sans', 'Lato', 'Noto Sans', 'Carlito', 'Arimo', 'Atkinson Hyperlegible', 'Inter', 'Nunito Sans',
    'IBM Plex Sans', 'Work Sans', 'Figtree', 'Lexend', 'Source Sans 3', 'Public Sans', 'Roboto', 'Mulish',
]
ESTILOS = [('Regular', 0, 400), ('Italic', 1, 400), ('Bold', 0, 700), ('BoldItalic', 1, 700)]
APTOS = 'https://download.microsoft.com/download/8/6/0/860a94fa-7feb-44ef-ac79-c072d9113d69/Microsoft%20Aptos%20Fonts.zip'
DESTINO = os.path.join(os.environ['LOCALAPPDATA'], 'Microsoft', 'Windows', 'Fonts')
CLAVE = r'Software\Microsoft\Windows NT\CurrentVersion\Fonts'


def bajar(url, ua='Mozilla/4.0'):
    req = urllib.request.Request(url, headers={'User-Agent': ua})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read()


def nombre_completo(datos):
    """Nombre completo (nameID 4) de una fuente TrueType/OpenType; None si no es una fuente válida."""
    if datos[:4] not in (b'\x00\x01\x00\x00', b'OTTO', b'true'):
        return None
    n = struct.unpack('>H', datos[4:6])[0]
    for i in range(n):
        tag, _, off, _ = struct.unpack('>4sIII', datos[12 + 16 * i:28 + 16 * i])
        if tag != b'name':
            continue
        _, cuenta, base = struct.unpack('>HHH', datos[off:off + 6])
        mejor = None
        for j in range(cuenta):
            pid, eid, lid, nid, largo, o = struct.unpack('>6H', datos[off + 6 + 12 * j:off + 18 + 12 * j])
            if nid != 4:
                continue
            crudo = datos[off + base + o:off + base + o + largo]
            if pid == 3:
                texto = crudo.decode('utf-16-be', 'replace')
                if lid == 0x409 or mejor is None:
                    mejor = texto
            elif pid == 1 and mejor is None:
                mejor = crudo.decode('latin-1')
        return mejor
    return None


def _descartar(ruta, archivo):
    """Borra el archivo recién escrito para que la próxima ejecución reintente
    la instalación (si quedara en DESTINO, main lo daría por «ya estaba» para
    siempre). Si aun así no se puede borrar, se dice claramente: no es lo
    mismo que un rechazo limpio."""
    try:
        os.remove(ruta)
    except FileNotFoundError:
        pass
    except OSError as e:
        print(f'  OJO: no pude borrar el archivo a medias {archivo} ({e}); se quedará como «ya estaba» y habrá que quitarlo a mano.')


def instalar(datos, archivo, registro, add_font_resource=None, remove_font_resource=None):
    nombre = nombre_completo(datos)
    if not nombre:
        print('  no es una fuente válida, la salto:', archivo)
        return False
    ruta = os.path.join(DESTINO, archivo)
    if os.path.exists(ruta):
        return False
    anadir = add_font_resource or ctypes.windll.gdi32.AddFontResourceW
    retirar = remove_font_resource or ctypes.windll.gdi32.RemoveFontResourceW
    anadida = False
    try:
        with open(ruta, 'wb') as f:
            f.write(datos)
        if not anadir(ruta):
            # AddFontResourceW devolvió 0: Windows rechazó la fuente. No se
            # escribe el valor de registro como instalada y se borra el
            # archivo recién escrito, para el reintento de la próxima vez.
            print('  Windows rechazó la fuente (AddFontResourceW=0); no la marco instalada:', archivo)
            _descartar(ruta, archivo)
            return False
        anadida = True
        winreg.SetValueEx(registro, f'{nombre} (TrueType)', 0, winreg.REG_SZ, ruta)
    except Exception as e:
        # Fallo a mitad de camino (escritura parcial, registro denegado…):
        # sin limpieza, el archivo quedaría en DESTINO y main lo tomaría por
        # «ya estaba» para siempre. Se desregistra de la sesión si llegó a
        # añadirse, se borra el archivo y se devuelve False para reintentar.
        if anadida:
            try:
                retirar(ruta)
            except Exception as e2:
                print(f'  OJO: no pude retirar de esta sesión la fuente a medias {archivo} ({e2}); seguirá visible hasta reiniciar las aplicaciones.')
        print('  no pude instalar la fuente; no la marco instalada y se reintentará:', archivo, e)
        _descartar(ruta, archivo)
        return False
    return True


def main():
    descarga = sys.argv[1]
    os.makedirs(descarga, exist_ok=True)
    os.makedirs(DESTINO, exist_ok=True)
    nuevas = 0
    faltan = []
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, CLAVE) as reg:
        for fam in FAMILIAS:
            base = fam.replace(' ', '')
            hechas = []
            for estilo, ital, peso in ESTILOS:
                archivo = f'{base}-{estilo}.ttf'
                if os.path.exists(os.path.join(DESTINO, archivo)):
                    hechas.append(estilo + ' (ya estaba)')
                    continue
                url_css = ('https://fonts.googleapis.com/css2?family=' + fam.replace(' ', '+')
                           + f':ital,wght@{ital},{peso}')
                try:
                    css = bajar(url_css).decode('utf-8')
                except Exception:
                    continue  # la familia no tiene ese estilo
                m = re.search(r'url\((https://fonts\.gstatic\.com/[^)]+\.ttf)\)', css)
                if not m:
                    continue
                datos = bajar(m.group(1))
                with open(os.path.join(descarga, archivo), 'wb') as f:
                    f.write(datos)
                if instalar(datos, archivo, reg):
                    nuevas += 1
                    hechas.append(estilo)
            print(f'{fam}: {", ".join(hechas) or "nada"}')
            if not hechas:
                faltan.append(fam)
        # Aptos, la letra por defecto de Word desde 2023
        try:
            z = zipfile.ZipFile(io.BytesIO(bajar(APTOS)))
            aptos = 0
            for n in z.namelist():
                if n.lower().endswith('.ttf') and '/' not in n.strip('/').split('/')[-1]:
                    archivo = os.path.basename(n)
                    datos = z.read(n)
                    with open(os.path.join(descarga, archivo), 'wb') as f:
                        f.write(datos)
                    if instalar(datos, archivo, reg):
                        aptos += 1
            nuevas += aptos
            print(f'Aptos (Microsoft): {aptos} archivos nuevos')
        except Exception as e:
            print('Aptos falló:', e)
    ctypes.windll.user32.SendMessageTimeoutW(0xFFFF, 0x001D, 0, 0, 2, 3000, None)  # WM_FONTCHANGE
    print(f'\nArchivos de fuente nuevos: {nuevas}')
    if faltan:
        print('Sin descargar:', ', '.join(faltan))


if __name__ == '__main__':
    main()
