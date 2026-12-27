//! Markdown y texto plano: encabezados `#` (fuera de bloques de código) o
//! líneas tipo «Capítulo N». Paridad con `entradas_texto` del kit Python.

use super::{Entrada, Destino, con_titulo, nombre_sin_extension};
use std::path::Path;

pub fn leer_texto(ruta: &Path) -> Result<String, String> {
    let datos = std::fs::read(ruta).map_err(|e| format!("no pude leer «{}»: {e}", ruta.display()))?;
    Ok(crate::entorno::decode_text_like_python(&datos))
}

fn encabezado_md(linea: &str) -> Option<(u32, String)> {
    // Hasta 3 espacios de indentación son ATX válido; 4 o más es bloque de
    // código indentado.
    let indent = linea.chars().take_while(|&c| c == ' ').count();
    if indent > 3 {
        return None;
    }
    let t = linea[indent..].trim_end();
    let nivel = t.chars().take_while(|&c| c == '#').count();
    if nivel == 0 || nivel > 6 {
        return None;
    }
    let resto = &t[nivel..];
    if !resto.starts_with(|c: char| c.is_whitespace()) && !resto.is_empty() {
        return None;
    }
    let mut titulo = resto.trim();
    // Cierre ATX: solo los «#» finales precedidos de espacio («## Título ##»
    // → «Título»); un «#» pegado a la última palabra es parte del título
    // («# Curso de C#» no se convierte en «Curso de C»).
    loop {
        let sin = titulo.trim_end_matches('#');
        if sin.len() == titulo.len() {
            break;
        }
        if sin.is_empty() {
            titulo = "";
            break;
        }
        if !sin.ends_with(|c: char| c.is_whitespace()) {
            break;
        }
        titulo = sin.trim_end();
    }
    if titulo.is_empty() {
        None
    } else {
        Some(((nivel - 1) as u32, titulo.to_string()))
    }
}

/// Estado de una valla de bloque de código Markdown: la abre una línea de
/// tres o más `` ` `` o `~` (con o sin lenguaje detrás) y la cierra solo la
/// misma clase de carácter, de longitud igual o mayor y sin texto detrás.
/// Devuelve true si la línea es el delimitador (abre o cierra).
fn revisar_valla(valla: &mut Option<(char, usize)>, linea: &str) -> bool {
    // Con 4 o más espacios de indentación es código indentado, no valla.
    let espacios = linea.chars().take_while(|&c| c == ' ').count();
    if espacios > 3 {
        return false;
    }
    let t = &linea[espacios..];
    let primero = match t.chars().next() {
        Some(c @ ('`' | '~')) => c,
        _ => return false,
    };
    let n = t.chars().take_while(|&c| c == primero).count();
    match *valla {
        None => {
            // La info de una valla de backticks no puede contener backticks:
            // «```x```» en una línea es texto, no una valla que nunca cierra.
            if n >= 3 && !(primero == '`' && t[n..].contains('`')) {
                *valla = Some((primero, n));
                true
            } else {
                false
            }
        }
        Some((c, largo)) => {
            if primero == c && n >= largo && t[n..].trim().is_empty() {
                *valla = None;
                true
            } else {
                false
            }
        }
    }
}

const PALABRAS_CAPITULO: &[&str] = &[
    "capitulo", "parte", "seccion", "libro", "prologo", "epilogo", "introduccion", "conclusion",
    "apendice",
];

const ORDINALES: &[&str] = &[
    "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "primero", "primera", "segundo",
    "segunda", "tercero", "tercera", "cuarto", "cuarta", "quinto", "quinta", "sexto", "sexta",
    "septimo", "septima", "octavo", "octava", "noveno", "novena", "decimo", "decima",
];

