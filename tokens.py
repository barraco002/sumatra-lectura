"""Tokens de diseño (Material 3) a partir del color de acento de Windows, con verificación de contraste WCAG 2.2.

Genera tokens.json: paletas tonales, roles de color para los esquemas claro y oscuro, escala tipográfica,
espaciado (rejilla de 4/8 px), radios y duraciones de movimiento. Lo usan la ventana «Lecturas recientes» y el
tema de SumatraPDF. El tono de cada color es su luminosidad L* (CIELAB), como en Material 3.
"""
import json, math, os, sys, winreg

AQUI = os.path.dirname(os.path.abspath(__file__))
SALIDA = os.path.join(AQUI, 'tokens.json')

# ------------------------------------------------------------------ color: sRGB <-> CIELAB / LCh (D65)
M = ((0.4124564, 0.3575761, 0.1804375), (0.2126729, 0.7151522, 0.0721750), (0.0193339, 0.1191920, 0.9503041))
MINV = ((3.2404542, -1.5371385, -0.4985314), (-0.9692660, 1.8760108, 0.0415560), (0.0556434, -0.2040259, 1.0572252))
BLANCO = (0.95047, 1.0, 1.08883)
D = 6 / 29


def a_lineal(c):
    c /= 255
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def a_srgb(c):
    v = 12.92 * c if c <= 0.0031308 else 1.055 * c ** (1 / 2.4) - 0.055
    return v * 255


def hex_a_rgb(h):
    h = h.lstrip('#')
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def rgb_a_hex(rgb):
    return '#' + ''.join(f'{max(0, min(255, round(v))):02x}' for v in rgb)


def rgb_a_lch(rgb):
    lin = [a_lineal(c) for c in rgb]
    xyz = [sum(M[i][j] * lin[j] for j in range(3)) / BLANCO[i] for i in range(3)]
    f = [t ** (1 / 3) if t > D ** 3 else t / (3 * D * D) + 4 / 29 for t in xyz]
    L, a, b = 116 * f[1] - 16, 500 * (f[0] - f[1]), 200 * (f[1] - f[2])
    return L, math.hypot(a, b), math.degrees(math.atan2(b, a)) % 360


def lch_a_lineal(L, C, h):
    a, b = C * math.cos(math.radians(h)), C * math.sin(math.radians(h))
    fy = (L + 16) / 116
    f = (fy + a / 500, fy, fy - b / 200)
    xyz = [BLANCO[i] * (t ** 3 if t > D else 3 * D * D * (t - 4 / 29)) for i, t in enumerate(f)]
    return [sum(MINV[i][j] * xyz[j] for j in range(3)) for i in range(3)]


def tono(h, C, L):
    """El color de matiz h y luminosidad L con el croma más alto que quepa en sRGB (hasta C)."""
    if L <= 0:
        return '#000000'
    if L >= 100:
        return '#ffffff'
    lo, hi = 0.0, C
    for _ in range(30):
        mid = (lo + hi) / 2
        if all(-1e-4 <= v <= 1 + 1e-4 for v in lch_a_lineal(L, mid, h)):
            lo = mid
        else:
            hi = mid
    return rgb_a_hex([a_srgb(max(0.0, min(1.0, v))) for v in lch_a_lineal(L, lo, h)])


def luminancia(hex_):
    r, g, b = (a_lineal(c) for c in hex_a_rgb(hex_))
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contraste(a, b):
    la, lb = sorted((luminancia(a), luminancia(b)), reverse=True)
    return (la + 0.05) / (lb + 0.05)


def mezclar(base, capa, alfa):
    """Una capa de estado (p. ej. onSurface al 8 %) sobre un fondo, como color opaco."""
    return rgb_a_hex([b * (1 - alfa) + c * alfa for b, c in zip(hex_a_rgb(base), hex_a_rgb(capa))])


