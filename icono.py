"""Íconos de «Sumatra Lectura» y «Lecturas recientes» en el color primario del tema. Python puro, sin Qt.

    python icono.py      escribe iconos\\sumatra-lectura.ico e iconos\\lecturas-recientes.ico

Los dos van sobre el mismo cuadro del color primario, para que se reconozcan como parte del kit y no se
confundan con el ícono de SumatraPDF: un libro abierto para Sumatra Lectura, y una lista de tapas con su
avance, como la de la ventana, para Lecturas recientes. Cada tamaño se dibuja aparte en vez de reducir el
de 256, y en los chicos los bordes caen en píxeles enteros para que se vean nítidos.
"""
import math, os, struct, sys, zlib

AQUI = os.path.dirname(os.path.abspath(__file__))
CARPETA = os.path.join(AQUI, 'iconos')
TAMANOS = (16, 20, 24, 32, 40, 48, 64, 256)
SUB = 8  # columnas de muestreo por píxel; en vertical la cobertura es exacta


def _rgb(h):
    h = h.lstrip('#')
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


class Franja:
    """Figura entre x0 y x1 limitada arriba y abajo por funciones de x: cuadros, barras y páginas."""

    def __init__(self, x0, x1, arriba, abajo, ymin, ymax, color, alfa=1.0):
        self.x0, self.x1, self.arriba, self.abajo = x0, x1, arriba, abajo
        self.ymin, self.ymax, self.color, self.alfa = ymin, ymax, _rgb(color), alfa

    def cobertura(self, px, py):
        # Atajo para el interior: los bordes son monótonos dentro de un píxel, basta mirar sus dos lados.
        if self.x0 <= px and px + 1 <= self.x1 and max(self.arriba(px), self.arriba(px + 1)) <= py \
                and min(self.abajo(px), self.abajo(px + 1)) >= py + 1:
            return 1.0
        total = 0.0
        for i in range(SUB):
            x = px + (i + 0.5) / SUB
            if self.x0 <= x <= self.x1:
                a, b = max(py, self.arriba(x)), min(py + 1, self.abajo(x))
                if b > a:
                    total += b - a
        return total / SUB


def rectangulo(x0, y0, x1, y1, color, alfa=1.0):
    return Franja(x0, x1, lambda x: y0, lambda x: y1, y0, y1, color, alfa)


def redondeado(x0, y0, x1, y1, r, color):
    def esquina(x):
        d = x0 + r - x if x < x0 + r else x - (x1 - r) if x > x1 - r else 0.0
        return r - math.sqrt(max(0.0, r * r - d * d)) if d > 0 else 0.0
    return Franja(x0, x1, lambda x: y0 + esquina(x), lambda x: y1 - esquina(x), y0, y1, color)


def pagina(x_lomo, x_borde, arriba_borde, arriba_lomo, abajo_borde, abajo_lomo, color):
    """Una página del libro abierto: más baja junto al lomo, como cuando el libro se abre."""
    xa, xb = min(x_lomo, x_borde), max(x_lomo, x_borde)

    def recta(y_borde, y_lomo):
        return lambda x: y_borde + (y_lomo - y_borde) * (x - x_borde) / (x_lomo - x_borde)
    return Franja(xa, xb, recta(arriba_borde, arriba_lomo), recta(abajo_borde, abajo_lomo),
                  min(arriba_borde, arriba_lomo), max(abajo_borde, abajo_lomo), color)


def pintar(tam, figuras):
    """Filas RGBA de 8 bits con las figuras compuestas en orden (operador «sobre»)."""
    filas = []
    for py in range(tam):
        fila = bytearray()
        for px in range(tam):
            r = g = b = a = 0.0  # premultiplicado
            for f in figuras:
                if px + 1 <= f.x0 or px >= f.x1 or py + 1 <= f.ymin or py >= f.ymax:
                    continue
                c = f.cobertura(px, py) * f.alfa
                if c <= 0:
                    continue
                fr, fg, fb = f.color
                r, g, b, a = fr * c + r * (1 - c), fg * c + g * (1 - c), fb * c + b * (1 - c), c + a * (1 - c)
            if a > 0.002:
                fila += bytes((min(255, round(r / a)), min(255, round(g / a)), min(255, round(b / a)), round(a * 255)))
            else:
                fila += b'\0\0\0\0'
        filas.append(bytes(fila))
    return filas


