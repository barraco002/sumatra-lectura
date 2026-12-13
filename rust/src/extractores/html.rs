//! HTML suelto (no necesariamente XML): parser por bloques propio, como el
//! `_BloquesHTML` del kit Python. Mayúsculas, etiquetas sin cerrar, `<head>`
//! saltado y `br`/`div`/`td` como bloques separados. Incluye el decodificador
//! de entidades que también usa el extractor EPUB.

use super::{Entrada, Destino, con_titulo, nombre_sin_extension};
use std::path::Path;

/// Entidades con nombre frecuentes en libros (las numéricas van aparte).
/// El Python usaba `html.unescape` completo; esto cubre el subconjunto real
/// de los EPUB/HTML en español e inglés.
pub fn entidad_con_nombre(nombre: &str) -> Option<String> {
    let s: &str = match nombre {
        "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", "apos" => "'",
        "nbsp" => " ", "iexcl" => "¡", "iquest" => "¿",
        "aacute" => "á", "eacute" => "é", "iacute" => "í", "oacute" => "ó", "uacute" => "ú",
        "Aacute" => "Á", "Eacute" => "É", "Iacute" => "Í", "Oacute" => "Ó", "Uacute" => "Ú",
        "agrave" => "à", "egrave" => "è", "igrave" => "ì", "ograve" => "ò", "ugrave" => "ù",
        "Agrave" => "À", "Egrave" => "È", "Igrave" => "Ì", "Ograve" => "Ò", "Ugrave" => "Ù",
        "acirc" => "â", "ecirc" => "ê", "icirc" => "î", "ocirc" => "ô", "ucirc" => "û",
        "Acirc" => "Â", "Ecirc" => "Ê", "Icirc" => "Î", "Ocirc" => "Ô", "Ucirc" => "Û",
        "atilde" => "ã", "otilde" => "õ", "Atilde" => "Ã", "Otilde" => "Õ",
        "auml" => "ä", "euml" => "ë", "iuml" => "ï", "ouml" => "ö", "uuml" => "ü",
        "Auml" => "Ä", "Euml" => "Ë", "Iuml" => "Ï", "Ouml" => "Ö", "Uuml" => "Ü",
        "ntilde" => "ñ", "Ntilde" => "Ñ", "ccedil" => "ç", "Ccedil" => "Ç",
        "szlig" => "ß", "oslash" => "ø", "Oslash" => "Ø", "ae" => "æ", "AE" => "Æ",
        "oe" => "œ", "OE" => "Œ",
        "mdash" => "—", "ndash" => "–", "hellip" => "…", "mldr" => "…",
        "ldquo" => "“", "rdquo" => "”", "lsquo" => "‘", "rsquo" => "’",
        "laquo" => "«", "raquo" => "»", "lsaquo" => "‹", "rsaquo" => "›",
        "cent" => "¢", "pound" => "£", "euro" => "€", "yen" => "¥",
        "copy" => "©", "reg" => "®", "trade" => "™",
        "bull" => "•", "middot" => "·", "deg" => "°", "plusmn" => "±",
        "times" => "×", "divide" => "÷", "frac12" => "½", "frac14" => "¼", "frac34" => "¾",
        "alpha" => "α", "beta" => "β", "gamma" => "γ", "delta" => "δ", "omega" => "ω",
        "infin" => "∞", "ne" => "≠", "le" => "≤", "ge" => "≥",
        "larr" => "←", "rarr" => "→", "uarr" => "↑", "darr" => "↓", "harr" => "↔",
        "dagger" => "†", "Dagger" => "‡", "permil" => "‰",
        "prime" => "′", "Prime" => "″",
        // Variantes en mayúscula de HTML5 y espacios/guiones invisibles que
        // traen muchos EPUB (antes se perdían como un espacio).
        "AMP" => "&", "LT" => "<", "GT" => ">", "QUOT" => "\"",
        "shy" => "\u{ad}", "zwnj" => "\u{200c}", "zwj" => "\u{200d}", "lrm" => "", "rlm" => "",
        "thinsp" => "\u{2009}", "ensp" => "\u{2002}", "emsp" => "\u{2003}",
        "sbquo" => "‚", "bdquo" => "„", "sect" => "§", "para" => "¶", "ordf" => "ª", "ordm" => "º",
        "sup1" => "¹", "sup2" => "²", "sup3" => "³", "not" => "¬", "micro" => "µ",
        "acute" => "´", "uml" => "¨", "cedil" => "¸", "macr" => "¯", "curren" => "¤", "brvbar" => "¦",
        "minus" => "−", "lowast" => "∗", "sim" => "∼", "asymp" => "≈", "equiv" => "≡",
        "Alpha" => "Α", "Beta" => "Β", "Gamma" => "Γ", "Delta" => "Δ", "Omega" => "Ω",
        "epsilon" => "ε", "zeta" => "ζ", "eta" => "η", "theta" => "θ", "iota" => "ι", "kappa" => "κ",
        "lambda" => "λ", "mu" => "μ", "nu" => "ν", "xi" => "ξ", "omicron" => "ο", "pi" => "π",
        "rho" => "ρ", "sigma" => "σ", "sigmaf" => "ς", "tau" => "τ", "upsilon" => "υ", "phi" => "φ",
        "chi" => "χ", "psi" => "ψ", "Theta" => "Θ", "Lambda" => "Λ", "Pi" => "Π", "Sigma" => "Σ",
        "Phi" => "Φ", "Psi" => "Ψ",
        _ => return None,
    };
    Some(s.to_string())
}

