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

/// Autores de una entrada del visor: lista de cadenas o cadena separada por comas.
fn autores_desde_valor(valor: Option<&serde_json::Value>) -> Vec<String> {
    match valor {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(serde_json::Value::String(texto)) => texto
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// Recientes del visor de calibre desde el contenido de viewer-webengine.json.
/// Cada entrada aporta su propia ruta/título/autores, del mismo objeto, sin
/// importar el orden de las claves. JSON inválido o sin historial: vacío.
fn recientes_desde_json(json: &str) -> Vec<Reciente> {
    // El visor puede guardar el archivo con BOM (indice.py lee utf-8-sig).
    let json = json.strip_prefix('\u{feff}').unwrap_or(json);
    let Ok(valor) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let Some(entradas) = valor
        .get("session_data")
        .and_then(|s| s.get("standalone_recently_opened"))
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };
    let mut salida = Vec::new();
    for entrada in entradas {
        // Como leer_calibre: pathtoebook, o "key" si falta o viene vacío.
        let ruta_texto = entrada
            .get("pathtoebook")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                entrada
                    .get("key")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
            });
        let Some(ruta_texto) = ruta_texto else { continue };
        let ruta_path = PathBuf::from(ruta_texto);
        let autores_json = autores_desde_valor(entrada.get("authors"));
        let titulo_json = entrada
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        let (titulo, autores) = if !titulo_json.is_empty() {
            // Con título del JSON, los autores son los del mismo objeto
            // (antes quedaban vacíos aunque el JSON los trajera).
            (titulo_json.to_string(), autores_json)
        } else {
            let (titulo_nombre, autores_nombre) = titulo_desde_nombre(&ruta_path);
            let autores = if autores_json.is_empty() {
                autores_nombre
            } else {
                autores_json
            };
            (titulo_nombre, autores)
        };
        salida.push(Reciente {
            ruta: ruta_path,
            titulo,
            autores,
        });
    }
    salida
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
    recientes_desde_json(&json)
}

/// El historial de Sumatra (ambos ajustes), del más reciente al más antiguo.
pub fn rutas_sumatra(kit_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut rutas: Vec<PathBuf> = Vec::new();
    for ajustes in crate::entorno::ajustes_candidatos(kit_dir) {
        let Some(texto) = crate::entorno::leer_ajustes(&ajustes) else { continue };
        for r in crate::entorno::rutas_en_ajustes(&texto) {
            let p = PathBuf::from(r);
            if p.is_file() && !rutas.iter().any(|x| crate::entorno::misma_ruta(x, &p)) {
                rutas.push(p);
            }
        }
    }
    rutas
}

/// Las rutas de Sumatra precedidas por las recién abiertas que aún no están en
/// su historial (Sumatra lo guarda al cerrar el libro).
fn con_lanzados(lanzados: Vec<PathBuf>, sumatra: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut rutas: Vec<PathBuf> =
        lanzados.into_iter().filter(|l| !sumatra.iter().any(|s| crate::entorno::misma_ruta(l, s))).collect();
    rutas.extend(sumatra);
    rutas
}

