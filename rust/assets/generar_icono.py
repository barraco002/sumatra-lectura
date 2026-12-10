"""Genera assets/sumatra-libra.ico y assets/preview_icon.png con Pillow.

Diseño (referencia del usuario): cuadrado verde bosque con esquinas
redondeadas y degradado vertical, filete interior fino y el glifo de
Libra (♎: arco sobre doble línea) en plateado, centrado con margen
generoso. El SVG fuente equivalente es sumatra-libra.svg.

Método: lienzo maestro de 1024x1024 reescalado con Lanczos por capa.
En 16/24 px el trazo del glifo se refuerza (mínimo ~1.9 px efectivos)
para que no se pierda ni se vea gris en la barra de tareas.

Uso:  python generar_icono.py
El .ico resultante es el que build.rs embebe tal cual si existe.
"""
import io
import struct
from PIL import Image, ImageDraw, ImageFont

TAMANOS = [16, 24, 32, 48, 64, 256]
MAESTRO = 1024

# Paleta Verde (la del .ico): degradado del cuadrado, filete, glifo y sombra.
BG_ARRIBA = (30, 122, 78)      # #1E7A4E
BG_ABAJO = (10, 61, 39)       # #0A3D27
FILETE = (99, 199, 154)       # #63C79A
PLATA = (238, 243, 238)       # #EEF3EE
SOMBRA = (5, 35, 26)          # #05231A

# Geometría normalizada (x/1024 en el maestro, igual que el SVG x4):
# arco elíptico sobre la línea base, patas hacia fuera y barra inferior.
ARCO_C = (512, 440)
ARCO_RX, ARCO_RY = 135, 105
PATA_IZQ = [(377, 440), (330, 510), (292, 545)]
PATA_DER = [(647, 440), (694, 510), (732, 545)]
BASE = ((292, 545), (732, 545))
BARRA_BAJA = ((297, 625), (727, 625))


def puntos_arco():
    import math
    pts = []
    for i in range(25):
        t = math.pi * i / 24
        pts.append((ARCO_C[0] + ARCO_RX * math.cos(t), ARCO_C[1] - ARCO_RY * math.sin(t)))
    return pts


def dibujar_glifo(d: ImageDraw.ImageDraw, ancho: int, dx: float = 0, dy: float = 0, color=None):
    color = color or PLATA + (255,)
    arco = [(x + dx, y + dy) for x, y in puntos_arco()]
    d.line(arco, fill=color, width=ancho, joint="curve")
    d.line([(x + dx, y + dy) for x, y in PATA_IZQ], fill=color, width=ancho, joint="curve")
    d.line([(x + dx, y + dy) for x, y in PATA_DER], fill=color, width=ancho, joint="curve")
    for (x1, y1), (x2, y2) in [BASE, BARRA_BAJA]:
        d.line([(x1 + dx, y1 + dy), (x2 + dx, y2 + dy)], fill=color, width=ancho)


def maestro(tam_objetivo: int, ref_16_24: bool) -> Image.Image:
    """Lienzo 1024 del diseño para una capa destino (trazos reforzados si
    el destino es 16/24 para que al reducir no sea < ~1.9 px de glifo)."""
    # Degradado vertical del cuadrado.
    columna = Image.new("RGB", (1, MAESTRO))
    for y in range(MAESTRO):
        t = y / (MAESTRO - 1)
        columna.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(BG_ARRIBA, BG_ABAJO)))
    degradado = columna.resize((MAESTRO, MAESTRO))
    mascara = Image.new("L", (MAESTRO, MAESTRO), 0)
    md = ImageDraw.Draw(mascara)
    md.rounded_rectangle([40, 40, 984, 984], radius=144, fill=255)
    img = Image.new("RGBA", (MAESTRO, MAESTRO), (0, 0, 0, 0))
    img.paste(degradado, (0, 0), mascara)
    d = ImageDraw.Draw(img)
    # Filete interior fino (solo se ve bien desde 32 px; en 16/24 se omite).
    if tam_objetivo >= 32:
        d.rounded_rectangle([88, 88, 936, 936], radius=104, outline=FILETE + (255,), width=7)
    # Grosor del glifo en el maestro: 56 px nominal; en 16/24, el necesario
    # para que al reducir quede >= 1.9 px efectivos.
    ancho_glifo = 44
    if ref_16_24:
        ancho_glifo = max(ancho_glifo, round(1.9 * MAESTRO / tam_objetivo))
    dibujar_glifo(d, ancho_glifo, dx=5, dy=7, color=SOMBRA + (255,))
    dibujar_glifo(d, ancho_glifo)
    return img


