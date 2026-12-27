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
            // Marcas de PDFium para el guion de fin de línea (U+0002 y U+FFFE)
            // que no se resolvieron, y demás controles: en el portapapeles salen
            // como cuadritos o rompen el pegado.
            '\u{fffe}' | '\u{ffff}' => {}
            c if c < ' ' && c != '\n' && c != '\t' => {}
            _ => s.push(c),
        }
    }
    s
}

/// Letra que puede continuar una palabra partida al final de línea:
/// minúscula de cualquier alfabeto, más las letras sin caja (hebreo, árabe,
/// CJK…) que `is_lowercase` no reconoce. Nunca una mayúscula.
fn es_minuscula_guion(c: char) -> bool {
    c.is_alphabetic() && !c.is_uppercase()
}

/// PDFium no entrega el guion de partición como «-»: lo cambia por una marca
/// (U+0002 carácter a carácter, U+FFFE en el texto corrido).
pub fn es_marca_guion_pdfium(c: char) -> bool {
    c == '\u{2}' || c == '\u{fffe}'
}

/// Vuelve a poner un «-» donde PDFium dejó su marca de guion (cuando no se
/// pidió unir las palabras partidas, para no perder el guion), salvo si la
/// palabra ya viene entera en la misma línea («psí` + marca + `quica»), donde
/// la marca se descarta como hace `unir_guiones`.
pub fn marcas_a_guion(texto: &str) -> String {
    let chars: Vec<char> = texto.chars().collect();
    let mut salida = String::with_capacity(texto.len());
    for (i, &c) in chars.iter().enumerate() {
        if es_marca_guion_pdfium(c) {
            let sigue_palabra = chars.get(i + 1).is_some_and(|&n| es_minuscula_guion(n));
            if !sigue_palabra {
                salida.push('-');
            }
        } else {
            salida.push(c);
        }
    }
    salida
}

/// Une las palabras partidas a caballo entre páginas («pala-» al final de una
/// y «bra» al principio de la siguiente), que `unir_guiones` por página nunca
/// ve. Solo fusiona cuando antes del guion/marca hay una letra que continúa
/// palabra y la página siguiente empieza con esa misma clase de letra.
pub fn fusionar_bordes_paginas(paginas: &[String]) -> Vec<String> {
    let mut salida: Vec<String> = Vec::with_capacity(paginas.len());
    for pag in paginas {
        let fusionada = match salida.last_mut() {
            Some(prev) => {
                let prev_trim = prev.trim_end();
                let marca = prev_trim.chars().last();
                let es_guion = marca == Some('-') || marca.is_some_and(es_marca_guion_pdfium);
                let antes = prev_trim.chars().rev().nth(1);
                let siguiente = pag.trim_start().chars().next();
                if es_guion
                    && antes.is_some_and(es_minuscula_guion)
                    && siguiente.is_some_and(es_minuscula_guion)
                {
                    // En sitio (`truncate` + `push_str`), sin `format!` que
                    // realocara y copiara TODO lo acumulado en cada página
                    // (4000 páginas encadenadas tardaban ~55 s: O(N²)).
                    let nueva_longitud = prev_trim.len() - marca.unwrap().len_utf8();
                    prev.truncate(nueva_longitud);
                    prev.push_str(pag.trim_start());
                    true
                } else {
                    false
                }
            }
            None => false,
        };
        if !fusionada {
            salida.push(pag.clone());
        }
    }
    salida
}

/// Deshace las palabras partidas al final de línea en un PDF: «pala-» + «bra» →
/// «palabra». Solo cuando el guion va pegado a una minúscula y le sigue otra
/// minúscula (tras espacios/tabs y UN salto), para no tocar listas ni diálogos.
/// La marca de guion de PDFium se resuelve igual: une si sigue una minúscula
/// en la línea siguiente, queda como «-» si sigue otra cosa, y desaparece si
/// PDFium ya juntó la palabra en la misma línea.
pub fn unir_guiones(texto: &str) -> String {
    let chars: Vec<char> = texto.chars().collect();
    let mut salida = String::with_capacity(texto.len());
    let mut i = 0;
    while i < chars.len() {
        if es_marca_guion_pdfium(chars[i]) {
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
                    i = k;
                } else {
                    salida.push('-');
                    i += 1;
                }
            } else {
                // Misma línea: la palabra ya está entera.
                i += 1;
            }
            continue;
        }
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