/// Decodifica `&nombre;`, `&#123;` y `&#x1F;`. Devuelve None si no se reconoce.
pub fn decodificar_entidad(entidad: &str) -> Option<String> {
    let interior = entidad.trim().trim_start_matches('&').trim_end_matches(';');
    if let Some(num) = interior.strip_prefix("#x").or_else(|| interior.strip_prefix("#X")) {
        return u32::from_str_radix(num, 16).ok().and_then(char::from_u32).map(|c| c.to_string());
    }
    if let Some(num) = interior.strip_prefix('#') {
        return num.parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string());
    }
    entidad_con_nombre(interior)
}

/// Sustituye las entidades de un fragmento de texto/HTML.
pub fn decodificar_entidades(texto: &str) -> String {
    let mut salida = String::with_capacity(texto.len());
    let chars: Vec<char> = texto.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' {
            let mut j = i + 1;
            while j < chars.len() && j - i <= 12 && (chars[j].is_alphanumeric() || chars[j] == '#') {
                j += 1;
            }
            if j < chars.len() && chars[j] == ';' && j > i + 1 {
                let entidad: String = chars[i..=j].iter().collect();
                if let Some(s) = decodificar_entidad(&entidad) {
                    salida.push_str(&s);
                    i = j + 1;
                    continue;
                }
            }
        }
        salida.push(chars[i]);
        i += 1;
    }
    salida
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bloque {
    /// 0 = párrafo; 1–6 = encabezado h1–h6.
    pub nivel: u32,
    pub texto: String,
}

const BLOQUES: &[&str] = &[
    "p", "div", "li", "blockquote", "pre", "tr", "td", "th", "figcaption", "dt", "dd", "caption",
    "section", "article", "header", "footer", "table",
];
const SALTAR: &[&str] = &["script", "style", "head"];

