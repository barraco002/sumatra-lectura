"""Pruebas de la parte PDF del copiador, con el Python del sistema (que sí trae PyMuPDF).

Se ejecuta desde pruebas.py, que pasa la carpeta temporal como primer argumento:

    python pruebas/pdf_copiar_indice.py <carpeta>
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import copiar_indice as ci
import pymupdf


def crear_pdf(ruta, paginas, marcadores):
    doc = pymupdf.open()
    for lineas in paginas:
        pagina = doc.new_page()
        for y, texto in lineas:
            pagina.insert_text((72, y), texto, fontsize=12)
    doc.set_toc(marcadores)
    doc.save(ruta)
    doc.close()


def main(carpeta):
    os.makedirs(carpeta, exist_ok=True)

    # 1) Portada, capítulo con texto previo en su página, y otro capítulo en la misma página.
    ruta = os.path.join(carpeta, 'marcadores.pdf')
    crear_pdf(ruta, [
        [(72, 'Página uno.')],
        [(72, 'Texto previo al capítulo dos.'), (220, 'Capítulo dos'), (320, 'Página dos.'),
         (480, 'Otra entrada'), (540, 'Texto de otra entrada.')],
        [(72, 'Página tres.')],
    ], [[1, 'Portada', 1], [1, 'Capítulo dos', 2], [1, 'Otra entrada', 2], [2, 'Sección', 3]])
    entradas = ci.entradas_pdf(ruta)
    assert [e['titulo'] for e in entradas] == ['Portada', 'Capítulo dos', 'Otra entrada', 'Sección'], entradas
    portada = ci.texto_capitulo_pdf(ruta, entradas, 0)
    assert 'Página uno.' in portada and 'Página dos.' not in portada, portada
    cap2 = ci.texto_capitulo_pdf(ruta, entradas, 1)
    assert 'Página dos.' in cap2 and 'Texto previo al capítulo dos.' not in cap2, cap2
    assert 'Texto de otra entrada.' not in cap2, cap2  # la siguiente entrada empieza en esa misma página
    otra = ci.texto_capitulo_pdf(ruta, entradas, 2)
    assert 'Texto de otra entrada.' in otra and 'Página tres.' in otra, otra

    # 2) Marcadores sin destino (página 0, -1, fuera del documento): no son entradas ni cortan capítulos.
    # PyMuPDF no deja crearlos, así que se simula su get_toc con los cuatro casos.
    class FalsoDocumento:
        def __enter__(self):
            return self

        def __exit__(self, *_):
            return False

        def __len__(self):
            return 2

        def get_toc(self):
            return [[1, 'Uno', 1], [1, 'Roto', -1], [1, 'Cero', 0], [1, 'Lejos', 99], [1, 'Dos', 2]]

    original = pymupdf.open
    pymupdf.open = lambda _ruta: FalsoDocumento()
    try:
        e2 = ci.entradas_pdf('cualquiera.pdf')
    finally:
        pymupdf.open = original
    assert [e['titulo'] for e in e2] == ['Uno', 'Dos'], e2

    # 3) «casa» en el texto anterior no debe confundirse con el título «Casa».
    ruta3 = os.path.join(carpeta, 'mayusculas.pdf')
    crear_pdf(ruta3, [[(72, 'La casa estaba vacía.'), (150, 'Casa'), (200, 'Cuerpo de Casa.')]],
              [[1, 'Casa', 1]])
    e3 = ci.entradas_pdf(ruta3)
    texto3 = ci.texto_capitulo_pdf(ruta3, e3, 0)
    assert texto3.startswith('Casa'), texto3
    assert 'La casa' not in texto3, texto3

    # 4) Palabras partidas al final de línea.
    ruta4 = os.path.join(carpeta, 'guiones.pdf')
    crear_pdf(ruta4, [[(72, 'una pala-'), (90, 'bra partida')]], [[1, 'Uno', 1]])
    e4 = ci.entradas_pdf(ruta4)
    assert 'una palabra partida' in ci.texto_capitulo_pdf(ruta4, e4, 0)

    # 5) El marcador dice «Capítulo 2» y el encabezado del cuerpo «2. Capítulo segundo»:
    # están en la misma página que el capítulo anterior y hay que separar bien.
    ruta5 = os.path.join(carpeta, 'titulos-distintos.pdf')
    doc = pymupdf.open()
    p1 = doc.new_page()
    p1.insert_text((72, 72), 'Texto del capítulo uno.', fontsize=12)
    p1.insert_text((72, 300), '2. Capítulo segundo', fontsize=20)
    p1.insert_text((72, 400), 'TEXTO DEL CAPÍTULO DOS.', fontsize=12)
    doc.set_toc([[1, 'Capítulo 1', 1], [1, 'Capítulo 2', 1]])
    doc.save(ruta5)
    doc.close()
    e5 = ci.entradas_pdf(ruta5)
    t5_1 = ci.texto_capitulo_pdf(ruta5, e5, 0)
    assert 'Texto del capítulo uno.' in t5_1 and 'TEXTO DEL CAPÍTULO DOS.' not in t5_1, t5_1
    t5_2 = ci.texto_capitulo_pdf(ruta5, e5, 1)
    assert 'TEXTO DEL CAPÍTULO DOS.' in t5_2 and 'Texto del capítulo uno.' not in t5_2, t5_2

    # 6) La cola del capítulo 1 está en la misma página donde empieza el 2.
    ruta6 = os.path.join(carpeta, 'cola.pdf')
    doc = pymupdf.open()
    doc.new_page().insert_text((72, 72), 'Cuerpo del capítulo uno.', fontsize=12)
    p2 = doc.new_page()
    p2.insert_text((72, 72), 'COLA DEL CAPÍTULO UNO.', fontsize=12)
    p2.insert_text((72, 300), 'Capítulo 2', fontsize=20)
    p2.insert_text((72, 400), 'Cuerpo del capítulo dos.', fontsize=12)
    doc.set_toc([[1, 'Capítulo uno', 1], [1, 'Capítulo 2', 2]])
    doc.save(ruta6)
    doc.close()
    e6 = ci.entradas_pdf(ruta6)
    t6 = ci.texto_capitulo_pdf(ruta6, e6, 0)
    assert 'COLA DEL CAPÍTULO UNO.' in t6, t6  # no se pierde la cola
    assert 'Cuerpo del capítulo dos.' not in t6, t6  # ni se cuela el siguiente

    print('ok pdf')


if __name__ == '__main__':
    main(sys.argv[1])