/// Número de página pegado a un borde de la línea (al principio o al final,
/// hasta 5 cifras): la línea sin él y el número. «12», «— 12 —», «Página 12»
/// y «Tratado de las estrellas 12» sirven; «Capítulo 5» también, pero solo
/// se quita si su número avanza con la página (ver `quitar_repetidos`).
fn numero_de_borde(normalizada: &str) -> Option<(String, i64)> {
    let t = normalizada.trim_matches(|c: char| !c.is_alphanumeric());
    // PDFium a veces separa las cifras del folio con un espacio («4 2» para
    // 42, «1 1» para 11): si la línea solo son dígitos y espacios, se compacta
    // y se trata como número de página.
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c.is_whitespace()) {
        let dig: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
        if !dig.is_empty() && dig.len() <= 5 {
            return Some(("#".to_string(), dig.parse().ok()?));
        }
        return None;
    }
    let inicio = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let final_ = t.len() - t.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (numero, clave) = if inicio > 0 {
        (&t[..inicio], format!("#{}", &t[inicio..]))
    } else if final_ > 0 {
        let corte = t.len() - final_;
        (&t[corte..], format!("{}#", &t[..corte]))
    } else {
        return None;
    };
    if numero.len() > 5 {
        return None;
    }
    Some((clave, numero.parse().ok()?))
}

/// Detecta las líneas que se repiten como primera o última línea no vacía en
/// ≥3 páginas (cabeceras/pies) y las quita de cada página. Los números de
/// página también: una línea de borde cuyo número avanza al mismo paso que
/// la página («7», «8», «9» o «Página 7»…) en ≥3 páginas. Un «Capítulo 5»
/// que aparece cada veinte páginas no avanza con ellas y se queda.
/// Nunca quita una línea que sea el título de algún marcador del rango.
/// Forma de comparación de un título protegido: tokens sin puntuación,
/// ordenados. La detección numérica recorta la puntuación de los extremos
/// («Capítulo 1.»), así que proteger por la línea normalizada exacta dejaba
/// fuera justo a esos títulos.
fn forma_protegida(texto: &str) -> String {
    let mut t: Vec<String> = tokens(texto).into_iter().collect();
    t.sort();
    t.join(" ")
}

