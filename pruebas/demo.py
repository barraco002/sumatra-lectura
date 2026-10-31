"""Datos de demostración (obras de dominio público) y capturas de «Lecturas recientes» para la documentación.

    calibre-debug -e pruebas\\demo.py

Genera portadas tipográficas, un lecturas.json de ejemplo y las capturas en docs\\capturas.
No lee el historial real de Sumatra ni de calibre.
"""
import json, os, subprocess, sys, tempfile
from datetime import datetime, timedelta, timezone

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SALIDA = os.path.join(RAIZ, 'docs', 'capturas')
DATOS = tempfile.mkdtemp(prefix='sumatra-lectura-demo-')

from qt.core import QColor, QFont, QGuiApplication, QImage, QPainter, QRectF, Qt
app = QGuiApplication.instance() or QGuiApplication([])

AHORA = datetime.now(timezone.utc)
LIBROS = [  # título, autor, color de tapa, avance, días desde que empezó, días desde la última lectura, páginas
    ('Don Quijote de la Mancha', 'Miguel de Cervantes', '#7a2e1f', 0.62, 19, 0, 1132),
    ('Niebla', 'Miguel de Unamuno', '#2f4858', 0.81, 6, 1, 286),
    ('Rimas', 'Gustavo Adolfo Bécquer', '#4a3b6b', 1.0, 29, 22, 154),
    ('La Regenta', 'Leopoldo Alas «Clarín»', '#1f5c4a', 0.27, 40, 9, 920),
    ('La vida es sueño', 'Pedro Calderón de la Barca', '#8a5a14', 1.0, 61, 48, 132),
    ('Fortunata y Jacinta', 'Benito Pérez Galdós', '#5b2a4a', 0.43, 80, 70, 1180),
]


def portada(titulo, autor, color, destino):
    img = QImage(280, 420, QImage.Format.Format_RGB32)
    img.fill(QColor(color))
    p = QPainter(img)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setPen(QColor(255, 255, 255, 60))
    p.drawRect(QRectF(14, 14, 252, 392))
    p.setPen(QColor('#ffffff'))
    f = QFont('Sitka')
    f.setStyleName('Display')
    f.setPixelSize(46)
    p.setFont(f)
    p.drawText(QRectF(24, 70, 232, 230), Qt.AlignmentFlag.AlignHCenter | Qt.AlignmentFlag.AlignVCenter | Qt.TextFlag.TextWordWrap, titulo)
    p.fillRect(QRectF(115, 314, 50, 3), QColor(255, 255, 255, 180))
    f.setStyleName('Subheading')
    f.setPixelSize(22)
    p.setFont(f)
    p.drawText(QRectF(24, 330, 232, 70), Qt.AlignmentFlag.AlignHCenter | Qt.TextFlag.TextWordWrap, autor)
    p.end()
    img.save(destino, 'JPEG', 92)


def datos_demo():
    os.makedirs(os.path.join(DATOS, 'portadas'))
    libros = {}
    for i, (titulo, autor, color, avance, desde, ultima, paginas) in enumerate(LIBROS):
        nombre = f'demo-{i}.jpg'
        portada(titulo, autor, color, os.path.join(DATOS, 'portadas', nombre))
        ruta = os.path.join('C:\\', 'Libros', f'{titulo} - {autor}.epub')
        libros[ruta.lower()] = {
            'ruta': ruta, 'titulo': titulo, 'autores': [autor], 'portada': os.path.join('portadas', nombre),
            'fuentes': ['sumatra'], 'oculto': False, 'falta': i == len(LIBROS) - 1, 'progreso': avance,
            'pagina': round(avance * paginas), 'paginas': paginas, 'paginas_exactas': i % 2 == 0,
            'inicio': (AHORA - timedelta(days=desde)).isoformat(timespec='seconds'),
            'ultima': (AHORA - timedelta(days=ultima, hours=1)).isoformat(timespec='seconds'),
            'fin': (AHORA - timedelta(days=ultima, hours=1)).isoformat(timespec='seconds') if avance >= 1 else None,
        }
    with open(os.path.join(DATOS, 'lecturas.json'), 'w', encoding='utf-8') as f:
        json.dump({'libros': libros}, f, ensure_ascii=False, indent=1)


def capturar(nombre, **extra):
    entorno = dict(os.environ, LECTURAS_DATOS=DATOS, LECTURAS_SIN_INDICE='1', LECTURAS_ESQUEMA='claro',
                   LECTURAS_CAPTURA=os.path.join(SALIDA, f'lecturas-{nombre}.png'))
    entorno.update(extra)
    subprocess.run([sys.executable, '-e', os.path.join(RAIZ, 'lecturas', 'ventana.py')], env=entorno, timeout=60)
    print('captura:', nombre)


if __name__ == '__main__':
    os.makedirs(SALIDA, exist_ok=True)
    datos_demo()
    capturar('claro', LECTURAS_FILA='0', LECTURAS_FOCO='1')
    capturar('oscuro', LECTURAS_ESQUEMA='oscuro', LECTURAS_FILA='0')
    capturar('busqueda', LECTURAS_BUSCAR='miguel')
    capturar('sin-resultados', LECTURAS_BUSCAR='Galdosiana')
    capturar('vacia', LECTURAS_VACIO='1')
    capturar('aviso', LECTURAS_FILA='1', LECTURAS_QUITAR='1')