fn colapsar(texto: &str) -> String {
    texto.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct Lector {
    bloques: Vec<Bloque>,
    actual: Vec<String>,
    encabezado: Option<u32>,
    saltar: usize,
}

impl Lector {
    fn cerrar(&mut self) {
        let texto = colapsar(&self.actual.concat());
        if !texto.is_empty() {
            self.bloques.push(Bloque { nivel: 0, texto });
        }
        self.actual.clear();
    }

    fn abrir(&mut self, tag: &str) {
        if SALTAR.contains(&tag) {
            self.saltar += 1;
            return;
        }
        if self.saltar > 0 {
            return;
        }
        if tag == "br" {
            if self.encabezado.is_some() {
                self.actual.push(" ".into());
            } else {
                self.cerrar();
            }
            return;
        }
        if let Some(n) = tag.strip_prefix('h').filter(|r| r.len() == 1 && r.chars().next().map(|c| ('1'..='6').contains(&c)).unwrap_or(false)) {
            if self.encabezado.is_none() {
                self.cerrar();
                self.encabezado = n.parse().ok();
            }
        } else if BLOQUES.contains(&tag) && self.encabezado.is_none() {
            self.cerrar();
        }
    }

    fn cerrar_tag(&mut self, tag: &str) {
        if SALTAR.contains(&tag) {
            self.saltar = self.saltar.saturating_sub(1);
            return;
        }
        if self.saltar > 0 {
            return;
        }
        if self.encabezado.map(|n| format!("h{n}")).as_deref() == Some(tag) {
            let nivel = self.encabezado.take().unwrap_or(1);
            let texto = colapsar(&self.actual.concat());
            if !texto.is_empty() {
                self.bloques.push(Bloque { nivel, texto });
            }
            self.actual.clear();
        } else if BLOQUES.contains(&tag) && self.encabezado.is_none() {
            self.cerrar();
        }
    }

    fn texto(&mut self, t: &str) {
        if self.saltar == 0 {
            self.actual.push(decodificar_entidades(t));
        }
    }
}

/// Convierte un HTML suelto en bloques de texto y encabezados.
pub fn bloques_de_html(contenido: &str) -> Vec<Bloque> {
    let mut lector = Lector { bloques: Vec::new(), actual: Vec::new(), encabezado: None, saltar: 0 };
    let chars: Vec<char> = contenido.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            // Comentarios y declaraciones.
            if chars.get(i + 1) == Some(&'!') {
                if chars.get(i + 2) == Some(&'-') && chars.get(i + 3) == Some(&'-') {
                    i += 4;
                    while i + 1 < chars.len() && !(chars[i] == '-' && chars[i + 1] == '-') {
                        i += 1;
                    }
                    i = (i + 2).min(chars.len());
                } else {
                    while i < chars.len() && chars[i] != '>' {
                        i += 1;
                    }
                    i += 1;
                }
                continue;
            }
            let mut j = i + 1;
            let cierre = chars.get(j) == Some(&'/');
            if cierre {
                j += 1;
            }
            let ini = j;
            while j < chars.len() && chars[j].is_alphanumeric() {
                j += 1;
            }
            if j == ini {
                // No es etiqueta: el '<' es texto.
                lector.texto("<");
                i += 1;
                continue;
            }
            let tag: String = chars[ini..j].iter().collect::<String>().to_lowercase();
            // Saltar hasta el '>' respetando comillas.
            let mut comilla: Option<char> = None;
            while j < chars.len() {
                let c = chars[j];
                match comilla {
                    Some(q) => {
                        if c == q {
                            comilla = None;
                        }
                    }
                    None => {
                        if c == '"' || c == '\'' {
                            comilla = Some(c);
                        } else if c == '>' {
                            break;
                        }
                    }
                }
                j += 1;
            }
            if cierre {
                lector.cerrar_tag(&tag);
            } else {
                lector.abrir(&tag);
            }
            i = (j + 1).min(chars.len());
        } else {
            let ini = i;
            while i < chars.len() && chars[i] != '<' {
                i += 1;
            }
            let texto: String = chars[ini..i].iter().collect();
            lector.texto(&texto);
        }
    }
    lector.cerrar();
    lector.bloques
}

pub fn bloques_html(ruta: &Path) -> Result<Vec<Bloque>, String> {
    let contenido = super::texto::leer_texto(ruta)?;
    Ok(bloques_de_html(&contenido))
}

pub fn entradas_html(ruta: &Path) -> Result<Vec<Entrada>, String> {
    let bloques = bloques_html(ruta)?;
    let mut entradas: Vec<Entrada> = bloques
        .iter()
        .enumerate()
        .filter(|(_, b)| b.nivel > 0)
        .map(|(k, b)| Entrada::new(b.nivel - 1, b.texto.clone(), Destino::Bloque(k)))
        .collect();
    if entradas.is_empty() {
        entradas.push(Entrada::new(0, nombre_sin_extension(ruta), Destino::Bloque(0)));
    }
    Ok(entradas)
}