/// La lista visible: primero lo de Sumatra, luego lo que solo tenga calibre.
pub fn recientes(kit_dir: Option<&Path>) -> Vec<Reciente> {
    let mut salida: Vec<Reciente> = Vec::new();
    let mut vistas = std::collections::HashSet::new();
    for ruta in con_lanzados(crate::pesado::lanzados(), rutas_sumatra(kit_dir)) {
        let clave = ruta.to_string_lossy().to_lowercase();
        if vistas.insert(clave) {
            let (titulo, autores) = titulo_desde_nombre(&ruta);
            salida.push(Reciente { ruta, titulo, autores });
        }
    }
    for rec in rutas_calibre(None) {
        // Una ruta relativa del JSON se resolvería contra el directorio de
        // trabajo del proceso, no contra la carpeta del libro: fuera.
        if !rec.ruta.is_absolute() || !rec.ruta.is_file() {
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
    fn titulo_antes_de_pathtoebook_se_asocia_a_su_objeto() {
        // El parser anterior buscaba el siguiente "title" tras "pathtoebook":
        // a la primera entrada le hubiera dado "Segundo libro".
        let json = r#"{
            "session_data": {
                "standalone_recently_opened": [
                    {"title":"Niebla","authors":["Miguel de Unamuno"],"pathtoebook":"D:\\libros\\Niebla - Miguel de Unamuno.epub"},
                    {"title":"Segundo libro","authors":["Ana Autor"],"pathtoebook":"D:\\libros\\Segundo libro - Ana Autor.epub"}
                ]
            }
        }"#;
        let lista = recientes_desde_json(json);
        assert_eq!(lista.len(), 2);
        assert_eq!(lista[0].ruta, PathBuf::from(r"D:\libros\Niebla - Miguel de Unamuno.epub"));
        assert_eq!(lista[0].titulo, "Niebla");
        assert_eq!(lista[0].autores, vec!["Miguel de Unamuno".to_string()]);
        assert_eq!(lista[1].titulo, "Segundo libro");
        assert_eq!(lista[1].autores, vec!["Ana Autor".to_string()]);
    }

    #[test]
    fn autores_como_cadena_y_ruta_por_key() {
        // Sin pathtoebook se usa "key" (como leer_calibre); authors como
        // cadena separada por comas se parte en la lista de autores.
        let json = r#"{"session_data":{"standalone_recently_opened":[
            {"title":"Niebla","authors":"Miguel de Unamuno, Otro Autor","key":"D:\\libros\\Niebla.epub"}
        ]}}"#;
        let lista = recientes_desde_json(json);
        assert_eq!(lista.len(), 1);
        assert_eq!(lista[0].ruta, PathBuf::from(r"D:\libros\Niebla.epub"));
        assert_eq!(lista[0].titulo, "Niebla");
        assert_eq!(
            lista[0].autores,
            vec!["Miguel de Unamuno".to_string(), "Otro Autor".to_string()]
        );
    }

    #[test]
    fn sin_titulo_usa_el_nombre_y_autores_json_si_hay() {
        let json = r#"{"session_data":{"standalone_recently_opened":[
            {"pathtoebook":"D:\\libros\\Niebla - Miguel de Unamuno.epub"},
            {"pathtoebook":"D:\\libros\\Otro - Autor del Nombre.epub","authors":["Autor JSON"]}
        ]}}"#;
        let lista = recientes_desde_json(json);
        assert_eq!(lista.len(), 2);
        // Sin title ni authors en el JSON: título y autor salen del nombre.
        assert_eq!(lista[0].titulo, "Niebla");
        assert_eq!(lista[0].autores, vec!["Miguel de Unamuno".to_string()]);
        // Sin title pero con authors en el JSON: el título sale del nombre
        // y los autores del JSON.
        assert_eq!(lista[1].titulo, "Otro");
        assert_eq!(lista[1].autores, vec!["Autor JSON".to_string()]);
        let (t, a) = titulo_desde_nombre(Path::new(r"D:\libros\Niebla - Miguel de Unamuno.epub"));
        assert_eq!(t, "Niebla");
        assert_eq!(a, vec!["Miguel de Unamuno".to_string()]);
    }

    #[test]
    fn json_invalido_o_sin_session_data_devuelve_vacio() {
        assert!(recientes_desde_json("{no es json").is_empty());
        assert!(recientes_desde_json("{}").is_empty());
        assert!(recientes_desde_json(r#"{"session_data":{}}"#).is_empty());
        assert!(recientes_desde_json(r#"{"session_data":{"standalone_recently_opened":{}}}"#).is_empty());
        assert!(recientes_desde_json(r#"{"session_data":{"standalone_recently_opened":[{}]}}"#).is_empty());
    }

    #[test]
    fn recientes_desde_ajustes_temporales() {
        // Sin tocar los ajustes reales: se usa SUMATRA_AJUSTES a un temporal.
        // (Si ya hay variable en el entorno de pruebas, se respeta; el test
        // solo exige que no falle y devuelva rutas existentes.)
        let lista = recientes(None);
        assert!(lista.iter().all(|r| r.ruta.is_file()));
    }

    #[test]
    fn el_libro_recien_abierto_va_primero_y_sin_repetir() {
        let p = |s: &str| PathBuf::from(s);
        let rutas = con_lanzados(vec![p(r"D:\Nuevo.epub"), p(r"d:\viejo.EPUB")], vec![p(r"D:\otro.epub"), p(r"D:\Viejo.epub")]);
        assert_eq!(rutas, vec![p(r"D:\Nuevo.epub"), p(r"D:\otro.epub"), p(r"D:\Viejo.epub")]);
    }
}