# ------------------------------------------------------------------ semilla
def acento_de_windows():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r'Software\Microsoft\Windows\DWM') as k:
            abgr = winreg.QueryValueEx(k, 'AccentColor')[0] & 0xFFFFFFFF
        return rgb_a_hex((abgr & 0xFF, (abgr >> 8) & 0xFF, (abgr >> 16) & 0xFF))
    except OSError:
        return '#0078d7'


def generar(semilla):
    _, Cs, h = rgb_a_lch(hex_a_rgb(semilla))
    # Esquema «tonal spot» de Material 3: primario con croma moderado, el resto derivado del mismo matiz.
    paletas = {
        'primary': (h, max(48.0, min(Cs, 60.0))),
        'secondary': (h, 16.0),
        'tertiary': ((h + 60) % 360, 30.0),
        'neutral': (h, 4.0),
        'neutralVariant': (h, 9.0),
        'error': (30.0, 64.0),
    }
    tonos = (0, 4, 6, 10, 12, 17, 20, 22, 24, 30, 40, 50, 60, 70, 80, 87, 90, 92, 94, 95, 96, 98, 99, 100)
    tonal = {n: {t: tono(hh, cc, t) for t in tonos} for n, (hh, cc) in paletas.items()}
    P, S, T, N, NV, E = (tonal[n] for n in ('primary', 'secondary', 'tertiary', 'neutral', 'neutralVariant', 'error'))
    claro = {
        'primary': P[40], 'onPrimary': P[100], 'primaryContainer': P[90], 'onPrimaryContainer': P[10],
        'secondary': S[40], 'onSecondary': S[100], 'secondaryContainer': S[90], 'onSecondaryContainer': S[10],
        'tertiary': T[40], 'onTertiary': T[100], 'tertiaryContainer': T[90], 'onTertiaryContainer': T[10],
        'error': E[40], 'onError': E[100], 'errorContainer': E[90], 'onErrorContainer': E[10],
        'surface': N[98], 'surfaceDim': N[87], 'surfaceBright': N[98],
        'surfaceContainerLowest': N[100], 'surfaceContainerLow': N[96], 'surfaceContainer': N[94],
        'surfaceContainerHigh': N[92], 'surfaceContainerHighest': N[90],
        'onSurface': N[10], 'onSurfaceVariant': NV[30], 'outline': NV[50], 'outlineVariant': NV[80],
        'inverseSurface': N[20], 'inverseOnSurface': N[95], 'inversePrimary': P[80], 'scrim': N[0],
    }
    oscuro = {
        'primary': P[80], 'onPrimary': P[20], 'primaryContainer': P[30], 'onPrimaryContainer': P[90],
        'secondary': S[80], 'onSecondary': S[20], 'secondaryContainer': S[30], 'onSecondaryContainer': S[90],
        'tertiary': T[80], 'onTertiary': T[20], 'tertiaryContainer': T[30], 'onTertiaryContainer': T[90],
        'error': E[80], 'onError': E[20], 'errorContainer': E[30], 'onErrorContainer': E[90],
        'surface': N[6], 'surfaceDim': N[6], 'surfaceBright': N[24],
        'surfaceContainerLowest': N[4], 'surfaceContainerLow': N[10], 'surfaceContainer': N[12],
        'surfaceContainerHigh': N[17], 'surfaceContainerHighest': N[22],
        'onSurface': N[90], 'onSurfaceVariant': NV[80], 'outline': NV[60], 'outlineVariant': NV[30],
        'inverseSurface': N[90], 'inverseOnSurface': N[20], 'inversePrimary': P[40], 'scrim': N[0],
    }
    for esquema in (claro, oscuro):  # capas de estado ya resueltas sobre las superficies que las usan
        esquema['hoverOnSurface'] = mezclar(esquema['surfaceContainerLow'], esquema['onSurface'], 0.08)
        esquema['pressedOnSurface'] = mezclar(esquema['surfaceContainerLow'], esquema['onSurface'], 0.10)
        esquema['disabledOnSurface'] = mezclar(esquema['surface'], esquema['onSurface'], 0.38)
    return {
        'semilla': semilla,
        'paletas': {n: {str(t): c for t, c in v.items()} for n, v in tonal.items()},
        'claro': claro,
        'oscuro': oscuro,
        # Escala tipográfica de Material 3 (px = sp a 96 ppp): tamaño, interlínea, peso
        'tipo': {
            'familia': 'Inter', 'lectura': 'Sitka Text',
            'displaySmall': [36, 44, 400], 'headlineMedium': [28, 36, 600], 'headlineSmall': [24, 32, 500],
            'titleLarge': [22, 28, 500], 'titleMedium': [16, 24, 600], 'bodyLarge': [16, 24, 400],
            'bodyMedium': [14, 20, 400], 'bodySmall': [12, 16, 400], 'labelLarge': [14, 20, 600],
            'labelMedium': [12, 16, 600],
        },
        'espacio': [4, 8, 12, 16, 24, 32, 48, 64],
        'radio': {'extraSmall': 4, 'small': 8, 'medium': 12, 'large': 16, 'extraLarge': 28, 'full': 999},
        'movimiento': {'corto': 150, 'medio': 250, 'largo': 400, 'curva': [0.2, 0.0, 0.0, 1.0]},
    }


