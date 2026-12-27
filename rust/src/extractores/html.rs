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

/// Carácter de una referencia numérica HTML (`&#128;`…): C1 (0x80–0x9F) se
/// mapea como windows-1252 y 0/sures/inválidos dan U+FFFD, como el navegador.
fn caracter_numerico(codigo: u32) -> char {
    match codigo {
        0 | 0xD800..=0xDFFF | 0x110000.. => '\u{FFFD}',
        0x80..=0x9F => crate::entorno::cp1252_char(codigo as u8),
        n => char::from_u32(n).unwrap_or('\u{FFFD}'),
    }
}

/// Decodifica `&nombre;`, `&#123;` y `&#x1F;`. Devuelve None si no se reconoce.
pub fn decodificar_entidad(entidad: &str) -> Option<String> {
    let interior = entidad.trim().trim_start_matches('&').trim_end_matches(';');
    if let Some(num) = interior.strip_prefix("#x").or_else(|| interior.strip_prefix("#X")) {
        return u32::from_str_radix(num, 16).ok().map(|c| caracter_numerico(c).to_string());
    }
    if let Some(num) = interior.strip_prefix('#') {
        return num.parse::<u32>().ok().map(|c| caracter_numerico(c).to_string());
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
            // El nombre de entidad HTML más largo tiene 31 letras.
            while j < chars.len() && j - i <= 32 && (chars[j].is_alphanumeric() || chars[j] == '#') {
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
    /// Etiquetas abiertas que se saltan (head/script/style), en orden.
    saltar: Vec<String>,
}

impl Lector {
    fn saltando(&self) -> bool {
        !self.saltar.is_empty()
    }

    fn cerrar(&mut self) {
        let texto = colapsar(&self.actual.concat());
        if !texto.is_empty() {
            self.bloques.push(Bloque { nivel: 0, texto });
        }
        self.actual.clear();
    }

    fn cerrar_encabezado(&mut self) {
        if let Some(nivel) = self.encabezado.take() {
            let texto = colapsar(&self.actual.concat());
            if !texto.is_empty() {
                self.bloques.push(Bloque { nivel, texto });
            }
            self.actual.clear();
        }
    }

    fn abrir(&mut self, tag: &str) {
        // Un `<body>` sin `</head>` cierra el head implícitamente: si no, el
        // contador de salto quedaría a >0 y se perdería todo el libro.
        if tag == "body"
            && self.saltar.iter().any(|t| t == "head")
            && !self.saltar.iter().any(|t| t == "script" || t == "style")
        {
            self.saltar.retain(|t| t != "head");
        }
        if SALTAR.contains(&tag) {
            // `<head><script>…</script></head>` SÍ apila script encima de
            // head (para que un `</head>` escrito dentro del JS no cierre el
            // head antes de tiempo); dentro de script/style ya abierto, un
            // `<style>` es texto crudo y NO se apila (evita salto fantasma).
            let tope = self.saltar.last().map(String::as_str);
            if tope.is_none() || (tope == Some("head") && tag != "head") {
                self.saltar.push(tag.to_string());
            }
            return;
        }
        if self.saltando() {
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
        let nivel_h = tag
            .strip_prefix('h')
            .filter(|r| r.len() == 1 && r.chars().next().map(|c| ('1'..='6').contains(&c)).unwrap_or(false))
            .and_then(|n| n.parse::<u32>().ok());
        if let Some(n) = nivel_h {
            // En HTML un encabezado no admite otro encabezado dentro ni un
            // bloque de párrafo: `<h1>Uno<p>Texto<h2>Dos` cierra implícitamente
            // el `<h1>` en `<p>` (y abre un `<h2>` nuevo en «Dos»). Antes
            // todo quedaba dentro del h1 y el índice se reducía a un título
            // gigante con el cuerpo pegado.
            self.cerrar_encabezado();
            self.cerrar();
            self.encabezado = Some(n);
        } else if BLOQUES.contains(&tag) {
            self.cerrar_encabezado();
            self.cerrar();
        }
    }

    fn cerrar_tag(&mut self, tag: &str) {
        if SALTAR.contains(&tag) {
            // Solo cierra el tope de la pila (LIFO real): un `</head>` dentro
            // de un `<script>` abierto en head no cierra el head.
            if self.saltar.last().map(String::as_str) == Some(tag) {
                self.saltar.pop();
            }
            return;
        }
        if self.saltando() {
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
        if !self.saltando() {
            self.actual.push(decodificar_entidades(t));
        }
    }

    fn texto_literal(&mut self, t: &str) {
        if !self.saltando() {
            self.actual.push(t.to_string());
        }
    }

    /// Cierre al EOF: un encabezado sin cerrar conserva su nivel en vez de
    /// salir como párrafo nivel 0 (y perder el capítulo del índice).
    fn cerrar_final(&mut self) {
        if self.encabezado.is_some() {
            self.cerrar_encabezado();
        } else {
            self.cerrar();
        }
    }
}

/// ¿Empieza en `i` el patrón ASCII `patron`?
fn empieza_en(chars: &[char], i: usize, patron: &str) -> bool {
    patron.chars().enumerate().all(|(k, c)| chars.get(i + k) == Some(&c))
}

/// Convierte un HTML suelto en bloques de texto y encabezados.
pub fn bloques_de_html(contenido: &str) -> Vec<Bloque> {
    let mut lector = Lector { bloques: Vec::new(), actual: Vec::new(), encabezado: None, saltar: Vec::new() };
    let chars: Vec<char> = contenido.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            // Comentarios <!-- ... --> (hasta el primer «-->»; si no cierra,
            // el resto es comentario y no texto con un «>» suelto).
            if empieza_en(&chars, i, "<!--") {
                i += 4;
                let mut cerrado = false;
                while i + 2 < chars.len() {
                    if chars[i] == '-' && chars[i + 1] == '-' && chars[i + 2] == '>' {
                        i += 3;
                        cerrado = true;
                        break;
                    }
                    i += 1;
                }
                if !cerrado {
                    break;
                }
                continue;
            }
            // Instrucciones de proceso (<?xml ... ?>): fuera, no son texto.
            if chars.get(i + 1) == Some(&'?') {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '?' && chars[i + 1] == '>') {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
                continue;
            }
            // <![CDATA[ ... ]]>: texto literal (sin decodificar entidades).
            if empieza_en(&chars, i, "<![CDATA[") {
                let inicio = i + 9;
                let mut j = inicio;
                while j + 2 < chars.len() && !(chars[j] == ']' && chars[j + 1] == ']' && chars[j + 2] == '>') {
                    j += 1;
                }
                let literal: String = chars[inicio..j.min(chars.len())].iter().collect();
                lector.texto_literal(&literal);
                i = if j + 2 < chars.len() { j + 3 } else { chars.len() };
                continue;
            }
            // Otras declaraciones (<!DOCTYPE ...>).
            if chars.get(i + 1) == Some(&'!') {
                while i < chars.len() && chars[i] != '>' {
                    i += 1;
                }
                i = (i + 1).min(chars.len());
                continue;
            }
            let mut j = i + 1;
            let cierre = chars.get(j) == Some(&'/');
            if cierre {
                j += 1;
            }
            // Una etiqueta empieza por letra ASCII: «a < 3» o «<3» es texto.
            if chars.get(j).is_none_or(|c| !c.is_ascii_alphabetic()) {
                lector.texto("<");
                i += 1;
                continue;
            }
            let ini = j;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '-' || chars[j] == ':') {
                j += 1;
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
            // Autocierre (<script src="x.js"/>, <div/>, <br/>): no deja
            // abierta la etiqueta (antes un <head/> o <script/> silenciaba
            // todo el resto del archivo).
            let autocierre = j < chars.len() && j > ini && chars[j - 1] == '/';
            if cierre {
                lector.cerrar_tag(&tag);
            } else {
                lector.abrir(&tag);
                if autocierre {
                    lector.cerrar_tag(&tag);
                }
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
    lector.cerrar_final();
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
    let ini = match entradas.get(i).and_then(|e| match &e.destino { Destino::Bloque(k) => Some(*k), _ => None }) {
        Some(k) => k,
        None if i >= entradas.len() => return Err("índice de entrada fuera de rango".to_string()),
        None => return Err("la entrada no es de HTML".into()),
    };
    let hasta = super::cierre(entradas, i, incluir_hijos, |e| matches!(e.destino, Destino::Bloque(_)))
        .map(|e| match e.destino { Destino::Bloque(k) => k, _ => bloques.len() })
        .unwrap_or(bloques.len());
    if ini >= bloques.len() {
        if ini == 0 {
            return Ok(con_titulo(&entradas[i].titulo, ""));
        }
        return Err(format!(
            "«{}» cambió desde que se leyó su índice; vuelve a abrirlo.",
            ruta.display()
        ));
    }
    let fin = hasta.min(bloques.len()).max(ini);
    let textos: Vec<&str> = bloques[ini..fin].iter().map(|b| b.texto.as_str()).collect();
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
        // Referencias numéricas C1 (cp1252) y nulas como en HTML5.
        assert_eq!(decodificar_entidades("&#146;hola&#147;"), "’hola“");
        assert_eq!(decodificar_entidades("a&#0;b"), "a\u{FFFD}b");
        assert_eq!(decodificar_entidades("&shy;x"), "\u{ad}x");
        assert_eq!(decodificar_entidades("&AMP;&lt;&gt;&QUOT;"), "&<>\"");
    }

    #[test]
    fn comentarios_declaraciones_y_cdata() {
        // Antes «-->» dejaba un «>» como texto.
        let b = bloques_de_html("<html><body><p>Hola<!-- nota --> mundo</p></body></html>");
        assert_eq!(b[0].texto, "Hola mundo");
        // <?xml ...?> y CDATA no salen como texto ni se corrompen.
        let b = bloques_de_html("<?xml version=\"1.0\"?><html><body><h1>Uno</h1><p>a<![CDATA[<b>x & y</b>]]>b</p></body></html>");
        assert_eq!(b[0].texto, "Uno");
        assert_eq!(b[1].texto, "a<b>x & y</b>b");
        // Comentario sin cerrar: no se cuelga ni inventa texto.
        let b = bloques_de_html("<p>visible</p><!-- sin cerrar");
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].texto, "visible");
    }

    #[test]
    fn h_sin_cerrar_se_cierra_al_siguiente_bloque_o_encabezado() {
        let b = bloques_de_html("<html><body><h1>Título Uno<p>Cuerpo uno largo.<h2>Sección Dos<p>Cuerpo dos.</body></html>");
        let titulos: Vec<&str> = b.iter().filter(|x| x.nivel > 0).map(|x| x.texto.as_str()).collect();
        assert_eq!(titulos, vec!["Título Uno", "Sección Dos"]);
        assert!(b.iter().any(|x| x.texto == "Cuerpo uno largo."));
        assert!(b.iter().any(|x| x.texto == "Cuerpo dos."));
    }

    #[test]
    fn cierre_head_dentro_de_script_no_fuga_el_js() {
        let html = "<html><head><script>var s = \"</head><h1>Fake</h1>\";</script></head><body><h1>Real</h1><p>Cuerpo real.</p></body></html>";
        let ruta = std::env::temp_dir().join(format!("libra-html-script-head-{}.html", std::process::id()));
        std::fs::write(&ruta, html).unwrap();
        let e = entradas_html(&ruta).unwrap();
        assert_eq!(e.len(), 1, "solo la entrada real: {e:?}");
        assert_eq!(e[0].titulo, "Real");
        let t = texto_capitulo_html(&ruta, &e, 0, true).unwrap();
        assert!(t.contains("Cuerpo real.") && !t.contains("Fake"));
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn html_indice_fuera_de_rango_no_paniquea() {
        let ruta = std::env::temp_dir().join(format!("libra-html-oob-{}.html", std::process::id()));
        std::fs::write(&ruta, "<h1>Uno</h1><p>x</p>").unwrap();
        let e = entradas_html(&ruta).unwrap();
        assert!(texto_capitulo_html(&ruta, &e, 99, true).is_err());
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn menos_que_en_texto_y_head_sin_cerrar() {
        // «<3» o «a < b» no son etiquetas: no deben comerse el texto.
        let b = bloques_de_html("<p>Te quiero <3 y 2 < 3.</p>");
        assert_eq!(b[0].texto, "Te quiero <3 y 2 < 3.");
        // HTML5 sin </head>: el body y su texto no se pierden.
        let b = bloques_de_html("<html><head><title>X</title><body><h1>Título</h1><p>Cuerpo.</p></body></html>");
        assert_eq!(b.iter().map(|x| x.texto.as_str()).collect::<Vec<_>>(), vec!["Título", "Cuerpo."]);
        // Etiqueta autocerrada de script no silencia lo que sigue.
        let b = bloques_de_html("<script src=\"x.js\"/><p>Después.</p>");
        assert_eq!(b[0].texto, "Después.");
    }

    #[test]
    fn encabezado_sin_cerrar_conserva_nivel_y_script_anidado_no_salta() {
        // Sin </h1> al EOF el título era un párrafo nivel 0 y el índice caía
        // al nombre de archivo.
        let b = bloques_de_html("<h1>Título sin cierre");
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].nivel, 1);
        assert_eq!(b[0].texto, "Título sin cierre");
        // Una etiqueta de salto dentro de un script es texto crudo: no deja
        // un salto fantasma que se coma lo que sigue.
        let b = bloques_de_html("<script>var s = \"<style>\";</script><p>Real.</p>");
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].texto, "Real.");
    }
}