# ------------------------------------------------------------------ dibujos

def _cuadro(tam, color):
    m = round(tam / 16)  # margen: 1 px a 16, 16 px a 256
    lado = tam - 2 * m
    return m, lado, redondeado(m, m, m + lado, m + lado, lado * 0.22, color)


def libro(tam, fondo, tinta, renglon):
    m, T, cuadro = _cuadro(tam, fondo)
    chico = tam <= 32
    centro = tam / 2
    medio = 1.0 if chico else max(1.0, T * 0.02)       # medio ancho del lomo
    borde = round(m + T * 0.15) if chico else m + T * 0.15  # canto exterior de la página izquierda
    hundido = max(1.0, round(T * 0.06)) if chico else T * 0.055
    arriba = round(m + T * 0.27) if chico else m + T * 0.27
    abajo = round(m + T * 0.70) if chico else m + T * 0.70
    figuras = [cuadro]
    for lado in (-1, 1):
        x_lomo, x_borde = centro + lado * medio, (centro - (borde - centro)) if lado > 0 else borde
        if tam <= 24:
            # En los tamaños mínimos la inclinación se vería borrosa: la página baja en un escalón de 1 px.
            x_medio = x_borde - lado * ((abs(x_lomo - x_borde)) // 2)
            for xa, xb, baja in ((x_borde, x_medio, 0), (x_medio, x_lomo, 1)):
                figuras.append(rectangulo(min(xa, xb), arriba + baja, max(xa, xb), abajo + baja, tinta))
            continue
        figuras.append(pagina(x_lomo, x_borde, arriba, arriba + hundido, abajo, abajo + hundido, tinta))
    if T >= 36:  # renglones: solo donde se distinguen
        grosor = max(1.0, T * 0.028)
        for lado in (-1, 1):
            ancho_pagina = centro - medio - borde
            for i, largo in enumerate((0.78, 0.78, 0.78, 0.5)):
                y = arriba + hundido * 0.5 + (abajo - arriba) * (0.24 + i * 0.17)
                x0 = borde + ancho_pagina * 0.16
                x1 = x0 + (ancho_pagina * 0.72) * largo / 0.78
                if lado > 0:
                    x0, x1 = 2 * centro - x1, 2 * centro - x0
                figuras.append(rectangulo(x0, y, x1, y + grosor, renglon))
    return figuras


def lista(tam, fondo, tinta):
    m, T, cuadro = _cuadro(tam, fondo)
    chico = tam <= 32
    figuras = [cuadro]
    alto_tapa = max(2.0, round(T * 0.17)) if chico else T * 0.17
    ancho_tapa = max(2.0, round(T * 0.13)) if chico else T * 0.13
    grosor = max(1.0, round(T * 0.06)) if chico else T * 0.06
    hueco = max(1.0, round(T * 0.06)) if chico else T * 0.06  # entre filas: en los chicos, píxeles enteros
    x_tapa = round(m + T * 0.20) if chico else m + T * 0.20
    x_barra = x_tapa + ancho_tapa + (max(2.0, round(T * 0.08)) if chico else T * 0.08)
    x_fin = round(m + T * 0.80) if chico else m + T * 0.80
    primera = m + (T - 3 * alto_tapa - 2 * hueco) / 2
    if chico:
        primera = round(primera)
    for i, avance in enumerate((0.8, 0.5, 0.25)):
        y_tapa = primera + i * (alto_tapa + hueco)
        y_barra = y_tapa + ((alto_tapa - grosor) // 2 if chico else (alto_tapa - grosor) / 2)
        x_avance = x_barra + (x_fin - x_barra) * avance
        if chico:
            x_avance = round(x_avance)
        figuras += [rectangulo(x_tapa, y_tapa, x_tapa + ancho_tapa, y_tapa + alto_tapa, tinta),
                    rectangulo(x_avance, y_barra, x_fin, y_barra + grosor, tinta, 0.4),
                    rectangulo(x_barra, y_barra, x_avance, y_barra + grosor, tinta)]
    return figuras


# ------------------------------------------------------------------ formatos

def png(tam, filas):
    def trozo(tipo, datos):
        return struct.pack('>I', len(datos)) + tipo + datos + struct.pack('>I', zlib.crc32(tipo + datos) & 0xffffffff)
    crudo = b''.join(b'\0' + f for f in filas)
    return (b'\x89PNG\r\n\x1a\n' + trozo(b'IHDR', struct.pack('>IIBBBBB', tam, tam, 8, 6, 0, 0, 0))
            + trozo(b'IDAT', zlib.compress(crudo, 9)) + trozo(b'IEND', b''))


def dib(tam, filas):
    """Mapa de bits de 32 bits como lo guarda un .ico: BGRA de abajo arriba y luego la máscara de 1 bit."""
    cabecera = struct.pack('<IiiHHIIiiII', 40, tam, tam * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixeles, mascara, ancho = bytearray(), bytearray(), ((tam + 31) // 32) * 4
    for f in reversed(filas):
        bits = bytearray(ancho)
        for x in range(tam):
            r, g, b, a = f[4 * x:4 * x + 4]
            pixeles += bytes((b, g, r, a))
            if a == 0:
                bits[x // 8] |= 0x80 >> (x % 8)
        mascara += bits
    return cabecera + bytes(pixeles) + bytes(mascara)


def ico(imagenes):
    """Un .ico con varias imágenes: mapa de bits hasta 64 px y PNG en la de 256, como los de Windows."""
    entradas, cuerpo, inicio = b'', b'', 6 + 16 * len(imagenes)
    for tam, filas in imagenes:
        datos = png(tam, filas) if tam >= 256 else dib(tam, filas)
        lado = 0 if tam >= 256 else tam
        entradas += struct.pack('<BBBBHHII', lado, lado, 0, 0, 1, 32, len(datos), inicio + len(cuerpo))
        cuerpo += datos
    return struct.pack('<HHH', 0, 1, len(imagenes)) + entradas + cuerpo


def escribir_iconos(tok, carpeta=None):
    """Escribe los dos íconos con los colores del esquema claro del tema y devuelve sus rutas.
    Si ya están hechos con el mismo color primario, no los vuelve a dibujar."""
    carpeta = carpeta or CARPETA
    os.makedirs(carpeta, exist_ok=True)
    e, P = tok['claro'], tok['paletas']
    dibujos = {'sumatra': ('sumatra-lectura.ico', lambda t: libro(t, e['primary'], e['onPrimary'], P['primary']['70'])),
               'lecturas': ('lecturas-recientes.ico', lambda t: lista(t, e['primary'], e['onPrimary']))}
    rutas = {clave: os.path.join(carpeta, nombre) for clave, (nombre, _) in dibujos.items()}
    marca = os.path.join(carpeta, 'color.txt')
    if all(os.path.isfile(r) for r in rutas.values()) and os.path.isfile(marca) \
            and open(marca, encoding='utf-8').read().strip() == e['primary']:
        return rutas
    for clave, (_, dibujo) in dibujos.items():
        with open(rutas[clave] + '.tmp', 'wb') as f:
            f.write(ico([(t, pintar(t, dibujo(t))) for t in TAMANOS]))
        os.replace(rutas[clave] + '.tmp', rutas[clave])
    with open(marca, 'w', encoding='utf-8') as f:
        f.write(e['primary'])
    return rutas


if __name__ == '__main__':
    sys.path.insert(0, AQUI)
    import tokens as tk
    for ruta in escribir_iconos(tk.generar(tk.acento_de_windows())).values():
        print(ruta)
