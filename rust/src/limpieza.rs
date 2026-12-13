//! Post-procesado determinista del texto extraído: lo mismo que el kit Python
//! (`limpiar_texto`, `_unir_guiones`, `_sin_tildes`) más la limpieza nueva de
//! cabeceras/pies repetidos en PDF. Todo en memoria, sin regex: microsegundos.

use std::collections::{HashMap, HashSet};

/// Quita guiones suaves (U+00AD), la marca de orden de byte y los espacios
/// duros y los caracteres nulos; normaliza los saltos de línea a `\n`.
pub fn limpiar_texto(texto: &str) -> String {
    let normalizado = texto.replace("\r\n", "\n").replace('\r', "\n");
    let mut s = String::with_capacity(normalizado.len());
    for c in normalizado.chars() {
        match c {
            // U+0000 corta el texto en el portapapeles de Windows (CF_UNICODETEXT
            // termina en el primer cero): lo que venía detrás se perdía al pegar.
            '\u{ad}' | '\u{feff}' | '\u{0}' => {}
            '\u{a0}' => s.push(' '),
            _ => s.push(c),
        }
    }
    s
}

fn es_minuscula_guion(c: char) -> bool {
    c.is_lowercase()
        && matches!(
            c,
            'a' | 'b' | 'c' | 'd' | 'e' | 'f' | 'g' | 'h' | 'i' | 'j' | 'k' | 'l' | 'm' | 'n' | 'o'
                | 'p' | 'q' | 'r' | 's' | 't' | 'u' | 'v' | 'w' | 'x' | 'y' | 'z' | 'á' | 'é'
                | 'í' | 'ó' | 'ú' | 'ü' | 'ñ'
        )
}

/// Deshace las palabras partidas al final de línea en un PDF: «pala-» + «bra» →
/// «palabra». Solo cuando el guion va pegado a una minúscula y le sigue otra
/// minúscula (tras espacios/tabs y UN salto), para no tocar listas ni diálogos.
pub fn unir_guiones(texto: &str) -> String {
    let chars: Vec<char> = texto.chars().collect();
    let mut salida = String::with_capacity(texto.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '-' && i > 0 && es_minuscula_guion(chars[i - 1]) {
            // Candidatos: [ \t]* \n [ \t]* minúscula
            let mut j = i + 1;
            while j < chars.len() && (chars[j] == ' ' || chars[j] == '\t') {
                j += 1;
            }
            if j < chars.len() && chars[j] == '\n' {
                let mut k = j + 1;
                while k < chars.len() && (chars[k] == ' ' || chars[k] == '\t') {
                    k += 1;
                }
                if k < chars.len() && es_minuscula_guion(chars[k]) {
                    i = k; // el guion y el salto se pierden: la palabra se une
                    continue;
                }
            }
        }
        salida.push(chars[i]);
        i += 1;
    }
    salida
}

fn base_sin_tilde(c: char) -> Option<char> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a',
        'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'u',
        'ý' | 'ÿ' | 'Ý' => 'y',
        'ñ' | 'Ñ' => 'n',
        'ç' | 'Ç' => 'c',
        'ß' => 'ß',
        _ => return None,
    })
}

/// Sin tildes/diacríticos y en minúsculas, como `_sin_tildes` del kit Python
/// (sin crate de normalización: tabla latina + descarte de marcas U+0300–036F).
pub fn sin_tildes(texto: &str) -> String {
    let mut s = String::with_capacity(texto.len());
    for c in texto.chars() {
        if ('\u{300}'..='\u{36f}').contains(&c) {
            continue;
        }
        match base_sin_tilde(c) {
            Some(b) => {
                for l in b.to_lowercase() {
                    s.push(l);
                }
            }
            None => {
                for l in c.to_lowercase() {
                    s.push(l);
                }
            }
        }
    }
    s
}

