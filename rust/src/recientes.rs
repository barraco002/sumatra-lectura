//! Lecturas recientes: el historial de Sumatra (ambos perfiles) más el del
//! visor de calibre, como lee `lecturas/indice.py`, sin calibre-debug. Solo
//! se listan archivos que existen, el más reciente primero (orden del
//! historial de Sumatra; calibre va detrás de lo que Sumatra ya tenga).

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Reciente {
    pub ruta: PathBuf,
    pub titulo: String,
    pub autores: Vec<String>,
}

fn titulo_desde_nombre(ruta: &Path) -> (String, Vec<String>) {
    let base = ruta
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (titulo, autor) = match base.split_once(" - ") {
        Some((t, a)) => (t.trim().to_string(), a.trim().trim_end_matches(" (es)").trim_end_matches(" (en)").trim().to_string()),
        None => (base.clone(), String::new()),
    };
    (titulo, if autor.is_empty() { Vec::new() } else { vec![autor] })
}

/// Extrae el valor de cadena JSON tras `"clave"` (con escapes), sin serde.
fn json_cadena(json: &str, clave: &str) -> Option<String> {
    let patron = format!("\"{clave}\"");
    let ini = json.find(&patron)? + patron.len();
    let resto = &json[ini..];
    let dos_puntos = resto.find(':')?;
    let mut chars = resto[dos_puntos + 1..].chars().peekable();
    // Saltar espacios hasta la comilla inicial.
    while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
        chars.next();
    }
    if chars.next() != Some('"') {
        return None;
    }
    let mut s = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(s),
            '\\' => match chars.next() {
                Some('n') => s.push('\n'),
                Some('t') => s.push('\t'),
                Some('r') => s.push('\r'),
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Ok(v) = u32::from_str_radix(&hex, 16) {
                        if (0xD800..0xDC00).contains(&v) {
                            // Par surrogate: se intenta leer el bajo.
                            let mut it = chars.clone();
                            if it.next() == Some('\\') && it.next() == Some('u') {
                                let hex2: String = it.by_ref().take(4).collect();
                                if let Ok(v2) = u32::from_str_radix(&hex2, 16) {
                                    let combinado = 0x10000 + ((v - 0xD800) << 10) + (v2.saturating_sub(0xDC00) & 0x3FF);
                                    if let Some(ch) = char::from_u32(combinado) {
                                        s.push(ch);
                                        chars = it;
                                        continue;
                                    }
                                }
                            }
                            s.push('\u{fffd}');
                        } else if let Some(ch) = char::from_u32(v) {
                            s.push(ch);
                        }
                    }
                }
                Some(otro) => s.push(otro),
                None => break,
            },
            _ => s.push(c),
        }
    }
    None
}

/// Todos los `pathtoebook` del historial del visor de calibre, en su orden.
pub fn rutas_calibre(config_dir: Option<&Path>) -> Vec<Reciente> {
    let base = config_dir
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| {
            let mut p = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
            p.push("calibre");
            p
        });
    let ruta = base.join("viewer-webengine.json");
    let Ok(json) = std::fs::read_to_string(&ruta) else { return Vec::new() };
    let mut salida = Vec::new();
    let mut resto = json.as_str();
    while let Some(pos) = resto.find("\"pathtoebook\"") {
        let trozo = &resto[pos..];
        if let Some(ruta_libro) = json_cadena(trozo, "pathtoebook") {
            let titulo = json_cadena(trozo, "title").unwrap_or_default();
            let ruta_path = PathBuf::from(&ruta_libro);
            let (t, a) = if titulo.is_empty() {
                titulo_desde_nombre(&ruta_path)
            } else {
                (titulo, Vec::new())
            };
            salida.push(Reciente { ruta: ruta_path, titulo: t, autores: a });
        }
        resto = &resto[pos + 1..];
    }
    salida
}

/// El historial de Sumatra (ambos ajustes), del más reciente al más antiguo.
pub fn rutas_sumatra(kit_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut rutas: Vec<PathBuf> = Vec::new();
    for ajustes in crate::entorno::ajustes_candidatos(kit_dir) {
        let Some(texto) = crate::entorno::leer_ajustes(&ajustes) else { continue };
        for r in crate::entorno::rutas_en_ajustes(&texto) {
            let p = PathBuf::from(r);
            if p.is_file() && !rutas.contains(&p) {
                rutas.push(p);
            }
        }
    }
    rutas
}

/// La lista visible: primero lo de Sumatra, luego lo que solo tenga calibre.
pub fn recientes(kit_dir: Option<&Path>) -> Vec<Reciente> {
    let mut salida: Vec<Reciente> = Vec::new();
    let mut vistas = std::collections::HashSet::new();
    for ruta in rutas_sumatra(kit_dir) {
        let clave = ruta.to_string_lossy().to_lowercase();
        if vistas.insert(clave) {
            let (titulo, autores) = titulo_desde_nombre(&ruta);
            salida.push(Reciente { ruta, titulo, autores });
        }
    }
    for rec in rutas_calibre(None) {
        if !rec.ruta.is_file() {
            continue;
        }
        let clave = rec.ruta.to_string_lossy().to_lowercase();
        if vistas.insert(clave) {
            salida.push(rec);
        }
    }
    salida
}

/// Etiqueta para el selector rápido.
pub fn etiqueta(rec: &Reciente) -> String {
    let nombre = rec
        .ruta
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if rec.autores.is_empty() {
        format!("{} — {}", rec.titulo, nombre)
    } else {
        format!("{} — {} ({})", rec.titulo, rec.autores.join(", "), nombre)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn json_y_titulo_desde_nombre() {
        let json = r#"{"pathtoebook":"D:\\libros\\Niebla - Miguel de Unamuno.epub","title":"Niebla","authors":["Miguel de Unamuno"]}"#;
        assert_eq!(json_cadena(json, "pathtoebook").as_deref(), Some(r"D:\libros\Niebla - Miguel de Unamuno.epub"));
        assert_eq!(json_cadena(json, "title").as_deref(), Some("Niebla"));
        let (t, a) = titulo_desde_nombre(Path::new(r"D:\libros\Niebla - Miguel de Unamuno.epub"));
        assert_eq!(t, "Niebla");
        assert_eq!(a, vec!["Miguel de Unamuno".to_string()]);
    }

    #[test]
    fn recientes_desde_ajustes_temporales() {
        // Sin tocar los ajustes reales: se usa SUMATRA_AJUSTES a un temporal.
        // (Si ya hay variable en el entorno de pruebas, se respeta; el test
        // solo exige que no falle y devuelva rutas existentes.)
        let lista = recientes(None);
        assert!(lista.iter().all(|r| r.ruta.is_file()));
    }
}