def capa(tam: int) -> Image.Image:
    return maestro(tam, tam <= 24).resize((tam, tam), Image.LANCZOS)


def dib_bytes(img: Image.Image) -> bytes:
    tam = img.width
    cabecera = struct.pack("<IiiHHIIiiII", 40, tam, tam * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    pixeles = bytearray()
    mascara = bytearray()
    ancho_mascara = ((tam + 31) // 32) * 4
    px = img.load()
    for y in range(tam - 1, -1, -1):
        bits = bytearray(ancho_mascara)
        for x in range(tam):
            r, g, b, a = px[x, y]
            pixeles += bytes((b, g, r, a))
            if a == 0:
                bits[x // 8] |= 0x80 >> (x % 8)
        mascara += bits
    return cabecera + bytes(pixeles) + bytes(mascara)


def escribir_ico(ruta: str, imagenes: dict[int, Image.Image]) -> None:
    entradas, cuerpo = b"", b""
    desde = 6 + 16 * len(imagenes)
    for tam in TAMANOS:
        img = imagenes[tam]
        if tam >= 256:
            buf = io.BytesIO()
            img.save(buf, format="PNG")
            datos = buf.getvalue()
        else:
            datos = dib_bytes(img)
        lado = 0 if tam >= 256 else tam
        entradas += struct.pack("<BBBBHHII", lado, lado, 0, 0, 1, 32, len(datos), desde)
        cuerpo += datos
        desde += len(datos)
    with open(ruta, "wb") as f:
        f.write(struct.pack("<HHH", 0, 1, len(imagenes)) + entradas + cuerpo)


def preview(imagenes: dict[int, Image.Image], ruta: str) -> None:
    try:
        font = ImageFont.truetype("arial.ttf", 20)
        font_s = ImageFont.truetype("arial.ttf", 15)
    except Exception:
        font = ImageFont.load_default(); font_s = font
    mostrar = [16, 24, 32, 48, 256]
    filas = {16: 110, 24: 110, 32: 110, 48: 120, 256: 286}
    ancho_panel = 340
    alto = sum(filas[t] for t in mostrar) + 60
    lienzo = Image.new("RGB", (ancho_panel * 2 + 120, alto), (128, 128, 128))
    d = ImageDraw.Draw(lienzo)
    d.text((10, 8), "FONDO NEGRO (barra de tareas)", fill="white", font=font_s)
    d.text((ancho_panel + 130, 8), "FONDO BLANCO (pestana Home)", fill="white", font=font_s)
    y = 34
    for tam in mostrar:
        icono = imagenes[tam]
        alto_fila = filas[tam]
        d.text((8, y + alto_fila // 2 - 8), f"{tam}px", fill="white", font=font)
        for x0, fondo in [(120, (0, 0, 0)), (120 + ancho_panel, (255, 255, 255))]:
            celda = Image.new("RGB", (ancho_panel, alto_fila), fondo)
            celda.paste(icono, (12, (alto_fila - tam) // 2), icono)
            if tam < 256:
                grande = icono.resize((96, 96), Image.NEAREST)
                celda.paste(grande, (12 + tam + 14, (alto_fila - 96) // 2), grande)
            lienzo.paste(celda, (x0, y))
        y += alto_fila
    lienzo.save(ruta)


def main() -> None:
    imagenes = {tam: capa(tam) for tam in TAMANOS}
    escribir_ico(r"assets\sumatra-libra.ico", imagenes)
    preview(imagenes, r"assets\preview_icon.png")
    print("assets/sumatra-libra.ico y assets/preview_icon.png generados (diseno Libra ♎ verde)")


if __name__ == "__main__":
    main()