/// «CAPÍTULO 1», «Parte I», «Libro segundo»… pero no prosa como «parte de la casa».
pub fn parece_encabezado(linea: &str) -> bool {
    if linea.chars().count() >= 120 {
        return false;
    }
    let recortada = linea.trim_start();
    let primera: String = recortada.chars().take_while(|c| c.is_alphabetic()).collect();
    if primera.is_empty() || !PALABRAS_CAPITULO.contains(&crate::limpieza::sin_tildes(&primera).as_str()) {
        return false;
    }
    // La palabra clave debe ser palabra completa.
    let tras = &recortada[primera.len()..];
    if tras.chars().next().map(|c| c.is_alphabetic()).unwrap_or(false) {
        return false;
    }
    if linea.split_whitespace().count() > 8 {
        return false;
    }
    let resto = tras.trim().trim_matches(|c| matches!(c, ' ' | '.' | ':' | '-' | '–' | '—'));
    if resto.is_empty() {
        return true;
    }
    let termina_punto = linea.trim_end().ends_with('.');
    let primero = resto.split_whitespace().next().unwrap_or("").trim_matches(|c| matches!(c, '.' | ',' | ':' | ';'));
    let primero_ok = primero.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
        || ORDINALES.contains(&crate::limpieza::sin_tildes(primero).as_str());
    if primero_ok {
        // «CAPÍTULO 1.» o «Parte I.» son encabezado; «Capítulo 1 fue el
        // mejor.» es prosa con punto final y no.
        return !(termina_punto && resto.split_whitespace().count() > 1);
    }
    let tiene_mayus = resto.chars().any(|c| c.is_alphabetic() && c.is_uppercase());
    let todo_mayus = resto.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_uppercase());
    tiene_mayus && todo_mayus && !termina_punto
}

pub fn entradas_texto(ruta: &Path) -> Result<Vec<Entrada>, String> {
    let lineas: Vec<String> = leer_texto(ruta)?.lines().map(|s| s.to_string()).collect();
    let mut marcas: Vec<(u32, String, usize)> = Vec::new();
    let mut valla: Option<(char, usize)> = None;
    for (n, linea) in lineas.iter().enumerate() {
        if revisar_valla(&mut valla, linea) || valla.is_some() {
            continue;
        }
        if let Some((nivel, titulo)) = encabezado_md(linea) {
            marcas.push((nivel, titulo, n));
        }
    }
    if marcas.is_empty() {
        // También el respaldo «CAPÍTULO N» sin `#` debe ignorar lo que hay
        // dentro de vallas de código (antes cortaba ahí el capítulo real).
        let mut valla_fb: Option<(char, usize)> = None;
        for (n, linea) in lineas.iter().enumerate() {
            if revisar_valla(&mut valla_fb, linea) || valla_fb.is_some() {
                continue;
            }
            if parece_encabezado(linea) {
                marcas.push((0, linea.trim().to_string(), n));
            }
        }
    }
    if marcas.is_empty() {
        return Ok(vec![Entrada::new(0, nombre_sin_extension(ruta), Destino::Linea(0))]);
    }
    Ok(marcas
        .into_iter()
        .map(|(nivel, titulo, n)| Entrada::new(nivel, titulo, Destino::Linea(n)))
        .collect())
}

