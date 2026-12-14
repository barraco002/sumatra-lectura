// Icono "Sumatra verde": la balanza de Libra minimalista (travesaño, fuste,
// dos platillos y base) en trazo verde esmeralda/bosque sobre papel blanco,
// encerrada en un cuadrado fino redondeado. Dibujado por tamaño (sin reducir
// el de 256) para que se lea nítido en 16 y 24 px. Sin dependencias: este
// mismo archivo lo incluye `build.rs` para generar `assets/sumatra-libra.ico`.

/// Tamaños reales dentro del `.ico` (256 va en PNG, el resto en BMP de 32 bpp).
pub const TAMANOS: [u32; 6] = [16, 24, 32, 48, 64, 256];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Paleta {
    /// Verde vivo: daemon activo y gancho sano.
    Verde,
    /// Verde atenuado/ámbar: pausado o reenganchando.
    Atenuado,
    /// Rojo sutil: error.
    Error,
}

struct Colores {
    fondo_arriba: [f64; 3],
    fondo_abajo: [f64; 3],
    filete: [f64; 3],
    plata: [f64; 3],
    sombra: [f64; 3],
}

fn paleta(p: Paleta) -> Colores {
    let hex = |s: &str| {
        [
            u8::from_str_radix(&s[0..2], 16).unwrap() as f64,
            u8::from_str_radix(&s[2..4], 16).unwrap() as f64,
            u8::from_str_radix(&s[4..6], 16).unwrap() as f64,
        ]
    };
    let ((a, b), filete, sombra) = match p {
        Paleta::Verde => (("1E7A4E", "0A3D27"), "63C79A", "05231A"),
        Paleta::Atenuado => (("9A742F", "54400F"), "D8B26A", "2E2308"),
        Paleta::Error => (("9C352B", "5E1712"), "E08A80", "2E0D08"),
    };
    Colores {
        fondo_arriba: hex(a),
        fondo_abajo: hex(b),
        filete: hex(filete),
        plata: hex("EEF3EE"),
        sombra: hex(sombra),
    }
}

fn dentro_redondeado(u: f64, v: f64, m: f64, r: f64) -> bool {
    if u < m || v < m || u > 1.0 - m || v > 1.0 - m {
        return false;
    }
    let (x0, y0, x1, y1) = (m + r, m + r, 1.0 - m - r, 1.0 - m - r);
    let cx = u.clamp(x0, x1);
    let cy = v.clamp(y0, y1);
    (u - cx).powi(2) + (v - cy).powi(2) <= r * r + 1e-12
}

