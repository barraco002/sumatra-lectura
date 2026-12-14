"""Activa el Inicio de Sumatra (la pestaña Home) y lo llena: tapas enteras y también los libros leídos en calibre.

    calibre-debug -e inicio.py

Sumatra guarda la miniatura de cada documento del Inicio como <md5 de la ruta>.png de 212x150 en sumatrapdfcache;
aquí se reemplaza por la tapa completa. Antes de escribir la configuración se guarda un respaldo
(se restaura con «calibre-debug -e tema_sumatra.py -- --deshacer»).
Si existe Sumatra Lectura (tema_sumatra.py --aparte), trabaja sobre ella y no sobre el Sumatra instalado.
"""
import hashlib, os, re, sys

RAIZ = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [RAIZ, os.path.join(RAIZ, 'lecturas')]
import indice, tema_sumatra
from qt.core import QColor, QGuiApplication, QImage, QPainter, QRect, Qt

ANCHO, ALTO = 212, 150  # miniaturas del Inicio de Sumatra
# Obras enormes (enciclopedias de varios tomos) tardan demasiado en paginarse en Sumatra: no se agregan al Inicio.
MAXIMO_PAGINAS = 20000
MAXIMO_BYTES = 300 * 1024 * 1024
LISTA = re.compile(r'^FileStates \[\n(.*?)^\]', re.M | re.S)
ENTRADA = re.compile(r'^\t\[\n.*?^\t\]\n', re.M | re.S)  # una entrada entera, con sus sublistas


def carpeta_de_miniaturas():
    return os.path.join(os.path.dirname(indice.SUMATRA_AJUSTES), 'sumatrapdfcache')


def demasiado_grande(rec):
    return (rec.get('paginas') or 0) > MAXIMO_PAGINAS or os.path.getsize(rec['ruta']) > MAXIMO_BYTES


def miniatura(portada, ruta, carpeta=None):
    """La tapa entera a toda la altura, sobre sus propios colores desenfocados: el Inicio ya no corta los títulos."""
    img = QImage(portada)
    if img.isNull():
        return False
    suave, libre = Qt.TransformationMode.SmoothTransformation, Qt.AspectRatioMode.IgnoreAspectRatio
    lienzo = img.scaled(4, 3, libre, suave).scaled(ANCHO, ALTO, libre, suave).convertToFormat(QImage.Format.Format_RGB32)
    tapa = img.scaled(ANCHO, ALTO, Qt.AspectRatioMode.KeepAspectRatio, suave)
    x, y = (ANCHO - tapa.width()) // 2, (ALTO - tapa.height()) // 2
    p = QPainter(lienzo)
    p.fillRect(lienzo.rect(), QColor(0, 0, 0, 64))
    for i in range(1, 6):  # sombra que se desvanece en 5 px
        p.fillRect(QRect(x - i, y - i, tapa.width() + 2 * i, tapa.height() + 2 * i), QColor(0, 0, 0, 14))
    p.drawImage(x, y, tapa)
    p.end()
    carpeta = carpeta or carpeta_de_miniaturas()
    os.makedirs(carpeta, exist_ok=True)
    return lienzo.save(os.path.join(carpeta, hashlib.md5(ruta.encode('utf-8')).hexdigest() + '.png'), 'PNG')


def guardar_posiciones(datos, claves):
    """Guardado final del índice al activar Inicio: recarga lecturas.json bajo el bloqueo y
    aplica solo las pos_sumatra de `claves` (los libros nuevos de calibre) desde la foto `datos`,
    para no pisar lo que otro escritor haya guardado durante las miniaturas. Devuelve lo guardado."""
    with indice.bloqueo_lecturas():
        frescos = indice.cargar()
        libros = frescos.setdefault('libros', {})
        for clave in claves:
            origen = datos.get('libros', {}).get(clave)
            if origen is not None and clave in libros and 'pos_sumatra' in origen:
                libros[clave]['pos_sumatra'] = origen['pos_sumatra']
        indice.guardar(frescos)
        return frescos


def _ruta_de(entrada):
    m = re.search(r'^\t\tFilePath = (.*)$', entrada, re.M)
    return m.group(1) if m else ''