pub fn texto_capitulo_texto(ruta: &Path, entradas: &[Entrada], i: usize, incluir_hijos: bool) -> Result<String, String> {
    let lineas: Vec<String> = leer_texto(ruta)?.lines().map(|s| s.to_string()).collect();
    let ini = match entradas.get(i).and_then(|e| match &e.destino { Destino::Linea(n) => Some(*n), _ => None }) {
        Some(n) => n,
        None if i >= entradas.len() => return Err("índice de entrada fuera de rango".to_string()),
        None => return Err("la entrada no es de texto plano".into()),
    };
    let hasta = super::cierre(entradas, i, incluir_hijos, |e| matches!(e.destino, Destino::Linea(_)))
        .map(|e| match e.destino { Destino::Linea(n) => n, _ => lineas.len() })
        .unwrap_or(lineas.len());
    if ini >= lineas.len() {
        if ini == 0 {
            return Ok(con_titulo(&entradas[i].titulo, ""));
        }
        return Err(format!(
            "«{}» cambió desde que se leyó su índice; vuelve a abrirlo.",
            ruta.display()
        ));
    }
    let fin = hasta.min(lineas.len()).max(ini);
    let mut cuerpo: Vec<String> = Vec::new();
    let mut valla: Option<(char, usize)> = None;
    for linea in &lineas[ini..fin] {
        if revisar_valla(&mut valla, linea) || valla.is_some() {
            cuerpo.push(linea.clone());
            continue;
        }
        match encabezado_md(linea) {
            Some((_, titulo)) => cuerpo.push(titulo),
            None => cuerpo.push(linea.clone()),
        }
    }
    Ok(con_titulo(&entradas[i].titulo, cuerpo.join("\n").trim()))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Write;

    fn temporal(nombre: &str, contenido: &[u8]) -> std::path::PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("sumatra-libra-test-{nombre}-{}", std::process::id()));
        std::fs::write(&p, contenido).unwrap();
        let _ = std::io::stderr().flush();
        p
    }

    #[test]
    fn markdown_y_texto() {
        let md = temporal("capitulos.md", b"# Uno\n\nTexto uno.\n\n## Uno A\n\nSub.\n\n# Dos\n\nTexto dos.\n");
        let e = entradas_texto(&md).unwrap();
        assert_eq!(e.iter().map(|x| x.titulo.as_str()).collect::<Vec<_>>(), vec!["Uno", "Uno A", "Dos"]);
        assert_eq!(
            texto_capitulo_texto(&md, &e, 0, true).unwrap(),
            "Uno\n\nTexto uno.\n\nUno A\n\nSub."
        );
        assert_eq!(texto_capitulo_texto(&md, &e, 2, true).unwrap(), "Dos\n\nTexto dos.");
        // «Copiar solo esta sección»: el padre sin sus subsecciones.
        assert_eq!(texto_capitulo_texto(&md, &e, 0, false).unwrap(), "Uno\n\nTexto uno.");

        let txt = temporal("capitulos.txt", "Introducción\n\nAlgo.\n\nCAPÍTULO 1\n\nCuerpo uno.\n\nCAPÍTULO 2\n\nCuerpo dos.\n".as_bytes());
        let e = entradas_texto(&txt).unwrap();
        assert_eq!(texto_capitulo_texto(&txt, &e, 1, true).unwrap(), "CAPÍTULO 1\n\nCuerpo uno.");

        let codigo = temporal("codigo.md", b"# Uno\n\n```\n# no es capitulo\n```\n\n# Dos\n");
        let e = entradas_texto(&codigo).unwrap();
        assert_eq!(e.iter().map(|x| x.titulo.as_str()).collect::<Vec<_>>(), vec!["Uno", "Dos"]);

        let prosa = temporal("prosa.txt", "parte de la casa estaba vacía.\n\nCAPÍTULO 1\n\nCuerpo.\n".as_bytes());
        let e = entradas_texto(&prosa).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].titulo, "CAPÍTULO 1");

        // UTF-16 del Bloc de notas.
        let mut u16bytes = vec![0xFFu8, 0xFE];
        for u in "CAPÍTULO 1\n\nCuerpo.\n".encode_utf16() {
            u16bytes.extend_from_slice(&u.to_le_bytes());
        }
        let unico = temporal("unico.txt", &u16bytes);
        let e = entradas_texto(&unico).unwrap();
        assert_eq!(texto_capitulo_texto(&unico, &e, 0, true).unwrap(), "CAPÍTULO 1\n\nCuerpo.");
        let _ = std::fs::remove_file(&md);
    }

    #[test]
    fn encabezados_de_texto_plano() {
        assert!(parece_encabezado("Libro segundo"));
        assert!(parece_encabezado("Capítulo primero"));
        assert!(!parece_encabezado("Capítulo 1 fue el mejor."));
        assert!(!parece_encabezado("parte de la casa estaba vacía"));
        // Un punto final no quita el encabezado si es «Palabra + número/ordinal».
        assert!(parece_encabezado("CAPÍTULO 1."));
        assert!(parece_encabezado("Parte I."));
        assert!(!parece_encabezado("PARTE DE LA CASA ESTABA VACÍA."));
    }

    #[test]
    fn markdown_almohadilla_final_no_se_come_el_titulo() {
        assert_eq!(encabezado_md("# Curso de C#"), Some((0, "Curso de C#".to_string())));
        assert_eq!(encabezado_md("## Título ##"), Some((1, "Título".to_string())));
        assert_eq!(encabezado_md("### Cierre ###  "), Some((2, "Cierre".to_string())));
        assert_eq!(encabezado_md("# ###"), None);
    }

    #[test]
    fn valla_mas_larga_no_se_cierra_con_tres() {
        let md = b"# Uno\n\n````markdown\n```\n# no es capitulo\n```\n````\n\n# Dos\n";
        let ruta = temporal("valla-larga.md", md);
        let e = entradas_texto(&ruta).unwrap();
        assert_eq!(e.iter().map(|x| x.titulo.as_str()).collect::<Vec<_>>(), vec!["Uno", "Dos"]);
        assert!(texto_capitulo_texto(&ruta, &e, 0, true).unwrap().contains("# no es capitulo"));
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn archivo_acortado_no_entra_en_panico() {
        let ruta = temporal("se-acorta.md", b"# Uno\n\nTexto.\n# Dos\n\nMas.\n");
        let e = entradas_texto(&ruta).unwrap();
        // El archivo cambia (se acorta) entre leer el índice y copiar.
        std::fs::write(&ruta, b"# Uno\n").unwrap();
        let r = texto_capitulo_texto(&ruta, &e, 1, true);
        assert!(r.is_err(), "fuera de rango tras acortarse: {r:?}");
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn fallback_capitulo_no_corta_en_codigo() {
        let texto = "CAPÍTULO 1\n\nTexto uno.\n\n```\nCAPÍTULO 99\n```\n\nMás texto.\n\nCAPÍTULO 2\n\nTexto dos.\n";
        let ruta = temporal("fallback-valla.txt", texto.as_bytes());
        let e = entradas_texto(&ruta).unwrap();
        assert_eq!(e.iter().map(|x| x.titulo.as_str()).collect::<Vec<_>>(), vec!["CAPÍTULO 1", "CAPÍTULO 2"]);
        let t0 = texto_capitulo_texto(&ruta, &e, 0, true).unwrap();
        assert!(t0.contains("Más texto."), "no se trunca en la valla: {t0}");
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn valla_indentada_cuatro_espacios_es_codigo_no_valla() {
        let texto = "# Uno\n\n    ```\n# Dos oculto\n\nTexto dos.\n";
        let ruta = temporal("valla-indent.md", texto.as_bytes());
        let e = entradas_texto(&ruta).unwrap();
        assert_eq!(e.iter().map(|x| x.titulo.as_str()).collect::<Vec<_>>(), vec!["Uno", "Dos oculto"]);
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn texto_indice_y_destinos_ajenos_no_paniquean() {
        let ruta = temporal("api-robusta.md", b"# Uno\n\na\n# Dos\n\nb\n");
        let e = entradas_texto(&ruta).unwrap();
        assert!(texto_capitulo_texto(&ruta, &e, 99, true).is_err());
        // Una entrada de otro formato (Bloque) NO es un corte válido para un
        // capítulo de líneas: `cierre` la descarta.
        let mixtas = vec![
            super::Entrada::new(0, "Uno", Destino::Linea(0)),
            super::Entrada::new(0, "Ajeno", Destino::Bloque(1)),
        ];
        let c = super::super::cierre(&mixtas, 0, false, |e| matches!(e.destino, Destino::Linea(_)));
        assert!(c.is_none(), "ningún corte Linea posterior: c={c:?}");
        assert!(super::super::cierre(&e, 99, false, |_| true).is_none());
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn atx_con_hasta_tres_espacios_y_valla_con_backtick_en_info() {
        assert_eq!(encabezado_md("  ## Dos"), Some((1, "Dos".to_string())));
        assert_eq!(encabezado_md("   # Tres"), Some((0, "Tres".to_string())));
        assert_eq!(encabezado_md("    # Cuatro"), None);
        // «```x```» en una línea no abre valla: los # siguientes son títulos.
        let ruta = temporal("inline.md", b"```x```\n# Uno\n\n## Dos\n");
        let e = entradas_texto(&ruta).unwrap();
        assert_eq!(e.iter().map(|x| x.titulo.as_str()).collect::<Vec<_>>(), vec!["Uno", "Dos"]);
        let _ = std::fs::remove_file(&ruta);
    }
}