fn dist_segmento(u: f64, v: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let largo2 = dx * dx + dy * dy;
    let t = if largo2 > 0.0 {
        (((u - ax) * dx + (v - ay) * dy) / largo2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (px, py) = (ax + t * dx, ay + t * dy);
    ((u - px).powi(2) + (v - py).powi(2)).sqrt()
}

/// ¿El punto cae en el trazo del glifo de Libra (♎)? Arco elíptico abierto
/// con patas hacia fuera sobre la línea base, y una segunda línea debajo.
/// Misma geometría que `assets/generar_icono.py` (coords /1024).
fn es_tinta_balanca(u: f64, v: f64, tam: u32) -> bool {
    // Semiancho: 44/2 px a 1024 en el maestro, mínimo efectivo ~1,9 px
    // de grosor total en las capas pequeñas (16/24).
    let hw: f64 = (22.0f64 / 1024.0).max(0.95 / tam as f64);
    let seg = |ax: f64, ay: f64, bx: f64, by: f64| dist_segmento(u, v, ax, ay, bx, by) < hw;
    // Arco (elipse muestreada en 24 segmentos).
    let (cx, cy, rx, ry) = (512.0 / 1024.0, 440.0 / 1024.0, 135.0 / 1024.0, 105.0 / 1024.0);
    let mut previo: Option<(f64, f64)> = None;
    for i in 0..=24u32 {
        let t = std::f64::consts::PI * i as f64 / 24.0;
        let p = (cx + rx * t.cos(), cy - ry * t.sin());
        if let Some(q) = previo {
            if seg(q.0, q.1, p.0, p.1) {
                return true;
            }
        }
        previo = Some(p);
    }
    // Patas hacia fuera hasta los extremos de la línea base.
    if seg(377.0 / 1024.0, 440.0 / 1024.0, 330.0 / 1024.0, 510.0 / 1024.0)
        || seg(330.0 / 1024.0, 510.0 / 1024.0, 292.0 / 1024.0, 545.0 / 1024.0)
        || seg(647.0 / 1024.0, 440.0 / 1024.0, 694.0 / 1024.0, 510.0 / 1024.0)
        || seg(694.0 / 1024.0, 510.0 / 1024.0, 732.0 / 1024.0, 545.0 / 1024.0)
    {
        return true;
    }
    // Línea base y barra inferior.
    seg(292.0 / 1024.0, 545.0 / 1024.0, 732.0 / 1024.0, 545.0 / 1024.0)
        || seg(297.0 / 1024.0, 625.0 / 1024.0, 727.0 / 1024.0, 625.0 / 1024.0)
}

/// Color (premultiplicado sobre transparente) en el punto normalizado (u, v).
fn muestra(u: f64, v: f64, tam: u32, c: &Colores) -> [f64; 4] {
    // Cuadrado verde degradado (inset 40/1024, radio 144/1024) con filete
    // interior fino desde 32 px y el glifo plateado con sombra suave.
    let m = 40.0 / 1024.0;
    let radio = 144.0 / 1024.0;
    if !dentro_redondeado(u, v, m, radio) {
        return [0.0; 4];
    }
    let t = ((v - m) / (1.0 - 2.0 * m)).clamp(0.0, 1.0);
    let fondo = [
        c.fondo_arriba[0] + (c.fondo_abajo[0] - c.fondo_arriba[0]) * t,
        c.fondo_arriba[1] + (c.fondo_abajo[1] - c.fondo_arriba[1]) * t,
        c.fondo_arriba[2] + (c.fondo_abajo[2] - c.fondo_arriba[2]) * t,
        255.0,
    ];
    if es_tinta_balanca(u, v, tam) {
        return [c.plata[0], c.plata[1], c.plata[2], 255.0];
    }
    if es_tinta_balanca(u - 5.0 / 1024.0, v - 7.0 / 1024.0, tam) {
        return [c.sombra[0], c.sombra[1], c.sombra[2], 255.0];
    }
    // Filete interior (rect [88..936] del maestro), solo desde 32 px.
    if tam >= 32 && !dentro_redondeado(u, v, 88.0 / 1024.0, 104.0 / 1024.0) {
        return [c.filete[0], c.filete[1], c.filete[2], 255.0];
    }
    fondo
}

/// Filas RGBA (arriba→abajo) rasterizadas con supermuestreo 4×4.
pub fn pintar(tam: u32, p: Paleta) -> Vec<u8> {
    let c = paleta(p);
    let mut salida = Vec::with_capacity((tam * tam * 4) as usize);
    for py in 0..tam {
        for px in 0..tam {
            let mut acc = [0.0f64; 4];
            for sy in 0..4 {
                for sx in 0..4 {
                    let u = (px as f64 + (sx as f64 + 0.5) / 4.0) / tam as f64;
                    let v = (py as f64 + (sy as f64 + 0.5) / 4.0) / tam as f64;
                    let s = muestra(u, v, tam, &c);
                    for i in 0..4 {
                        acc[i] += s[i];
                    }
                }
            }
            let a = acc[3] / 16.0;
            if a > 0.5 {
                for c in acc.iter().take(3) {
                    salida.push((c / 16.0 * 255.0 / a).round().clamp(0.0, 255.0) as u8);
                }
                salida.push(a.round().clamp(0.0, 255.0) as u8);
            } else {
                salida.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    salida
}

fn crc32(datos: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in datos {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

fn adler32(datos: &[u8]) -> u32 {
    let (mut a, mut b): (u32, u32) = (1, 0);
    for &x in datos {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// PNG válido con IDAT en bloques "stored" (sin comprimir): determinista.
pub fn png(tam: u32, rgba: &[u8]) -> Vec<u8> {
    fn trozo(tipo: &[u8; 4], datos: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&(datos.len() as u32).to_be_bytes());
        v.extend_from_slice(tipo);
        v.extend_from_slice(datos);
        let mut paquete = tipo.to_vec();
        paquete.extend_from_slice(datos);
        v.extend_from_slice(&crc32(&paquete).to_be_bytes());
        v
    }
    let mut crudo = Vec::with_capacity(rgba.len() + tam as usize);
    for y in 0..tam {
        crudo.push(0u8);
        let ini = (y * tam * 4) as usize;
        crudo.extend_from_slice(&rgba[ini..ini + (tam * 4) as usize]);
    }
    // zlib: cabecera 78 01 + bloques stored + adler32.
    let mut idat = vec![0x78u8, 0x01];
    let mut i = 0;
    loop {
        let fin = (crudo.len() - i).min(65535);
        let ultimo = i + fin >= crudo.len();
        idat.push(if ultimo { 1 } else { 0 });
        idat.extend_from_slice(&(fin as u16).to_le_bytes());
        idat.extend_from_slice(&(!(fin as u16)).to_le_bytes());
        idat.extend_from_slice(&crudo[i..i + fin]);
        i += fin;
        if ultimo {
            break;
        }
    }
    idat.extend_from_slice(&adler32(&crudo).to_be_bytes());
    let mut salida = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&tam.to_be_bytes());
    ihdr.extend_from_slice(&tam.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    salida.extend(trozo(b"IHDR", &ihdr));
    salida.extend(trozo(b"IDAT", &idat));
    salida.extend(trozo(b"IEND", &[]));
    salida
}

/// DIB de 32 bpp como lo guarda un `.ico` (BGRA abajo→arriba + máscara 1 bpp).
pub fn dib(tam: u32, rgba: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&(tam as i32).to_le_bytes());
    v.extend_from_slice(&((tam * 2) as i32).to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&0i32.to_le_bytes());
    v.extend_from_slice(&0i32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    let ancho_mascara = (tam.div_ceil(32) * 4) as usize;
    let mut mascara = Vec::new();
    for y in (0..tam).rev() {
        let mut bits = vec![0u8; ancho_mascara];
        for x in 0..tam {
            let i = ((y * tam + x) * 4) as usize;
            v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
            if rgba[i + 3] == 0 {
                bits[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        mascara.extend_from_slice(&bits);
    }
    v.extend(mascara);
    v
}

/// Bytes de la imagen de un tamaño: PNG en 256, DIB por debajo.
pub fn icono_bytes(tam: u32, p: Paleta) -> Vec<u8> {
    let rgba = pintar(tam, p);
    if tam >= 256 {
        png(tam, &rgba)
    } else {
        dib(tam, &rgba)
    }
}

/// Ensambla el archivo `.ico` completo desde pares (tamaño, bytes de imagen).
pub fn escribir_ico(imagenes: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut salida = Vec::new();
    salida.extend_from_slice(&0u16.to_le_bytes());
    salida.extend_from_slice(&1u16.to_le_bytes());
    salida.extend_from_slice(&(imagenes.len() as u16).to_le_bytes());
    let mut cuerpo: Vec<u8> = Vec::new();
    let mut desplazamiento = 6 + 16 * imagenes.len();
    for (tam, datos) in imagenes {
        let lado: u8 = if *tam >= 256 { 0 } else { *tam as u8 };
        salida.push(lado);
        salida.push(lado);
        salida.push(0);
        salida.push(0);
        salida.extend_from_slice(&1u16.to_le_bytes());
        salida.extend_from_slice(&32u16.to_le_bytes());
        salida.extend_from_slice(&(datos.len() as u32).to_le_bytes());
        salida.extend_from_slice(&(desplazamiento as u32).to_le_bytes());
        cuerpo.extend_from_slice(datos);
        desplazamiento += datos.len();
    }
    salida.extend(cuerpo);
    salida
}

/// Genera el `.ico` verde completo (determinista).
pub fn generar(p: Paleta) -> Vec<u8> {
    let imagenes: Vec<(u32, Vec<u8>)> = TAMANOS.iter().map(|&t| (t, icono_bytes(t, p))).collect();
    escribir_ico(&imagenes)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ico_multiresolucion_valido() {
        let ico = generar(Paleta::Verde);
        assert_eq!(&ico[0..2], &[0, 0]);
        assert_eq!(u16::from_le_bytes([ico[2], ico[3]]), 1);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 6);
        let mut lados = Vec::new();
        for i in 0..6 {
            let e = &ico[6 + 16 * i..22 + 16 * i];
            let ancho = if e[0] == 0 { 256 } else { e[0] as u32 };
            lados.push(ancho);
            let planos = u16::from_le_bytes([e[4], e[5]]);
            let bits = u16::from_le_bytes([e[6], e[7]]);
            let largo = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
            let desde = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
            assert_eq!((planos, bits), (1, 32));
            assert!(desde + largo <= ico.len());
            if ancho == 256 {
                assert_eq!(&ico[desde..desde + 4], b"\x89PNG");
            } else {
                assert_eq!(&ico[desde..desde + 4], &40u32.to_le_bytes());
            }
        }
        assert_eq!(lados, vec![16, 24, 32, 48, 64, 256]);
    }

    #[test]
    fn verde_presente_y_esquinas_transparentes() {
        let rgba = pintar(64, Paleta::Verde);
        let pixel = |x: u32, y: u32| {
            let i = ((y * 64 + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        assert_eq!(pixel(0, 0)[3], 0, "la esquina debe ser transparente");
        // Arco del glifo ♎ (tope del arco y≈0,33·64) en plateado.
        let arco = pixel(32, 21);
        assert!(arco[0] > 200 && arco[1] > 200 && arco[2] > 200 && arco[3] == 255, "arco plateado: {arco:?}");
        // Barra inferior del glifo (y≈0,61·64) también plateada.
        let barra = pixel(32, 39);
        assert!(barra[0] > 200 && barra[1] > 200, "barra plateada: {barra:?}");
        // Filete superior interior (anillo desde 32 px).
        let borde = pixel(32, 5);
        assert!(borde[1] > borde[0] + 20 && borde[1] > borde[2], "filete: {borde:?}");
        // Fondo verde bosque dentro del contraforma del arco (centro).
        let fondo = pixel(32, 28);
        assert!(fondo[1] > fondo[0] && fondo[0] < 80 && fondo[3] == 255, "fondo verde oscuro: {fondo:?}");
        assert_ne!(pintar(32, Paleta::Verde), pintar(32, Paleta::Error));
    }

    #[test]
    fn generacion_determinista() {
        assert_eq!(generar(Paleta::Verde), generar(Paleta::Verde));
    }
}