pub fn texto_capitulo_html(ruta: &Path, entradas: &[Entrada], i: usize, incluir_hijos: bool) -> Result<String, String> {
    let bloques = bloques_html(ruta)?;
    let ini = match entradas[i].destino {
        Destino::Bloque(k) => k,
        _ => return Err("la entrada no es de HTML".into()),
    };
    let hasta = super::cierre(entradas, i, incluir_hijos, |_| true)
        .map(|e| match e.destino { Destino::Bloque(k) => k, _ => bloques.len() })
        .unwrap_or(bloques.len());
    let textos: Vec<&str> = bloques[ini..hasta.min(bloques.len())].iter().map(|b| b.texto.as_str()).collect();
    Ok(con_titulo(&entradas[i].titulo, &textos.join("\n\n")))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn html_suelto_mayusculas_y_bloques() {
        let bloques = bloques_de_html(
            "<HTML><HEAD><META charset=\"utf-8\"><TITLE>X</TITLE></HEAD><BODY><H1>Uno</H1><P>linea uno<BR>linea dos<IMG src=\"x.png\"></P><H1>Dos</H1><P>dos</P></BODY></HTML>",
        );
        let textos: Vec<&str> = bloques.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(textos, vec!["Uno", "linea uno", "linea dos", "Dos", "dos"]);
        assert_eq!(bloques[0].nivel, 1);
    }

    #[test]
    fn div_br_y_celdas_no_se_pegan() {
        let ruta = std::env::temp_dir().join("sumatra-libra-bloques.html");
        std::fs::write(
            &ruta,
            "<html><body><h1>Uno</h1><div>linea uno</div><div>linea dos</div><p>a<br>b</p><table><tr><td>celda a</td><td>celda b</td></tr></table></body></html>",
        )
        .unwrap();
        let e = entradas_html(&ruta).unwrap();
        let t = texto_capitulo_html(&ruta, &e, 0, true).unwrap();
        assert!(t.contains("linea uno\n\nlinea dos"), "{t}");
        assert!(t.contains("a\n\nb"), "{t}");
        assert!(t.contains("celda a") && t.contains("celda b") && !t.contains("celda acelda"), "{t}");

        std::fs::write(&ruta, "<html><head><title>TituloPagina</title></head><body><h1>Uno<br>Dos</h1><p>x</p></body></html>").unwrap();
        let e = entradas_html(&ruta).unwrap();
        assert_eq!(e[0].titulo, "Uno Dos");
        assert!(!texto_capitulo_html(&ruta, &e, 0, true).unwrap().contains("TituloPagina"));
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn entradas_y_texto_exactos_via_fichero() {
        // G8: filas 10/20 del inventario — vía `entradas_html`/
        // `texto_capitulo_html`, no solo por bloques.
        let ruta = std::env::temp_dir().join(format!("sumatra-libra-g8-{}.html", std::process::id()));
        std::fs::write(
            &ruta,
            "<HTML><HEAD><META charset=\"utf-8\"><TITLE>X</TITLE></HEAD><BODY><H1>Uno</H1><P>linea uno<BR>linea dos<IMG src=\"x.png\"></P><H1>Dos</H1><P>dos</P></BODY></HTML>",
        )
        .unwrap();
        let e = entradas_html(&ruta).unwrap();
        assert_eq!(e.iter().map(|x| x.titulo.as_str()).collect::<Vec<_>>(), vec!["Uno", "Dos"]);
        assert_eq!(texto_capitulo_html(&ruta, &e, 0, true).unwrap(), "Uno\n\nlinea uno\n\nlinea dos");
        assert_eq!(texto_capitulo_html(&ruta, &e, 1, true).unwrap(), "Dos\n\ndos");
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn entidades() {
        assert_eq!(decodificar_entidades("Cap&iacute;tulo&nbsp;1"), "Capítulo 1");
        assert_eq!(decodificar_entidades("Uno&mdash;dos &#8212; tres"), "Uno—dos — tres");
    }
}