pub fn quitar_repetidos(paginas: &[String], titulos_protegidos: &[String]) -> Vec<String> {
    let protegidos: HashSet<String> = titulos_protegidos.iter().map(|t| forma_protegida(t)).collect();
    let mut conteo: HashMap<String, usize> = HashMap::new();
    let mut conteo_num: HashMap<(String, i64), usize> = HashMap::new();
    let bordes = |pg: &str| -> Vec<String> {
        let primera = pg.lines().find(|l| !l.trim().is_empty()).map(normalizar);
        let ultima = pg.lines().rev().find(|l| !l.trim().is_empty()).map(normalizar);
        let mut v: Vec<String> = primera.into_iter().collect();
        if let Some(u) = ultima {
            if !v.contains(&u) {
                v.push(u);
            }
        }
        v
    };
    for (n, pg) in paginas.iter().enumerate() {
        let mut vistas_num = HashSet::new();
        for l in bordes(pg) {
            if let Some((clave, valor)) = numero_de_borde(&l) {
                let k = (clave, valor - n as i64);
                if vistas_num.insert(k.clone()) {
                    *conteo_num.entry(k).or_default() += 1;
                }
            }
            *conteo.entry(l).or_default() += 1;
        }
    }
    let repetidas: HashSet<String> = conteo
        .into_iter()
        .filter(|(l, n)| *n >= 3 && !protegidos.contains(&forma_protegida(l)) && !l.is_empty())
        .map(|(l, _)| l)
        .collect();
    let numeradas: HashSet<(String, i64)> = conteo_num
        .into_iter()
        .filter(|(_, n)| *n >= 3)
        .map(|(k, _)| k)
        .collect();
    if repetidas.is_empty() && numeradas.is_empty() {
        return paginas.to_vec();
    }
    paginas
        .iter()
        .enumerate()
        .map(|(n, pg)| {
            let lineas: Vec<&str> = pg.lines().collect();
            let ini = lineas.iter().position(|l| !l.trim().is_empty());
            let fin = lineas.iter().rposition(|l| !l.trim().is_empty());
            let mut deja: Vec<&str> = Vec::with_capacity(lineas.len());
            for (i, l) in lineas.iter().enumerate() {
                let es_borde = Some(i) == ini || Some(i) == fin;
                if es_borde {
                    let norm = normalizar(l);
                    let numerada = numero_de_borde(&norm)
                        .map(|(clave, valor)| numeradas.contains(&(clave, valor - n as i64)))
                        .unwrap_or(false);
                    if !protegidos.contains(&forma_protegida(l)) && (repetidas.contains(&norm) || numerada) {
                        continue;
                    }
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
        // La marca de guion de PDFium (U+0002 / U+FFFE).
        assert_eq!(unir_guiones("con ella se mez\u{2}\nclaban"), "con ella se mezclaban");
        assert_eq!(unir_guiones("psí\u{fffe}quica"), "psíquica");
        assert_eq!(unir_guiones("Jean\u{2}\nPaul"), "Jean-\nPaul");
        assert_eq!(marcas_a_guion("mez\u{2}\nclaban"), "mez-\nclaban");
        // Sin unir: la marca a mitad de línea (palabra ya entera) desaparece.
        assert_eq!(marcas_a_guion("psí\u{fffe}quica"), "psíquica");
        // Letras con diacríticos de otros idiomas también se unen.
        assert_eq!(unir_guiones("élève-\ntes"), "élèvetes");
        assert_eq!(unir_guiones("català-\nment"), "catalàment");
        assert_eq!(unir_guiones("palabra-\n123"), "palabra-\n123");
    }

    #[test]
    fn limpia_invisibles() {
        assert_eq!(limpiar_texto("a\u{ad}gua\u{a0}y\u{feff}b"), "agua yb");
        assert_eq!(limpiar_texto("uno\r\ndos\rtres"), "uno\ndos\ntres");
        // Un nulo en medio cortaba lo pegado desde el portapapeles.
        assert_eq!(limpiar_texto("antes\u{0}después"), "antesdespués");
        assert_eq!(limpiar_texto("a\u{2}b\u{fffe}c\td\u{7}"), "abc\td");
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
        // Los números de página (7, 8, 9) avanzan con la página: fuera.
        assert_eq!(limpias[0], "Texto uno.", "{limpias:?}");
        assert_eq!(limpias[2], "Texto tres.", "{limpias:?}");
        // Con solo 2 páginas repetidas no se toca nada.
        let dos = quitar_repetidos(&paginas[..2], &[]);
        assert_eq!(dos, paginas[..2]);
        // Un título protegido nunca se quita.
        let pro = quitar_repetidos(&paginas, &["Libro X".into()]);
        assert!(pro[..3].iter().all(|p| p.starts_with("Libro X")));
    }

    #[test]
    fn numeros_de_pagina_si_capitulos_no() {
        // «Página N» al pie y un «Capítulo N» que no avanza con la página.
        let paginas: Vec<String> = (0..6)
            .map(|n| {
                let cabeza = if n % 3 == 0 { format!("Capítulo {}\n", n / 3 + 1) } else { String::new() };
                format!("{cabeza}Cuerpo {n}.\nPágina {}", n + 40)
            })
            .collect();
        let limpias = quitar_repetidos(&paginas, &[]);
        assert!(limpias.iter().all(|p| !p.contains("Página")), "{limpias:?}");
        assert!(limpias[0].starts_with("Capítulo 1"), "{limpias:?}");
        assert!(limpias[3].starts_with("Capítulo 2"), "{limpias:?}");
        // Un número suelto que no sigue a la página se queda.
        let raras = vec!["A\n3".to_string(), "B\n3".to_string(), "C\n9".to_string()];
        assert_eq!(quitar_repetidos(&raras, &[]), raras);
        // Folios con cifras separadas por espacio («4 2», «4 3», «4 4»).
        let espaciados = vec![
            "Cuerpo a.\n4 2".to_string(),
            "Cuerpo b.\n4 3".to_string(),
            "Cuerpo c.\n4 4".to_string(),
        ];
        let le = quitar_repetidos(&espaciados, &[]);
        assert_eq!(le, vec!["Cuerpo a.".to_string(), "Cuerpo b.".to_string(), "Cuerpo c.".to_string()]);
        let raros = vec!["A\n3 3".to_string(), "B\n7 7".to_string(), "C\n1 9".to_string()];
        let li = quitar_repetidos(&raros, &[]);
        assert_eq!(li, raros, "números espaciados que no avanzan con la página se quedan");
    }

    #[test]
    fn titulo_protegido_con_numero_correlativo_no_se_quita() {
        // «Capítulo 1..3» en páginas consecutivas avanza igual que la página,
        // pero es el título de un marcador del rango: se conserva.
        let letras = ["Uno", "Dos", "Tres", "Cuatro"];
        let paginas: Vec<String> = (0..4)
            .map(|n| format!("Capítulo {}\nCuerpo {}.\nCierre {}.", n + 1, letras[n], letras[n]))
            .collect();
        let protegidos = vec![
            "Capítulo 1".to_string(),
            "Capítulo 2".to_string(),
            "Capítulo 3".to_string(),
            "Capítulo 4".to_string(),
        ];
        let limpias = quitar_repetidos(&paginas, &protegidos);
        assert_eq!(limpias, paginas, "los títulos protegidos no se quitan aunque avancen con la página");
        // Sin protección, el mismo patrón sí se detecta como numeración.
        let sin = quitar_repetidos(&paginas, &[]);
        assert!(sin.iter().all(|p| !p.starts_with("Capítulo")), "{sin:?}");
    }

    #[test]
    fn fusionar_bordes_no_es_cuadratico() {
        let base = format!("{}parte-", "palabra ".repeat(200));
        let paginas: Vec<String> = (0..3_000).map(|_| base.clone()).chain(std::iter::once("fin".to_string())).collect();
        let t0 = std::time::Instant::now();
        let salida = fusionar_bordes_paginas(&paginas);
        let ms = t0.elapsed().as_millis();
        assert_eq!(salida.len(), 1, "todo queda en un solo párrafo");
        assert!(ms < 2_000, "fusión en tiempo lineal (tardó {ms} ms)");
        assert_eq!(salida[0].matches("partepalabra").count(), 2_999);
    }

    #[test]
    fn titulos_protegidos_con_puntuacion_no_se_quitan() {
        // La línea lleva punto final («Capítulo 1.») y el marcador no: la
        // protección debe comparar por tokens, no por la línea exacta.
        let letras = ["Uno", "Dos", "Tres", "Cuatro"];
        let paginas: Vec<String> = (0..4)
            .map(|n| format!("Capítulo {}.\nCuerpo {}.\nCierre {}.", n + 1, letras[n], letras[n]))
            .collect();
        let protegidos = vec![
            "Capítulo 1".to_string(),
            "Capítulo 2".to_string(),
            "Capítulo 3".to_string(),
            "Capítulo 4".to_string(),
        ];
        assert_eq!(quitar_repetidos(&paginas, &protegidos), paginas);
    }

    #[test]
    fn une_partidas_entre_paginas() {
        assert_eq!(
            fusionar_bordes_paginas(&["una pala-".to_string(), "bra bonita.".to_string()]),
            vec!["una palabra bonita.".to_string()]
        );
        assert_eq!(
            fusionar_bordes_paginas(&["mez\u{2}".to_string(), "claban".to_string()]),
            vec!["mezclaban".to_string()]
        );
        // Con mayúscula al empezar la página siguiente no se fusiona.
        assert_eq!(
            fusionar_bordes_paginas(&["Jean-".to_string(), "Paul llegó.".to_string()]),
            vec!["Jean-".to_string(), "Paul llegó.".to_string()]
        );
        // Letras sin caja (CJK) también encadenan; mayúsculas no.
        assert_eq!(
            fusionar_bordes_paginas(&["漢字-".to_string(), "音楽".to_string()]),
            vec!["漢字音楽".to_string()]
        );
        // Guion suelto de lista/dialogo tampoco.
        assert_eq!(
            fusionar_bordes_paginas(&["casa -".to_string(), "calle".to_string()]),
            vec!["casa -".to_string(), "calle".to_string()]
        );
    }
}