/// Texto normalizado para comparar: sin tildes, espacios colapsados, minúsculas.
pub fn normalizar(texto: &str) -> String {
    sin_tildes(&texto.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub fn tokens(texto: &str) -> HashSet<String> {
    sin_tildes(texto)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

/// Colapsa espacios múltiples por línea y deja como mucho una línea vacía
/// seguida (los párrafos reales se respetan: llegan como `\n\n`).
pub fn normalizar_espacios(texto: &str) -> String {
    let mut salida: Vec<String> = Vec::new();
    let mut vacias = 0usize;
    for linea in texto.lines() {
        let limpia = linea.split_whitespace().collect::<Vec<_>>().join(" ");
        if limpia.is_empty() {
            vacias += 1;
            if vacias <= 1 && !salida.is_empty() {
                salida.push(String::new());
            }
            continue;
        }
        vacias = 0;
        salida.push(limpia);
    }
    while salida.last().map(|s| s.is_empty()).unwrap_or(false) {
        salida.pop();
    }
    salida.join("\n")
}

/// Detecta las líneas que se repiten como primera o última línea no vacía en
/// ≥3 páginas (cabeceras/pies/números de página) y las quita de cada página.
/// Nunca quita una línea que sea el título de algún marcador del rango.
pub fn quitar_repetidos(paginas: &[String], titulos_protegidos: &[String]) -> Vec<String> {
    let protegidos: HashSet<String> = titulos_protegidos.iter().map(|t| normalizar(t)).collect();
    let mut conteo: HashMap<String, usize> = HashMap::new();
    let primera = |pg: &str| pg.lines().find(|l| !l.trim().is_empty()).map(|l| normalizar(l));
    let ultima = |pg: &str| pg.lines().rev().find(|l| !l.trim().is_empty()).map(|l| normalizar(l));
    for pg in paginas {
        let mut vistas = HashSet::new();
        if let Some(l) = primera(pg) {
            if vistas.insert(l.clone()) {
                *conteo.entry(l).or_default() += 1;
            }
        }
        if let Some(l) = ultima(pg) {
            if vistas.insert(l.clone()) {
                *conteo.entry(l).or_default() += 1;
            }
        }
    }
    let repetidas: HashSet<String> = conteo
        .into_iter()
        .filter(|(l, n)| *n >= 3 && !protegidos.contains(l) && !l.is_empty())
        .map(|(l, _)| l)
        .collect();
    if repetidas.is_empty() {
        return paginas.to_vec();
    }
    paginas
        .iter()
        .map(|pg| {
            let lineas: Vec<&str> = pg.lines().collect();
            let ini = lineas.iter().position(|l| !l.trim().is_empty());
            let fin = lineas.iter().rposition(|l| !l.trim().is_empty());
            let mut deja: Vec<&str> = Vec::with_capacity(lineas.len());
            for (i, l) in lineas.iter().enumerate() {
                let es_borde = Some(i) == ini || Some(i) == fin;
                if es_borde && repetidas.contains(&normalizar(l)) {
                    continue;
                }
                deja.push(l);
            }
            deja.join("\n")
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn une_palabras_partidas() {
        assert_eq!(unir_guiones("una pala-\nbra"), "una palabra");
        assert_eq!(unir_guiones("texto\n- item"), "texto\n- item");
        assert_eq!(unir_guiones("psí-\nquica"), "psíquica");
        assert_eq!(unir_guiones("casa -\ncalle"), "casa -\ncalle");
    }

    #[test]
    fn limpia_invisibles() {
        assert_eq!(limpiar_texto("a\u{ad}gua\u{a0}y\u{feff}b"), "agua yb");
        assert_eq!(limpiar_texto("uno\r\ndos\rtres"), "uno\ndos\ntres");
        // Un nulo en medio cortaba lo pegado desde el portapapeles.
        assert_eq!(limpiar_texto("antes\u{0}después"), "antesdespués");
    }

    #[test]
    fn sin_tildes_y_tokens() {
        assert_eq!(sin_tildes("Capítulo SEGUNDO"), "capitulo segundo");
        assert_eq!(normalizar("  Hola   ÁÉÍ  mundo "), "hola aei mundo");
        assert!(tokens("Capítulo 2.").contains("capitulo"));
    }

    #[test]
    fn quita_cabeceras_repetidas() {
        let paginas = vec![
            "Libro X\nTexto uno.\n7".to_string(),
            "Libro X\nTexto dos.\n8".to_string(),
            "Libro X\nTexto tres.\n9".to_string(),
            "Texto cuatro.".to_string(),
        ];
        let limpias = quitar_repetidos(&paginas, &[]);
        assert!(limpias.iter().all(|p| !p.starts_with("Libro X")), "{limpias:?}");
        assert!(limpias[0].contains("Texto uno."));
        // Con solo 2 páginas repetidas no se toca nada.
        let dos = quitar_repetidos(&paginas[..2], &[]);
        assert_eq!(dos, paginas[..2]);
        // Un título protegido nunca se quita.
        let pro = quitar_repetidos(&paginas, &["Libro X".into()]);
        assert!(pro[..3].iter().all(|p| p.starts_with("Libro X")));
    }
}