def main():
    app = QGuiApplication.instance() or QGuiApplication([])  # QImage necesita una aplicación de Qt
    ajustes = indice.SUMATRA_AJUSTES
    if not os.path.isfile(ajustes):
        print('Todavía no existe la configuración de Sumatra. Ábrelo y ciérralo una vez, y vuelve a ejecutar esto.')
        return 1
    datos = indice.actualizar()
    candidatos = [rec for rec in indice.visibles(datos) if not rec.get('falta') and not demasiado_grande(rec)]
    # Las tapas primero (lo lento), y solo después leer-cambiar-escribir la configuración: así la ventana en la
    # que Sumatra puede guardar su historial entre medias queda en milisegundos, no en lo que tarden las tapas.
    portadas = sum(miniatura(os.path.join(indice.DATOS_DIR, rec['portada']), rec['ruta'])
                   for rec in candidatos if rec.get('portada'))
    nuevos = []
    claves_nuevos = []
    respaldo = None

    def transformar(t):
        nonlocal nuevos, claves_nuevos
        nuevos = []
        claves_nuevos = []
        for clave, valor in (('NoHomeTab', 'false'), ('ShowStartPage', 'true'), ('RestoreSession', 'false'),
                             ('HomePageSortByFrequentlyRead', 'false')):
            t = tema_sumatra.poner(t, clave, valor)
        if not LISTA.search(t):
            t = t.rstrip('\n') + '\nFileStates [\n]\n'
        m = LISTA.search(t)
        existentes = ENTRADA.findall(m.group(1))
        en_sumatra = {indice.clave(_ruta_de(e)) for e in existentes}

        for rec in candidatos:
            # Lo leído en el visor de calibre que Sumatra todavía no tiene en su historial.
            if indice.clave(rec['ruta']) not in en_sumatra and 'calibre' in rec.get('fuentes', []):
                pagina = max(1, round((rec.get('progreso') or 0) * (rec.get('paginas') or 1)))
                rec['pos_sumatra'] = str(pagina)  # así el índice no la toma por una lectura nueva en Sumatra
                claves_nuevos.append(indice.clave(rec['ruta']))
                nuevos.append((rec['ultima'], f'\t[\n\t\tFilePath = {rec["ruta"]}\n\t\tOpenCount = 1\n\t\tPageNo = {pagina}\n\t]\n'))

        if nuevos and ''.join(existentes) == m.group(1):
            # El historial de Sumatra va del más reciente al más antiguo: cada libro nuevo entra en su fecha.
            def fecha(entrada):
                return datos['libros'].get(indice.clave(_ruta_de(entrada)), {}).get('ultima') or ''
            nuevos.sort(reverse=True)
            cuerpo, i = [], 0
            for e in existentes:
                while i < len(nuevos) and nuevos[i][0] > fecha(e):
                    cuerpo.append(nuevos[i][1])
                    i += 1
                cuerpo.append(e)
            cuerpo += [texto for _, texto in nuevos[i:]]
        else:
            cuerpo = [m.group(1)] + [texto for _, texto in nuevos]
        return t[:m.start(1)] + ''.join(cuerpo) + t[m.end(1):]

    def antes():
        nonlocal respaldo
        respaldo = tema_sumatra.respaldar(ajustes)

    try:
        _final, escribio = tema_sumatra.modificar_ajustes(ajustes, transformar, antes_de_escribir=antes)
    except OSError:
        print('No pude activar Inicio: Sumatra guardó su configuración en los 3 intentos. Ciérralo y repite.')
        return 1
    if escribio:  # sin cambios no hay respaldo nuevo ni índice que guardar: repetir Inicio no toca nada
        # La foto `datos` es de antes de las miniaturas: al guardar se recarga lo fresco y
        # solo se aplican las pos_sumatra de los libros nuevos (ver guardar_posiciones).
        guardar_posiciones(datos, claves_nuevos)
        print('Respaldo:', respaldo)
    print(f'Inicio activado. Tapas: {portadas}. Agregados desde calibre: {len(nuevos)}.')
    for _, texto in nuevos:
        print('  +', os.path.basename(_ruta_de(texto)))
    return 0


if __name__ == '__main__':
    sys.exit(main())