# Pares que deben cumplir WCAG 2.2 AA: 4.5:1 para texto normal, 3:1 para texto grande y componentes (1.4.11).
PARES = [
    ('onSurface', 'surface', 4.5), ('onSurface', 'surfaceContainerLow', 4.5), ('onSurface', 'surfaceContainer', 4.5),
    ('onSurfaceVariant', 'surface', 4.5), ('onSurfaceVariant', 'surfaceContainerLow', 4.5),
    ('onSurfaceVariant', 'surfaceContainerHigh', 4.5), ('primary', 'surface', 4.5), ('primary', 'surfaceContainerLow', 4.5),
    ('onPrimary', 'primary', 4.5), ('onPrimaryContainer', 'primaryContainer', 4.5),
    ('onSecondaryContainer', 'secondaryContainer', 4.5), ('inverseOnSurface', 'inverseSurface', 4.5),
    ('inversePrimary', 'inverseSurface', 4.5), ('onErrorContainer', 'errorContainer', 4.5),
    # Avisos de Sumatra: texto y enlaces del tema sobre su fondo
    ('onSurface', 'surfaceContainerHighest', 4.5), ('primary', 'surfaceContainerHighest', 4.5),
    ('onTertiaryContainer', 'tertiaryContainer', 4.5),
    ('outline', 'surface', 3.0), ('outline', 'surfaceContainerLow', 3.0), ('primary', 'secondaryContainer', 3.0),
    ('onSurface', 'hoverOnSurface', 4.5), ('onSurfaceVariant', 'hoverOnSurface', 4.5),
]


def verificar(tokens):
    fallos = 0
    for nombre in ('claro', 'oscuro'):
        e = tokens[nombre]
        for texto, fondo, minimo in PARES:
            r = contraste(e[texto], e[fondo])
            ok = r >= minimo
            fallos += not ok
            print(f"{nombre:7} {texto:22} sobre {fondo:24} {e[texto]} / {e[fondo]}  {r:5.2f}:1  "
                  f"{'cumple' if ok else 'NO CUMPLE'} (mín. {minimo})")
    return fallos


if __name__ == '__main__':
    tokens = generar(sys.argv[1] if len(sys.argv) > 1 else acento_de_windows())
    fallos = verificar(tokens)
    with open(SALIDA, 'w', encoding='utf-8') as f:
        json.dump(tokens, f, ensure_ascii=False, indent=1)
    print(f'\nsemilla {tokens["semilla"]} -> {SALIDA} | pares que no cumplen: {fallos}')
